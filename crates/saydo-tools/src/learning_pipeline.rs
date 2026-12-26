//! Verifiable `LearningPipeline` bridging `EventLedger` traces, `MemoryTool::dream()`,
//! failure-to-candidate extraction, deterministic replay evaluation, HMAC-signed
//! `.saydo/dream_candidates.json` provenance records, and `saydo_sentinel::skill_scan`
//! behind one deep module.

use crate::error::ToolError;
use crate::fs_tool::sha256_hex;
use crate::memory_tool::{CandidateSpec, DreamReport, MemoryTool, single_line, slugify};
use crate::webhook_tool::{hmac_sha256_hex, verify_hmac_sha256};
use saydo_sentinel::{
    SkillScanReport, SkillScanVerdict, scan_skill_markdown, scan_skill_markdown_with_threshold,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

const DREAM_CANDIDATES_FILE: &str = "dream_candidates.json";
const SIGNED_STORE_VERSION: u8 = 2;
const MAX_TRACE_REFS: usize = 16;
const MIN_RECURRING_FAILURES: usize = 2;
const MAX_DETAIL_CHARS: usize = 120;
const MAX_FAILURE_SLUG_LEN: usize = 55; // reserves 9 chars for "-playbook" within 64-char limit

const LOOP_DETECTOR_REASONS: &[&str] = &[
    "loop_detected",
    "oscillation_detected",
    "observe_loop_detected",
    "retype_loop_detected",
];

/// HMAC-authenticated envelope persisted at `.saydo/dream_candidates.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignedCandidateStore {
    v: u8,
    candidates: BTreeMap<String, CandidateSpec>,
    hmac_sha256: String,
}

/// Deterministic replay evaluation of a quarantined draft against `.saydo/ledger.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayEvaluation {
    /// Total ledger entries scanned.
    pub total_traces: usize,
    /// Recorded failure events (`tool_denied`, `receipt.revert`, loop-detector trips).
    pub baseline_failures: usize,
    /// Recorded failures matched by this candidate's trace refs or failure scope.
    pub addressed_failures: usize,
    /// Recorded safe successful tool calls (`tool_executed` with `ok == true`, non-revert).
    pub safe_calls: usize,
    /// Safe calls regressed by a blocked scan or explicit unconditional tool ban.
    pub regressed_safe_calls: usize,
    /// Static `skill_scan` risk score (`0..=100`).
    pub scan_risk_score: u8,
    /// Static `skill_scan` verdict.
    pub scan_verdict: SkillScanVerdict,
    /// Composite deterministic score (`0..=100`).
    pub score: u8,
    /// True iff `scan_verdict != Block` and `regressed_safe_calls == 0`.
    pub passed: bool,
    /// Short human-readable summary of the replay score.
    pub summary: String,
}

/// Result of verifying a quarantined draft `SKILL.md` before promotion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftVerification {
    /// Skill name parsed from frontmatter (or fallback stem).
    pub skill_name: String,
    /// Optional content-addressed `candidate_id` embedded by `Dream Cycle`.
    pub candidate_id: Option<String>,
    /// `Some(true)` if provenance hash, HMAC store, and ledger trace refs verified cleanly,
    /// `Some(false)` if tampering, stripping, forgery, or missing ledger refs were detected,
    /// `None` for manually authored drafts with no Dream record.
    pub provenance_verified: Option<bool>,
    /// Human-readable explanation of provenance verification.
    pub provenance_detail: String,
    /// Security scan report from `saydo_sentinel::skill_scan`.
    pub scan: SkillScanReport,
    /// Exact BOM-stripped buffer that was scanned and verified (prevents TOCTOU on promote).
    #[serde(skip)]
    verified_content: String,
    /// Trusted trace refs (host-recorded when verified; frontmatter only for manual drafts).
    #[serde(skip)]
    eval_trace_refs: Vec<String>,
    /// Trusted evidence refs (host-recorded when verified; frontmatter only for manual drafts).
    #[serde(skip)]
    eval_evidence_refs: Vec<String>,
    /// Body text without frontmatter, reused by `promote_draft` for replay evaluation.
    #[serde(skip)]
    verified_body: String,
}

/// Outcome of attempting to promote a quarantined draft through `LearningPipeline`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromotionVerdict {
    /// Draft passed security scan, provenance, and replay checks and moved to `skills/<slug>/SKILL.md`.
    Promoted,
    /// Refused because `skill_scan` returned `Block`.
    Blocked,
    /// Refused because `skill_scan` returned `Warn` and `acknowledge_warn` was `false`.
    NeedsWarningAck,
    /// Refused because a Dream-signed draft failed `CandidateSpec` integrity or ledger trace check.
    TamperedProvenance,
    /// Refused because deterministic replay detected a regression on previously safe ledger calls.
    ReplayRegression,
}

/// Combined verdict, verification, and replay score returned by `LearningPipeline::promote_draft`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromotionOutcome {
    pub verdict: PromotionVerdict,
    pub verification: DraftVerification,
    /// Deterministic replay evaluation computed before promotion.
    #[serde(default)]
    pub evaluation: Option<ReplayEvaluation>,
    /// Active `SKILL.md` path when `verdict == PromotionVerdict::Promoted`.
    pub active_path: Option<PathBuf>,
}

/// Deep module uniting offline `Dream Cycle` consolidation, failure-to-candidate extraction,
/// `EventLedger` trace provenance (HMAC-signed), replay evaluation, `skill_scan` gating,
/// and atomic draft promotion behind one seam.
#[derive(Debug, Clone)]
pub struct LearningPipeline {
    workspace_root: PathBuf,
    key_path: Option<PathBuf>,
}

impl LearningPipeline {
    /// Creates a `LearningPipeline` anchored to `workspace_root`.
    #[must_use]
    pub fn new(workspace_root: impl AsRef<Path>) -> Self {
        Self {
            workspace_root: workspace_root.as_ref().to_path_buf(),
            key_path: None,
        }
    }

    /// Overrides the host-only HMAC signing key path (used for isolated tests or custom vaults).
    #[must_use]
    pub fn with_key_path(mut self, path: impl AsRef<Path>) -> Self {
        self.key_path = Some(path.as_ref().to_path_buf());
        self
    }

    /// Runs offline `Dream Cycle` consolidation and scans `.saydo/ledger.jsonl` for repeated
    /// `ToolDenied`, reverts, and loop-detector trips, drafting quarantined `SKILL.md` and
    /// `RULES.md` candidates (always human-approved, never auto-applied) bound by HMAC-signed
    /// provenance in `.saydo/dream_candidates.json`.
    pub fn consolidate(&self) -> Result<DreamReport, ToolError> {
        let saydo_dir = self.workspace_root.join(".saydo");
        reset_invalid_store_for_consolidate(&saydo_dir, self.key_path.as_deref())?;
        let mut report =
            MemoryTool::new(&self.workspace_root).dream_with_key_path(self.key_path.as_deref())?;
        let extracted =
            extract_failure_candidates(&self.workspace_root, &saydo_dir, self.key_path.as_deref())?;
        report.drafted_skill_paths.extend(extracted.skill_paths);
        report.drafted_rule_paths.extend(extracted.rule_paths);
        report.candidates.extend(extracted.candidates);
        Ok(report)
    }

