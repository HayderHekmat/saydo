//! Verifiable `LearningPipeline` bridging `EventLedger` traces, `MemoryTool::dream()`,
//! host-owned `CandidateSpec` provenance records (`.saydo/dream_candidates.json`), and
//! `saydo_sentinel::skill_scan` behind one deep module.

use crate::error::ToolError;
use crate::memory_tool::{CandidateSpec, DreamReport, MemoryTool};
use saydo_sentinel::{SkillScanReport, SkillScanVerdict, scan_skill_markdown_with_threshold};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const DREAM_CANDIDATES_FILE: &str = "dream_candidates.json";
const MAX_TRACE_REFS: usize = 16;

/// Result of verifying a quarantined draft `SKILL.md` before promotion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftVerification {
    /// Skill name parsed from frontmatter (or fallback stem).
    pub skill_name: String,
    /// Optional content-addressed `candidate_id` embedded by `Dream Cycle`.
    pub candidate_id: Option<String>,
    /// `Some(true)` if provenance hash and ledger trace refs verified cleanly against the
    /// host-owned `.saydo/dream_candidates.json` store,
    /// `Some(false)` if tampering, stripping, forgery, or missing ledger refs were detected,
    /// `None` for manually authored drafts with no Dream record.
    pub provenance_verified: Option<bool>,
    /// Human-readable explanation of provenance verification.
    pub provenance_detail: String,
    /// Security scan report from `saydo_sentinel::skill_scan`.
    pub scan: SkillScanReport,
    /// Exact BOM-stripped buffer that was scanned and verified (used by `promote_draft`
    /// to prevent TOCTOU races without re-reading from disk).
    #[serde(skip)]
    verified_content: String,
}

/// Outcome of attempting to promote a quarantined draft through `LearningPipeline`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromotionVerdict {
    /// Draft passed security scan and provenance checks and was moved to `skills/<slug>/SKILL.md`.
    Promoted,
    /// Refused because `skill_scan` returned `Block`.
    Blocked,
    /// Refused because `skill_scan` returned `Warn` and `acknowledge_warn` was `false`.
    NeedsWarningAck,
    /// Refused because a Dream-signed draft failed `CandidateSpec` integrity or ledger trace check.
    TamperedProvenance,
}

/// Combined verdict + verification telemetry returned by `LearningPipeline::promote_draft`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromotionOutcome {
    pub verdict: PromotionVerdict,
    pub verification: DraftVerification,
    /// Active `SKILL.md` path when `verdict == PromotionVerdict::Promoted`.
    pub active_path: Option<PathBuf>,
}

/// Deep module uniting offline `Dream Cycle` consolidation, `EventLedger` trace provenance,
/// `skill_scan` security gating, and atomic draft promotion behind one seam.
#[derive(Debug, Clone)]
pub struct LearningPipeline {
    workspace_root: PathBuf,
}

impl LearningPipeline {
    /// Creates a `LearningPipeline` anchored to `workspace_root`.
    #[must_use]
    pub fn new(workspace_root: impl AsRef<Path>) -> Self {
        Self {
            workspace_root: workspace_root.as_ref().to_path_buf(),
        }
    }

    /// Runs the offline `Dream Cycle` consolidation, binding every drafted skill to recent
    /// `EventLedger` hashes, `skill_scan` verdicts, and host-owned provenance records.
    pub fn consolidate(&self) -> Result<DreamReport, ToolError> {
        MemoryTool::new(&self.workspace_root).dream()
    }

    /// Verifies a quarantined draft's security scan and (if Dream-signed or recorded in
    /// host-owned `.saydo/dream_candidates.json`) its content-addressed `CandidateSpec`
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

        let host_records = load_dream_candidates(&self.workspace_root.join(".saydo"))?;
        let host_expected = host_records.get(&skill_name).or_else(|| {
            folder_slug
                .as_deref()
                .and_then(|slug| host_records.get(&format!("{slug}-playbook")))
        });

