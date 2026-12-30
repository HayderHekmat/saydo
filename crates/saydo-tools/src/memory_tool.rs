use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use chrono::{DateTime, Utc};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Default maximum number of active episodic memories kept in `.saydo/episodes.jsonl`
/// before least-recently-used non-pinned records overflow into `.saydo/memory-archive.jsonl`.
pub const DEFAULT_MAX_ACTIVE_EPISODES: usize = 200;

/// Single episodic observation recorded in `.saydo/episodes.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeRecord {
    /// UTC timestamp when recorded.
    pub timestamp: DateTime<Utc>,
    /// Logical topic or tag (e.g., `"build"`, `"gemini-cache"`).
    pub topic: String,
    /// Concise factual observation.
    pub fact: String,
    /// Last time this memory was created, recalled, or restored (for LRU soft-archiving).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_accessed: Option<DateTime<Utc>>,
    /// Essential memories marked `pinned` never overflow into the archive.
    #[serde(default)]
    pub pinned: bool,
}

/// Content-addressed provenance proof binding a Dream-drafted Skill Capsule to immutable
/// `EventLedger` trace hashes, episodic evidence, and its `skill_scan` security verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateSpec {
    /// Deterministic SHA-256 hex digest over canonical skill name, body, `trace_refs`, and `evidence_refs`.
    pub id: String,
    /// Drafted skill identifier (`<slug>-playbook`).
    pub skill_name: String,
    /// Sorted immutable `EventLedger` trace references (`ledger:<seq>:<hash_prefix>`).
    pub trace_refs: Vec<String>,
    /// Sorted episodic evidence references (`episode:<topic>:<count>`).
    pub evidence_refs: Vec<String>,
    /// Static `saydo_sentinel::scan_skill_markdown` verdict.
    pub scan_verdict: saydo_sentinel::SkillScanVerdict,
    /// Cumulative `skill_scan` risk score (`0..=100`).
    pub scan_risk_score: u8,
}

impl CandidateSpec {
    /// Builds a canonically sorted, SHA-256 content-addressed `CandidateSpec`.
    #[must_use]
    pub fn new(
        skill_name: impl Into<String>,
        body: &str,
        mut trace_refs: Vec<String>,
        mut evidence_refs: Vec<String>,
        scan_verdict: saydo_sentinel::SkillScanVerdict,
        scan_risk_score: u8,
    ) -> Self {
        let skill_name = skill_name.into();
        for r in &mut trace_refs {
            *r = r.trim().to_owned();
        }
        trace_refs.retain(|r| !r.is_empty());
        trace_refs.sort();
        trace_refs.dedup();

        for r in &mut evidence_refs {
            *r = r.trim().to_owned();
        }
        evidence_refs.retain(|r| !r.is_empty());
        evidence_refs.sort();
        evidence_refs.dedup();

        let id = compute_candidate_id(&skill_name, body, &trace_refs, &evidence_refs);
        Self {
            id,
            skill_name,
            trace_refs,
            evidence_refs,
            scan_verdict,
            scan_risk_score,
        }
    }

    /// Verifies that `self.id`, `trace_refs`, `evidence_refs`, and `body` have not been tampered
    /// with or reordered out of canonical form.
    #[must_use]
    pub fn verify_integrity(&self, body: &str) -> bool {
        let sorted_traces = self.trace_refs.windows(2).all(|w| w[0] < w[1]);
        let sorted_evidence = self.evidence_refs.windows(2).all(|w| w[0] < w[1]);
        if !sorted_traces || !sorted_evidence {
            return false;
        }
        compute_candidate_id(
            &self.skill_name,
            body,
            &self.trace_refs,
            &self.evidence_refs,
        ) == self.id
    }
}