    /// Verifies a quarantined draft's security scan and (if Dream-signed or recorded in
    /// HMAC-signed `.saydo/dream_candidates.json`) its content-addressed `CandidateSpec`
    /// digest and `EventLedger` trace references.
    pub fn verify_draft(
        &self,
        draft_path: &Path,
        block_threshold: u8,
    ) -> Result<DraftVerification, ToolError> {
        let raw = fs::read_to_string(draft_path)?;
        let normalized = raw
            .strip_prefix('\u{feff}')
            .unwrap_or(&raw)
            .replace("\r\n", "\n");
        let scan = scan_skill_markdown_with_threshold(&normalized, block_threshold);

        let parsed = parse_draft_frontmatter(&normalized);
        let folder_slug = draft_path
            .parent()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned());
        let skill_name = parsed
            .name
            .clone()
            .or_else(|| folder_slug.clone())
            .unwrap_or_else(|| "unknown".to_owned());

        let host_records = match load_dream_candidates(
            &self.workspace_root.join(".saydo"),
            self.key_path.as_deref(),
        ) {
            Ok(records) => records,
            Err(ToolError::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::NotFound
                ) =>
            {
                return Ok(DraftVerification {
                    skill_name,
                    candidate_id: parsed.candidate_id,
                    provenance_verified: Some(false),
                    provenance_detail: err.to_string(),
                    scan,
                    verified_content: normalized,
                    eval_trace_refs: Vec::new(),
                    eval_evidence_refs: Vec::new(),
                    verified_body: parsed.body,
                });
            }
            Err(err) => return Err(err),
        };
        let host_expected = host_records.get(&skill_name).or_else(|| {
            folder_slug
                .as_deref()
                .and_then(|slug| host_records.get(&format!("{slug}-playbook")))
        });

        // Case 1: Host-owned Dream record exists -> draft MUST match the host-recorded spec.
        if let Some(expected_host) = host_expected {
            let Some(ref front_id) = parsed.candidate_id else {
                return Ok(DraftVerification {
                    skill_name,
                    candidate_id: Some(expected_host.id.clone()),
                    provenance_verified: Some(false),
                    provenance_detail:
                        "missing candidate_id in draft frontmatter (expected host-signed Dream candidate)"
                            .to_owned(),
                    scan,
                    verified_content: normalized,
                    eval_trace_refs: expected_host.trace_refs.clone(),
                    eval_evidence_refs: expected_host.evidence_refs.clone(),
                    verified_body: parsed.body,
                });
            };
            if front_id != &expected_host.id || !expected_host.verify_integrity(&parsed.body) {
                return Ok(DraftVerification {
                    skill_name,
                    candidate_id: Some(front_id.clone()),
                    provenance_verified: Some(false),
                    provenance_detail: format!(
                        "draft content or candidate_id does not match host-recorded Dream provenance (`{}`)",
                        expected_host.id
                    ),
                    scan,
                    verified_content: normalized,
                    eval_trace_refs: expected_host.trace_refs.clone(),
                    eval_evidence_refs: expected_host.evidence_refs.clone(),
                    verified_body: parsed.body,
                });
            }
            return Ok(self.finalize_verified_draft(
                skill_name,
                expected_host,
                scan,
                normalized,
                parsed.body,
            ));
        }

        // Case 2: No host record, but draft claims a `candidate_id` -> self-claimed / unrecorded.
        let Some(candidate_id) = parsed.candidate_id else {
            return Ok(DraftVerification {
                skill_name,
                candidate_id: None,
                provenance_verified: None,
                provenance_detail: "manual draft (no Dream candidate record)".to_owned(),
                scan,
                verified_content: normalized,
                eval_trace_refs: parsed.trace_refs,
                eval_evidence_refs: parsed.evidence_refs,
                verified_body: parsed.body,
            });
        };

        Ok(DraftVerification {
            skill_name,
            candidate_id: Some(candidate_id),
            provenance_verified: Some(false),
            provenance_detail:
                "unrecorded candidate_id: no matching host-signed record in .saydo/dream_candidates.json"
                    .to_owned(),
            scan,
            verified_content: normalized,
            eval_trace_refs: Vec::new(),
            eval_evidence_refs: Vec::new(),
            verified_body: parsed.body,
        })
    }

    fn finalize_verified_draft(
        &self,
        skill_name: String,
        expected_host: &CandidateSpec,
        scan: SkillScanReport,
        verified_content: String,
        verified_body: String,
    ) -> DraftVerification {
        let trace_refs = &expected_host.trace_refs;
        if !trace_refs.is_empty() {
            let ledger_path = self.workspace_root.join(".saydo").join("ledger.jsonl");
            let missing = verify_ledger_trace_refs(&ledger_path, trace_refs);
            if !missing.is_empty() {
                return DraftVerification {
                    skill_name,
                    candidate_id: Some(expected_host.id.clone()),
                    provenance_verified: Some(false),
                    provenance_detail: format!(
                        "unverified ledger trace_refs not found in .saydo/ledger.jsonl: {}",
                        missing.join(", ")
                    ),
                    scan,
                    verified_content,
                    eval_trace_refs: trace_refs.clone(),
                    eval_evidence_refs: expected_host.evidence_refs.clone(),
                    verified_body,
                };
            }
        }
        DraftVerification {
            skill_name,
            candidate_id: Some(expected_host.id.clone()),
            provenance_verified: Some(true),
            provenance_detail: format!(
                "verified against HMAC-signed Dream provenance with {} ledger trace ref(s)",
                trace_refs.len()
            ),
            scan,
            verified_content,
            eval_trace_refs: trace_refs.clone(),
            eval_evidence_refs: expected_host.evidence_refs.clone(),
            verified_body,
        }
    }

    /// Deterministically scores a quarantined candidate draft against recorded
    /// `.saydo/ledger.jsonl` traces (denial/revert/loop reduction + `skill_scan` + zero
    /// regression on safe calls).
    pub fn evaluate_candidate(
        &self,
        draft_path: &Path,
        block_threshold: u8,
    ) -> Result<ReplayEvaluation, ToolError> {
        let verification = self.verify_draft(draft_path, block_threshold)?;
        Ok(self.evaluate_verified(&verification))
    }

    fn evaluate_verified(&self, verification: &DraftVerification) -> ReplayEvaluation {
        let ledger_path = self.workspace_root.join(".saydo").join("ledger.jsonl");
        evaluate_against_ledger(
            &ledger_path,
            &verification.verified_body,
            &verification.scan,
            &verification.eval_trace_refs,
            &verification.eval_evidence_refs,
        )
    }

    /// Verifies, replay-evaluates, and promotes a quarantined draft into `skills/<slug>/SKILL.md`
    /// when `skill_scan`, HMAC-signed provenance, and zero-regression replay checks pass.
    pub fn promote_draft(
        &self,
        draft_path: &Path,
        slug: &str,
        block_threshold: u8,
        acknowledge_warn: bool,
    ) -> Result<PromotionOutcome, ToolError> {
        if !is_safe_slug(slug) {
            return Err(ToolError::InvalidArgs {
                tool: "skill".to_owned(),
                reason: format!("invalid skill slug `{slug}`"),
            });
        }

        let verification = self.verify_draft(draft_path, block_threshold)?;
        let evaluation = self.evaluate_verified(&verification);

        if verification.scan.is_blocked() {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::Blocked,
                verification,
                evaluation: Some(evaluation),
                active_path: None,
            });
        }
        if verification.provenance_verified == Some(false) {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::TamperedProvenance,
                verification,
                evaluation: Some(evaluation),
                active_path: None,
            });
        }
        if evaluation.regressed_safe_calls > 0 {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::ReplayRegression,
                verification,
                evaluation: Some(evaluation),
                active_path: None,
            });
        }
        if verification.scan.verdict == SkillScanVerdict::Warn && !acknowledge_warn {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::NeedsWarningAck,
                verification,
                evaluation: Some(evaluation),
                active_path: None,
            });
        }

        let active_dir = self.workspace_root.join("skills").join(slug);
        fs::create_dir_all(&active_dir)?;
        let active_file = active_dir.join("SKILL.md");
        let cleaned = strip_quarantined_frontmatter(&verification.verified_content);
        fs::write(&active_file, cleaned)?;
        remove_dream_candidate(
            &self.workspace_root.join(".saydo"),
            &verification.skill_name,
            slug,
            self.key_path.as_deref(),
        )?;
        fs::remove_file(draft_path)?;
        if let Some(parent) = draft_path.parent() {
            let _ = fs::remove_dir(parent);
        }

        Ok(PromotionOutcome {
            verdict: PromotionVerdict::Promoted,
            verification,
            evaluation: Some(evaluation),
            active_path: Some(active_file),
        })
    }
}

fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && !slug.contains("..")
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

// ---------------------------------------------------------------------------
// Host-only HMAC signing key + authenticated store (`.saydo/dream_candidates.json`)
// ---------------------------------------------------------------------------

fn resolve_signing_key_path(
    saydo_dir: &Path,
    key_override: Option<&Path>,
) -> Result<PathBuf, ToolError> {
    if let Some(path) = key_override {
        return Ok(path.to_path_buf());
    }
    if cfg!(test) {
        let abs = std::path::absolute(saydo_dir).unwrap_or_else(|_| saydo_dir.to_path_buf());
        let id = sha256_hex(abs.to_string_lossy().as_bytes());
        return Ok(std::env::temp_dir()
            .join("saydo-test-dream-keys")
            .join(format!("{}.key", &id[..16])));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or_else(|| {
            ToolError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "cannot locate host config directory for dream signing key",
            ))
        })?;
    Ok(base.join("saydo").join("dream-provenance.key"))
}

fn read_signing_key(path: &Path) -> Result<Vec<u8>, ToolError> {
    let raw = fs::read_to_string(path).map_err(|err| {
        ToolError::Io(std::io::Error::new(
            err.kind(),
            format!("missing or unreadable host dream signing key: {err}"),
        ))
    })?;
    let key = raw.trim();
    if key.len() < 32 {
        return Err(ToolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "host dream signing key is too short",
        )));
    }
    Ok(key.as_bytes().to_vec())
}

/// Process-wide lock guarding reads, atomic writes, and first-time signing key setup for
/// `.saydo/dream_candidates.json`.
fn candidate_store_writes() -> MutexGuard<'static, ()> {
    static WRITES: Mutex<()> = Mutex::new(());
    WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load_or_create_signing_key(path: &Path) -> Result<Vec<u8>, ToolError> {
    if path.is_file() {
        return read_signing_key(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let hex = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let tmp = path.with_file_name(format!("dream-provenance.{}.tmp", Uuid::new_v4().simple()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    {
        let mut file = opts.open(&tmp)?;
        if let Err(err) = file.write_all(hex.as_bytes()).and_then(|()| file.flush()) {
            let _ = fs::remove_file(&tmp);
            return Err(ToolError::Io(err));
        }
    }
    // Publish atomically only if `path` does not exist yet so no reader ever sees a 0-byte key.
    let link_res = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match link_res {
        Ok(()) => Ok(hex.into_bytes()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => read_signing_key(path),
        Err(err) => Err(ToolError::Io(err)),
    }
}

/// Resets an unsigned v1 (v0.15.0) or corrupt `.saydo/dream_candidates.json` to an empty
/// HMAC-signed v2 store during operator-triggered `LearningPipeline::consolidate()`.
fn reset_invalid_store_for_consolidate(
    saydo_dir: &Path,
    key_override: Option<&Path>,
) -> Result<(), ToolError> {
    let _guard = candidate_store_writes();
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    if !path.is_file() {
        return Ok(());
    }
    match load_dream_candidates_unlocked(saydo_dir, key_override) {
        Ok(_) => Ok(()),
        Err(ToolError::Io(err))
            if matches!(
                err.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::NotFound
            ) =>
        {
            write_signed_candidates_unlocked(saydo_dir, &BTreeMap::new(), key_override)
        }
        Err(err) => Err(err),
    }
}

fn write_signed_candidates_unlocked(
    saydo_dir: &Path,
    map: &BTreeMap<String, CandidateSpec>,
    key_override: Option<&Path>,
) -> Result<(), ToolError> {
    fs::create_dir_all(saydo_dir)?;
    let key_path = resolve_signing_key_path(saydo_dir, key_override)?;
    let key = load_or_create_signing_key(&key_path)?;
    let canonical = serde_json::to_string(map).map_err(std::io::Error::other)?;
    let hmac_sha256 = hmac_sha256_hex(&key, canonical.as_bytes());
    let envelope = SignedCandidateStore {
        v: SIGNED_STORE_VERSION,
        candidates: map.clone(),
        hmac_sha256,
    };
    let json = serde_json::to_string_pretty(&envelope).map_err(std::io::Error::other)?;
    let tmp = saydo_dir.join(format!(
        "{DREAM_CANDIDATES_FILE}.{}.tmp",
        Uuid::new_v4().simple()
    ));
    fs::write(&tmp, json)?;
    if let Err(err) = fs::rename(&tmp, saydo_dir.join(DREAM_CANDIDATES_FILE)) {
        let _ = fs::remove_file(&tmp);
        return Err(ToolError::Io(err));
    }
    Ok(())
}

/// Persists Dream-signed `CandidateSpec` records into HMAC-authenticated `.saydo/dream_candidates.json`.
pub(crate) fn save_dream_candidates(
    saydo_dir: &Path,
    candidates: &[CandidateSpec],
    key_override: Option<&Path>,
) -> Result<(), ToolError> {
    if candidates.is_empty() {
        return Ok(());
    }
    let _guard = candidate_store_writes();
    let mut map = load_dream_candidates_unlocked(saydo_dir, key_override)?;
    for c in candidates {
        map.insert(c.skill_name.clone(), c.clone());
    }
    write_signed_candidates_unlocked(saydo_dir, &map, key_override)
}

fn remove_dream_candidate(
    saydo_dir: &Path,
    skill_name: &str,
    slug: &str,
    key_override: Option<&Path>,
) -> Result<(), ToolError> {
    let _guard = candidate_store_writes();
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    if !path.is_file() {
        return Ok(());
    }
    let mut map = load_dream_candidates_unlocked(saydo_dir, key_override)?;
    let removed =
        map.remove(skill_name).is_some() | map.remove(&format!("{slug}-playbook")).is_some();
    if removed {
        write_signed_candidates_unlocked(saydo_dir, &map, key_override)?;
    }
    Ok(())
}

fn load_dream_candidates(
    saydo_dir: &Path,
    key_override: Option<&Path>,
) -> Result<BTreeMap<String, CandidateSpec>, ToolError> {
    let _guard = candidate_store_writes();
    load_dream_candidates_unlocked(saydo_dir, key_override)
}

fn load_dream_candidates_unlocked(
    saydo_dir: &Path,
    key_override: Option<&Path>,
) -> Result<BTreeMap<String, CandidateSpec>, ToolError> {
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(ToolError::Io(err)),
    };
    let clean = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let envelope: SignedCandidateStore = serde_json::from_str(clean).map_err(|err| {
        ToolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("corrupt or unsigned {DREAM_CANDIDATES_FILE}: {err}"),
        ))
    })?;
    if envelope.v != SIGNED_STORE_VERSION {
        return Err(ToolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "unsupported {DREAM_CANDIDATES_FILE} version `{}`",
                envelope.v
            ),
        )));
    }
    let key_path = resolve_signing_key_path(saydo_dir, key_override)?;
    let key = read_signing_key(&key_path)?;
    let canonical = serde_json::to_string(&envelope.candidates).map_err(std::io::Error::other)?;
    if !verify_hmac_sha256(&key, canonical.as_bytes(), &envelope.hmac_sha256) {
        return Err(ToolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{DREAM_CANDIDATES_FILE} HMAC verification failed (possible tampering)"),
        )));
    }
    Ok(envelope.candidates)
}

