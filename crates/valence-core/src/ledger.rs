use crate::error::CoreError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const GENESIS_HASH: &str = "GENESIS";

/// Canonical event types recorded in the Valence `EventLedger`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    TaskStarted,
    ModelCalled,
    TierEscalated,
    ToolAuthorized,
    ToolDenied,
    ToolExecuted,
    SteeringInjected,
    SubagentForked,
    BudgetHalted,
    MemoryConsolidated,
    TaskCompleted,
}

/// Single tamper-evident record in the hash-chained `EventLedger`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// UTC timestamp when appended.
    pub timestamp: DateTime<Utc>,
    /// Hex SHA-256 of the preceding entry (or `"GENESIS"` for seq 1).
    pub prev_hash: String,
    /// Hex SHA-256 of this entry's canonical fields.
    pub hash: String,
    /// Actor identifier (e.g., `"coordinator"`, `"worker-1"`, `"heartbeat"`).
    pub actor: String,
    /// Optional causal parent sequence number (used for subagent forks and tool causality).
    pub parent_seq: Option<u64>,
    /// Event discriminant.
    pub kind: EventKind,
    /// Structured event payload (must never contain unredacted secrets).
    pub payload: serde_json::Value,
}

impl LedgerEntry {
    fn compute_hash(
        seq: u64,
        timestamp: &DateTime<Utc>,
        prev_hash: &str,
        actor: &str,
        parent_seq: Option<u64>,
        kind: EventKind,
        payload: &serde_json::Value,
    ) -> Result<String, CoreError> {
        let kind_str = serde_json::to_string(&kind)?;
        let payload_str = serde_json::to_string(payload)?;
        let parent_str = parent_seq.map_or_else(|| "none".to_owned(), |p| p.to_string());

        let mut hasher = Sha256::new();
        hasher.update(seq.to_string().as_bytes());
        hasher.update(b"|");
        hasher.update(timestamp.to_rfc3339().as_bytes());
        hasher.update(b"|");
        hasher.update(prev_hash.as_bytes());
        hasher.update(b"|");
        hasher.update(actor.as_bytes());
        hasher.update(b"|");
        hasher.update(parent_str.as_bytes());
        hasher.update(b"|");
        hasher.update(kind_str.as_bytes());
        hasher.update(b"|");
        hasher.update(payload_str.as_bytes());

        Ok(hex_encode(&hasher.finalize()))
    }
}