fn compute_candidate_id(
    skill_name: &str,
    body: &str,
    trace_refs: &[String],
    evidence_refs: &[String],
) -> String {
    let canonical = json!({
        "v": 1,
        "skill_name": skill_name,
        "body": body,
        "trace_refs": trace_refs,
        "evidence_refs": evidence_refs,
    })
    .to_string();
    crate::fs_tool::sha256_hex(canonical.as_bytes())
}

/// Summary produced by an offline `DreamCycle`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamReport {
    /// Total raw episodes scanned.
    pub scanned_episodes: usize,
    /// Deduplicated episode count kept.
    pub unique_episodes: usize,
    /// Facts promoted to `MEMORY.md`.
    pub promoted_facts: Vec<String>,
    /// Paths of the quarantined candidate `SKILL.md` drafts written, one per recurring topic.
    pub drafted_skill_paths: Vec<PathBuf>,
    /// Paths of the quarantined candidate `RULES.md` drafts written (never auto-applied).
    #[serde(default)]
    pub drafted_rule_paths: Vec<PathBuf>,
    /// Content-addressed `CandidateSpec` provenance proofs for each drafted skill.
    #[serde(default)]
    pub candidates: Vec<CandidateSpec>,
}

/// Unified persistent memory & offline Dreaming tool (`remember`, `recall`, `forget`, `dream`).
#[derive(Debug, Clone)]
pub struct MemoryTool {
    saydo_dir: PathBuf,
    skills_dir: PathBuf,
    max_active_episodes: usize,
}

impl MemoryTool {
    /// Creates a `MemoryTool` anchored inside `workspace_root/.saydo` and `workspace_root/skills`.
    #[must_use]
    pub fn new(workspace_root: &Path) -> Self {
        Self {
            saydo_dir: workspace_root.join(".saydo"),
            skills_dir: workspace_root.join("skills"),
            max_active_episodes: DEFAULT_MAX_ACTIVE_EPISODES,
        }
    }

    /// Overrides the active episodic cap before LRU soft-archiving moves older entries to
    /// `.saydo/memory-archive.jsonl`.
    #[must_use]
    pub fn with_max_active_episodes(mut self, max: usize) -> Self {
        self.max_active_episodes = max.max(1);
        self
    }

    fn memory_md(&self) -> PathBuf {
        self.saydo_dir.join("MEMORY.md")
    }

    fn episodes_path(&self) -> PathBuf {
        self.saydo_dir.join("episodes.jsonl")
    }

    fn archive_path(&self) -> PathBuf {
        self.saydo_dir.join("memory-archive.jsonl")
    }

    /// Number of soft-archived memories stored in `.saydo/memory-archive.jsonl`.
    pub fn archived_count(&self) -> Result<usize, ToolError> {
        Ok(self.read_records_at(&self.archive_path())?.len())
    }

    /// Appends a fact to episodic storage, soft-archiving LRU non-pinned overflow.
    pub fn remember_fact(&self, topic: &str, fact: &str) -> Result<(), ToolError> {
        self.remember_fact_with_pin(topic, fact, false)
    }

