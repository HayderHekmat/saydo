//! Routines: saved tasks the UI server sends into a chat when their Schedule falls due
//! (ADR 0009). The Heartbeat looks once a minute at the active folder; every Routine Run is
//! kept in `.saydo/routine-runs.json`, which agents cannot write.

use crate::error::UiError;
use chrono::{DateTime, Duration, Local, NaiveDateTime, Timelike, Utc};
use saydo_core::ModelChoice;
use saydo_orchestrator::CronExpr;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex as StdMutex, PoisonError};
use tokio::sync::Mutex;
use uuid::Uuid;

/// A saved task of one folder, with its Schedule and the chat that receives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub name: String,
    /// When it falls due: a 5-field cron expression in this computer's local time.
    pub cron: String,
    /// The agent or team whose chat receives the task.
    pub target: String,
    pub task: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Spending limit per run; none keeps the limit a typed message would have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_usd: Option<f64>,
    /// Why Saydo switched the Routine off, shown until it is switched on again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<String>,
    /// Optional pre-check script path relative to `.saydo/scripts/`.
    /// If its last non-empty stdout line is `{"wakeAgent": false}`, the run succeeds at $0.00.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_script: Option<String>,
    /// Optional UTC cutoff time; once reached, the routine auto-pauses with zero model calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<DateTime<Utc>>,
    /// Optional per-routine model/provider override (e.g. a cheaper model for polling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<ModelChoice>,
}

/// Directory inside each Cell holding allowed routine pre-check scripts.
pub const ROUTINE_SCRIPTS_DIR: &str = ".saydo/scripts";

/// Resolves a routine pre-check script strictly inside `<cell>/.saydo/scripts/`.
/// Rejects empty paths, NUL bytes, parent traversal (`..`), absolute paths, and symlink escapes.
pub fn resolve_check_script(cell: &Path, raw: &str) -> Result<PathBuf, UiError> {
    let cleaned = raw.replace('\\', "/").trim().to_owned();
    if cleaned.is_empty() || cleaned.contains('\0') {
        return Err(UiError::BadRequest(
            "check_script must be a relative path inside .saydo/scripts/".to_owned(),
        ));
    }
    if cleaned.starts_with('/')
        || cleaned.chars().nth(1) == Some(':')
        || cleaned.split('/').any(|seg| seg == "..")
    {
        return Err(UiError::BadRequest(
            "check_script cannot use absolute paths or `..`".to_owned(),
        ));
    }
    let root = cell.join(".saydo").join("scripts");
    let root_canon = fs::canonicalize(&root).map_err(|_| {
        UiError::BadRequest(format!(
            "check script `{cleaned}` not found (create it in {ROUTINE_SCRIPTS_DIR}/)"
        ))
    })?;
    let candidate = root.join(&cleaned);
    let canon = fs::canonicalize(&candidate).map_err(|_| {
        UiError::BadRequest(format!(
            "check script `{cleaned}` not found in {ROUTINE_SCRIPTS_DIR}/"
        ))
    })?;
    if !canon.starts_with(&root_canon) || !canon.is_file() {
        return Err(UiError::BadRequest(
            "check_script must point to a file strictly inside .saydo/scripts/".to_owned(),
        ));
    }
    Ok(canon)
}

/// Returns `false` only when the last non-empty stdout line is JSON with `"wakeAgent": false`.
#[must_use]
pub fn should_wake_agent(stdout: &str) -> bool {
    let Some(last) = stdout.lines().rev().find(|l| !l.trim().is_empty()) else {
        return true;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(last.trim()) else {
        return true;
    };
    val.get("wakeAgent").and_then(serde_json::Value::as_bool) != Some(false)
}

/// Returns `true` if `routine` has passed its `ends_at` cutoff timestamp.
#[must_use]
pub fn is_expired(routine: &Routine, now: DateTime<Utc>) -> bool {
    routine.ends_at.is_some_and(|end| now >= end)
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Done,
    Failed,
    Missed,
}

/// One time a Routine fell due, or was started with Run now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineRun {
    pub id: String,
    /// The local time it fell due; none for Run now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<NaiveDateTime>,
    pub started_at: DateTime<Utc>,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl RoutineRun {
    fn new(due: Option<NaiveDateTime>, status: RunStatus, note: Option<&str>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            due,
            started_at: Utc::now(),
            status,
            cost_usd: None,
            note: note.map(str::to_owned),
        }
    }
}

