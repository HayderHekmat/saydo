use super::runtime::CellRuntime;
use crate::error::UiError;
use crate::state::{AppState, sanitize_identifier};
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use saydo_core::EventKind;
use saydo_tools::{SKILL_TEMPLATES, SkillCapsule, SkillTool, skill_template};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/skills", get(get_skills))
        .route("/api/skills/scan", post(post_skill_scan))
        .route("/api/skills/draft", post(post_skill_draft))
        .route("/api/skills/promote", post(post_skill_promote))
        .route("/api/skills/delete", post(post_skill_delete))
        .route(
            "/api/skills/templates",
            get(get_skill_templates).post(post_skill_template),
        )
}

fn skill_folder(skill: &SkillCapsule) -> Option<String> {
    skill
        .path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
}

async fn get_skills(State(rt): State<CellRuntime>) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let cell = rt.active_cell().await;
    let threshold = rt.skill_block_threshold(&cell);
    Ok(Json(
        SkillTool::new(&cell).discover_with_threshold(threshold)?,
    ))
}

#[derive(Debug, Deserialize)]
struct ScanSkillReq {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    block_threshold: Option<u8>,
}

async fn post_skill_scan(
    State(rt): State<CellRuntime>,
    Json(req): Json<ScanSkillReq>,
) -> Json<saydo_sentinel::SkillScanReport> {
    let cell = rt.active_cell().await;
    let threshold = req
        .block_threshold
        .map(|t| t.clamp(1, 100))
        .unwrap_or_else(|| rt.skill_block_threshold(&cell));
    let report = match req.content {
        Some(raw) if !raw.trim().is_empty() => {
            saydo_sentinel::scan_skill_markdown_with_threshold(&raw, threshold)
        }
        _ => saydo_sentinel::scan_skill_parts_with_threshold(
            req.name.trim(),
            req.description.trim(),
            req.instructions.trim(),
            threshold,
        ),
    };
    Json(report)
}

#[derive(Debug, Deserialize)]
struct DraftSkillReq {
    name: String,
    description: String,
    instructions: String,
}

async fn post_skill_draft(
    State(rt): State<CellRuntime>,
    Json(req): Json<DraftSkillReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let cell = rt.active_cell().await;
    let threshold = rt.skill_block_threshold(&cell);
    let name = req.name.trim();
    let description = req.description.trim();
    let instructions = req.instructions.trim();
    let report =
        saydo_sentinel::scan_skill_parts_with_threshold(name, description, instructions, threshold);
    SkillTool::new(&cell).propose_draft(name, description, instructions)?;
    let kind = if report.is_blocked() {
        EventKind::ToolDenied
    } else {
        EventKind::ToolAuthorized
    };
    rt.append_ledger_event(
        &cell,
        "skill-scanner",
        kind,
        serde_json::json!({
            "action": "skill.draft_scan",
            "skill": name,
            "verdict": report.verdict,
            "risk_score": report.risk_score,
            "block_threshold": report.block_threshold,
            "findings_count": report.findings.len(),
            "summary": report.summary(),
        }),
    );
    Ok(Json(
        SkillTool::new(&cell).discover_with_threshold(threshold)?,
    ))
}

#[derive(Debug, Deserialize)]
struct PromoteSkillReq {
    name: String,
    /// Explicit operator confirmation required when a draft has `warn` findings.
    /// `block` verdicts cannot be overridden and must be edited or deleted.
    #[serde(default)]
    acknowledge_warn: bool,
}

