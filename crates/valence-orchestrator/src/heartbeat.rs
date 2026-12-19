use crate::engine::Orchestrator;
use crate::error::OrchestratorError;
use chrono::{DateTime, Datelike, Timelike, Utc};
use serde::{Deserialize, Serialize};
use valence_core::TaskSpec;
use valence_gemini::ModelAdapter;

/// Pure-Rust 5-field cron expression (`minute hour day_of_month month day_of_week`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    raw: String,
    minute: CronField,
    hour: CronField,
    dom: CronField,
    month: CronField,
    dow: CronField,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CronField {
    Any,
    /// `*/every`, counted from the field's first value (`start`).
    Step {
        start: u32,
        every: u32,
    },
    Values(Vec<u32>),
}

impl CronExpr {
    /// Parses a standard 5-field cron expression.
    pub fn parse(expr: &str) -> Result<Self, OrchestratorError> {
        let parts: Vec<&str> = expr.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(OrchestratorError::InvalidCron {
                expr: expr.to_owned(),
                reason: format!("expected 5 space-separated fields, found {}", parts.len()),
            });
        }
        Ok(Self {
            raw: expr.trim().to_owned(),
            minute: parse_field(parts[0], 0, 59, expr)?,
            hour: parse_field(parts[1], 0, 23, expr)?,
            dom: parse_field(parts[2], 1, 31, expr)?,
            month: parse_field(parts[3], 1, 12, expr)?,
            dow: parse_field(parts[4], 0, 6, expr)?,
        })
    }

    /// Returns `true` when `dt` (truncated to minute precision) matches the expression. As in
    /// cron, when day of month and day of week are both given (neither starts with `*`),
    /// matching either one is enough. `dt` is read in its own clock: pass a local time to
    /// match local wall-clock times.
    #[must_use]
    pub fn matches(&self, dt: impl Datelike + Timelike) -> bool {
        self.minute.matches(dt.minute())
            && self.hour.matches(dt.hour())
            && self.month.matches(dt.month())
            && match (&self.dom, &self.dow) {
                (CronField::Values(_), CronField::Values(_)) => {
                    self.dom.matches(dt.day())
                        || self.dow.matches(dt.weekday().num_days_from_sunday())
                }
                _ => {
                    self.dom.matches(dt.day())
                        && self.dow.matches(dt.weekday().num_days_from_sunday())
                }
            }
    }

    /// Original cron expression text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

impl CronField {
    fn matches(&self, value: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Step { start, every } => value.saturating_sub(*start).is_multiple_of(*every),
            Self::Values(vals) => vals.contains(&value),
        }
    }
}

fn parse_field(
    raw: &str,
    min: u32,
    max: u32,
    full_expr: &str,
) -> Result<CronField, OrchestratorError> {
    if raw == "*" {
        return Ok(CronField::Any);
    }
    if let Some(step_str) = raw.strip_prefix("*/") {
        let step: u32 = step_str
            .parse()
            .map_err(|_| OrchestratorError::InvalidCron {
                expr: full_expr.to_owned(),
                reason: format!("invalid step `{raw}`"),
            })?;
        let span = max - min + 1;
        if step == 0 || step > span {
            return Err(OrchestratorError::InvalidCron {
                expr: full_expr.to_owned(),
                reason: format!("step must be between 1 and {span}"),
            });
        }
        return Ok(CronField::Step {
            start: min,
            every: step,
        });
    }

    let mut values = Vec::new();
    for segment in raw.split(',') {
        if let Some((a, b)) = segment.split_once('-') {
            let start: u32 = a.parse().map_err(|_| OrchestratorError::InvalidCron {
                expr: full_expr.to_owned(),
                reason: format!("invalid range `{segment}`"),
            })?;
            let end: u32 = b.parse().map_err(|_| OrchestratorError::InvalidCron {
                expr: full_expr.to_owned(),
                reason: format!("invalid range `{segment}`"),
            })?;
            if start > end || start < min || end > max {
                return Err(OrchestratorError::InvalidCron {
                    expr: full_expr.to_owned(),
                    reason: format!("range `{segment}` out of bounds {min}..={max}"),
                });
            }
            values.extend(start..=end);
        } else {
            let v: u32 = segment
                .parse()
                .map_err(|_| OrchestratorError::InvalidCron {
                    expr: full_expr.to_owned(),
                    reason: format!("invalid number `{segment}`"),
                })?;
            if v < min || v > max {
                return Err(OrchestratorError::InvalidCron {
                    expr: full_expr.to_owned(),
                    reason: format!("value {v} out of bounds {min}..={max}"),
                });
            }
            values.push(v);
        }
    }
    Ok(CronField::Values(values))
}