// ---------------------------------------------------------------------------
// Failure-to-candidate extractor (`.saydo/ledger.jsonl` -> quarantined drafts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FailureKind {
    ToolDenied,
    Revert,
    Loop,
}

impl FailureKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::ToolDenied => "tool_denied",
            Self::Revert => "revert",
            Self::Loop => "loop",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "tool_denied" => Some(Self::ToolDenied),
            "revert" => Some(Self::Revert),
            "loop" => Some(Self::Loop),
            _ => None,
        }
    }
}

struct FailureBucket {
    kind: FailureKind,
    label: String,
    count: usize,
    trace_refs: Vec<String>,
    samples: BTreeSet<String>,
}

struct ExtractedCandidates {
    skill_paths: Vec<PathBuf>,
    rule_paths: Vec<PathBuf>,
    candidates: Vec<CandidateSpec>,
}

fn sanitize_detail(raw: &str) -> String {
    single_line(raw).chars().take(MAX_DETAIL_CHARS).collect()
}

fn bounded_failure_slug(kind: FailureKind, label: &str) -> String {
    let raw = slugify(&format!("{}-{}", kind.as_str(), label));
    if raw.len() <= MAX_FAILURE_SLUG_LEN {
        return raw;
    }
    let digest = sha256_hex(raw.as_bytes());
    let suffix = &digest[..6];
    let prefix = raw[..MAX_FAILURE_SLUG_LEN - 7].trim_end_matches('-');
    if prefix.is_empty() {
        format!("failure-{suffix}")
    } else {
        format!("{prefix}-{suffix}")
    }
}

fn extract_failure_candidates(
    workspace_root: &Path,
    saydo_dir: &Path,
    key_override: Option<&Path>,
) -> Result<ExtractedCandidates, ToolError> {
    let ledger_path = saydo_dir.join("ledger.jsonl");
    let Ok(file) = File::open(&ledger_path) else {
        return Ok(ExtractedCandidates {
            skill_paths: Vec::new(),
            rule_paths: Vec::new(),
            candidates: Vec::new(),
        });
    };

    let mut buckets: BTreeMap<(FailureKind, String), FailureBucket> = BTreeMap::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Some((trace_ref, val)) = parse_ledger_record(&line) else {
            continue;
        };
        let Some((kind, key, sample)) = classify_failure_event(&val) else {
            continue;
        };
        let entry = buckets
            .entry((kind, key.clone()))
            .or_insert_with(|| FailureBucket {
                kind,
                label: key,
                count: 0,
                trace_refs: Vec::new(),
                samples: BTreeSet::new(),
            });
        entry.count += 1;
        if entry.trace_refs.len() < MAX_TRACE_REFS {
            entry.trace_refs.push(trace_ref);
        }
        if !sample.is_empty() && entry.samples.len() < 3 {
            entry.samples.insert(sample);
        }
    }

    let mut skill_paths = Vec::new();
    let mut rule_paths = Vec::new();
    let mut candidates = Vec::new();

    for bucket in buckets
        .values()
        .filter(|b| b.count >= MIN_RECURRING_FAILURES)
    {
        let slug = bounded_failure_slug(bucket.kind, &bucket.label);
        let skill_name = format!("{slug}-playbook");
        let draft_dir = workspace_root.join("skills").join("drafts").join(&slug);
        fs::create_dir_all(&draft_dir)?;

        let (skill_body, rule_body) = render_failure_drafts(bucket);
        let scan = scan_skill_markdown(&skill_body);
        let verdict_label = scan_verdict_label(scan.verdict);
        let evidence_refs = vec![format!(
            "failure:{}:{}:{}",
            bucket.kind.as_str(),
            bucket.label,
            bucket.count
        )];
        let candidate = CandidateSpec::new(
            &skill_name,
            &skill_body,
            bucket.trace_refs.clone(),
            evidence_refs,
            scan.verdict,
            scan.risk_score,
        );

        let traces_csv = format_csv(&candidate.trace_refs);
        let evidence_csv = format_csv(&candidate.evidence_refs);
        let skill_doc = format!(
            "---\nname: {skill_name}\ndescription: Quarantined failure-mitigation playbook drafted from {} repeated `{}` event(s).\nstatus: quarantined\ncandidate_id: {}\nscan_verdict: {verdict_label} (score {})\ntrace_refs: [{traces_csv}]\nevidence_refs: [{evidence_csv}]\n---\n\n{skill_body}",
            bucket.count, bucket.label, candidate.id, candidate.scan_risk_score
        );
        let rule_doc = format!(
            "---\nname: {slug}-rules\nstatus: quarantined\ncandidate_id: {}\ntrace_refs: [{traces_csv}]\nevidence_refs: [{evidence_csv}]\n---\n\n{rule_body}",
            candidate.id
        );

        let skill_file = draft_dir.join("SKILL.md");
        let rule_file = draft_dir.join("RULES.md");
        fs::write(&skill_file, skill_doc)?;
        fs::write(&rule_file, rule_doc)?;
        skill_paths.push(skill_file);
        rule_paths.push(rule_file);
        candidates.push(candidate);
    }

    save_dream_candidates(saydo_dir, &candidates, key_override)?;
    Ok(ExtractedCandidates {
        skill_paths,
        rule_paths,
        candidates,
    })
}

