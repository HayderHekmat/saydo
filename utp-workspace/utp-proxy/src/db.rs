use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utp_core::{compute_sts360, GENESIS_STS360};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefRecord {
    pub id: String,
    pub content: String,
    pub sha256: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefSummary {
    pub id: String,
    pub sha256: String,
    pub bytes: usize,
    pub lines: usize,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub seq: i64,
    pub tablet_id: String,
    pub canonical: String,
    pub seal_360: String,
    pub handle_60: String,
    pub prev_seal: String,
    pub utp_tokens: i64,
    pub json_equiv_tokens: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub valid: bool,
    pub checked_entries: usize,
    pub broken_at_seq: Option<i64>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path.as_ref()).with_context(|| {
            format!(
                "failed to open SQLite database at {}",
                path.as_ref().display()
            )
        })?;
        Self::init_conn(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("failed to open in-memory SQLite")?;
        Self::init_conn(conn)
    }

    fn init_conn(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS refs (
                 id TEXT PRIMARY KEY,
                 content TEXT NOT NULL,
                 sha256 TEXT NOT NULL,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS ledger (
                 seq INTEGER PRIMARY KEY AUTOINCREMENT,
                 tablet_id TEXT NOT NULL,
                 canonical TEXT NOT NULL,
                 seal_360 TEXT NOT NULL,
                 handle_60 TEXT NOT NULL,
                 prev_seal TEXT NOT NULL,
                 utp_tokens INTEGER NOT NULL,
                 json_equiv_tokens INTEGER NOT NULL,
                 created_at INTEGER NOT NULL
             );",
        )
        .context("failed to initialize UTP SQLite schema")?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn upsert_ref(&self, id: &str, content: &str) -> Result<RefSummary> {
        let sha256 = sha256_hex(content.as_bytes());
        let now = unix_now();
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("database mutex poisoned"))?;
        conn.execute(
            "INSERT INTO refs (id, content, sha256, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 content = excluded.content,
                 sha256 = excluded.sha256,
                 created_at = excluded.created_at",
            params![id, content, sha256, now],
        )
        .context("failed to upsert reference")?;

        Ok(RefSummary {
            id: id.to_owned(),
            sha256,
            bytes: content.len(),
            lines: content.lines().count(),
            created_at: now,
        })
    }

    pub fn get_ref(&self, id: &str) -> Result<Option<RefRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("database mutex poisoned"))?;
        let record = conn
            .query_row(
                "SELECT id, content, sha256, created_at FROM refs WHERE id = ?1",
                params![id],
                |row| {
                    Ok(RefRecord {
                        id: row.get(0)?,
                        content: row.get(1)?,
                        sha256: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .context("failed to query reference")?;
        Ok(record)
    }

    pub fn list_refs(&self) -> Result<Vec<RefSummary>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("database mutex poisoned"))?;
        let mut stmt = conn.prepare(
            "SELECT id, content, sha256, created_at FROM refs ORDER BY created_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let content: String = row.get(1)?;
            let sha256: String = row.get(2)?;
            let created_at: i64 = row.get(3)?;
            Ok(RefSummary {
                id,
                sha256,
                bytes: content.len(),
                lines: content.lines().count(),
                created_at,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    /// Atomically chains a canonical unsigned tablet to the latest ledger seal and inserts it.
    pub fn seal_and_append(
        &self,
        tablet_id: &str,
        canonical_unsigned: &str,
        utp_tokens: usize,
        json_equiv_tokens: usize,
    ) -> Result<LedgerEntry> {
        let now = unix_now();
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("database mutex poisoned"))?;

        let prev_seal: String = conn
            .query_row(
                "SELECT seal_360 FROM ledger ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .context("failed to read latest ledger seal")?
            .unwrap_or_else(|| GENESIS_STS360.to_owned());

        let seal = compute_sts360(canonical_unsigned, &prev_seal);

        conn.execute(
            "INSERT INTO ledger (tablet_id, canonical, seal_360, handle_60, prev_seal, utp_tokens, json_equiv_tokens, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                tablet_id,
                canonical_unsigned,
                seal.seal_360,
                seal.handle_60,
                prev_seal,
                utp_tokens as i64,
                json_equiv_tokens as i64,
                now
            ],
        )
        .context("failed to insert ledger entry")?;

        let seq = conn.last_insert_rowid();
        Ok(LedgerEntry {
            seq,
            tablet_id: tablet_id.to_owned(),
            canonical: canonical_unsigned.to_owned(),
            seal_360: seal.seal_360,
            handle_60: seal.handle_60,
            prev_seal,
            utp_tokens: utp_tokens as i64,
            json_equiv_tokens: json_equiv_tokens as i64,
            created_at: now,
        })
    }

    pub fn list_ledger(&self) -> Result<Vec<LedgerEntry>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("database mutex poisoned"))?;
        let mut stmt = conn.prepare(
            "SELECT seq, tablet_id, canonical, seal_360, handle_60, prev_seal, utp_tokens, json_equiv_tokens, created_at
             FROM ledger ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LedgerEntry {
                seq: row.get(0)?,
                tablet_id: row.get(1)?,
                canonical: row.get(2)?,
                seal_360: row.get(3)?,
                handle_60: row.get(4)?,
                prev_seal: row.get(5)?,
                utp_tokens: row.get(6)?,
                json_equiv_tokens: row.get(7)?,
                created_at: row.get(8)?,
            })
        })?;
        let mut entries = Vec::new();
        for entry in rows {
            entries.push(entry?);
        }
        Ok(entries)
    }

    pub fn audit_chain(&self) -> Result<AuditReport> {
        let entries = self.list_ledger()?;
        let mut expected_prev = GENESIS_STS360.to_owned();

        for (idx, entry) in entries.iter().enumerate() {
            if entry.prev_seal != expected_prev {
                return Ok(AuditReport {
                    valid: false,
                    checked_entries: idx + 1,
                    broken_at_seq: Some(entry.seq),
                });
            }
            let recomputed = compute_sts360(&entry.canonical, &expected_prev);
            if recomputed.seal_360 != entry.seal_360 || recomputed.handle_60 != entry.handle_60 {
                return Ok(AuditReport {
                    valid: false,
                    checked_entries: idx + 1,
                    broken_at_seq: Some(entry.seq),
                });
            }
            expected_prev = entry.seal_360.clone();
        }

        Ok(AuditReport {
            valid: true,
            checked_entries: entries.len(),
            broken_at_seq: None,
        })
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