/// Scheduled task registered with `HeartbeatScheduler`.
#[derive(Debug, Clone)]
pub struct HeartbeatTask {
    /// Unique identifier.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Parsed 5-field schedule.
    pub cron: CronExpr,
    /// Prompt executed when due.
    pub prompt: String,
    /// Last UTC minute this task executed (prevents double-firing within the same minute).
    pub last_run_minute: Option<i64>,
}

/// Summary of a single `HeartbeatScheduler::tick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatReport {
    /// Number of tasks skipped (not due -> 0 tokens spent).
    pub skipped_idle: usize,
    /// Identifiers of tasks executed during this tick.
    pub executed_ids: Vec<String>,
    /// One `"<task id>: <error>"` line per due task that failed during this tick.
    #[serde(default)]
    pub failures: Vec<String>,
}

/// Zero-idle scheduler waking the orchestrator strictly when a cron task is due.
#[derive(Debug, Default)]
pub struct HeartbeatScheduler {
    tasks: Vec<HeartbeatTask>,
}

impl HeartbeatScheduler {
    /// Creates an empty scheduler.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a scheduled task.
    pub fn add_task(&mut self, task: HeartbeatTask) {
        self.tasks.push(task);
    }

    /// Evaluates due tasks at `now`. Idle tasks consume zero model calls or tokens.
    /// A failing task is reported in `failures` and does not stop the remaining due tasks;
    /// it counts as run for this minute, so it is not retried until its next cron match.
    pub async fn tick<A: ModelAdapter + 'static>(
        &mut self,
        now: DateTime<Utc>,
        orchestrator: &mut Orchestrator<A>,
    ) -> Result<HeartbeatReport, OrchestratorError> {
        let minute_epoch = now.timestamp().div_euclid(60);
        let mut skipped_idle = 0;
        let mut executed_ids = Vec::new();
        let mut failures = Vec::new();

        for task in &mut self.tasks {
            let already_ran = task.last_run_minute == Some(minute_epoch);
            if already_ran || !task.cron.matches(now) {
                skipped_idle += 1;
                continue;
            }
            let spec = TaskSpec::new(format!("hb-{}", task.id), task.prompt.clone());
            task.last_run_minute = Some(minute_epoch);
            match orchestrator.run_task(&spec).await {
                Ok(_) => executed_ids.push(task.id.clone()),
                Err(e) => failures.push(format!("{}: {e}", task.id)),
            }
        }

        Ok(HeartbeatReport {
            skipped_idle,
            executed_ids,
            failures,
        })
    }
}

/// Least-privilege permissions block matching Antigravity `/automation` `sidecar.json` schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPermissionsBlueprint {
    /// Explicit scoped `access_grants` (never wildcards).
    pub access_grants: Vec<String>,
}

/// Antigravity `/automation` `sidecar.json` blueprint generated by `valence heartbeat --export-sidecar`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravitySidecarBlueprint {
    pub builtin: String,
    pub args: Vec<String>,
    pub restart_policy: String,
    pub display_name: String,
    pub description: String,
    pub agent_permissions: AgentPermissionsBlueprint,
}