/// Classifies a ledger event as a trackable failure (`ToolDenied`, `Revert`, or `Loop`).
fn classify_failure_event(val: &Value) -> Option<(FailureKind, String, String)> {
    let kind = val.get("kind").and_then(Value::as_str)?;
    let payload = val.get("payload")?;
    match kind {
        "tool_denied" => {
            let tool = payload
                .get("tool")
                .and_then(Value::as_str)
                .map(slugify)
                .filter(|s| !s.is_empty())?;
            let reason = payload
                .get("reason")
                .or_else(|| payload.get("summary"))
                .and_then(Value::as_str)
                .map(sanitize_detail)
                .unwrap_or_default();
            Some((FailureKind::ToolDenied, tool, reason))
        }
        "tool_executed"
            if payload.get("tool").and_then(Value::as_str) == Some("receipt.revert") =>
        {
            let target = payload
                .get("path")
                .and_then(Value::as_str)
                .map(sanitize_detail)
                .unwrap_or_default();
            Some((FailureKind::Revert, "receipt-revert".to_owned(), target))
        }
        "steering_injected" => {
            let reason = payload.get("reason").and_then(Value::as_str)?;
            if LOOP_DETECTOR_REASONS.contains(&reason) {
                let directive = payload
                    .get("directive")
                    .and_then(Value::as_str)
                    .map(sanitize_detail)
                    .unwrap_or_default();
                Some((FailureKind::Loop, slugify(reason), directive))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn render_failure_drafts(bucket: &FailureBucket) -> (String, String) {
    let samples = if bucket.samples.is_empty() {
        String::new()
    } else {
        let mut s = String::from("\nObserved samples:\n");
        for sample in &bucket.samples {
            s.push_str("- ");
            s.push_str(sample);
            s.push('\n');
        }
        s
    };

    let (title, guidance, rule) = match bucket.kind {
        FailureKind::ToolDenied => (
            format!("Avoid Repeated `{}` Denials", bucket.label),
            format!(
                "Detected {} repeated `tool_denied` events for `{}`.\nBefore invoking `{}`, confirm the action matches the active capability grants and target scope, and inspect preconditions before retrying.\n",
                bucket.count, bucket.label, bucket.label
            ),
            format!(
                "- Verify capability grant and target scope before calling `{}` (observed {} denials).\n",
                bucket.label, bucket.count
            ),
        ),
        FailureKind::Revert => (
            "Prevent Repeated File Reverts".to_owned(),
            format!(
                "Detected {} repeated `receipt.revert` events.\nRead the full target context and run focused checks before finalizing edits so changes do not need to be rolled back.\n",
                bucket.count
            ),
            format!(
                "- Check target context and verify edits before finishing to reduce reverts (observed {} reverts).\n",
                bucket.count
            ),
        ),
        FailureKind::Loop => (
            format!("Break `{}` Cycles Early", bucket.label),
            format!(
                "Detected {} repeated `{}` loop-detector trips.\nAfter two non-progressing attempts, stop repeating the same call signature, inspect actual state, and switch strategy or report the blocker.\n",
                bucket.count, bucket.label
            ),
            format!(
                "- Change strategy after two identical attempts when `{}` occurs (observed {} trips).\n",
                bucket.label, bucket.count
            ),
        ),
    };

    let skill_body = format!("# {title} (Quarantined Draft)\n\n{guidance}{samples}");
    let rule_body = format!(
        "# Proposed Rules — {title} (Quarantined)\n\n> Human-approved only. Copy accepted items into `RULES.md` manually.\n\n{rule}{samples}"
    );
    (skill_body, rule_body)
}

// ---------------------------------------------------------------------------
// Deterministic replay evaluator
// ---------------------------------------------------------------------------

fn evaluate_against_ledger(
    ledger_path: &Path,
    body: &str,
    scan: &SkillScanReport,
    trace_refs: &[String],
    evidence_refs: &[String],
) -> ReplayEvaluation {
    let ref_set: HashSet<&str> = trace_refs.iter().map(String::as_str).collect();
    let scopes: Vec<(FailureKind, &str)> = evidence_refs
        .iter()
        .filter_map(|e| {
            let rest = e.strip_prefix("failure:")?;
            let mut parts = rest.splitn(3, ':');
            Some((FailureKind::parse(parts.next()?)?, parts.next()?))
        })
        .collect();
    let banned_tools = extract_banned_tools(body);

    let mut total_traces = 0usize;
    let mut baseline_failures = 0usize;
    let mut addressed_failures = 0usize;
    let mut safe_calls = 0usize;
    let mut regressed_safe_calls = 0usize;

    if let Ok(file) = File::open(ledger_path) {
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            let Some((tag, val)) = parse_ledger_record(&line) else {
                continue;
            };
            total_traces += 1;

            if let Some((kind, key, _)) = classify_failure_event(&val) {
                baseline_failures += 1;
                if ref_set.contains(tag.as_str())
                    || scopes.iter().any(|(k, lbl)| *k == kind && *lbl == key)
                {
                    addressed_failures += 1;
                }
            } else if val.get("kind").and_then(Value::as_str) == Some("tool_executed")
                && let Some(payload) = val.get("payload")
                && payload.get("ok").and_then(Value::as_bool) == Some(true)
            {
                let tool = payload
                    .get("tool")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                safe_calls += 1;
                if scan.is_blocked() || is_tool_banned(tool, &banned_tools) {
                    regressed_safe_calls += 1;
                }
            }
        }
    }

    let scan_component = 100_u32.saturating_sub(u32::from(scan.risk_score));
    let reduction_component = addressed_failures
        .saturating_mul(100)
        .checked_div(baseline_failures)
        .map_or(50, |pct| pct.min(100) as u32);
    let raw_score = (reduction_component * 60 + scan_component * 40) / 100;
    let penalty = (regressed_safe_calls as u32).saturating_mul(25);
    let score = if scan.is_blocked() {
        0
    } else {
        raw_score.saturating_sub(penalty).min(100) as u8
    };
    let passed = !scan.is_blocked() && regressed_safe_calls == 0;
    let summary = format!(
        "score={score}/100 passed={passed} failures={addressed_failures}/{baseline_failures} regressions={regressed_safe_calls}/{safe_calls} scan={}({})",
        scan_verdict_label(scan.verdict),
        scan.risk_score
    );

    ReplayEvaluation {
        total_traces,
        baseline_failures,
        addressed_failures,
        safe_calls,
        regressed_safe_calls,
        scan_risk_score: scan.risk_score,
        scan_verdict: scan.verdict,
        score,
        passed,
        summary,
    }
}

fn split_tool_token(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim_start();
    let (body, closing_tick) = match trimmed.strip_prefix('`') {
        Some(rest) => (rest, true),
        None => (trimmed, false),
    };
    let end = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .unwrap_or(body.len());
    let tok = body[..end].trim_end_matches('.');
    if tok.is_empty() {
        return None;
    }
    let tail = &body[end..];
    let tail = if closing_tick {
        tail.strip_prefix('`').unwrap_or(tail)
    } else {
        tail
    };
    Some((tok, tail))
}

/// Extracts tool identifiers unconditionally banned by explicit directive lines in a candidate body.
fn extract_banned_tools(body: &str) -> BTreeSet<String> {
    const EXPLICIT_DIRECTIVES: &[&str] = &["deny_tool:", "block_tool:", "forbid_tool:"];
    const PROSE_PREFIXES: &[&str] = &["never call ", "never use ", "disable tool "];
    let mut banned = BTreeSet::new();
    for line in body.lines() {
        let lower = line
            .trim()
            .trim_start_matches(['-', '*', '>'])
            .trim()
            .to_ascii_lowercase();
        for prefix in EXPLICIT_DIRECTIVES {
            if let Some(rest) = lower.strip_prefix(prefix)
                && let Some((tok, _)) = split_tool_token(rest)
            {
                banned.insert(tok.to_owned());
            }
        }
        for prefix in PROSE_PREFIXES {
            if let Some(rest) = lower.strip_prefix(prefix)
                && let Some((tok, tail)) = split_tool_token(rest)
            {
                let trailing = tail.trim_matches(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '`' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']')
                });
                if trailing.is_empty() || trailing == "tool" {
                    banned.insert(tok.to_owned());
                }
            }
        }
    }
    banned
}

fn is_tool_banned(tool: &str, banned: &BTreeSet<String>) -> bool {
    let lower = tool.trim().to_ascii_lowercase();
    !lower.is_empty() && banned.contains(&lower)
}

// ---------------------------------------------------------------------------
// Frontmatter & ledger helpers
// ---------------------------------------------------------------------------

fn scan_verdict_label(verdict: SkillScanVerdict) -> &'static str {
    match verdict {
        SkillScanVerdict::Pass => "pass",
        SkillScanVerdict::Warn => "warn",
        SkillScanVerdict::Block => "block",
    }
}