    /// Appends a fact (optionally pinned so it never soft-archives) to episodic storage.
    pub fn remember_fact_with_pin(
        &self,
        topic: &str,
        fact: &str,
        pinned: bool,
    ) -> Result<(), ToolError> {
        let _writing = memory_writes();
        fs::create_dir_all(&self.saydo_dir)?;
        let now = Utc::now();
        let record = EpisodeRecord {
            timestamp: now,
            topic: single_line(topic),
            fact: single_line(fact),
            last_accessed: Some(now),
            pinned,
        };
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.episodes_path())?;
        writeln!(file, "{}", serde_json::to_string(&record)?)?;
        self.evict_lru_overflow()?;
        Ok(())
    }

    /// Searches `MEMORY.md`, active `episodes.jsonl`, and `.saydo/memory-archive.jsonl`.
    /// Matching archived memories are transparently restored into active storage with a fresh
    /// `last_accessed` timestamp (re-applying the LRU cap if needed).
    pub fn recall(&self, query: &str) -> Result<Vec<String>, ToolError> {
        let q = query.trim().to_ascii_lowercase();
        let mut hits = Vec::new();
        if self.memory_md().exists() {
            for line in fs::read_to_string(self.memory_md())?.lines() {
                if (q.is_empty() || line.to_ascii_lowercase().contains(&q))
                    && !line.trim().is_empty()
                {
                    hits.push(line.to_owned());
                }
            }
        }
        let _writing = memory_writes();
        let now = Utc::now();
        let mut active = self.read_episodes()?;
        let mut active_dirty = false;
        for ep in &mut active {
            let formatted = format!("[{}] {}", ep.topic, ep.fact);
            if q.is_empty() || formatted.to_ascii_lowercase().contains(&q) {
                hits.push(formatted);
                if !q.is_empty() {
                    ep.last_accessed = Some(now);
                    active_dirty = true;
                }
            }
        }
        if !q.is_empty() && self.archive_path().exists() {
            let archived = self.read_records_at(&self.archive_path())?;
            let mut still_archived = Vec::new();
            let mut restored = Vec::new();
            for mut ep in archived {
                let formatted = format!("[{}] {}", ep.topic, ep.fact);
                if formatted.to_ascii_lowercase().contains(&q) {
                    hits.push(formatted);
                    ep.last_accessed = Some(now);
                    restored.push(ep);
                } else {
                    still_archived.push(ep);
                }
            }
            if !restored.is_empty() {
                active.extend(restored);
                self.write_records_at(&self.archive_path(), &still_archived)?;
                active_dirty = true;
            }
        }
        if active_dirty {
            self.write_episodes(&active)?;
            self.evict_lru_overflow()?;
        }
        Ok(hits)
    }

    fn evict_lru_overflow(&self) -> Result<usize, ToolError> {
        let mut active = self.read_episodes()?;
        if active.len() <= self.max_active_episodes {
            return Ok(0);
        }
        let excess = active.len() - self.max_active_episodes;
        let mut evictable: Vec<usize> = active
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.pinned)
            .map(|(i, _)| i)
            .collect();
        evictable.sort_by_key(|&i| {
            let e = &active[i];
            (e.last_accessed.unwrap_or(e.timestamp), e.timestamp)
        });
        let to_evict: BTreeSet<usize> = evictable.into_iter().take(excess).collect();
        if to_evict.is_empty() {
            return Ok(0);
        }
        let mut kept = Vec::with_capacity(active.len() - to_evict.len());
        let mut overflow = Vec::with_capacity(to_evict.len());
        for (i, rec) in active.drain(..).enumerate() {
            if to_evict.contains(&i) {
                overflow.push(rec);
            } else {
                kept.push(rec);
            }
        }
        let mut archive = self.read_records_at(&self.archive_path())?;
        let count = overflow.len();
        archive.extend(overflow);
        self.write_records_at(&self.archive_path(), &archive)?;
        self.write_episodes(&kept)?;
        Ok(count)
    }

    /// Removes matching episodes by substring filter, returning how many were removed.
    pub fn forget(&self, query: &str) -> Result<usize, ToolError> {
        let _writing = memory_writes();
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() || !self.episodes_path().exists() {
            return Ok(0);
        }
        let episodes = self.read_episodes()?;
        let before = episodes.len();
        let kept: Vec<EpisodeRecord> = episodes
            .into_iter()
            .filter(|e| {
                !e.fact.to_ascii_lowercase().contains(&q)
                    && !e.topic.to_ascii_lowercase().contains(&q)
            })
            .collect();
        let removed = before.saturating_sub(kept.len());
        self.write_episodes(&kept)?;
        Ok(removed)
    }

    /// Removes the notes with exactly this topic and fact (the operator's "Forget" on one
    /// note), returning how many were removed.
    pub fn forget_note(&self, topic: &str, fact: &str) -> Result<usize, ToolError> {
        let _writing = memory_writes();
        if !self.episodes_path().exists() {
            return Ok(0);
        }
        let episodes = self.read_episodes()?;
        let before = episodes.len();
        let kept: Vec<EpisodeRecord> = episodes
            .into_iter()
            .filter(|e| e.topic != topic || e.fact != fact)
            .collect();
        let removed = before - kept.len();
        if removed > 0 {
            self.write_episodes(&kept)?;
        }
        Ok(removed)
    }

    /// Runs an offline deterministic `DreamCycle`:
    /// 1. Deduplicates `episodes.jsonl`.
    /// 2. Promotes facts seen `>= 2` times into `.saydo/MEMORY.md`.
    /// 3. Synthesizes a quarantined draft `SKILL.md` into `skills/drafts/` for recurring topics.
    pub fn dream(&self) -> Result<DreamReport, ToolError> {
        self.dream_with_key_path(None)
    }

    /// Runs `dream()` signing `.saydo/dream_candidates.json` with an explicit key path override
    /// (used by `LearningPipeline` and isolated tests).
    pub(crate) fn dream_with_key_path(
        &self,
        key_path: Option<&Path>,
    ) -> Result<DreamReport, ToolError> {
        let _writing = memory_writes();
        fs::create_dir_all(&self.saydo_dir)?;
        let raw = self.read_episodes()?;
        let scanned_episodes = raw.len();

        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut unique_records: Vec<EpisodeRecord> = Vec::new();
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();

        for ep in raw {
            let key = (ep.topic.clone(), ep.fact.clone());
            *counts.entry(key.clone()).or_insert(0) += 1;
            if seen.insert(key) {
                unique_records.push(ep);
            }
        }
        let unique_episodes = unique_records.len();
        self.write_episodes(&unique_records)?;

        let existing_memory = if self.memory_md().exists() {
            fs::read_to_string(self.memory_md())?
        } else {
            "# Saydo Memory\n".to_owned()
        };

        let mut promoted_facts = Vec::new();
        let mut topic_counts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut updated_memory = existing_memory.clone();

        for ((topic, fact), count) in &counts {
            topic_counts
                .entry(topic.clone())
                .or_default()
                .push(fact.clone());
            if *count >= 2 && !updated_memory.contains(fact) {
                let bullet = format!("- [{topic}] {fact}\n");
                updated_memory.push_str(&bullet);
                promoted_facts.push(fact.clone());
            }
        }

        if !promoted_facts.is_empty() || !self.memory_md().exists() {
            fs::write(self.memory_md(), updated_memory)?;
        }

        let trace_refs = crate::learning_pipeline::read_recent_ledger_trace_refs(
            &self.saydo_dir.join("ledger.jsonl"),
        );
        let mut drafted_skill_paths = Vec::new();
        let mut candidates = Vec::new();
        for (top_topic, facts) in topic_counts.iter().filter(|(_, facts)| facts.len() >= 2) {
            let slug = slugify(top_topic);
            let skill_name = format!("{slug}-playbook");
            let draft_dir = self.skills_dir.join("drafts").join(&slug);
            fs::create_dir_all(&draft_dir)?;
            let draft_file = draft_dir.join("SKILL.md");

            let mut markdown_body = format!("# {top_topic} Playbook (Quarantined Draft)\n\n");
            for f in facts {
                markdown_body.push_str("- ");
                markdown_body.push_str(f);
                markdown_body.push('\n');
            }

            let scan = saydo_sentinel::scan_skill_markdown(&markdown_body);
            let verdict_label = match scan.verdict {
                saydo_sentinel::SkillScanVerdict::Pass => "pass",
                saydo_sentinel::SkillScanVerdict::Warn => "warn",
                saydo_sentinel::SkillScanVerdict::Block => "block",
            };
            let evidence_refs = vec![format!("episode:{slug}:{}", facts.len())];
            let candidate = CandidateSpec::new(
                &skill_name,
                &markdown_body,
                trace_refs.clone(),
                evidence_refs,
                scan.verdict,
                scan.risk_score,
            );

            let traces_csv = if candidate.trace_refs.is_empty() {
                "none".to_owned()
            } else {
                candidate.trace_refs.join(", ")
            };
            let evidence_csv = if candidate.evidence_refs.is_empty() {
                "none".to_owned()
            } else {
                candidate.evidence_refs.join(", ")
            };
            let full_doc = format!(
                "---\nname: {skill_name}\ndescription: Quarantined auto-drafted skill consolidated from recurring `{top_topic}` episodes.\nstatus: quarantined\ncandidate_id: {}\nscan_verdict: {verdict_label} (score {})\ntrace_refs: [{traces_csv}]\nevidence_refs: [{evidence_csv}]\n---\n\n{markdown_body}",
                candidate.id, candidate.scan_risk_score
            );
            fs::write(&draft_file, full_doc)?;
            drafted_skill_paths.push(draft_file);
            candidates.push(candidate);
        }
        crate::learning_pipeline::save_dream_candidates(&self.saydo_dir, &candidates, key_path)?;

        Ok(DreamReport {
            scanned_episodes,
            unique_episodes,
            promoted_facts,
            drafted_skill_paths,
            drafted_rule_paths: Vec::new(),
            candidates,
        })
    }

    fn read_episodes(&self) -> Result<Vec<EpisodeRecord>, ToolError> {
        self.read_records_at(&self.episodes_path())
    }

    fn write_episodes(&self, records: &[EpisodeRecord]) -> Result<(), ToolError> {
        self.write_records_at(&self.episodes_path(), records)
    }

    fn read_records_at(&self, path: &Path) -> Result<Vec<EpisodeRecord>, ToolError> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let mut out = Vec::new();
        for line_res in reader.lines() {
            let line = line_res?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(mut rec) = serde_json::from_str::<EpisodeRecord>(&line) {
                // Records written before sanitizing existed may still hold newlines.
                rec.topic = single_line(&rec.topic);
                rec.fact = single_line(&rec.fact);
                out.push(rec);
            }
        }
        Ok(out)
    }

    fn write_records_at(&self, path: &Path, records: &[EpisodeRecord]) -> Result<(), ToolError> {
        fs::create_dir_all(&self.saydo_dir)?;
        let mut file = File::create(path)?;
        for rec in records {
            writeln!(file, "{}", serde_json::to_string(rec)?)?;
        }
        Ok(())
    }
}