/// Builds a least-privilege Antigravity `sidecar.json` blueprint without writing to user config or auto-enabling.
#[must_use]
pub fn build_antigravity_sidecar(
    display_name: impl Into<String>,
    iana_timezone: &str,
    cron_5_field: &str,
    prompt: impl Into<String>,
    access_grants: Vec<String>,
) -> AntigravitySidecarBlueprint {
    let name = display_name.into();
    let prompt_str = prompt.into();
    let schedule_arg = format!("CRON_TZ={iana_timezone} {cron_5_field}");

    AntigravitySidecarBlueprint {
        builtin: "schedule".to_owned(),
        args: vec![
            schedule_arg,
            "agentapi".to_owned(),
            "new-conversation".to_owned(),
            "--".to_owned(),
            prompt_str.clone(),
        ],
        restart_policy: "always".to_owned(),
        display_name: name.clone(),
        description: format!(
            "Scheduled Valence automation ({cron_5_field} {iana_timezone}): {prompt_str}"
        ),
        agent_permissions: AgentPermissionsBlueprint { access_grants },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::sync::Arc;
    use tempfile::tempdir;
    use valence_core::{EventLedger, TokenUsage};
    use valence_gemini::{MockScriptedAdapter, ModelResponse, PrefixFrame};
    use valence_sentinel::Sentinel;
    use valence_tools::ToolRegistry;

    #[test]
    fn steps_count_from_the_field_start_and_two_day_fields_are_alternatives() {
        let at = |day, hour, minute| {
            Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
                .unwrap()
        };

        let quarter_hours = CronExpr::parse("*/15 * * * *").unwrap();
        assert!(quarter_hours.matches(at(3, 7, 0)) && quarter_hours.matches(at(3, 7, 45)));
        assert!(!quarter_hours.matches(at(3, 7, 10)));

        // Days start at 1: every second day is the 1st, 3rd, 5th...
        let every_other_day = CronExpr::parse("0 0 */2 * *").unwrap();
        assert!(every_other_day.matches(at(1, 0, 0)) && every_other_day.matches(at(31, 0, 0)));
        assert!(!every_other_day.matches(at(2, 0, 0)));

        // Day of month and day of week both given: either one is enough, as in cron.
        // 1 December 2026 is a Tuesday, the 7th a Monday.
        let first_or_monday = CronExpr::parse("0 9 1 * 1").unwrap();
        assert!(first_or_monday.matches(at(1, 9, 0)) && first_or_monday.matches(at(7, 9, 0)));
        assert!(!first_or_monday.matches(at(8, 9, 0)));
        // With only one of them given, the other still has to hold.
        let mondays = CronExpr::parse("0 9 * * 1").unwrap();
        assert!(mondays.matches(at(7, 9, 0)) && !mondays.matches(at(1, 9, 0)));

        // A step larger than the field is a typo, not a schedule.
        assert!(CronExpr::parse("*/100 * * * *").is_err());
        assert!(CronExpr::parse("0 */24 * * *").is_ok());
    }

    #[tokio::test]
    async fn heartbeat_burns_zero_tokens_when_idle_and_wakes_when_due() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("Valence", Vec::new(), tools.compact_catalog());
        let adapter = Arc::new(MockScriptedAdapter::new(vec![ModelResponse {
            text: "Audit clean.".to_owned(),
            tool_calls: Vec::new(),
            usage: TokenUsage::default(),
            model_id: "gemini-4-hydrogen".to_owned(),
        }]));
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            Default::default(),
        );

        let mut scheduler = HeartbeatScheduler::new();
        scheduler.add_task(HeartbeatTask {
            id: "audit".to_owned(),
            name: "Daily Audit".to_owned(),
            cron: CronExpr::parse("0 9 * * *").unwrap(),
            prompt: "Run audit".to_owned(),
            last_run_minute: None,
        });

        // 08:59 -> idle, zero adapter calls
        let idle_time = Utc.with_ymd_and_hms(2026, 12, 15, 8, 59, 0).unwrap();
        let r1 = scheduler.tick(idle_time, &mut orch).await.unwrap();
        assert_eq!(r1.skipped_idle, 1);
        assert!(r1.executed_ids.is_empty());
        assert!(adapter.recorded_requests().is_empty());

        // 09:00 -> wakes once
        let due_time = Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap();
        let r2 = scheduler.tick(due_time, &mut orch).await.unwrap();
        assert_eq!(r2.executed_ids, vec!["audit"]);
        assert_eq!(adapter.recorded_requests().len(), 1);
    }

    #[tokio::test]
    async fn heartbeat_reports_failed_task_and_continues_with_the_rest() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tools = ToolRegistry::with_standard_tools(dir.path());
        let frame = PrefixFrame::new("Valence", Vec::new(), tools.compact_catalog());
        // Empty script: every model call fails.
        let adapter = Arc::new(MockScriptedAdapter::new(Vec::new()));
        let mut orch = Orchestrator::new(
            Arc::clone(&adapter),
            sentinel,
            tools,
            frame,
            EventLedger::in_memory(),
            Default::default(),
        );

        let mut scheduler = HeartbeatScheduler::new();
        for id in ["first", "second"] {
            scheduler.add_task(HeartbeatTask {
                id: id.to_owned(),
                name: id.to_owned(),
                cron: CronExpr::parse("* * * * *").unwrap(),
                prompt: "Run audit".to_owned(),
                last_run_minute: None,
            });
        }

        let now = Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap();
        let report = scheduler.tick(now, &mut orch).await.unwrap();
        assert!(report.executed_ids.is_empty());
        assert_eq!(report.failures.len(), 2, "{:?}", report.failures);
        assert!(report.failures[1].starts_with("second: "));

        // Same minute again: the failed tasks are not retried.
        let calls = adapter.recorded_requests().len();
        let again = scheduler.tick(now, &mut orch).await.unwrap();
        assert_eq!(again.skipped_idle, 2);
        assert_eq!(adapter.recorded_requests().len(), calls);
    }

    #[test]
    fn sidecar_blueprint_matches_antigravity_automation_contract() {
        let bp = build_antigravity_sidecar(
            "Daily Valence Audit",
            "Europe/Berlin",
            "0 9 * * *",
            "Audit ledger",
            vec!["command(valence ledger verify)".to_owned()],
        );
        assert_eq!(bp.builtin, "schedule");
        assert_eq!(bp.restart_policy, "always");
        assert_eq!(bp.args[0], "CRON_TZ=Europe/Berlin 0 9 * * *");
        assert_eq!(bp.args[1], "agentapi");
        assert_eq!(bp.args[2], "new-conversation");
        assert_eq!(bp.args[3], "--");
        assert_eq!(bp.args[4], "Audit ledger");
    }
}