        // Case 1: Host-owned Dream record exists -> draft MUST match the host-owned `CandidateSpec`.
        // Deleting `candidate_id:` or recomputing a forged SHA-256 in the agent-writable draft fails here.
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
                });
            }
            return Ok(self.finalize_verified_draft(
                skill_name,
                expected_host.id.clone(),
                &expected_host.trace_refs,
                "verified against host-owned Dream provenance",
                scan,
                normalized,
            ));
        }

        // Case 2: No host record, but draft claims a `candidate_id` -> self-claimed / unrecorded.
        // Never report `Some(true)` without a matching host-owned record in `.saydo/dream_candidates.json`.
        let Some(candidate_id) = parsed.candidate_id else {
            return Ok(DraftVerification {
                skill_name,
                candidate_id: None,
                provenance_verified: None,
                provenance_detail: "manual draft (no Dream candidate record)".to_owned(),
                scan,
                verified_content: normalized,
            });
        };

        Ok(DraftVerification {
            skill_name,
            candidate_id: Some(candidate_id),
            provenance_verified: Some(false),
            provenance_detail:
                "unrecorded candidate_id: no matching host-owned record in .saydo/dream_candidates.json"
                    .to_owned(),
            scan,
            verified_content: normalized,
        })
    }

    fn finalize_verified_draft(
        &self,
        skill_name: String,
        candidate_id: String,
        trace_refs: &[String],
        ok_label: &str,
        scan: SkillScanReport,
        verified_content: String,
    ) -> DraftVerification {
        if !trace_refs.is_empty() {
            let ledger_path = self.workspace_root.join(".saydo").join("ledger.jsonl");
            let missing = verify_ledger_trace_refs(&ledger_path, trace_refs);
            if !missing.is_empty() {
                return DraftVerification {
                    skill_name,
                    candidate_id: Some(candidate_id),
                    provenance_verified: Some(false),
                    provenance_detail: format!(
                        "unverified ledger trace_refs not found in .saydo/ledger.jsonl: {}",
                        missing.join(", ")
                    ),
                    scan,
                    verified_content,
                };
            }
        }
        DraftVerification {
            skill_name,
            candidate_id: Some(candidate_id),
            provenance_verified: Some(true),
            provenance_detail: format!("{ok_label} with {} ledger trace ref(s)", trace_refs.len()),
            scan,
            verified_content,
        }
    }

    /// Verifies and promotes a quarantined draft into `skills/<slug>/SKILL.md` when both
    /// `skill_scan` and `CandidateSpec` provenance checks pass. Writes the exact verified
    /// buffer (eliminating TOCTOU races) and rejects unsafe `slug` values.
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
        if verification.scan.is_blocked() {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::Blocked,
                verification,
                active_path: None,
            });
        }
        if verification.provenance_verified == Some(false) {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::TamperedProvenance,
                verification,
                active_path: None,
            });
        }
        if verification.scan.verdict == SkillScanVerdict::Warn && !acknowledge_warn {
            return Ok(PromotionOutcome {
                verdict: PromotionVerdict::NeedsWarningAck,
                verification,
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
        )?;
        fs::remove_file(draft_path)?;
        if let Some(parent) = draft_path.parent() {
            let _ = fs::remove_dir(parent);
        }

        Ok(PromotionOutcome {
            verdict: PromotionVerdict::Promoted,
            verification,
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

/// Persists Dream-signed `CandidateSpec` records into host-protected `.saydo/dream_candidates.json`.
pub(crate) fn save_dream_candidates(
    saydo_dir: &Path,
    candidates: &[CandidateSpec],
) -> Result<(), ToolError> {
    if candidates.is_empty() {
        return Ok(());
    }
    let mut map = load_dream_candidates(saydo_dir)?;
    for c in candidates {
        map.insert(c.skill_name.clone(), c.clone());
    }
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    let json = serde_json::to_string_pretty(&map).map_err(std::io::Error::other)?;
    fs::write(path, json)?;
    Ok(())
}

fn remove_dream_candidate(saydo_dir: &Path, skill_name: &str, slug: &str) -> Result<(), ToolError> {
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    if !path.is_file() {
        return Ok(());
    }
    let mut map = load_dream_candidates(saydo_dir)?;
    let removed =
        map.remove(skill_name).is_some() | map.remove(&format!("{slug}-playbook")).is_some();
    if removed {
        let json = serde_json::to_string_pretty(&map).map_err(std::io::Error::other)?;
        fs::write(path, json)?;
    }
    Ok(())
}

fn load_dream_candidates(saydo_dir: &Path) -> Result<BTreeMap<String, CandidateSpec>, ToolError> {
    let path = saydo_dir.join(DREAM_CANDIDATES_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(ToolError::Io(err)),
    };
    let clean = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    serde_json::from_str(clean).map_err(|err| {
        ToolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("corrupt {DREAM_CANDIDATES_FILE}: {err}"),
        ))
    })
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
        if let Some(tag) = parse_ledger_trace_ref(&line) {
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
            if let Some(tag) = parse_ledger_trace_ref(&line) {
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

fn parse_ledger_trace_ref(line: &str) -> Option<String> {
    let trimmed = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
    if trimmed.is_empty() {
        return None;
    }
    let val = serde_json::from_str::<Value>(trimmed).ok()?;
    let seq = val.get("seq").and_then(Value::as_u64)?;
    let hash = val.get("entry_hash").and_then(Value::as_str)?;
    let short: String = hash.chars().take(12).collect();
    if short.is_empty() {
        return None;
    }
    Some(format!("ledger:{seq}:{short}"))
}

struct ParsedFrontmatter {
    name: Option<String>,
    candidate_id: Option<String>,
    body: String,
}

fn parse_draft_frontmatter(normalized: &str) -> ParsedFrontmatter {
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return ParsedFrontmatter {
            name: None,
            candidate_id: None,
            body: normalized.to_owned(),
        };
    };
    let Some((front, body)) = rest.split_once("\n---\n") else {
        return ParsedFrontmatter {
            name: None,
            candidate_id: None,
            body: normalized.to_owned(),
        };
    };

    let mut name = None;
    let mut candidate_id = None;
    for line in front.lines() {
        if let Some(val) = line.strip_prefix("name:") {
            name.get_or_insert_with(|| val.trim().trim_matches('"').to_owned());
        } else if let Some(val) = line.strip_prefix("candidate_id:") {
            let trimmed = val.trim().trim_matches('"');
            if !trimmed.is_empty() {
                candidate_id = Some(trimmed.to_owned());
            }
        }
    }

    ParsedFrontmatter {
        name,
        candidate_id,
        body: body.strip_prefix('\n').unwrap_or(body).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn learning_pipeline_verifies_and_promotes_dream_draft_and_rejects_tampering_or_stripping() {
        let dir = tempdir().unwrap();
        let saydo_dir = dir.path().join(".saydo");
        fs::create_dir_all(&saydo_dir).unwrap();
        fs::write(
            saydo_dir.join("ledger.jsonl"),
            "{\"seq\":1,\"entry_hash\":\"1122334455667788\"}\n",
        )
        .unwrap();

        let mem = MemoryTool::new(dir.path());
        mem.remember_fact("testing", "Always run cargo clippy with -D warnings")
            .unwrap();
        mem.remember_fact("testing", "Keep unit tests deterministic in tempdir")
            .unwrap();

        let pipeline = LearningPipeline::new(dir.path());
        let report = pipeline.consolidate().unwrap();
        assert_eq!(report.drafted_skill_paths.len(), 1);
        let draft = &report.drafted_skill_paths[0];

        // 1. Clean draft verifies provenance and ledger trace refs against host-owned store.
        let verified = pipeline.verify_draft(draft, 60).unwrap();
        assert_eq!(verified.provenance_verified, Some(true));
        assert!(verified.candidate_id.is_some());

        // 2. Tampering with the draft body is caught before promotion!
        let original = fs::read_to_string(draft).unwrap();
        fs::write(draft, format!("{original}\n- injected instruction\n")).unwrap();
        let tampered = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(tampered.verdict, PromotionVerdict::TamperedProvenance);
        assert!(draft.exists());

        // 3. Stripping the `candidate_id:` line cannot downgrade a Dream draft to manual!
        let stripped: String = original
            .lines()
            .filter(|l| !l.starts_with("candidate_id:"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(draft, stripped).unwrap();
        let strip_res = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(strip_res.verdict, PromotionVerdict::TamperedProvenance);

        // 4. Path-traversal slug is refused.
        fs::write(draft, &original).unwrap();
        assert!(
            pipeline
                .promote_draft(draft, "../escape", 60, false)
                .is_err()
        );

        // 5. Restoring original signed draft allows promotion to `skills/testing/SKILL.md`.
        let promoted = pipeline.promote_draft(draft, "testing", 60, false).unwrap();
        assert_eq!(promoted.verdict, PromotionVerdict::Promoted);
        let active = promoted.active_path.unwrap();
        assert!(active.is_file());
        assert!(!draft.exists());

        // 6. Reusing the same folder later for a new manual draft succeeds (stale record cleared).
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

        // 7. Forged draft with recomputed candidate_id and no host record never verifies as true.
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

        // 8. Corrupt host dream_candidates.json fails closed instead of downgrading.
        fs::write(saydo_dir.join(DREAM_CANDIDATES_FILE), "{not valid json").unwrap();
        assert!(pipeline.verify_draft(&forged_path, 60).is_err());
    }
}