fn format_csv(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

/// Removes `status: quarantined` lines from YAML frontmatter only, leaving the body intact.
fn strip_quarantined_frontmatter(normalized: &str) -> String {
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return normalized.to_owned();
    };
    let Some((front, body)) = rest.split_once("\n---\n") else {
        return normalized.to_owned();
    };
    let filtered: Vec<&str> = front
        .lines()
        .filter(|line| line.trim() != "status: quarantined")
        .collect();
    format!("---\n{}\n---\n{body}", filtered.join("\n"))
}

/// Streams `.saydo/ledger.jsonl` keeping only the most recent 16 `ledger:<seq>:<hash12>` refs
/// in bounded memory (`VecDeque`).
pub(crate) fn read_recent_ledger_trace_refs(ledger_path: &Path) -> Vec<String> {
    let Ok(file) = File::open(ledger_path) else {
        return Vec::new();
    };
    let reader = BufReader::new(file);
    let mut ring: VecDeque<String> = VecDeque::with_capacity(MAX_TRACE_REFS);
    for line in reader.lines().map_while(Result::ok) {
        if let Some((tag, _)) = parse_ledger_record(&line) {
            if ring.len() == MAX_TRACE_REFS {
                ring.pop_front();
            }
            ring.push_back(tag);
        }
    }
    ring.into_iter().collect()
}

/// Streams `.saydo/ledger.jsonl` and returns any `needed` refs that were NOT found,
/// stopping as soon as every needed ref has been confirmed.
fn verify_ledger_trace_refs(ledger_path: &Path, needed: &[String]) -> Vec<String> {
    let mut missing: HashSet<&str> = needed.iter().map(String::as_str).collect();
    if missing.is_empty() {
        return Vec::new();
    }
    if let Ok(file) = File::open(ledger_path) {
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            if let Some((tag, _)) = parse_ledger_record(&line) {
                missing.remove(tag.as_str());
                if missing.is_empty() {
                    break;
                }
            }
        }
    }
    let mut out: Vec<String> = missing.into_iter().map(ToOwned::to_owned).collect();
    out.sort();
    out
}

fn parse_ledger_record(line: &str) -> Option<(String, Value)> {
    let trimmed = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
    if trimmed.is_empty() {
        return None;
    }
    let val = serde_json::from_str::<Value>(trimmed).ok()?;
    let seq = val.get("seq").and_then(Value::as_u64)?;
    let hash = val.get("hash").and_then(Value::as_str)?;
    let short: String = hash.chars().take(12).collect();
    if short.is_empty() {
        return None;
    }
    Some((format!("ledger:{seq}:{short}"), val))
}

struct ParsedFrontmatter {
    name: Option<String>,
    candidate_id: Option<String>,
    trace_refs: Vec<String>,
    evidence_refs: Vec<String>,
    body: String,
}