fn canonicalize_json_value(mut val: serde_json::Value) -> Result<serde_json::Value, CoreError> {
    // Round-trip through JSON serialization so in-memory floats/maps reach the exact
    // representation produced when reloading from JSONL on disk.
    for _ in 0..2 {
        let s = serde_json::to_string(&val)?;
        let next: serde_json::Value = serde_json::from_str(&s)?;
        if serde_json::to_string(&next)? == s {
            return Ok(next);
        }
        val = next;
    }
    Ok(val)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Append-only SHA-256 hash-chained event ledger supporting recovery, verification, and ShareGPT export.
#[derive(Debug, Clone)]
pub struct EventLedger {
    path: Option<PathBuf>,
    entries: Vec<LedgerEntry>,
}

impl EventLedger {
    /// Creates an ephemeral in-memory ledger (ideal for tests and isolated worker runs).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            entries: Vec::new(),
        }
    }

    /// Opens or initializes a JSONL-backed ledger at `path`, verifying existing entries if present.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let mut entries = Vec::new();
        if path_buf.exists() {
            let file = File::open(&path_buf)?;
            let reader = BufReader::new(file);
            for (idx, line_res) in reader.lines().enumerate() {
                let line = line_res?;
                if line.trim().is_empty() {
                    continue;
                }
                let entry: LedgerEntry =
                    serde_json::from_str(&line).map_err(|e| CoreError::LedgerIntegrity {
                        seq: (idx + 1) as u64,
                        reason: format!("corrupt JSONL record: {e}"),
                    })?;
                entries.push(entry);
            }
        }

        let ledger = Self {
            path: Some(path_buf),
            entries,
        };
        ledger.verify_chain()?;
        Ok(ledger)
    }

    /// Appends a new event to the chain and flushes to disk when file-backed.
    pub fn append(
        &mut self,
        actor: impl Into<String>,
        parent_seq: Option<u64>,
        kind: EventKind,
        payload: serde_json::Value,
    ) -> Result<LedgerEntry, CoreError> {
        let payload = canonicalize_json_value(payload)?;
        let seq = (self.entries.len() as u64).saturating_add(1);
        let prev_hash = self
            .entries
            .last()
            .map_or_else(|| GENESIS_HASH.to_owned(), |e| e.hash.clone());
        let timestamp = Utc::now();
        let actor_str = actor.into();
        let hash = LedgerEntry::compute_hash(
            seq, &timestamp, &prev_hash, &actor_str, parent_seq, kind, &payload,
        )?;

        let entry = LedgerEntry {
            seq,
            timestamp,
            prev_hash,
            hash,
            actor: actor_str,
            parent_seq,
            kind,
            payload,
        };

        if let Some(path) = &self.path {
            let mut file = OpenOptions::new().create(true).append(true).open(path)?;
            let line = serde_json::to_string(&entry)?;
            writeln!(file, "{line}")?;
        }

        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Verifies sequence monotonicity, `prev_hash` linkage, and SHA-256 digests from genesis.
    pub fn verify_chain(&self) -> Result<usize, CoreError> {
        let mut expected_prev = GENESIS_HASH.to_owned();
        for (idx, entry) in self.entries.iter().enumerate() {
            let expected_seq = (idx as u64).saturating_add(1);
            if entry.seq != expected_seq {
                return Err(CoreError::LedgerIntegrity {
                    seq: entry.seq,
                    reason: format!("expected seq {expected_seq}, found {}", entry.seq),
                });
            }
            if entry.prev_hash != expected_prev {
                return Err(CoreError::LedgerIntegrity {
                    seq: entry.seq,
                    reason: format!(
                        "prev_hash mismatch: expected {expected_prev}, found {}",
                        entry.prev_hash
                    ),
                });
            }
            let recomputed = LedgerEntry::compute_hash(
                entry.seq,
                &entry.timestamp,
                &entry.prev_hash,
                &entry.actor,
                entry.parent_seq,
                entry.kind,
                &entry.payload,
            )?;
            if entry.hash != recomputed {
                return Err(CoreError::LedgerIntegrity {
                    seq: entry.seq,
                    reason: "SHA-256 hash mismatch (payload or header tampered)".to_owned(),
                });
            }
            expected_prev.clone_from(&entry.hash);
        }
        Ok(self.entries.len())
    }

    /// Returns all entries currently recorded in memory.
    #[must_use]
    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// Returns the most recent sequence number, if any.
    #[must_use]
    pub fn last_seq(&self) -> Option<u64> {
        self.entries.last().map(|e| e.seq)
    }

    /// Exports task episodes into ShareGPT JSONL format (`{"conversations": [{"from", "value"}]}`)
    /// compatible with Hermes / SFT fine-tuning harnesses.
    pub fn export_sharegpt(&self, out_path: impl AsRef<Path>) -> Result<usize, CoreError> {
        self.verify_chain()?;
        let out_ref = out_path.as_ref();
        if let Some(parent) = out_ref.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let mut trajectories: Vec<Vec<ShareGptTurn>> = Vec::new();
        let mut current: Vec<ShareGptTurn> = Vec::new();

        for entry in &self.entries {
            match entry.kind {
                EventKind::TaskStarted => {
                    if !current.is_empty() {
                        trajectories.push(std::mem::take(&mut current));
                    }
                    if let Some(prompt) = entry.payload.get("prompt").and_then(|v| v.as_str()) {
                        current.push(ShareGptTurn {
                            from: "human".to_owned(),
                            value: prompt.to_owned(),
                        });
                    }
                }
                EventKind::ModelCalled => {
                    let mut parts = Vec::new();
                    if let Some(text) = entry.payload.get("text").and_then(|v| v.as_str())
                        && !text.is_empty()
                    {
                        parts.push(text.to_owned());
                    }
                    if let Some(calls) = entry.payload.get("tool_calls")
                        && !calls.as_array().is_some_and(Vec::is_empty)
                    {
                        parts.push(format!("<tool_call>{calls}</tool_call>"));
                    }
                    if !parts.is_empty() {
                        current.push(ShareGptTurn {
                            from: "gpt".to_owned(),
                            value: parts.join("\n"),
                        });
                    }
                }
                EventKind::ToolExecuted => {
                    let tool = entry
                        .payload
                        .get("tool")
                        .and_then(|v| v.as_str())
                        .unwrap_or("tool");
                    let output = entry
                        .payload
                        .get("output")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    current.push(ShareGptTurn {
                        from: "tool".to_owned(),
                        value: format!("[{tool}] {output}"),
                    });
                }
                EventKind::TaskCompleted => {
                    if let Some(answer) = entry.payload.get("answer").and_then(|v| v.as_str())
                        && !answer.is_empty()
                    {
                        current.push(ShareGptTurn {
                            from: "gpt".to_owned(),
                            value: answer.to_owned(),
                        });
                    }
                    if !current.is_empty() {
                        trajectories.push(std::mem::take(&mut current));
                    }
                }
                _ => {}
            }
        }
        if !current.is_empty() {
            trajectories.push(current);
        }

        let mut file = File::create(out_ref)?;
        for convo in &trajectories {
            let record = serde_json::json!({ "conversations": convo });
            writeln!(file, "{}", serde_json::to_string(&record)?)?;
        }
        Ok(trajectories.len())
    }
}