/// Runs kept per Routine; older ones are still in the activity log.
pub const KEPT_RUNS: usize = 20;
/// Failed runs in a row that switch a Routine off.
pub const FAILURES_TO_PAUSE: usize = 3;
/// How far back missed times are looked for after a gap.
const LOOKBACK_DAYS: i64 = 31;
/// A due time this close to now still runs; older ones were missed.
const ON_TIME_MINUTES: i64 = 2;

pub const MISSED_CLOSED: &str = "Saydo was not running, or this folder was not open";
pub const MISSED_BUSY: &str = "the previous run was still waiting for the chat";

/// The runs of each Routine (oldest first) and the last local minute the Heartbeat handled.
#[derive(Debug, Default, Serialize, Deserialize)]
struct RunBook {
    #[serde(default)]
    checked_until: Option<NaiveDateTime>,
    #[serde(default)]
    runs: HashMap<String, Vec<RoutineRun>>,
}

/// One writer at a time for every folder's run book.
// ponytail: one lock for all folders; per-folder locks if many folders run Routines at once.
static BOOK_LOCK: Mutex<()> = Mutex::const_new(());
/// Runs going on in this process. A run marked Running that is not here was cut off when
/// Saydo stopped.
static ACTIVE: LazyLock<StdMutex<HashSet<String>>> = LazyLock::new(StdMutex::default);

fn active() -> std::sync::MutexGuard<'static, HashSet<String>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn book_path(cell: &Path) -> PathBuf {
    cell.join(".saydo").join("routine-runs.json")
}

