use crate::error::CoreError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const GENESIS_HASH: &str = "GENESIS";

/// Held for every file-backed open and append in this process, so several ledger handles on
/// one file (parallel runs in one Cell) extend a single chain.
// ponytail: one lock for all ledger files, and none across processes. Use a file lock if the
// CLI and the UI must write the same Cell at the same time.
static FILE_WRITES: Mutex<()> = Mutex::new(());

fn lock_file_writes() -> MutexGuard<'static, ()> {
    FILE_WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Acquires a cross-process advisory exclusive lock on a sibling `.lock` file next to `path`.
/// Locking a dedicated sibling file avoids Windows mandatory-lock conflicts when reading
/// `ledger.jsonl` inside `catch_up` while holding the lock.
fn lock_ledger_file(path: &Path) -> Result<File, CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut lock_name = path.as_os_str().to_os_string();
    lock_name.push(".lock");
    let lock_path = PathBuf::from(lock_name);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    file.lock()?;
    Ok(file)
}

/// Canonical event types recorded in the Saydo `EventLedger`.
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
    /// A stronger tier was consulted once with a compact brief (Advisor).
    AdvisorConsulted,
    /// Old tool outputs were replaced by stubs to shrink the prompt.
    ContextCompacted,
    /// A second co-worker reviewed a finished answer.
    PeerReviewed,
    /// Per-cell durable taint state was freshly initialized clean for a new workspace.
    TaintInitialized,
    /// Per-cell durable taint label was set from a source tool or proxy inspection.
    TaintSet,
    /// A tainted sink action was blocked (or held pending approval).
    TaintBlocked,
    /// A tainted sink action was allowed (allow-listed host, log-only mode, or user approval).
    TaintAllowed,
    /// Durable taint state was explicitly cleared by the user (UI or CLI).
    TaintCleared,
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

        Ok(format!("{:x}", hasher.finalize()))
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

/// External tip checkpoint stored outside the project folder so `verify_chain` detects
/// truncation from the end of `ledger.jsonl` and full-chain rewrites.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LedgerCheckpoint {
    seq: u64,
    hash: String,
}

/// Resolves `path` to an absolute path and canonicalizes its nearest existing ancestor so that
/// missing trailing segments (such as a deleted `.saydo/ledger.jsonl`) still carry the platform's
/// canonical root prefix (`\\?\` on Windows, `/private/...` on macOS).
fn canonicalize_nearest_ancestor(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut missing = Vec::new();
    let mut cursor = abs.as_path();
    loop {
        if let Ok(canon) = fs::canonicalize(cursor) {
            let mut out = canon;
            for part in missing.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        let (Some(name), Some(parent)) = (cursor.file_name(), cursor.parent()) else {
            return abs;
        };
        missing.push(name.to_os_string());
        cursor = parent;
    }
}

fn is_temp_path(path: &Path) -> bool {
    let temp = std::env::temp_dir();
    let canon_temp = fs::canonicalize(&temp).unwrap_or(temp);
    let key = canonicalize_nearest_ancestor(path);
    key.starts_with(&canon_temp)
}

fn default_checkpoint_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("saydo").join("ledger-checkpoints"))
}