#[derive(Debug, Serialize)]
struct ShareGptTurn {
    from: String,
    value: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn ledger_verifies_and_detects_single_byte_tampering() {
        let dir = tempdir().unwrap();
        let ledger_path = dir.path().join("ledger.jsonl");

        {
            let mut ledger = EventLedger::open(&ledger_path).unwrap();
            ledger
                .append(
                    "coordinator",
                    None,
                    EventKind::TaskStarted,
                    json!({"prompt": "Hello Valence"}),
                )
                .unwrap();
            ledger
                .append(
                    "coordinator",
                    Some(1),
                    EventKind::TaskCompleted,
                    json!({"answer": "Done"}),
                )
                .unwrap();
            assert_eq!(ledger.verify_chain().unwrap(), 2);
        }

        // Reopen untouched ledger -> passes
        assert_eq!(EventLedger::open(&ledger_path).unwrap().entries().len(), 2);

        // Tamper with payload text on disk
        let raw = fs::read_to_string(&ledger_path).unwrap();
        let tampered = raw.replacen("Hello Valence", "Hello Evil!!!", 1);
        fs::write(&ledger_path, tampered).unwrap();

        let err = EventLedger::open(&ledger_path).unwrap_err();
        assert!(matches!(err, CoreError::LedgerIntegrity { seq: 1, .. }));
    }

    #[test]
    fn ledger_exports_sharegpt_jsonl() {
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("sharegpt.jsonl");
        let mut ledger = EventLedger::in_memory();
        ledger
            .append(
                "coordinator",
                None,
                EventKind::TaskStarted,
                json!({"prompt": "Read Cargo.toml"}),
            )
            .unwrap();
        ledger
            .append(
                "coordinator",
                Some(1),
                EventKind::ToolExecuted,
                json!({"tool": "fs", "output": "[package]"}),
            )
            .unwrap();
        ledger
            .append(
                "coordinator",
                Some(2),
                EventKind::TaskCompleted,
                json!({"answer": "Found package section."}),
            )
            .unwrap();

        let count = ledger.export_sharegpt(&out_path).unwrap();
        assert_eq!(count, 1);
        let exported = fs::read_to_string(&out_path).unwrap();
        assert!(exported.contains("\"from\":\"human\""));
        assert!(exported.contains("\"from\":\"tool\""));
        assert!(exported.contains("\"from\":\"gpt\""));
    }

    #[test]
    fn ledger_roundtrips_float_ratios_cleanly_across_reopen() {
        let dir = tempdir().unwrap();
        let ledger_path = dir.path().join("ledger.jsonl");

        {
            let mut ledger = EventLedger::open(&ledger_path).unwrap();
            let ratio: f64 = 4800.0 / 5200.0;
            ledger
                .append(
                    "coordinator",
                    Some(1),
                    EventKind::ModelCalled,
                    json!({
                        "cache_hit_ratio": ratio,
                        "total_cost_usd": 0.001_643_75_f64,
                        "tool_calls": []
                    }),
                )
                .unwrap();
        }

        let reopened = EventLedger::open(&ledger_path).unwrap();
        assert_eq!(reopened.verify_chain().unwrap(), 1);
    }
}