fn load_book(cell: &Path) -> RunBook {
    fs::read_to_string(book_path(cell))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

async fn update_book<R>(cell: &Path, change: impl FnOnce(&mut RunBook) -> R) -> Result<R, UiError> {
    let _guard = BOOK_LOCK.lock().await;
    let mut book = load_book(cell);
    let out = change(&mut book);
    let text = serde_json::to_string_pretty(&book)?;
    fs::create_dir_all(cell.join(".saydo"))?;
    fs::write(book_path(cell), text)?;
    Ok(out)
}

fn push_run(runs: &mut Vec<RoutineRun>, run: RoutineRun) {
    runs.push(run);
    let extra = runs.len().saturating_sub(KEPT_RUNS);
    runs.drain(..extra);
}

/// The runs of every Routine of `cell`, newest first. A run left Running by a stopped
/// Saydo shows as Failed.
pub async fn runs_of(cell: &Path) -> HashMap<String, Vec<RoutineRun>> {
    let _guard = BOOK_LOCK.lock().await;
    let mut runs = load_book(cell).runs;
    let active = active();
    for list in runs.values_mut() {
        for run in list.iter_mut() {
            settle_cut_off(run, &active);
        }
        list.reverse();
    }
    runs
}

fn settle_cut_off(run: &mut RoutineRun, active: &HashSet<String>) {
    if run.status == RunStatus::Running && !active.contains(&run.id) {
        run.status = RunStatus::Failed;
        run.note = Some("Saydo stopped before the run finished".to_owned());
    }
}

/// This computer's local time, to the minute.
#[must_use]
pub fn local_minute() -> NaiveDateTime {
    let now = Local::now().naive_local();
    now.with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(now)
}

/// The local time zone as an offset, such as `UTC+01:00`.
#[must_use]
pub fn zone_label() -> String {
    format!("UTC{}", Local::now().format("%:z"))
}

/// The next `count` local minutes after `after` that `cron` falls due, within a year.
// ponytail: walks minute by minute (up to ~527k checks for a rare cron, a few ms); jump by
// field if a preview ever feels slow.
#[must_use]
pub fn next_times(cron: &CronExpr, after: NaiveDateTime, count: usize) -> Vec<NaiveDateTime> {
    let mut found = Vec::new();
    let mut at = after;
    for _ in 0..366 * 24 * 60 {
        at += Duration::minutes(1);
        if cron.matches(at) {
            found.push(at);
            if found.len() == count {
                break;
            }
        }
    }
    found
}

/// What the minutes `(from, now]` mean for one Routine.
#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    Run(NaiveDateTime),
    Missed(NaiveDateTime, &'static str),
}

/// Plans one Routine over `(from, now]`: its latest due time within the last
/// [`ON_TIME_MINUTES`] runs, unless the previous run is still `busy`; the latest older one
/// was missed. Several missed times count once.
#[must_use]
pub fn plan(cron: &CronExpr, from: NaiveDateTime, now: NaiveDateTime, busy: bool) -> Vec<Due> {
    let on_time_after = now - Duration::minutes(ON_TIME_MINUTES);
    let (mut late, mut on_time) = (None, None);
    let mut at = from.max(now - Duration::days(LOOKBACK_DAYS));
    while at < now {
        at += Duration::minutes(1);
        if cron.matches(at) {
            if at > on_time_after {
                on_time = Some(at);
            } else {
                late = Some(at);
            }
        }
    }
    let mut plan = Vec::new();
    if let Some(at) = late {
        plan.push(Due::Missed(at, MISSED_CLOSED));
    }
    if let Some(at) = on_time {
        plan.push(if busy {
            Due::Missed(at, MISSED_BUSY)
        } else {
            Due::Run(at)
        });
    }
    plan
}

/// One look at `cell` at local minute `now`: records missed times and returns the runs to
/// start, already recorded as Running and marked as going on.
pub async fn due_runs(
    cell: &Path,
    routines: &[Routine],
    now: NaiveDateTime,
) -> Result<Vec<(Routine, ActiveRun)>, UiError> {
    update_book(cell, |book| {
        let from = book.checked_until.unwrap_or(now - Duration::minutes(1));
        // The clock went back (daylight saving ends): those minutes were handled already.
        if now <= from {
            return Vec::new();
        }
        book.checked_until = Some(now);
        let mut active = active();
        let mut starts = Vec::new();
        for routine in routines.iter().filter(|r| r.enabled) {
            let Ok(cron) = CronExpr::parse(&routine.cron) else {
                continue;
            };
            // A Routine the run book has never seen was made (or first switched on) after the last
            // look: nothing before this minute was missed.
            let seen = book.runs.contains_key(&routine.id);
            let from = if seen {
                from
            } else {
                from.max(now - Duration::minutes(1))
            };
            let runs = book.runs.entry(routine.id.clone()).or_default();
            runs.iter_mut().for_each(|run| settle_cut_off(run, &active));
            let busy = runs.last().is_some_and(|r| r.status == RunStatus::Running);
            for due in plan(&cron, from, now, busy) {
                match due {
                    Due::Missed(at, why) => {
                        push_run(
                            runs,
                            RoutineRun::new(Some(at), RunStatus::Missed, Some(why)),
                        );
                    }
                    Due::Run(at) => {
                        let run = RoutineRun::new(Some(at), RunStatus::Running, None);
                        active.insert(run.id.clone());
                        starts.push((routine.clone(), ActiveRun(run.id.clone())));
                        push_run(runs, run);
                    }
                }
            }
        }
        starts
    })
    .await
}

/// Records a Run now, marked as going on; refused while the Routine already has a run going.
pub async fn start_manual_run(cell: &Path, routine_id: &str) -> Result<ActiveRun, UiError> {
    update_book(cell, |book| {
        let mut active = active();
        let runs = book.runs.entry(routine_id.to_owned()).or_default();
        runs.iter_mut().for_each(|run| settle_cut_off(run, &active));
        if runs.last().is_some_and(|r| r.status == RunStatus::Running) {
            return Err(UiError::BadRequest(
                "this routine is running already".to_owned(),
            ));
        }
        let run = RoutineRun::new(None, RunStatus::Running, None);
        active.insert(run.id.clone());
        let started = ActiveRun(run.id.clone());
        push_run(runs, run);
        Ok(started)
    })
    .await?
}

/// A run going on in this process, marked from the moment it is recorded so no reader
/// takes it for a cut-off run; dropping it unmarks the run.
#[derive(Debug)]
pub struct ActiveRun(String);

impl ActiveRun {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.0
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        active().remove(&self.0);
    }
}