fn checkpoint_file_for(ledger_path: &Path, checkpoint_dir: &Path) -> PathBuf {
    let key_path = canonicalize_nearest_ancestor(ledger_path);
    let mut hasher = Sha256::new();
    hasher.update(key_path.to_string_lossy().as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    checkpoint_dir.join(format!("{digest}.json"))
}

/// Append-only SHA-256 hash-chained event ledger supporting recovery, verification, and ShareGPT export.
#[derive(Debug, Clone)]
pub struct EventLedger {
    path: Option<PathBuf>,
    checkpoint_path: Option<PathBuf>,
    entries: Vec<LedgerEntry>,
    /// Bytes of the file already read into `entries` (or verified past when `append_only`).
    synced_len: u64,
    /// Sequence number of the last entry on the chain (0 when empty).
    tip_seq: u64,
    /// Hash of the last entry on the chain (`GENESIS_HASH` when empty).
    tip_hash: String,
    /// Lightweight writer handle created by [`Self::fork_handle`]: appends directly to the shared
    /// file without keeping historical `LedgerEntry` payloads in memory.
    append_only: bool,
}

impl EventLedger {
    /// Creates an ephemeral in-memory ledger (ideal for tests and isolated worker runs).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            checkpoint_path: None,
            entries: Vec::new(),
            synced_len: 0,
            tip_seq: 0,
            tip_hash: GENESIS_HASH.to_owned(),
            append_only: false,
        }
    }

    /// Opens or initializes a JSONL-backed ledger at `path`, verifying existing entries if present.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let p = path.as_ref();
        let cp_dir = if is_temp_path(p) {
            None
        } else {
            default_checkpoint_dir()
        };
        Self::open_inner(p, cp_dir.as_deref())
    }

    /// Removes the external tip checkpoint for `ledger_path`, if one exists.
    ///
    /// Intended strictly for explicit operator recovery (e.g., `saydo ledger reset-checkpoint`)
    /// after intentionally wiping `.saydo/` or recreating a fresh folder at the same path.
    pub fn reset_checkpoint(ledger_path: impl AsRef<Path>) -> Result<Option<PathBuf>, CoreError> {
        let Some(dir) = default_checkpoint_dir() else {
            return Ok(None);
        };
        Self::reset_checkpoint_in(ledger_path, dir)
    }

    /// Removes the external tip checkpoint for `ledger_path` inside `checkpoint_dir`.
    pub fn reset_checkpoint_in(
        ledger_path: impl AsRef<Path>,
        checkpoint_dir: impl AsRef<Path>,
    ) -> Result<Option<PathBuf>, CoreError> {
        let cp = checkpoint_file_for(ledger_path.as_ref(), checkpoint_dir.as_ref());
        if cp.exists() {
            fs::remove_file(&cp)?;
            Ok(Some(cp))
        } else {
            Ok(None)
        }
    }

    /// Opens or initializes a JSONL-backed ledger using an explicit directory for external tip
    /// checkpoints (used to detect truncation and full-chain rewrites).
    pub fn open_with_checkpoint_dir(
        path: impl AsRef<Path>,
        checkpoint_dir: impl AsRef<Path>,
    ) -> Result<Self, CoreError> {
        Self::open_inner(path.as_ref(), Some(checkpoint_dir.as_ref()))
    }

    fn open_inner(path: &Path, checkpoint_dir: Option<&Path>) -> Result<Self, CoreError> {
        let path_buf = path.to_path_buf();
        let _files = lock_file_writes();
        if let Some(parent) = path_buf.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let _advisory_lock = lock_ledger_file(&path_buf)?;
        let checkpoint_path = checkpoint_dir.map(|dir| checkpoint_file_for(&path_buf, dir));

        let mut entries = Vec::new();
        // Byte offset of a torn final record (a crash mid-append), to be cut off below.
        let mut torn_at = None;
        // A crash between a record and its newline: the next append would glue two records.
        let mut unterminated = false;
        if path_buf.exists() {
            let bytes = fs::read(&path_buf)?;
            unterminated = bytes.last().is_some_and(|b| *b != b'\n');
            let mut offset = 0;
            for (idx, line) in bytes.split(|b| *b == b'\n').enumerate() {
                let next = offset + line.len() + 1;
                if !line.trim_ascii().is_empty() {
                    match serde_json::from_slice::<LedgerEntry>(line) {
                        Ok(entry) => entries.push(entry),
                        Err(_)
                            if bytes
                                .get(next..)
                                .is_none_or(|rest| rest.trim_ascii().is_empty()) =>
                        {
                            torn_at = Some(offset as u64);
                        }
                        Err(e) => {
                            return Err(CoreError::LedgerIntegrity {
                                seq: (idx + 1) as u64,
                                reason: format!("corrupt JSONL record: {e}"),
                            });
                        }
                    }
                }
                offset = next;
            }
        }

        let tip_seq = entries.last().map_or(0, |e| e.seq);
        let tip_hash = entries
            .last()
            .map_or_else(|| GENESIS_HASH.to_owned(), |e| e.hash.clone());
        let mut ledger = Self {
            path: Some(path_buf),
            checkpoint_path,
            entries,
            synced_len: 0,
            tip_seq,
            tip_hash,
            append_only: false,
        };
        ledger.verify_chain()?;
        if let Some(path) = &ledger.path {
            match torn_at {
                Some(len) => OpenOptions::new().write(true).open(path)?.set_len(len)?,
                None if unterminated => {
                    OpenOptions::new()
                        .append(true)
                        .open(path)?
                        .write_all(b"\n")?;
                }
                None => {}
            }
            ledger.synced_len = fs::metadata(path).map_or(0, |meta| meta.len());
        }
        if let Some(last) = ledger.entries.last()
            && ledger
                .checkpoint_path
                .as_ref()
                .is_some_and(|cp| !cp.exists())
        {
            ledger.save_checkpoint(last.seq, &last.hash);
        }
        Ok(ledger)
    }

    /// Reads the records another handle appended to the same file since this one last looked,
    /// verifying both `prev_hash` linkage and every entry's SHA-256 hash before accepting them.
    /// The caller holds the process mutex and cross-process advisory file lock.
    fn catch_up(&mut self) -> Result<(), CoreError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let len = fs::metadata(path).map_or(0, |meta| meta.len());
        if len == self.synced_len {
            return Ok(());
        }
        if len < self.synced_len {
            return Err(CoreError::LedgerIntegrity {
                seq: self.tip_seq,
                reason: "the ledger file became shorter while it was open".to_owned(),
            });
        }
        let mut bytes = Vec::new();
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.synced_len))?;
        file.read_to_end(&mut bytes)?;
        let mut next_seq = self.tip_seq;
        let mut next_hash = self.tip_hash.clone();
        let mut pending = Vec::new();
        for line in bytes.split(|b| *b == b'\n') {
            if line.trim_ascii().is_empty() {
                continue;
            }
            let seq = next_seq.saturating_add(1);
            let entry: LedgerEntry =
                serde_json::from_slice(line).map_err(|e| CoreError::LedgerIntegrity {
                    seq,
                    reason: format!("corrupt JSONL record: {e}"),
                })?;
            if entry.seq != seq || entry.prev_hash != next_hash {
                return Err(CoreError::LedgerIntegrity {
                    seq: entry.seq,
                    reason: "a record from another writer does not continue the chain".to_owned(),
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
                    reason: "SHA-256 hash mismatch in caught-up entry (tampered record)".to_owned(),
                });
            }
            next_seq = entry.seq;
            next_hash.clone_from(&entry.hash);
            if !self.append_only {
                pending.push(entry);
            }
        }
        self.tip_seq = next_seq;
        self.tip_hash = next_hash;
        if !self.append_only {
            self.entries.extend(pending);
        }
        self.synced_len += bytes.len() as u64;
        Ok(())
    }

    /// Returns the backing JSONL file path, or `None` for in-memory ledgers.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns a lightweight append-only handle sharing the same backing file (if file-backed) so
    /// parallel workers append directly to disk without cloning historical entries in memory. For
    /// in-memory ledgers, returns a fresh in-memory ledger whose entries are merged afterwards.
    #[must_use]
    pub fn fork_handle(&self) -> Self {
        if self.path.is_some() {
            Self {
                path: self.path.clone(),
                checkpoint_path: self.checkpoint_path.clone(),
                entries: Vec::new(),
                synced_len: self.synced_len,
                tip_seq: self.tip_seq,
                tip_hash: self.tip_hash.clone(),
                append_only: true,
            }
        } else {
            Self::in_memory()
        }
    }

    /// Pulls any records appended by other handles sharing this ledger file.
    pub fn sync(&mut self) -> Result<(), CoreError> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let _files = lock_file_writes();
        let _advisory_lock = lock_ledger_file(&path)?;
        self.catch_up()
    }

    /// Appends a new event to the chain and flushes to disk when file-backed.
    pub fn append(
        &mut self,
        actor: impl Into<String>,
        parent_seq: Option<u64>,
        kind: EventKind,
        payload: serde_json::Value,
    ) -> Result<LedgerEntry, CoreError> {
        self.append_at(actor, parent_seq, kind, payload, Utc::now())
    }

    /// Appends an event preserving an explicit UTC timestamp (used when merging entries from
    /// isolated in-memory worker ledgers so audit timestamps match when work actually happened).
    pub fn append_at(
        &mut self,
        actor: impl Into<String>,
        parent_seq: Option<u64>,
        kind: EventKind,
        payload: serde_json::Value,
        timestamp: DateTime<Utc>,
    ) -> Result<LedgerEntry, CoreError> {
        let payload = canonicalize_json_value(payload)?;
        let _files = self.path.is_some().then(lock_file_writes);
        let _advisory_lock = self.path.as_deref().map(lock_ledger_file).transpose()?;
        self.catch_up()?;
        let seq = self.tip_seq.saturating_add(1);
        let prev_hash = self.tip_hash.clone();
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
            // One write for the record and its line end: a half-written record is then a
            // torn tail, never two records on one line.
            let line = serde_json::to_string(&entry)? + "\n";
            file.write_all(line.as_bytes())?;
            self.synced_len += line.len() as u64;
            self.save_checkpoint(entry.seq, &entry.hash);
        }

        self.tip_seq = entry.seq;
        self.tip_hash = entry.hash.clone();
        if !self.append_only {
            self.entries.push(entry.clone());
        }
        Ok(entry)
    }

    fn save_checkpoint(&self, seq: u64, hash: &str) {
        let Some(cp) = &self.checkpoint_path else {
            return;
        };
        if let Some(parent) = cp.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let checkpoint = LedgerCheckpoint {
            seq,
            hash: hash.to_owned(),
        };
        let Ok(bytes) = serde_json::to_vec(&checkpoint) else {
            return;
        };
        let tmp = cp.with_extension(format!("json.tmp.{}", std::process::id()));
        let write_ok = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .and_then(|mut f| {
                f.write_all(&bytes)?;
                f.sync_all()
            });
        if write_ok.is_err() || fs::rename(&tmp, cp).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }

    fn verify_checkpoint(&self) -> Result<(), CoreError> {
        let Some(cp_path) = &self.checkpoint_path else {
            return Ok(());
        };
        if !cp_path.exists() {
            return Ok(());
        }
        let bytes = fs::read(cp_path)?;
        let cp: LedgerCheckpoint =
            serde_json::from_slice(&bytes).map_err(|e| CoreError::LedgerIntegrity {
                seq: self.entries.len() as u64,
                reason: format!(
                    "corrupt external ledger checkpoint ({}): {e}. Run `saydo ledger reset-checkpoint` to clear it.",
                    cp_path.display()
                ),
            })?;
        if cp.seq == 0 {
            return Ok(());
        }
        let found = self.entries.len() as u64;
        if found < cp.seq {
            return Err(CoreError::LedgerIntegrity {
                seq: cp.seq,
                reason: format!(
                    "ledger truncated: external checkpoint expects at least {} entries, found {} (checkpoint: {}). If you intentionally deleted or reset `.saydo/`, run `saydo ledger reset-checkpoint`.",
                    cp.seq,
                    found,
                    cp_path.display()
                ),
            });
        }
        let idx = usize::try_from(cp.seq - 1).map_err(|_| CoreError::LedgerIntegrity {
            seq: cp.seq,
            reason: "external checkpoint sequence out of range".to_owned(),
        })?;
        if self.entries[idx].hash != cp.hash {
            return Err(CoreError::LedgerIntegrity {
                seq: cp.seq,
                reason: format!(
                    "ledger history rewritten: hash at seq {} does not match external checkpoint ({}). If you intentionally reset `.saydo/`, run `saydo ledger reset-checkpoint`.",
                    cp.seq,
                    cp_path.display()
                ),
            });
        }
        Ok(())
    }

    /// Verifies sequence monotonicity, `prev_hash` linkage, and SHA-256 digests from genesis,
    /// plus the external tip checkpoint when present.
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
        self.verify_checkpoint()?;
        Ok(self.entries.len())
    }

    /// Returns all entries currently recorded in memory.
    #[must_use]
    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// Returns `true` if this ledger records any prior taint initialization or taint lifecycle event.
    #[must_use]
    pub fn has_taint_history(&self) -> bool {
        self.entries.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::TaintInitialized
                    | EventKind::TaintSet
                    | EventKind::TaintBlocked
                    | EventKind::TaintAllowed
                    | EventKind::TaintCleared
            )
        })
    }

    /// Returns the most recent sequence number, if any.
    #[must_use]
    pub fn last_seq(&self) -> Option<u64> {
        (self.tip_seq > 0).then_some(self.tip_seq)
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

        // Runs overlap in the ledger, so an entry is sorted into its task by `parent_seq` (the
        // seq of the task's `TaskStarted`). An entry without a known parent joins the task
        // that started last and is still open.
        struct Task {
            started_at: Option<u64>,
            open: bool,
            turns: Vec<ShareGptTurn>,
        }
        let mut tasks: Vec<Task> = Vec::new();

        for entry in &self.entries {
            if matches!(entry.kind, EventKind::TaskStarted) {
                tasks.push(Task {
                    started_at: Some(entry.seq),
                    open: true,
                    turns: Vec::new(),
                });
            }
            let own = tasks.iter().rposition(|task| {
                task.started_at.is_some()
                    && (task.started_at == entry.parent_seq || task.started_at == Some(entry.seq))
            });
            let at = own
                .or_else(|| tasks.iter().rposition(|task| task.open))
                .unwrap_or_else(|| {
                    tasks.push(Task {
                        started_at: None,
                        open: true,
                        turns: Vec::new(),
                    });
                    tasks.len() - 1
                });
            let task = &mut tasks[at];
            let current = &mut task.turns;
            match entry.kind {
                EventKind::TaskStarted => {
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
                        && !calls.is_null()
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
                    task.open = false;
                }
                _ => {}
            }
        }
        let trajectories: Vec<Vec<ShareGptTurn>> = tasks
            .into_iter()
            .map(|task| task.turns)
            .filter(|turns| !turns.is_empty())
            .collect();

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
                    json!({"prompt": "Hello Saydo"}),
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
        let tampered = raw.replacen("Hello Saydo", "Hello Evil!!!", 1);
        fs::write(&ledger_path, tampered).unwrap();

        let err = EventLedger::open(&ledger_path).unwrap_err();
        assert!(matches!(err, CoreError::LedgerIntegrity { seq: 1, .. }));
    }

    #[test]
    fn ledger_checkpoint_detects_truncation_and_full_rewrite() {
        let dir = tempdir().unwrap();
        let cp_dir = tempdir().unwrap();
        let ledger_path = dir.path().join("ledger.jsonl");

        {
            let mut ledger =
                EventLedger::open_with_checkpoint_dir(&ledger_path, cp_dir.path()).unwrap();
            for n in 1..=5 {
                ledger
                    .append("coder", None, EventKind::TaskStarted, json!({"turn": n}))
                    .unwrap();
            }
            assert_eq!(ledger.verify_chain().unwrap(), 5);
        }

        // Remove the last two entries from the end of ledger.jsonl.
        let lines: Vec<String> = fs::read_to_string(&ledger_path)
            .unwrap()
            .lines()
            .take(3)
            .map(ToOwned::to_owned)
            .collect();
        fs::write(&ledger_path, lines.join("\n") + "\n").unwrap();

        let err = EventLedger::open_with_checkpoint_dir(&ledger_path, cp_dir.path()).unwrap_err();
        assert!(
            matches!(err, CoreError::LedgerIntegrity { seq: 5, ref reason } if reason.contains("truncated")),
            "expected truncation error, got: {err:?}"
        );

        // Rewrite the entire chain with 5 valid, freshly-hashed entries -> still caught!
        fs::remove_file(&ledger_path).unwrap();
        {
            let mut forged = EventLedger::open(&ledger_path).unwrap();
            for n in 1..=5 {
                forged
                    .append(
                        "coder",
                        None,
                        EventKind::TaskStarted,
                        json!({"turn": n + 100}),
                    )
                    .unwrap();
            }
        }
        let err = EventLedger::open_with_checkpoint_dir(&ledger_path, cp_dir.path()).unwrap_err();
        assert!(
            matches!(err, CoreError::LedgerIntegrity { seq: 5, ref reason } if reason.contains("rewritten") && reason.contains("reset-checkpoint")),
            "expected rewrite error with recovery hint, got: {err:?}"
        );

        // Explicit operator reset clears the stale checkpoint even after `.saydo/` is deleted.
        let saydo_dir = dir.path().join(".saydo");
        let nested_ledger = saydo_dir.join("ledger.jsonl");
        {
            let mut nested =
                EventLedger::open_with_checkpoint_dir(&nested_ledger, cp_dir.path()).unwrap();
            nested
                .append("coder", None, EventKind::TaskStarted, json!({"n": 1}))
                .unwrap();
        }
        fs::remove_dir_all(&saydo_dir).unwrap();
        let removed_nested =
            EventLedger::reset_checkpoint_in(&nested_ledger, cp_dir.path()).unwrap();
        assert!(
            removed_nested.is_some(),
            "reset_checkpoint_in must still match after .saydo/ is deleted"
        );
        let fresh = EventLedger::open_with_checkpoint_dir(&nested_ledger, cp_dir.path()).unwrap();
        assert!(fresh.entries().is_empty());

        // `is_temp_path` detects non-existent nested temp paths and rejects non-temp paths.
        assert!(is_temp_path(
            &dir.path()
                .join("not-created-yet")
                .join(".saydo")
                .join("ledger.jsonl")
        ));
        let non_temp = Path::new(if cfg!(windows) {
            r"C:\saydo-non-temp-check\.saydo\ledger.jsonl"
        } else {
            "/var/saydo-non-temp-check/.saydo/ledger.jsonl"
        });
        assert!(!is_temp_path(non_temp));

        // Explicit operator reset also clears the rewritten-ledger checkpoint above.
        let removed = EventLedger::reset_checkpoint_in(&ledger_path, cp_dir.path()).unwrap();
        assert!(removed.is_some());
        let reopened = EventLedger::open_with_checkpoint_dir(&ledger_path, cp_dir.path()).unwrap();
        assert_eq!(reopened.entries().len(), 5);
    }

    #[test]
    fn several_handles_on_one_file_extend_one_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.jsonl");
        let mut first = EventLedger::open(&path).unwrap();
        let mut second = EventLedger::open(&path).unwrap();

        // Interleaved appends from two handles: each catches up before it writes.
        first
            .append("a", None, EventKind::TaskStarted, json!({ "n": 1 }))
            .unwrap();
        second
            .append("b", None, EventKind::TaskStarted, json!({ "n": 2 }))
            .unwrap();
        let third = first
            .append("a", Some(1), EventKind::TaskCompleted, json!({ "n": 3 }))
            .unwrap();
        assert_eq!(third.seq, 3);
        assert_eq!(first.verify_chain().unwrap(), 3);

        // Four threads, each with its own handle.
        let writers: Vec<_> = (0..4)
            .map(|worker| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let mut ledger = EventLedger::open(&path).unwrap();
                    for n in 0..25 {
                        ledger
                            .append(
                                format!("w{worker}"),
                                None,
                                EventKind::ModelCalled,
                                json!({ "n": n }),
                            )
                            .unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(
            EventLedger::open(&path).unwrap().verify_chain().unwrap(),
            103
        );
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

    #[test]
    fn open_drops_torn_last_line_but_rejects_corrupt_middle_line() {
        let dir = tempdir().unwrap();
        let ledger_path = dir.path().join("ledger.jsonl");
        {
            let mut ledger = EventLedger::open(&ledger_path).unwrap();
            for prompt in ["one", "two"] {
                ledger
                    .append("c", None, EventKind::TaskStarted, json!({"prompt": prompt}))
                    .unwrap();
            }
        }
        let good = fs::read(&ledger_path).unwrap();

        // Crash mid-append: half a record, cut inside a multi-byte character, no newline.
        let mut torn = good.clone();
        torn.extend_from_slice(b"{\"seq\":3,\"actor\":\"\xc3");
        fs::write(&ledger_path, &torn).unwrap();
        let mut ledger = EventLedger::open(&ledger_path).unwrap();
        assert_eq!(ledger.entries().len(), 2);
        assert_eq!(fs::read(&ledger_path).unwrap(), good);
        ledger
            .append("c", None, EventKind::TaskCompleted, json!({"answer": "ok"}))
            .unwrap();
        assert_eq!(EventLedger::open(&ledger_path).unwrap().entries().len(), 3);

        // Crash between a record and its newline: the next append must start a new line.
        fs::write(&ledger_path, good.trim_ascii_end()).unwrap();
        let mut ledger = EventLedger::open(&ledger_path).unwrap();
        ledger
            .append("c", None, EventKind::TaskCompleted, json!({"answer": "ok"}))
            .unwrap();
        assert_eq!(EventLedger::open(&ledger_path).unwrap().entries().len(), 3);

        // The same garbage followed by a valid record is corruption, not a torn tail.
        let mut middle = b"{\"seq\":3,\n".to_vec();
        middle.extend_from_slice(&good);
        fs::write(&ledger_path, &middle).unwrap();
        let err = EventLedger::open(&ledger_path).unwrap_err();
        assert!(matches!(err, CoreError::LedgerIntegrity { seq: 1, .. }));
    }

    #[test]
    fn sharegpt_export_skips_null_and_empty_tool_calls() {
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("sharegpt.jsonl");
        let mut ledger = EventLedger::in_memory();
        for calls in [json!(null), json!([])] {
            ledger
                .append(
                    "c",
                    None,
                    EventKind::ModelCalled,
                    json!({"text": "hi", "tool_calls": calls}),
                )
                .unwrap();
        }

        ledger.export_sharegpt(&out_path).unwrap();
        let exported = fs::read_to_string(&out_path).unwrap();
        assert!(!exported.contains("tool_call"), "{exported}");
    }

    #[test]
    fn sharegpt_export_keeps_overlapping_tasks_apart() {
        let dir = tempdir().unwrap();
        let out_path = dir.path().join("sharegpt.jsonl");
        let mut ledger = EventLedger::in_memory();
        let mut add =
            |parent, kind, payload| ledger.append("c", parent, kind, payload).unwrap().seq;
        let a = add(None, EventKind::TaskStarted, json!({"prompt": "ask A"}));
        let b = add(None, EventKind::TaskStarted, json!({"prompt": "ask B"}));
        add(
            Some(a),
            EventKind::ModelCalled,
            json!({"text": "thinking about A"}),
        );
        add(
            Some(b),
            EventKind::TaskCompleted,
            json!({"answer": "B done"}),
        );
        add(
            Some(a),
            EventKind::TaskCompleted,
            json!({"answer": "A done"}),
        );

        assert_eq!(ledger.export_sharegpt(&out_path).unwrap(), 2);
        let exported = fs::read_to_string(&out_path).unwrap();
        let lines: Vec<&str> = exported.lines().collect();
        assert!(lines[0].contains("ask A") && lines[0].contains("thinking about A"));
        assert!(lines[0].contains("A done") && !lines[0].contains("B done"));
        assert!(lines[1].contains("ask B") && lines[1].contains("B done"));
    }

    #[test]
    fn catch_up_rejects_tampered_entry_and_concurrent_writers_produce_valid_chain() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ledger.jsonl");
        let cp_dir = dir.path().join("checkpoints");

        // 1. Tampered entry appended directly to disk (valid seq + prev_hash, invalid SHA-256 hash)
        //    must be rejected by `catch_up` (`sync` and `append`).
        let mut ledger = EventLedger::open_with_checkpoint_dir(&path, &cp_dir).unwrap();
        let first = ledger
            .append("a", None, EventKind::TaskStarted, json!({"n": 1}))
            .unwrap();
        let mut forged = LedgerEntry {
            seq: 2,
            timestamp: Utc::now(),
            prev_hash: first.hash.clone(),
            hash: "0".repeat(64),
            actor: "attacker".to_owned(),
            parent_seq: None,
            kind: EventKind::TaskCompleted,
            payload: json!({"tampered": true}),
        };
        // Also test a valid hash computed over different payload then mutated:
        forged.hash = LedgerEntry::compute_hash(
            forged.seq,
            &forged.timestamp,
            &forged.prev_hash,
            &forged.actor,
            forged.parent_seq,
            forged.kind,
            &json!({"tampered": false}),
        )
        .unwrap();
        let mut raw = OpenOptions::new().append(true).open(&path).unwrap();
        raw.write_all((serde_json::to_string(&forged).unwrap() + "\n").as_bytes())
            .unwrap();
        drop(raw);

        let sync_err = ledger.sync().unwrap_err();
        assert!(matches!(
            sync_err,
            CoreError::LedgerIntegrity { seq: 2, .. }
        ));
        let append_err = ledger
            .append("a", None, EventKind::TaskCompleted, json!({"n": 3}))
            .unwrap_err();
        assert!(matches!(
            append_err,
            CoreError::LedgerIntegrity { seq: 2, .. }
        ));

        // 2. Two concurrent writers sharing one ledger + checkpoint dir produce one verified chain.
        let conc_dir = tempdir().unwrap();
        let conc_path = conc_dir.path().join("ledger.jsonl");
        let conc_cp = conc_dir.path().join("checkpoints");
        let _init = EventLedger::open_with_checkpoint_dir(&conc_path, &conc_cp).unwrap();

        let p1 = conc_path.clone();
        let c1 = conc_cp.clone();
        let t1 = std::thread::spawn(move || {
            let mut l = EventLedger::open_with_checkpoint_dir(&p1, &c1).unwrap();
            for i in 0..20 {
                l.append("w1", None, EventKind::TaskStarted, json!({"w": 1, "i": i}))
                    .unwrap();
            }
        });
        let p2 = conc_path.clone();
        let c2 = conc_cp.clone();
        let t2 = std::thread::spawn(move || {
            let mut l = EventLedger::open_with_checkpoint_dir(&p2, &c2).unwrap();
            for i in 0..20 {
                l.append("w2", None, EventKind::TaskStarted, json!({"w": 2, "i": i}))
                    .unwrap();
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();

        let verified = EventLedger::open_with_checkpoint_dir(&conc_path, &conc_cp).unwrap();
        assert_eq!(verified.verify_chain().unwrap(), 40);
    }
}