async fn post_skill_promote(
    State(rt): State<CellRuntime>,
    Json(req): Json<PromoteSkillReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let wanted = sanitize_identifier(&req.name)?;
    let cell = rt.active_cell().await;
    let threshold = rt.skill_block_threshold(&cell);
    let tool = SkillTool::new(&cell);
    // A draft is found by its skill name or by its folder name: memory drafts live in
    // `drafts/<topic>` but are named `<topic>-playbook`.
    let draft = tool
        .discover_with_threshold(threshold)?
        .into_iter()
        .find(|s| {
            s.quarantined && (s.name == wanted || skill_folder(s).as_deref() == Some(&wanted))
        })
        .ok_or_else(|| UiError::NotFound(format!("draft skill `{wanted}` not found")))?;
    let slug = sanitize_identifier(&skill_folder(&draft).unwrap_or(wanted))?;

    let pipeline = rt.learning_pipeline(&cell);
    let outcome = pipeline.promote_draft(&draft.path, &slug, threshold, req.acknowledge_warn)?;
    let report = &outcome.verification.scan;
    let kind = if outcome.verdict == saydo_tools::PromotionVerdict::Promoted {
        EventKind::ToolAuthorized
    } else {
        EventKind::ToolDenied
    };
    rt.append_ledger_event(
        &cell,
        "skill-scanner",
        kind,
        serde_json::json!({
            "action": "skill.promote_scan",
            "skill": draft.name,
            "slug": slug,
            "verdict": report.verdict,
            "risk_score": report.risk_score,
            "block_threshold": report.block_threshold,
            "findings_count": report.findings.len(),
            "acknowledge_warn": req.acknowledge_warn,
            "candidate_id": outcome.verification.candidate_id,
            "provenance_verified": outcome.verification.provenance_verified,
            "replay_evaluation": outcome.evaluation,
            "summary": report.summary(),
        }),
    );
    match outcome.verdict {
        saydo_tools::PromotionVerdict::Promoted => {
            Ok(Json(tool.discover_with_threshold(threshold)?))
        }
        saydo_tools::PromotionVerdict::Blocked => Err(UiError::Forbidden(format!(
            "skill `{}` is blocked by the security scanner (threshold {}/100): {}. Edit or delete the draft.",
            draft.name,
            report.block_threshold,
            report.summary()
        ))),
        saydo_tools::PromotionVerdict::TamperedProvenance => Err(UiError::Forbidden(format!(
            "skill `{}` failed provenance verification: {}. Tidy up notes again or delete the draft.",
            draft.name, outcome.verification.provenance_detail
        ))),
        saydo_tools::PromotionVerdict::ReplayRegression => {
            let detail = outcome.evaluation.as_ref().map_or_else(
                || "it blocks tool calls that succeeded in the activity log".to_owned(),
                |e| {
                    let n = e.regressed_safe_calls;
                    let calls = if n == 1 { "call" } else { "calls" };
                    format!("it blocks {n} safe tool {calls} recorded in the activity log")
                },
            );
            Err(UiError::Forbidden(format!(
                "skill `{}` did not pass the replay check: {detail}. Edit or delete the draft.",
                draft.name
            )))
        }
        saydo_tools::PromotionVerdict::NeedsWarningAck => Err(UiError::Forbidden(format!(
            "skill `{}` has security warnings: {}. Confirm warnings (acknowledge_warn=true) to activate.",
            draft.name,
            report.summary()
        ))),
    }
}

#[derive(Debug, Deserialize)]
struct DeleteSkillReq {
    name: String,
    /// Optional disambiguator when both a draft and an active skill share a name.
    #[serde(default)]
    quarantined: Option<bool>,
}

async fn post_skill_delete(
    State(rt): State<CellRuntime>,
    Json(req): Json<DeleteSkillReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let wanted = sanitize_identifier(&req.name)?;
    let cell = rt.active_cell().await;
    let threshold = rt.skill_block_threshold(&cell);
    let tool = SkillTool::new(&cell);
    let target = tool
        .discover_with_threshold(threshold)?
        .into_iter()
        .find(|s| {
            req.quarantined.is_none_or(|q| s.quarantined == q)
                && (s.name == wanted || skill_folder(s).as_deref() == Some(&wanted))
        })
        .ok_or_else(|| UiError::NotFound(format!("skill `{wanted}` not found")))?;
    let was_draft = target.quarantined;
    let deleted_name = target.name.clone();
    fs::remove_file(&target.path)?;
    if let Some(parent) = target.path.parent() {
        let _ = fs::remove_dir(parent);
    }
    rt.append_ledger_event(
        &cell,
        "skill-scanner",
        EventKind::ToolAuthorized,
        serde_json::json!({
            "action": if was_draft { "skill.draft_deleted" } else { "skill.deleted" },
            "skill": deleted_name,
        }),
    );
    Ok(Json(tool.discover_with_threshold(threshold)?))
}

#[derive(Debug, Serialize)]
struct SkillTemplateInfo {
    slug: &'static str,
    description: String,
    installed: bool,
}

async fn get_skill_templates(
    State(rt): State<CellRuntime>,
) -> Result<Json<Vec<SkillTemplateInfo>>, UiError> {
    let cell = rt.active_cell().await;
    Ok(Json(
        SKILL_TEMPLATES
            .iter()
            .map(|(slug, text)| SkillTemplateInfo {
                slug,
                description: text
                    .lines()
                    .find_map(|line| line.strip_prefix("description:"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                installed: cell.join("skills").join(slug).join("SKILL.md").exists(),
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
struct InstallTemplateReq {
    slug: String,
}

/// Installs a built-in skill template as an active skill. Templates ship with the binary and
/// the operator asks for them one by one, so they skip the draft quarantine.
async fn post_skill_template(
    State(rt): State<CellRuntime>,
    Json(req): Json<InstallTemplateReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let slug = sanitize_identifier(&req.slug)?;
    let text = skill_template(&slug)
        .ok_or_else(|| UiError::NotFound(format!("skill template `{slug}` not found")))?;
    let cell = rt.active_cell().await;
    let dir = cell.join("skills").join(&slug);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("SKILL.md"), text)?;
    Ok(Json(SkillTool::new(&cell).discover()?))
}