impl Tool for MemoryTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "memory".to_owned(),
            summary: "Persistent MEMORY.md, episodic storage, and offline Dreaming consolidation."
                .to_owned(),
            actions: vec![
                "remember".to_owned(),
                "recall".to_owned(),
                "forget".to_owned(),
                "dream".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "memory".to_owned(),
            description: "Manage persistent cell memory (`remember`, `recall`, `forget`, `dream`)."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["remember", "recall", "forget", "dream"] },
                    "topic": { "type": "string" },
                    "fact": { "type": "string" },
                    "query": { "type": "string" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "memory".to_owned(),
                    reason: "missing string `action`".to_owned(),
                }
            })?;

            // The memory files sit under `.saydo/`, outside the path grants, so read-only
            // mode is checked here.
            if sentinel.is_read_only() && matches!(action, "remember" | "forget" | "dream") {
                return Ok(ToolOutput::err(format!(
                    "read-only mode: memory `{action}` is not allowed; `recall` is"
                )));
            }

            match action {
                "remember" => {
                    let topic = args
                        .get("topic")
                        .and_then(Value::as_str)
                        .unwrap_or("general");
                    let fact = args.get("fact").and_then(Value::as_str).ok_or_else(|| {
                        ToolError::InvalidArgs {
                            tool: "memory".to_owned(),
                            reason: "missing string `fact`".to_owned(),
                        }
                    })?;
                    let whole = format!("{topic} {fact}");
                    if looks_like_secret(&whole) || sentinel.scrub_observation(&whole) != whole {
                        return Ok(ToolOutput::err(
                            "refused: a memory may not hold a password, key or token",
                        ));
                    }
                    self.remember_fact(topic, fact)?;
                    Ok(ToolOutput::ok(format!("remembered [{topic}] {fact}")))
                }
                "recall" => {
                    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
                    let hits = self.recall(query)?;
                    Ok(ToolOutput::ok(if hits.is_empty() {
                        "no memory hits".to_owned()
                    } else {
                        hits.join("\n")
                    }))
                }
                "forget" => {
                    let query = args.get("query").and_then(Value::as_str).ok_or_else(|| {
                        ToolError::InvalidArgs {
                            tool: "memory".to_owned(),
                            reason: "missing string `query`".to_owned(),
                        }
                    })?;
                    let removed = self.forget(query)?;
                    Ok(ToolOutput::ok(format!("removed {removed} episode(s)")))
                }
                "dream" => {
                    let report = self.dream()?;
                    Ok(ToolOutput::ok(serde_json::to_string_pretty(&report)?))
                }
                other => Err(ToolError::InvalidArgs {
                    tool: "memory".to_owned(),
                    reason: format!("unsupported memory action `{other}`"),
                }),
            }
        })
    }
}