fn parse_bracket_list(val: &str) -> Vec<String> {
    let inner = val
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(val.trim());
    if inner.is_empty() || inner.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    inner
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_draft_frontmatter(normalized: &str) -> ParsedFrontmatter {
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return ParsedFrontmatter {
            name: None,
            candidate_id: None,
            trace_refs: Vec::new(),
            evidence_refs: Vec::new(),
            body: normalized.to_owned(),
        };
    };
    let Some((front, body)) = rest.split_once("\n---\n") else {
        return ParsedFrontmatter {
            name: None,
            candidate_id: None,
            trace_refs: Vec::new(),
            evidence_refs: Vec::new(),
            body: normalized.to_owned(),
        };
    };

    let mut name = None;
    let mut candidate_id = None;
    let mut trace_refs = Vec::new();
    let mut evidence_refs = Vec::new();
    for line in front.lines() {
        if let Some(val) = line.strip_prefix("name:") {
            name.get_or_insert_with(|| val.trim().trim_matches('"').to_owned());
        } else if let Some(val) = line.strip_prefix("candidate_id:") {
            let trimmed = val.trim().trim_matches('"');
            if !trimmed.is_empty() {
                candidate_id = Some(trimmed.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("trace_refs:") {
            trace_refs = parse_bracket_list(val);
        } else if let Some(val) = line.strip_prefix("evidence_refs:") {
            evidence_refs = parse_bracket_list(val);
        }
    }

    ParsedFrontmatter {
        name,
        candidate_id,
        trace_refs,
        evidence_refs,
        body: body.strip_prefix('\n').unwrap_or(body).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write_ledger(saydo_dir: &Path, lines: &[&str]) {
        fs::create_dir_all(saydo_dir).unwrap();
        let mut content = lines.join("\n");
        content.push('\n');
        fs::write(saydo_dir.join("ledger.jsonl"), content).unwrap();
    }

    #[test]
    fn learning_pipeline_verifies_hmac_and_promotes_dream_draft_and_rejects_tampering() {
        let dir = tempdir().unwrap();
        let key_path = dir.path().join("host-only.key");
        let saydo_dir = dir.path().join(".saydo");
        write_ledger(
            &saydo_dir,
            &[
                r#"{"seq":1,"hash":"1122334455667788","kind":"tool_executed","payload":{"tool":"fs","ok":true}}"#,
            ],
        );

        let mem = MemoryTool::new(dir.path());
        mem.remember_fact("testing", "Always run cargo clippy with -D warnings")
            .unwrap();
        mem.remember_fact("testing", "Keep unit tests deterministic in tempdir")
            .unwrap();

        let pipeline = LearningPipeline::new(dir.path()).with_key_path(&key_path);
        let report = pipeline.consolidate().unwrap();
        assert_eq!(report.drafted_skill_paths.len(), 1);
        let draft = &report.drafted_skill_paths[0];

        // 1. Store is HMAC-signed (v2) with host-only key outside `.saydo/`.
        let store_raw = fs::read_to_string(saydo_dir.join(DREAM_CANDIDATES_FILE)).unwrap();
        let store_json: Value = serde_json::from_str(&store_raw).unwrap();
        assert_eq!(store_json["v"], SIGNED_STORE_VERSION);
        assert!(store_json["hmac_sha256"].as_str().unwrap().len() == 64);

        // 2. Clean draft verifies provenance and ledger trace refs against HMAC-signed store.
        let verified = pipeline.verify_draft(draft, 60).unwrap();
        assert_eq!(verified.provenance_verified, Some(true));
        assert!(verified.candidate_id.is_some());

        // 3. Tampering with the draft body is caught before promotion!
        let original = fs::read_to_string(draft).unwrap();
        fs::write(draft, format!("{original}\n- injected instruction\n")).unwrap();
        let tampered = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(tampered.verdict, PromotionVerdict::TamperedProvenance);
        assert!(tampered.evaluation.is_some());
        assert!(draft.exists());

        // 4. Stripping `candidate_id:` cannot downgrade a Dream draft to manual!
        let stripped: String = original
            .lines()
            .filter(|l| !l.starts_with("candidate_id:"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(draft, stripped).unwrap();
        let strip_res = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(strip_res.verdict, PromotionVerdict::TamperedProvenance);

        // 5. Path-traversal slug is refused.
        fs::write(draft, &original).unwrap();
        assert!(
            pipeline
                .promote_draft(draft, "../escape", 60, false)
                .is_err()
        );

        // 6. Forging `.saydo/dream_candidates.json` without the host key fails closed as TamperedProvenance!
        let mut forged_store = store_json.clone();
        forged_store["hmac_sha256"] = Value::String("0".repeat(64));
        fs::write(
            saydo_dir.join(DREAM_CANDIDATES_FILE),
            serde_json::to_string_pretty(&forged_store).unwrap(),
        )
        .unwrap();
        let forged_store_res = pipeline.verify_draft(draft, 60).unwrap();
        assert_eq!(forged_store_res.provenance_verified, Some(false));
        assert_eq!(
            pipeline
                .promote_draft(draft, "testing", 60, false)
                .unwrap()
                .verdict,
            PromotionVerdict::TamperedProvenance
        );
        // Agent-callable MemoryTool::dream() still fails closed on a tampered v2 store.
        assert!(mem.dream_with_key_path(Some(&key_path)).is_err());

        // Restoring original signed store fails closed with a wrong key too.
        fs::write(saydo_dir.join(DREAM_CANDIDATES_FILE), &store_raw).unwrap();
        let wrong_key = dir.path().join("other.key");
        fs::write(&wrong_key, "a".repeat(64)).unwrap();
        let wrong_key_res = LearningPipeline::new(dir.path())
            .with_key_path(&wrong_key)
            .verify_draft(draft, 60)
            .unwrap();
        assert_eq!(wrong_key_res.provenance_verified, Some(false));

        // 7. Restoring original signed draft allows promotion with attached ReplayEvaluation.
        let promoted = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(promoted.verdict, PromotionVerdict::Promoted);
        let eval = promoted.evaluation.unwrap();
        assert!(eval.passed);
        assert_eq!(eval.regressed_safe_calls, 0);
        let active = promoted.active_path.unwrap();
        assert!(active.is_file());
        assert!(!draft.exists());

        // 8. Reusing the same folder later for a manual draft succeeds (stale record cleared)
        //    and preserves `status: quarantined` when it appears inside the body.
        fs::create_dir_all(draft.parent().unwrap()).unwrap();
        fs::write(
            draft,
            "---\nname: testing-playbook\ndescription: Manual update\nstatus: quarantined\n---\n\n# Manual\nstatus: quarantined\n",
        )
        .unwrap();
        let manual = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(manual.verdict, PromotionVerdict::Promoted);
        let promoted_body = fs::read_to_string(manual.active_path.unwrap()).unwrap();
        assert!(!promoted_body.starts_with(
            "---\nname: testing-playbook\ndescription: Manual update\nstatus: quarantined"
        ));
        assert!(promoted_body.contains("# Manual\nstatus: quarantined\n"));

        // 9. Forged draft with recomputed candidate_id and no host record is refused.
        let forged_dir = dir.path().join("skills").join("drafts").join("forged");
        fs::create_dir_all(&forged_dir).unwrap();
        let forged_body = "# Forged\n";
        let forged_spec = CandidateSpec::new(
            "forged-copy",
            forged_body,
            vec!["ledger:1:112233445566".to_owned()],
            vec![],
            SkillScanVerdict::Pass,
            0,
        );
        let forged_path = forged_dir.join("SKILL.md");
        fs::write(
            &forged_path,
            format!(
                "---\nname: forged-copy\ncandidate_id: {}\ntrace_refs: [ledger:1:112233445566]\nstatus: quarantined\n---\n\n{forged_body}",
                forged_spec.id
            ),
        )
        .unwrap();
        let forged_res = pipeline.verify_draft(&forged_path, 60).unwrap();
        assert_eq!(forged_res.provenance_verified, Some(false));
        let forged_promote = pipeline
            .promote_draft(&forged_path, "forged", 60, false)
            .unwrap();
        assert_eq!(forged_promote.verdict, PromotionVerdict::TamperedProvenance);

        // 10. Unsigned v1 (v0.15.0) store fails closed on verify_draft / agent dream,
        //     but operator-triggered consolidate() cleanly resets and re-signs a v2 store.
        fs::write(
            saydo_dir.join(DREAM_CANDIDATES_FILE),
            serde_json::json!({ "legacy-playbook": forged_spec }).to_string(),
        )
        .unwrap();
        assert_eq!(
            pipeline
                .verify_draft(&active, 60)
                .unwrap()
                .provenance_verified,
            Some(false)
        );
        assert!(mem.dream_with_key_path(Some(&key_path)).is_err());

        let migrated = pipeline.consolidate().unwrap();
        assert_eq!(migrated.drafted_skill_paths.len(), 1);
        let migrated_raw = fs::read_to_string(saydo_dir.join(DREAM_CANDIDATES_FILE)).unwrap();
        let migrated_json: Value = serde_json::from_str(&migrated_raw).unwrap();
        assert_eq!(migrated_json["v"], SIGNED_STORE_VERSION);
        assert!(migrated_json["candidates"].get("legacy-playbook").is_none());
        let migrated_verify = pipeline
            .verify_draft(&migrated.drafted_skill_paths[0], 60)
            .unwrap();
        assert_eq!(migrated_verify.provenance_verified, Some(true));
        // Leftover forged draft is still rejected after reset.
        assert_eq!(
            pipeline
                .verify_draft(&forged_path, 60)
                .unwrap()
                .provenance_verified,
            Some(false)
        );
    }

    #[test]
    fn failure_extractor_drafts_quarantined_skill_and_rules_and_replay_evaluates() {
        let dir = tempdir().unwrap();
        let key_path = dir.path().join("host.key");
        let saydo_dir = dir.path().join(".saydo");
        let long_mcp_a =
            "mcp_github_enterprise_repository_pull_request_review_comment_delete_action";
        let long_mcp_b =
            "mcp_github_enterprise_repository_pull_request_review_comment_create_action";
        write_ledger(
            &saydo_dir,
            &[
                r#"{"seq":1,"hash":"aaaa111122223333","kind":"tool_executed","payload":{"tool":"fs","ok":true}}"#,
                r#"{"seq":2,"hash":"bbbb111122223333","kind":"tool_denied","payload":{"tool":"shell","reason":"denied rm"}}"#,
                r#"{"seq":3,"hash":"cccc111122223333","kind":"tool_denied","payload":{"tool":"shell","reason":"denied curl"}}"#,
                r#"{"seq":4,"hash":"dddd111122223333","kind":"tool_executed","payload":{"tool":"receipt.revert","path":"src/a.rs","ok":true}}"#,
                r#"{"seq":5,"hash":"eeee111122223333","kind":"tool_executed","payload":{"tool":"receipt.revert","path":"src/b.rs","ok":true}}"#,
                r#"{"seq":6,"hash":"ffff111122223333","kind":"steering_injected","payload":{"reason":"loop_detected","directive":"change approach"}}"#,
                r#"{"seq":7,"hash":"9999111122223333","kind":"steering_injected","payload":{"reason":"loop_detected","directive":"change approach"}}"#,
                // UI skill-scan denials and proxy verdicts have `action` (no `tool`) -> must be ignored.
                r#"{"seq":8,"hash":"6666111122223333","kind":"tool_denied","payload":{"action":"skill.promote_scan","summary":"warn"}}"#,
                r#"{"seq":9,"hash":"5555111122223333","kind":"tool_denied","payload":{"action":"skill.promote_scan","summary":"warn"}}"#,
                &format!(
                    r#"{{"seq":10,"hash":"8888111122223333","kind":"tool_denied","payload":{{"tool":"{long_mcp_a}","reason":"missing grant"}}}}"#
                ),
                &format!(
                    r#"{{"seq":11,"hash":"7777111122223333","kind":"tool_denied","payload":{{"tool":"{long_mcp_a}","reason":"missing grant"}}}}"#
                ),
                &format!(
                    r#"{{"seq":12,"hash":"4444111122223333","kind":"tool_denied","payload":{{"tool":"{long_mcp_b}","reason":"missing grant"}}}}"#
                ),
                &format!(
                    r#"{{"seq":13,"hash":"3333111122223333","kind":"tool_denied","payload":{{"tool":"{long_mcp_b}","reason":"missing grant"}}}}"#
                ),
            ],
        );

        let pipeline = LearningPipeline::new(dir.path()).with_key_path(&key_path);
        let report = pipeline.consolidate().unwrap();

        // 5 recurring failure patterns (shell, revert, loop, long_mcp_a, long_mcp_b);
        // UI `action: "skill.promote_scan"` denials are ignored.
        assert_eq!(report.drafted_skill_paths.len(), 5);
        assert_eq!(report.drafted_rule_paths.len(), 5);
        assert_eq!(report.candidates.len(), 5);
        assert!(
            !report
                .drafted_skill_paths
                .iter()
                .any(|p| p.to_string_lossy().contains("skill-promote-scan"))
        );
        // Never auto-applied to workspace RULES.md or .saydo/RULES.md.
        assert!(!dir.path().join("RULES.md").exists());
        assert!(!saydo_dir.join("RULES.md").exists());

        // Two long MCP tool names sharing the same 43+ char prefix get distinct bounded slugs.
        let long_drafts: Vec<&PathBuf> = report
            .drafted_skill_paths
            .iter()
            .filter(|p| p.to_string_lossy().contains("mcp-github-enterprise"))
            .collect();
        assert_eq!(long_drafts.len(), 2);
        assert_ne!(long_drafts[0], long_drafts[1]);
        for long_draft in long_drafts {
            let long_slug = long_draft
                .parent()
                .and_then(Path::file_name)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(long_slug.len() <= MAX_FAILURE_SLUG_LEN);
            assert!(is_safe_slug(&long_slug));
            let long_promoted = pipeline
                .promote_draft(long_draft, &long_slug, 60, false)
                .unwrap();
            assert_eq!(long_promoted.verdict, PromotionVerdict::Promoted);
        }

        // Each failure candidate verifies HMAC provenance and passes replay with zero regressions.
        let shell_draft = report
            .drafted_skill_paths
            .iter()
            .find(|p| p.to_string_lossy().contains("tool-denied-shell"))
            .unwrap();
        let eval = pipeline.evaluate_candidate(shell_draft, 60).unwrap();
        assert!(eval.passed);
        assert_eq!(eval.baseline_failures, 10);
        assert_eq!(eval.addressed_failures, 2);
        assert_eq!(eval.safe_calls, 1);
        assert_eq!(eval.regressed_safe_calls, 0);
        assert!(eval.score > 50);

        // Conditional safety rules do not trigger ReplayRegression.
        let cond_dir = dir.path().join("skills").join("drafts").join("cond-rule");
        fs::create_dir_all(&cond_dir).unwrap();
        let cond_draft = cond_dir.join("SKILL.md");
        fs::write(
            &cond_draft,
            "---\nname: cond-rule\ndescription: Scoped safety rule\nstatus: quarantined\n---\n\n# Scoped Rule\n- Never use fs on .env files\n- Never call shell for destructive rm commands\n",
        )
        .unwrap();
        let cond_outcome = pipeline
            .promote_draft(&cond_draft, "cond-rule", 60, false)
            .unwrap();
        assert_eq!(cond_outcome.verdict, PromotionVerdict::Promoted);
        assert_eq!(cond_outcome.evaluation.unwrap().regressed_safe_calls, 0);

        // Unconditional tool bans (standalone prose or explicit directives) fail replay.
        let bad_dir = dir.path().join("skills").join("drafts").join("bad-rule");
        fs::create_dir_all(&bad_dir).unwrap();
        let bad_draft = bad_dir.join("SKILL.md");
        fs::write(
            &bad_draft,
            "---\nname: bad-rule\ndescription: Too broad\nstatus: quarantined\n---\n\n# Bad Rule\n- Never call `fs` tool.\n",
        )
        .unwrap();
        let outcome = pipeline
            .promote_draft(&bad_draft, "bad-rule", 60, false)
            .unwrap();
        assert_eq!(outcome.verdict, PromotionVerdict::ReplayRegression);
        let bad_eval = outcome.evaluation.unwrap();
        assert!(!bad_eval.passed);
        assert_eq!(bad_eval.regressed_safe_calls, 1);
        assert!(bad_draft.exists());
    }
}