/// Stores how a run ended. True when the Routine has now failed
/// [`FAILURES_TO_PAUSE`] times in a row and should be switched off.
pub async fn finish_run(
    cell: &Path,
    routine_id: &str,
    run_id: &str,
    status: RunStatus,
    cost_usd: Option<f64>,
    note: Option<String>,
) -> Result<bool, UiError> {
    update_book(cell, |book| {
        let runs = book.runs.entry(routine_id.to_owned()).or_default();
        if let Some(run) = runs.iter_mut().find(|r| r.id == run_id) {
            run.status = status;
            run.cost_usd = cost_usd;
            run.note = note;
        }
        let finished: Vec<RunStatus> = runs
            .iter()
            .rev()
            .map(|r| r.status)
            .filter(|s| matches!(s, RunStatus::Done | RunStatus::Failed))
            .take(FAILURES_TO_PAUSE)
            .collect();
        finished.len() == FAILURES_TO_PAUSE && finished.iter().all(|s| *s == RunStatus::Failed)
    })
    .await
}

/// Forgets the runs of a removed Routine.
pub async fn forget(cell: &Path, routine_id: &str) -> Result<(), UiError> {
    update_book(cell, |book| {
        book.runs.remove(routine_id);
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use tempfile::tempdir;

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .and_then(|d| d.and_hms_opt(hour, minute, 0))
            .expect("valid time")
    }

    fn cron(expr: &str) -> CronExpr {
        CronExpr::parse(expr).expect("valid cron")
    }

    #[test]
    fn plans_on_time_runs_missed_gaps_and_busy_chats() {
        let daily = cron("0 9 * * *");
        assert_eq!(
            plan(&daily, at(21, 8, 59), at(21, 9, 0), false),
            vec![Due::Run(at(21, 9, 0))]
        );
        assert!(plan(&daily, at(21, 9, 0), at(21, 9, 1), false).is_empty());
        // Closed over two mornings: one Missed, nothing runs late.
        assert_eq!(
            plan(&daily, at(19, 12, 0), at(21, 12, 0), false),
            vec![Due::Missed(at(21, 9, 0), MISSED_CLOSED)]
        );
        assert_eq!(
            plan(&daily, at(21, 8, 59), at(21, 9, 0), true),
            vec![Due::Missed(at(21, 9, 0), MISSED_BUSY)]
        );
        // 22 December 2026 is a Tuesday: weekdays at 09:00 next fall on Tue, Wed, Thu.
        assert_eq!(
            next_times(&cron("0 9 * * 1-5"), at(21, 9, 0), 3),
            vec![at(22, 9, 0), at(23, 9, 0), at(24, 9, 0)]
        );
    }

    #[tokio::test]
    async fn due_runs_are_recorded_and_three_failures_pause() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join(".saydo")).expect("dir");
        let routine = Routine {
            id: "r1".to_owned(),
            name: "Daily".to_owned(),
            cron: "* * * * *".to_owned(),
            target: "verifier".to_owned(),
            task: "check".to_owned(),
            enabled: true,
            budget_usd: None,
            paused_reason: None,
            check_script: None,
            ends_at: None,
            choice: None,
        };
        let routines = [routine];
        let started = due_runs(dir.path(), &routines, at(21, 9, 1)).await.unwrap();
        assert_eq!(started.len(), 1);
        // Marked as going on from the moment it is recorded.
        assert_eq!(
            runs_of(dir.path()).await["r1"][0].status,
            RunStatus::Running
        );
        // The same minute again does nothing.
        assert!(
            due_runs(dir.path(), &routines, at(21, 9, 1))
                .await
                .unwrap()
                .is_empty()
        );
        // As if Saydo had stopped: the next look settles the run as cut off.
        drop(started);
        let next = due_runs(dir.path(), &routines, at(21, 9, 2)).await.unwrap();
        assert_eq!(next.len(), 1);
        drop(next);
        let runs = runs_of(dir.path()).await;
        assert_eq!(runs["r1"][1].status, RunStatus::Failed);
        assert_eq!(runs["r1"][0].status, RunStatus::Failed, "shown as cut off");

        // A run going on blocks Run now; three failures in a row pause, a success resets.
        let mut paused = Vec::new();
        for status in [
            RunStatus::Done,
            RunStatus::Failed,
            RunStatus::Failed,
            RunStatus::Failed,
        ] {
            let run = start_manual_run(dir.path(), "r1").await.unwrap();
            assert!(start_manual_run(dir.path(), "r1").await.is_err());
            paused.push(
                finish_run(dir.path(), "r1", run.id(), status, None, None)
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(paused, [false, false, false, true]);

        // Two days later a new Routine joins: the gap is missed only by the one that existed.
        let nightly = Routine {
            id: "r2".to_owned(),
            cron: "0 3 * * *".to_owned(),
            ..routines[0].clone()
        };
        let both = [routines[0].clone(), nightly];
        drop(due_runs(dir.path(), &both, at(23, 12, 0)).await.unwrap());
        let runs = runs_of(dir.path()).await;
        // r1 (every minute) runs now and missed the gap before it.
        assert_eq!(runs["r1"][1].status, RunStatus::Missed);
        assert!(runs["r2"].is_empty(), "{:?}", runs["r2"]);
    }

    #[test]
    fn check_script_wake_gate_and_jail_work() {
        assert!(!should_wake_agent("log line\n{\"wakeAgent\": false}\n"));
        assert!(!should_wake_agent("{\"wakeAgent\":false}"));
        assert!(should_wake_agent("{\"wakeAgent\": true}"));
        assert!(should_wake_agent("plain output"));
        assert!(should_wake_agent(""));

        let dir = tempdir().expect("tempdir");
        let scripts = dir.path().join(".saydo").join("scripts");
        fs::create_dir_all(&scripts).unwrap();
        let ok_file = scripts.join("poll.py");
        fs::write(&ok_file, "print('{\"wakeAgent\": false}')").unwrap();
        assert!(resolve_check_script(dir.path(), "poll.py").is_ok());
        assert!(resolve_check_script(dir.path(), "../secret.py").is_err());
        assert!(resolve_check_script(dir.path(), "/etc/passwd").is_err());
        assert!(resolve_check_script(dir.path(), "missing.py").is_err());
    }

    #[test]
    fn routine_ends_at_and_model_choice_deserialize() {
        let past = Utc::now() - Duration::minutes(5);
        let r: Routine = serde_json::from_value(serde_json::json!({
            "id": "r-temp",
            "name": "Temp watch",
            "cron": "*/5 * * * *",
            "target": "verifier",
            "task": "check build",
            "ends_at": past.to_rfc3339(),
            "check_script": "poll.sh",
            "choice": { "model": "gemini-2.5-flash" }
        }))
        .unwrap();
        assert!(is_expired(&r, Utc::now()));
        assert_eq!(r.check_script.as_deref(), Some("poll.sh"));
        assert_eq!(
            r.choice.as_ref().and_then(|c| c.model.as_deref()),
            Some("gemini-2.5-flash")
        );
    }
}