/// Replaces control characters (newlines included) with spaces so the field stays on one line
/// and cannot forge extra `MEMORY.md` bullets or `SKILL.md` frontmatter lines.
/// Runs overlap, and `forget` and `dream` rewrite the episode file: a fact appended between
/// their read and their write would be lost. So memory changes take turns.
// ponytail: one lock for every folder and none across processes, like the ledger's.
fn memory_writes() -> std::sync::MutexGuard<'static, ()> {
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn single_line(raw: &str) -> String {
    raw.replace(char::is_control, " ").trim().to_owned()
}

pub(crate) fn slugify(raw: &str) -> String {
    let mut slug = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "draft".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Whether `fact` carries a credential: a known key prefix, a private key, or a password or
/// token given by name. Registered secrets are caught by the vault's scrub instead.
fn looks_like_secret(fact: &str) -> bool {
    const KEY_PREFIXES: &[&str] = &[
        "sk-",
        "sk_live_",
        "sk_test_",
        "ghp_",
        "gho_",
        "github_pat_",
        "glpat-",
        "akia",
        "xoxb-",
        "xoxp-",
        "ya29.",
        "aiza",
    ];
    const NAMES: &[&str] = &[
        "password",
        "passwd",
        "pwd",
        "token",
        "secret",
        "api_key",
        "apikey",
        "access_key",
        "private_key",
    ];
    let lower = fact.to_ascii_lowercase();
    if lower.contains("-----begin ") {
        return true;
    }
    // A real key is long; `sk-learn` is a word.
    let key_like = |v: &str| v.len() >= 16 && KEY_PREFIXES.iter().any(|p| v.starts_with(p));
    let mut tokens = lower
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'))
        .filter(|t| !t.is_empty())
        .peekable();
    while let Some(token) = tokens.next() {
        if key_like(token) {
            return true;
        }
        // `password=hunter2`, `DB_PASSWORD=x`, `token: abc`; a bare "password" in a sentence
        // is a word.
        if let Some((name, value)) = token.split_once(['=', ':']) {
            let named = NAMES.iter().any(|n| name.ends_with(n));
            if key_like(value) || (named && (!value.is_empty() || tokens.peek().is_some())) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn remember_refuses_passwords_keys_and_registered_secrets() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path());
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.register_secret("gh", "ghs_realvalue123", Vec::new(), Vec::new());
        for fact in [
            "db password: hunter22",
            "deploy token=abc123",
            "OPENAI_API_KEY=sk-abcdefghijklmnopqrstuvwxyz",
            "set GITHUB_TOKEN=ghp_0123456789abcdef0123456789", // gitleaks:allow (fake test value)
            "DB_PASSWORD=x",
            "the key is sk-proj-abcdef0123456789",
            "AKIAIOSFODNN7EXAMPLE is the access key",
            "-----BEGIN RSA PRIVATE KEY----- MIIE",
            "use ghs_realvalue123 for GitHub",
        ] {
            let out = mem
                .execute(
                    json!({"action": "remember", "topic": "t", "fact": fact}),
                    &sentinel,
                )
                .await
                .unwrap();
            assert!(
                !out.ok && out.content.contains("refused"),
                "{fact}: {}",
                out.content
            );
        }
        let ok = mem
            .execute(
                json!({"action": "remember", "topic": "t", "fact": "The password reset page is /reset; the token is sent by mail"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(ok.ok, "{}", ok.content);
        assert!(!looks_like_secret("Likes jazz"));
        assert!(!looks_like_secret("uses sk-learn for clustering"));
        // The topic is checked too.
        let topic = mem
            .execute(
                json!({"action": "remember", "topic": "password: hunter2", "fact": "see above"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!topic.ok);
        assert!(mem.recall("hunter2").unwrap().is_empty());
    }

    #[test]
    fn dream_deduplicates_promotes_and_drafts_quarantined_skill() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path());
        mem.remember_fact("cache", "Keep PrefixFrame sorted")
            .unwrap();
        mem.remember_fact("cache", "Keep PrefixFrame sorted")
            .unwrap();
        mem.remember_fact("cache", "Put timestamps in suffix")
            .unwrap();

        let report = mem.dream().unwrap();
        assert_eq!(report.scanned_episodes, 3);
        assert_eq!(report.unique_episodes, 2);
        assert_eq!(report.promoted_facts, vec!["Keep PrefixFrame sorted"]);
        let draft = &report.drafted_skill_paths[0];
        assert!(draft.to_string_lossy().contains("drafts"));
        assert!(draft.exists());
    }

    #[test]
    fn facts_added_while_others_are_forgotten_are_all_kept() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path());
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let mem = &mem;
                scope.spawn(move || {
                    for n in 0..25 {
                        mem.remember_fact("keep", &format!("fact {writer}-{n}"))
                            .unwrap();
                    }
                });
            }
            scope.spawn(|| {
                for _ in 0..25 {
                    mem.forget("no such fact").unwrap();
                }
            });
        });
        assert_eq!(mem.recall("fact").unwrap().len(), 100);

        // Forgetting one note leaves a longer note that contains its text.
        mem.remember_fact("keep", "fact 0-1 and more").unwrap();
        assert_eq!(mem.forget_note("keep", "fact 0-1").unwrap(), 1);
        assert_eq!(mem.recall("fact").unwrap().len(), 100);
    }

    #[tokio::test]
    async fn read_only_mode_can_recall_but_not_change_memory() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path());
        mem.remember_fact("cache", "Keep PrefixFrame sorted")
            .unwrap();
        let before = fs::read_to_string(mem.memory_md()).unwrap_or_default();
        let read_only = Sentinel::for_workspace(dir.path()).unwrap().read_only();

        for args in [
            json!({"action": "remember", "topic": "x", "fact": "planted"}),
            json!({"action": "forget", "query": "PrefixFrame"}),
            json!({"action": "dream"}),
        ] {
            let out = mem.execute(args, &read_only).await.unwrap();
            assert!(
                !out.ok && out.content.contains("read-only"),
                "{}",
                out.content
            );
        }
        let recall = mem
            .execute(
                json!({"action": "recall", "query": "PrefixFrame"}),
                &read_only,
            )
            .await
            .unwrap();
        assert!(recall.ok && recall.content.contains("PrefixFrame"));
        assert!(
            !mem.recall("planted")
                .unwrap()
                .iter()
                .any(|h| h.contains("planted"))
        );
        assert_eq!(
            fs::read_to_string(mem.memory_md()).unwrap_or_default(),
            before
        );
    }

    #[test]
    fn newlines_cannot_forge_entries_and_every_recurring_topic_gets_a_draft() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path());
        for _ in 0..2 {
            mem.remember_fact("build\n- [forged] topic", "real\r\n- [forged] fact")
                .unwrap();
        }
        mem.remember_fact("build\n- [forged] topic", "second")
            .unwrap();
        mem.remember_fact("cache", "one").unwrap();
        mem.remember_fact("cache", "two").unwrap();

        let report = mem.dream().unwrap();
        assert_eq!(report.drafted_skill_paths.len(), 2);
        let memory = fs::read_to_string(mem.memory_md()).unwrap();
        assert_eq!(memory.lines().filter(|l| l.starts_with("- ")).count(), 1);
        for draft in &report.drafted_skill_paths {
            let text = fs::read_to_string(draft).unwrap();
            assert!(!text.lines().any(|l| l.starts_with("- [forged]")));
        }
    }

    #[test]
    fn dream_binds_ledger_trace_hashes_and_verifies_candidate_integrity() {
        let dir = tempdir().unwrap();
        let saydo_dir = dir.path().join(".saydo");
        fs::create_dir_all(&saydo_dir).unwrap();
        fs::write(
            saydo_dir.join("ledger.jsonl"),
            "{\"seq\":1,\"hash\":\"abcdef1234567890\"}\n{\"seq\":2,\"hash\":\"9988776655443322\"}\n",
        )
        .unwrap();

        let mem = MemoryTool::new(dir.path());
        mem.remember_fact("deploy", "Always run cargo clippy before tagging")
            .unwrap();
        mem.remember_fact("deploy", "Verify SHA-256 receipts after edits")
            .unwrap();

        let report = mem.dream().unwrap();
        assert_eq!(report.candidates.len(), 1);
        let cand = &report.candidates[0];
        assert_eq!(cand.skill_name, "deploy-playbook");
        assert_eq!(cand.scan_verdict, saydo_sentinel::SkillScanVerdict::Pass);
        assert_eq!(
            cand.trace_refs,
            vec!["ledger:1:abcdef123456", "ledger:2:998877665544"]
        );

        let draft_text = fs::read_to_string(&report.drafted_skill_paths[0]).unwrap();
        assert!(draft_text.contains(&format!("candidate_id: {}", cand.id)));
        assert!(draft_text.contains("ledger:1:abcdef123456"));

        let body = draft_text.split_once("\n---\n\n").unwrap().1;
        assert!(cand.verify_integrity(body));
        assert!(!cand.verify_integrity("tampered body"));

        let mut tampered = cand.clone();
        tampered.trace_refs.reverse();
        assert!(!tampered.verify_integrity(body));
    }

    #[test]
    fn memory_lru_archives_overflow_preserves_pinned_and_restores_on_recall() {
        let dir = tempdir().unwrap();
        let mem = MemoryTool::new(dir.path()).with_max_active_episodes(2);

        mem.remember_fact_with_pin("core", "Never push secrets", true)
            .unwrap();
        mem.remember_fact("build", "Old note about alpha").unwrap();
        // Touching build keeps it newer than the next archived note only if re-recalled;
        // add a third note so "alpha" overflows into memory-archive.jsonl.
        mem.remember_fact("deploy", "Recent note about beta")
            .unwrap();

        assert_eq!(mem.archived_count().unwrap(), 1);
        assert!(dir.path().join(".saydo/memory-archive.jsonl").exists());

        // Recalling the archived note restores it transparently and evicts "beta" instead.
        let hits = mem.recall("alpha").unwrap();
        assert!(hits.iter().any(|h| h.contains("alpha")));
        let active = mem.read_episodes().unwrap();
        assert_eq!(active.len(), 2);
        assert!(active.iter().any(|e| e.fact.contains("Never push secrets")));
        assert!(active.iter().any(|e| e.fact.contains("alpha")));
        assert_eq!(mem.archived_count().unwrap(), 1);
    }
}
