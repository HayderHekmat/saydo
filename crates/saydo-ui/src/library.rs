//! Reusable Library of Agent, Team, Goal, and Workflow templates.
//!
//! Built-in templates ship inside the binary; custom and imported templates live in one
//! operator-owned JSON file (`%APPDATA%\saydo\library.json` on Windows,
//! `$XDG_CONFIG_HOME/saydo/library.json` or `$HOME/.config/saydo/library.json` on Unix, or
//! `SAYDO_LIBRARY_PATH` when set). In tests, the library lives at `<initial_cell>/.saydo/library.json`
//! so parallel test servers never touch each other or the user's profile.
//!
//! Security invariants:
//! - Templates never store `provider` pins, folder/worktree paths, or raw secret values.
//! - Built-in skill slugs are verified against `saydo_tools::skill_template`.
//! - Custom skills bundled inside a template are always written to quarantined `skills/drafts/`.
//! - Routines added from a template are always written paused (`enabled: false`).

use crate::error::UiError;
use crate::routines::Routine;
use crate::state::{
    AgentKind, AgentProfile, TeamProfile, load_agents, load_cell_config, load_teams, roster_writes,
    sanitize_identifier, save_agents, save_cell_config, save_teams,
};
use saydo_core::{ElementTier, ModelChoice, ThinkingLevel};
use saydo_orchestrator::CronExpr;
use saydo_tools::{SkillTool, skill_template};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Default paused-routine reason applied whenever a template installs a routine.
pub const PAUSED_FROM_LIBRARY: &str = "Added from library — switch on when ready";

/// High-level kind of a [`LibraryTemplate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateKind {
    Agent,
    Team,
    Goal,
    Workflow,
    Plugin,
}

impl TemplateKind {
    /// Lowercase API string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Team => "team",
            Self::Goal => "goal",
            Self::Workflow => "workflow",
            Self::Plugin => "plugin",
        }
    }
}

/// Whether a template ships inside the binary or was saved/imported by the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateOrigin {
    BuiltIn,
    #[default]
    Custom,
}

/// Optional paused schedule bundled with a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineBlueprint {
    pub name: String,
    pub cron: String,
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_usd: Option<f64>,
}

/// Custom skill bundled with an imported or saved template; always quarantined on install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledSkill {
    pub name: String,
    pub description: String,
    pub instructions: String,
}

/// Portable agent specification (never stores `provider`, `parent_id`, or `created_by`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentBlueprint {
    #[serde(default)]
    pub slug: String,
    pub name: String,
    pub role: String,
    pub system_focus: String,
    #[serde(default)]
    pub kind: AgentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_tier: Option<ElementTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ThinkingLevel>,
    #[serde(default = "default_agent_budget")]
    pub budget_usd: f64,
    #[serde(default)]
    pub icon: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_write_paths: Vec<String>,
}

const fn default_agent_budget() -> f64 {
    0.75
}

/// Portable team specification carrying full member blueprints and team guidance
/// (never stores paths or model overrides).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamBlueprint {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub soul: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rules: String,
    #[serde(default)]
    pub members: Vec<AgentBlueprint>,
}

/// Reusable outcome template loaded into the composer with Plan Mode ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalBlueprint {
    pub prompt: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default = "default_true")]
    pub plan_first: bool,
    #[serde(default)]
    pub second_opinion: bool,
}

const fn default_true() -> bool {
    true
}

/// One per-agent assignment inside a multi-agent [`WorkflowStep`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowTask {
    pub actor: String,
    pub instruction: String,
}

/// Current portable workflow blueprint format version supported by this build.
pub const CURRENT_WORKFLOW_FORMAT_VERSION: u32 = 1;

const fn default_workflow_format_version() -> u32 {
    CURRENT_WORKFLOW_FORMAT_VERSION
}

/// JSON value type enforced for a typed workflow step output field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowFieldType {
    String,
    Number,
    Boolean,
    Array,
    Object,
}

/// One declared typed output field produced by a [`WorkflowStep`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowOutputField {
    pub name: String,
    pub field_type: WorkflowFieldType,
    #[serde(default = "default_true")]
    pub required: bool,
    /// Optional enum allowlist when `field_type == String`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_values: Vec<String>,
}

/// One ordered step in a [`WorkflowBlueprint`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStep {
    /// Optional step identifier used in `{{step.field}}` interpolation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default)]
    pub instruction: String,
    /// Optional list of parallel per-agent assignments. When non-empty, each named agent runs
    /// its own instruction side by side in this step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<WorkflowTask>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub review: bool,
    /// Optional workspace-relative files that must exist and be non-empty after this step runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected_files: Vec<String>,
    /// Optional case-insensitive text (or `|`-separated alternatives) that must appear in the
    /// step's reply for the step to count as passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_pattern: Option<String>,
    /// Optional typed output schema enforced fail-closed after the step completes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_schema: Vec<WorkflowOutputField>,
}

/// Reusable multi-step workflow blueprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowBlueprint {
    #[serde(default = "default_workflow_format_version")]
    pub format_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
}

/// Portable plugin/extension specification carrying manifest metadata and source files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginBlueprint {
    #[serde(default)]
    pub slug: String,
    #[serde(default = "default_plugin_entry")]
    pub entry: String,
    #[serde(default = "default_plugin_mount")]
    pub mount: String,
    #[serde(default = "default_plugin_kind")]
    pub kind: String,
    #[serde(default)]
    pub files: std::collections::HashMap<String, String>,
}

fn default_plugin_entry() -> String {
    "index.html".to_owned()
}

fn default_plugin_mount() -> String {
    "panel".to_owned()
}

fn default_plugin_kind() -> String {
    "html".to_owned()
}

/// Kind-tagged specification carried by a [`LibraryTemplate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "spec", rename_all = "snake_case")]
pub enum TemplatePayload {
    Agent(AgentBlueprint),
    Team(TeamBlueprint),
    Goal(GoalBlueprint),
    Workflow(WorkflowBlueprint),
    Plugin(PluginBlueprint),
}

impl TemplatePayload {
    /// Returns the [`TemplateKind`] matching this payload variant.
    #[must_use]
    pub const fn kind(&self) -> TemplateKind {
        match self {
            Self::Agent(_) => TemplateKind::Agent,
            Self::Team(_) => TemplateKind::Team,
            Self::Goal(_) => TemplateKind::Goal,
            Self::Workflow(_) => TemplateKind::Workflow,
            Self::Plugin(_) => TemplateKind::Plugin,
        }
    }
}

/// One template stored in the built-in catalog or the operator's `library.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryTemplate {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub origin: TemplateOrigin,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub custom_skills: Vec<BundledSkill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine: Option<RoutineBlueprint>,
    #[serde(default)]
    pub starters: Vec<String>,
    #[serde(flatten)]
    pub payload: TemplatePayload,
}

/// A [`LibraryTemplate`] annotated with whether it is already installed in the active Cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryTemplateView {
    #[serde(flatten)]
    pub template: LibraryTemplate,
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_channel: Option<String>,
    /// True when the template declares a newer `format_version` than this build supports.
    #[serde(default)]
    pub read_only: bool,
}

/// Prompt payload returned when applying a Goal template into the chat composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposerPrefill {
    pub prompt: String,
    pub plan_first: bool,
    pub second_opinion: bool,
    pub placeholders: Vec<String>,
}

/// Ordered steps and compiled prompt returned when applying a Workflow template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRunPlan {
    pub steps: Vec<WorkflowStep>,
    pub compiled_prompt: String,
}

/// Options accepted by `POST /api/library/{id}/apply`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApplyTemplateReq {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub install_routine: bool,
}

/// Outcome of applying a template to a Cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyTemplateResp {
    pub kind: TemplateKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    pub message: String,
    pub installed_skills: Vec<String>,
    pub drafted_skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_routine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composer: Option<ComposerPrefill>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<WorkflowRunPlan>,
}

/// Optional overrides when saving an existing agent, team, or routine to the library.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SaveFromEntityReq {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryFile {
    #[serde(default)]
    templates: Vec<LibraryTemplate>,
}

/// Resolves the library JSON path:
/// 1. `<initial_cell>/.saydo/library.json` during tests (keeps parallel tests isolated even if
///    `SAYDO_LIBRARY_PATH` is set in the shell).
/// 2. `SAYDO_LIBRARY_PATH` when set and non-empty.
/// 3. `%APPDATA%\saydo\library.json` (Windows) or `$XDG_CONFIG_HOME/saydo/library.json` /
///    `$HOME/.config/saydo/library.json` (Unix).
/// 4. Fallback to `<initial_cell>/.saydo/library.json`.
#[must_use]
pub fn default_library_path(initial_cell: &Path) -> PathBuf {
    if cfg!(test) {
        return initial_cell.join(".saydo").join("library.json");
    }
    if let Some(custom) = std::env::var_os("SAYDO_LIBRARY_PATH")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
    {
        return custom;
    }
    let config_root = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    match config_root {
        Some(base) => base.join("saydo").join("library.json"),
        None => initial_cell.join(".saydo").join("library.json"),
    }
}

/// Process-wide lock guarding reads and atomic writes to `library.json`.
fn library_writes() -> MutexGuard<'static, ()> {
    static WRITES: Mutex<()> = Mutex::new(());
    WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), UiError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Converts any display title or name into a safe lowercase slug.
pub fn slugify_template_id(raw: &str) -> String {
    let mut slug = String::new();
    let mut last_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if matches!(ch, ' ' | '-' | '_' | '/' | ':') && !slug.is_empty() && !last_sep {
            slug.push('-');
            last_sep = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "template".to_owned()
    } else {
        slug
    }
}

fn unique_slug(base: &str, taken: &HashSet<String>) -> String {
    let clean = slugify_template_id(base);
    if !taken.contains(&clean) {
        return clean;
    }
    let first_custom = format!("{clean}-custom");
    if !taken.contains(&first_custom) {
        return first_custom;
    }
    let mut idx = 2_usize;
    loop {
        let candidate = format!("{clean}-{idx}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

fn scrub_string(s: &mut String, secrets: &[String]) {
    for secret in secrets {
        if !secret.is_empty() && s.contains(secret.as_str()) {
            *s = s.replace(secret.as_str(), "[REDACTED]");
        }
    }
}

fn scrub_opt(opt: &mut Option<String>, secrets: &[String]) {
    if let Some(val) = opt.as_mut() {
        scrub_string(val, secrets);
    }
}

fn scrub_agent(bp: &mut AgentBlueprint, secrets: &[String]) {
    scrub_string(&mut bp.slug, secrets);
    scrub_string(&mut bp.name, secrets);
    scrub_string(&mut bp.role, secrets);
    scrub_string(&mut bp.system_focus, secrets);
    scrub_opt(&mut bp.model, secrets);
    scrub_string(&mut bp.icon, secrets);
    for path in &mut bp.allowed_write_paths {
        scrub_string(path, secrets);
    }
}

pub(crate) fn scrub_template(tpl: &mut LibraryTemplate, raw_secrets: &[String]) {
    if raw_secrets.is_empty() {
        return;
    }
    let mut secrets: Vec<String> = raw_secrets
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    if secrets.is_empty() {
        return;
    }

    scrub_string(&mut tpl.id, &secrets);
    scrub_string(&mut tpl.title, &secrets);
    scrub_string(&mut tpl.summary, &secrets);
    scrub_string(&mut tpl.category, &secrets);
    for s in &mut tpl.skills {
        scrub_string(s, &secrets);
    }
    for cs in &mut tpl.custom_skills {
        scrub_string(&mut cs.name, &secrets);
        scrub_string(&mut cs.description, &secrets);
        scrub_string(&mut cs.instructions, &secrets);
    }
    if let Some(rt) = tpl.routine.as_mut() {
        scrub_string(&mut rt.name, &secrets);
        scrub_string(&mut rt.cron, &secrets);
        scrub_string(&mut rt.task, &secrets);
    }
    for starter in &mut tpl.starters {
        scrub_string(starter, &secrets);
    }
    match &mut tpl.payload {
        TemplatePayload::Agent(bp) => scrub_agent(bp, &secrets),
        TemplatePayload::Team(bp) => {
            scrub_string(&mut bp.name, &secrets);
            scrub_string(&mut bp.description, &secrets);
            scrub_string(&mut bp.goal, &secrets);
            scrub_string(&mut bp.soul, &secrets);
            scrub_string(&mut bp.rules, &secrets);
            for member in &mut bp.members {
                scrub_agent(member, &secrets);
            }
        }
        TemplatePayload::Goal(bp) => {
            scrub_string(&mut bp.prompt, &secrets);
            for item in &mut bp.success_criteria {
                scrub_string(item, &secrets);
            }
            scrub_opt(&mut bp.target, &secrets);
        }
        TemplatePayload::Workflow(bp) => {
            scrub_opt(&mut bp.target, &secrets);
            for step in &mut bp.steps {
                scrub_string(&mut step.title, &secrets);
                scrub_opt(&mut step.actor, &secrets);
                scrub_string(&mut step.instruction, &secrets);
                for task in &mut step.tasks {
                    scrub_string(&mut task.actor, &secrets);
                    scrub_string(&mut task.instruction, &secrets);
                }
                scrub_string(&mut step.mode, &secrets);
            }
        }
        TemplatePayload::Plugin(bp) => {
            scrub_string(&mut bp.slug, &secrets);
            scrub_string(&mut bp.entry, &secrets);
            scrub_string(&mut bp.mount, &secrets);
            for content in bp.files.values_mut() {
                scrub_string(content, &secrets);
            }
        }
    }
}

fn validate_agent_bp(bp: &mut AgentBlueprint) -> Result<(), UiError> {
    bp.name = bp.name.trim().to_owned();
    bp.role = bp.role.trim().to_owned();
    bp.system_focus = bp.system_focus.trim().to_owned();
    if bp.name.is_empty() {
        return Err(UiError::BadRequest("agent name cannot be empty".to_owned()));
    }
    if bp.role.is_empty() {
        return Err(UiError::BadRequest("agent role cannot be empty".to_owned()));
    }
    if bp.system_focus.is_empty() {
        return Err(UiError::BadRequest(
            "agent instructions cannot be empty".to_owned(),
        ));
    }
    if !bp.budget_usd.is_finite() || bp.budget_usd <= 0.0 {
        return Err(UiError::BadRequest(
            "agent spending limit must be a positive amount".to_owned(),
        ));
    }
    bp.budget_usd = bp.budget_usd.max(0.05);
    if bp.slug.trim().is_empty() {
        bp.slug = slugify_template_id(&bp.name);
    } else {
        bp.slug = slugify_template_id(&bp.slug);
    }
    if !bp.icon.trim().is_empty() {
        bp.icon = sanitize_identifier(bp.icon.trim())?;
    } else {
        bp.icon.clear();
    }
    let validated = ModelChoice {
        provider: None,
        model: bp.model.clone(),
        effort: bp.effort,
    }
    .validated()
    .map_err(UiError::BadRequest)?;
    bp.model = validated.model;
    bp.effort = validated.effort;
    bp.allowed_write_paths = sanitize_write_paths(&bp.allowed_write_paths)?;
    Ok(())
}

/// Trims, normalizes to POSIX slashes, deduplicates, and rejects absolute or `..` traversal
/// write-path entries.
pub(crate) fn sanitize_write_paths(raw: &[String]) -> Result<Vec<String>, UiError> {
    let mut out = Vec::new();
    for entry in raw {
        let p = entry.trim().replace('\\', "/");
        let p = p.strip_prefix("./").unwrap_or(&p).trim();
        if p.is_empty() {
            continue;
        }
        if p.starts_with('/')
            || p.split('/').any(|seg| seg == "..")
            || (p.len() >= 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic())
        {
            return Err(UiError::BadRequest(format!(
                "invalid allowed_write_paths entry `{entry}`: must be workspace-relative without `..`"
            )));
        }
        if !out.iter().any(|existing: &String| existing == p) {
            out.push(p.to_owned());
        }
    }
    Ok(out)
}

fn validate_template(tpl: &mut LibraryTemplate) -> Result<(), UiError> {
    tpl.title = tpl.title.trim().to_owned();
    tpl.summary = tpl.summary.trim().to_owned();
    tpl.category = tpl.category.trim().to_owned();
    if tpl.title.is_empty() {
        return Err(UiError::BadRequest(
            "template title cannot be empty".to_owned(),
        ));
    }
    if tpl.category.is_empty() {
        tpl.category = match tpl.payload.kind() {
            TemplateKind::Agent => "Agents".to_owned(),
            TemplateKind::Team => "Teams".to_owned(),
            TemplateKind::Goal => "Goals".to_owned(),
            TemplateKind::Workflow => "Workflows".to_owned(),
            TemplateKind::Plugin => "Plugins".to_owned(),
        };
    }

    const MAX_SKILLS_PER_TEMPLATE: usize = 64;
    if tpl.skills.len() > MAX_SKILLS_PER_TEMPLATE {
        return Err(UiError::BadRequest(format!(
            "template defines too many skills (max {MAX_SKILLS_PER_TEMPLATE})"
        )));
    }
    let mut clean_skills = Vec::new();
    for raw in &tpl.skills {
        let slug = sanitize_identifier(raw)?;
        if skill_template(&slug).is_none() {
            return Err(UiError::BadRequest(format!(
                "unknown built-in skill template `{slug}`"
            )));
        }
        if !clean_skills.contains(&slug) {
            clean_skills.push(slug);
        }
    }
    tpl.skills = clean_skills;

    const MAX_CUSTOM_SKILLS_PER_TEMPLATE: usize = 32;
    if tpl.custom_skills.len() > MAX_CUSTOM_SKILLS_PER_TEMPLATE {
        return Err(UiError::BadRequest(format!(
            "template defines too many custom skills (max {MAX_CUSTOM_SKILLS_PER_TEMPLATE})"
        )));
    }
    let mut clean_custom = Vec::new();
    for skill in &tpl.custom_skills {
        let name = slugify_template_id(&skill.name);
        let description = skill.description.trim().replace(['\r', '\n'], " ");
        let instructions = skill.instructions.trim().to_owned();
        if instructions.is_empty() {
            return Err(UiError::BadRequest(format!(
                "custom skill `{name}` needs instructions"
            )));
        }
        clean_custom.push(BundledSkill {
            name,
            description: if description.is_empty() {
                "Bundled template skill".to_owned()
            } else {
                description
            },
            instructions,
        });
    }
    tpl.custom_skills = clean_custom;

    if let Some(rt) = tpl.routine.as_mut() {
        rt.name = rt.name.trim().to_owned();
        rt.task = rt.task.trim().to_owned();
        if rt.name.is_empty() || rt.name.chars().count() > 80 {
            return Err(UiError::BadRequest(
                "template routine name must be 1 to 80 characters".to_owned(),
            ));
        }
        if rt.task.is_empty() {
            return Err(UiError::BadRequest(
                "template routine task cannot be empty".to_owned(),
            ));
        }
        let parsed = CronExpr::parse(rt.cron.trim())?;
        rt.cron = parsed.as_str().to_owned();
        if rt.budget_usd.is_some_and(|b| !b.is_finite() || b <= 0.0) {
            return Err(UiError::BadRequest(
                "template routine spending limit must be a positive amount".to_owned(),
            ));
        }
    }

    tpl.starters = tpl
        .starters
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();

    match &mut tpl.payload {
        TemplatePayload::Agent(bp) => validate_agent_bp(bp)?,
        TemplatePayload::Team(bp) => {
            bp.name = bp.name.trim().to_owned();
            bp.description = bp.description.trim().to_owned();
            bp.goal = bp.goal.trim().to_owned();
            bp.soul = bp.soul.trim().to_owned();
            bp.rules = bp.rules.trim().to_owned();
            if bp.name.is_empty() {
                return Err(UiError::BadRequest("team name cannot be empty".to_owned()));
            }
            for member in &mut bp.members {
                validate_agent_bp(member)?;
            }
        }
        TemplatePayload::Goal(bp) => {
            bp.prompt = bp.prompt.trim().to_owned();
            if bp.prompt.is_empty() {
                return Err(UiError::BadRequest(
                    "goal prompt cannot be empty".to_owned(),
                ));
            }
            bp.success_criteria = bp
                .success_criteria
                .iter()
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty())
                .collect();
            bp.target = bp
                .target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(sanitize_identifier)
                .transpose()?;
        }
        TemplatePayload::Workflow(bp) => {
            if bp.steps.is_empty() {
                return Err(UiError::BadRequest(
                    "workflow template needs at least one step".to_owned(),
                ));
            }
            bp.target = bp
                .target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(sanitize_identifier)
                .transpose()?;
            for (idx, step) in bp.steps.iter_mut().enumerate() {
                step.title = step.title.trim().to_owned();
                if step.title.is_empty() {
                    step.title = format!("Step {}", idx + 1);
                }
                step.instruction = step.instruction.trim().to_owned();
                let mut clean_tasks = Vec::with_capacity(step.tasks.len());
                for task in &step.tasks {
                    let raw_actor = task.actor.trim();
                    let raw_actor = raw_actor.strip_prefix('@').unwrap_or(raw_actor);
                    if raw_actor.is_empty() && task.instruction.trim().is_empty() {
                        continue;
                    }
                    let actor = sanitize_identifier(raw_actor)?;
                    let instruction = task.instruction.trim().to_owned();
                    if instruction.is_empty() {
                        return Err(UiError::BadRequest(format!(
                            "workflow step `{}` task for `@{actor}` needs an instruction",
                            step.title
                        )));
                    }
                    clean_tasks.push(WorkflowTask { actor, instruction });
                }
                step.tasks = clean_tasks;
                if step.instruction.is_empty() && step.tasks.is_empty() {
                    return Err(UiError::BadRequest(format!(
                        "workflow step `{}` needs an instruction or at least one task",
                        step.title
                    )));
                }
                step.actor = step
                    .actor
                    .as_deref()
                    .map(str::trim)
                    .map(|s| s.strip_prefix('@').unwrap_or(s))
                    .filter(|s| !s.is_empty())
                    .map(sanitize_identifier)
                    .transpose()?;
                step.mode = step.mode.trim().to_ascii_lowercase();
                if !step.mode.is_empty() && step.mode != "plan" {
                    step.mode.clear();
                }
            }
        }
        TemplatePayload::Plugin(bp) => {
            bp.slug = if bp.slug.trim().is_empty() {
                slugify_template_id(&tpl.title)
            } else {
                slugify_template_id(&bp.slug)
            };
            bp.entry = bp.entry.trim().to_owned();
            if bp.entry.is_empty() {
                bp.entry = "index.html".to_owned();
            }
            crate::roam::safe_plugin_rel_path(&bp.entry)?;
            bp.mount = match bp.mount.trim().to_ascii_lowercase().as_str() {
                "widget" => "widget".to_owned(),
                "sidebar" => "sidebar".to_owned(),
                "overlay" => "overlay".to_owned(),
                _ => "panel".to_owned(),
            };
            for path in bp.files.keys() {
                crate::roam::safe_plugin_rel_path(path)?;
            }
        }
    }
    Ok(())
}

fn read_custom_unlocked(library_path: &Path) -> Result<Vec<LibraryTemplate>, UiError> {
    if !library_path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(library_path)?;
    let mut parsed: LibraryFile = serde_json::from_str(saydo_core::strip_utf8_bom(&raw))?;
    for tpl in &mut parsed.templates {
        tpl.origin = TemplateOrigin::Custom;
    }
    Ok(parsed.templates)
}

/// Loads custom templates saved or imported by the operator.
pub fn load_custom_templates(library_path: &Path) -> Result<Vec<LibraryTemplate>, UiError> {
    let _guard = library_writes();
    read_custom_unlocked(library_path)
}

/// Returns built-in templates followed by operator-saved custom templates.
pub fn load_all_templates(library_path: &Path) -> Result<Vec<LibraryTemplate>, UiError> {
    let mut all = builtin_templates();
    all.extend(load_custom_templates(library_path)?);
    Ok(all)
}

/// Returns all library templates annotated with whether each is installed in `cell`.
pub fn list_library_views(
    cell: &Path,
    library_path: &Path,
) -> Result<Vec<LibraryTemplateView>, UiError> {
    let agents = load_agents(cell)?;
    let teams = load_teams(cell)?;
    let templates = load_all_templates(library_path)?;
    Ok(templates
        .into_iter()
        .map(|template| {
            let installed_channel = match &template.payload {
                TemplatePayload::Agent(bp) => agents
                    .iter()
                    .find(|a| a.id == bp.slug)
                    .map(|a| a.id.clone()),
                TemplatePayload::Team(bp) => {
                    let team_slug = slugify_template_id(&bp.name);
                    let team_alt = format!("{team_slug}-team");
                    teams
                        .iter()
                        .find(|t| t.id == team_slug || t.id == team_alt)
                        .map(|t| t.id.clone())
                }
                TemplatePayload::Goal(_) | TemplatePayload::Workflow(_) => None,
                TemplatePayload::Plugin(bp) => {
                    let slug = if bp.slug.is_empty() {
                        slugify_template_id(&template.title)
                    } else {
                        bp.slug.clone()
                    };
                    crate::roam::load_plugin(cell, &slug).ok().map(|p| p.id)
                }
            };
            LibraryTemplateView {
                installed: installed_channel.is_some(),
                installed_channel,
                read_only: is_template_read_only(&template),
                template,
            }
        })
        .collect())
}

fn workflow_format_version(tpl: &LibraryTemplate) -> Option<u32> {
    match &tpl.payload {
        TemplatePayload::Workflow(wf) => Some(wf.format_version),
        _ => None,
    }
}

fn is_template_read_only(tpl: &LibraryTemplate) -> bool {
    workflow_format_version(tpl).is_some_and(|v| v > CURRENT_WORKFLOW_FORMAT_VERSION)
}

/// Validates a step's JSON output object against its declared [`WorkflowOutputField`] schema.
/// Fail-closed: returns explicit field-level errors if the object, required fields, types, or
/// enum allowlists do not match.
pub fn validate_workflow_outputs(
    schema: &[WorkflowOutputField],
    output: &Value,
) -> Result<(), Vec<String>> {
    if schema.is_empty() {
        return Ok(());
    }
    let Some(obj) = output.as_object() else {
        return Err(vec!["step output must be a JSON object".to_owned()]);
    };
    let mut errors = Vec::new();
    for field in schema {
        let Some(val) = obj.get(&field.name) else {
            if field.required {
                errors.push(format!("missing required output field `{}`", field.name));
            }
            continue;
        };
        if val.is_null() {
            if field.required {
                errors.push(format!("output field `{}` cannot be null", field.name));
            }
            continue;
        }
        let type_ok = match field.field_type {
            WorkflowFieldType::String => val.is_string(),
            WorkflowFieldType::Number => val.is_number(),
            WorkflowFieldType::Boolean => val.is_boolean(),
            WorkflowFieldType::Array => val.is_array(),
            WorkflowFieldType::Object => val.is_object(),
        };
        if !type_ok {
            errors.push(
                format!(
                    "output field `{}` must be of type `{:?}`",
                    field.name, field.field_type
                )
                .to_ascii_lowercase(),
            );
            continue;
        }
        if field.field_type == WorkflowFieldType::String && !field.allowed_values.is_empty() {
            if let Some(s) = val.as_str() {
                if !field.allowed_values.iter().any(|allowed| allowed == s) {
                    errors.push(format!(
                        "output field `{}` value `{s}` is not in allowed values [{}]",
                        field.name,
                        field.allowed_values.join(", ")
                    ));
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Fail-closed interpolation for `{{step.field}}` placeholders against completed step outputs.
/// Fails with an explicit error if any referenced step or field is missing or unclosed.
pub fn interpolate_workflow_template(
    template: &str,
    outputs: &std::collections::HashMap<String, Value>,
) -> Result<String, UiError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            return Err(UiError::BadRequest(
                "unclosed `{{` placeholder in workflow template".to_owned(),
            ));
        };
        let token = after_open[..end].trim();
        let Some((step_id, field)) = token.split_once('.') else {
            return Err(UiError::BadRequest(format!(
                "invalid workflow placeholder `{{{{{token}}}}}` (expected `step.field`)"
            )));
        };
        let step_id = step_id.trim();
        let field = field.trim();
        if step_id.is_empty() || field.is_empty() {
            return Err(UiError::BadRequest(format!(
                "invalid workflow placeholder `{{{{{token}}}}}` (expected `step.field`)"
            )));
        }
        let step_obj = outputs.get(step_id).ok_or_else(|| {
            UiError::BadRequest(format!(
                "missing output for workflow step `{step_id}` referenced by `{{{{{token}}}}}`"
            ))
        })?;
        let val = step_obj.get(field).ok_or_else(|| {
            UiError::BadRequest(format!(
                "missing field `{field}` in workflow step `{step_id}` output"
            ))
        })?;
        match val {
            Value::String(s) => out.push_str(s),
            other => out.push_str(&other.to_string()),
        }
        rest = &after_open[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn scan_value_for_secrets(path: &str, val: &Value, raw_secrets: &[String]) -> Result<(), UiError> {
    match val {
        Value::String(s) => {
            if raw_secrets
                .iter()
                .any(|sec| sec.len() >= 4 && s.contains(sec.as_str()))
            {
                return Err(UiError::BadRequest(format!(
                    "cannot export template: field `{path}` contains a registered secret"
                )));
            }
            let findings = crate::proxy_guard::scan_outbound_payload(
                s.as_bytes(),
                &saydo_sentinel::SecretVault::new(),
                &crate::proxy_guard::ProxyGuardConfig::strict(),
            );
            if let Some(first) = findings.first() {
                return Err(UiError::BadRequest(format!(
                    "cannot export template: field `{path}` contains a secret ({})",
                    first.rule
                )));
            }
            Ok(())
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                scan_value_for_secrets(&format!("{path}[{i}]"), item, raw_secrets)?;
            }
            Ok(())
        }
        Value::Object(map) => {
            for (k, v) in map {
                let next = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                scan_value_for_secrets(&next, v, raw_secrets)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Refuses export if any string field contains a vault secret or built-in credential pattern,
/// naming the offending field path.
pub fn export_template_json(
    tpl: &LibraryTemplate,
    raw_secrets: &[String],
) -> Result<Value, UiError> {
    let mut val = serde_json::to_value(tpl)?;
    scan_value_for_secrets("", &val, raw_secrets)?;
    if let Some(obj) = val.as_object_mut() {
        let ver = workflow_format_version(tpl).unwrap_or(CURRENT_WORKFLOW_FORMAT_VERSION);
        obj.entry("format_version".to_owned())
            .or_insert_with(|| Value::from(ver));
    }
    Ok(val)
}

fn builtin_ids() -> HashSet<String> {
    builtin_templates().into_iter().map(|t| t.id).collect()
}

/// Saves or updates a custom template in `library_path`, validating fields and scrubbing secrets.
pub fn upsert_custom_template(
    library_path: &Path,
    mut raw: LibraryTemplate,
    update_existing_id: Option<&str>,
    raw_secrets: &[String],
) -> Result<LibraryTemplate, UiError> {
    scrub_template(&mut raw, raw_secrets);
    validate_template(&mut raw)?;
    raw.origin = TemplateOrigin::Custom;

    let builtins = builtin_ids();
    let _guard = library_writes();
    let mut custom = read_custom_unlocked(library_path)?;

    if let Some(existing_raw) = update_existing_id.map(str::trim).filter(|s| !s.is_empty()) {
        let existing_id = sanitize_identifier(existing_raw)?;
        if builtins.contains(&existing_id) {
            return Err(UiError::BadRequest(
                "built-in templates cannot be overwritten; save as a new template".to_owned(),
            ));
        }
        if let Some(existing) = custom.iter().find(|t| t.id == existing_id)
            && is_template_read_only(existing)
        {
            let v = workflow_format_version(existing).unwrap_or(CURRENT_WORKFLOW_FORMAT_VERSION);
            return Err(UiError::BadRequest(format!(
                "template `{existing_id}` uses newer format_version {v} (supported: {CURRENT_WORKFLOW_FORMAT_VERSION}) and is read-only"
            )));
        }
        raw.id.clone_from(&existing_id);
        match custom.iter_mut().find(|t| t.id == existing_id) {
            Some(slot) => *slot = raw.clone(),
            None => custom.push(raw.clone()),
        }
    } else {
        let mut taken = builtins;
        for item in &custom {
            taken.insert(item.id.clone());
        }
        let seed = if raw.id.trim().is_empty() {
            raw.title.as_str()
        } else {
            raw.id.as_str()
        };
        raw.id = unique_slug(seed, &taken);
        custom.push(raw.clone());
    }

    let payload = serde_json::to_string_pretty(&LibraryFile { templates: custom })?;
    write_atomic(library_path, &payload)?;
    Ok(raw)
}

/// Saves a plugin snapshot into `library_path`, updating any existing custom template for the
/// same plugin slug in place so repeated or double-clicked saves never create duplicates.
pub fn upsert_plugin_template(
    library_path: &Path,
    mut raw: LibraryTemplate,
    raw_secrets: &[String],
) -> Result<LibraryTemplate, UiError> {
    scrub_template(&mut raw, raw_secrets);
    validate_template(&mut raw)?;
    raw.origin = TemplateOrigin::Custom;

    let plugin_slug = match &raw.payload {
        TemplatePayload::Plugin(bp) => Some(bp.slug.clone()),
        _ => None,
    };

    let builtins = builtin_ids();
    let _guard = library_writes();
    let mut custom = read_custom_unlocked(library_path)?;

    let existing_slot = custom.iter_mut().find(|t| {
        if let Some(slug) = plugin_slug.as_deref()
            && matches!(&t.payload, TemplatePayload::Plugin(bp) if bp.slug == slug)
        {
            return true;
        }
        !raw.id.trim().is_empty() && t.id == raw.id
    });

    if let Some(slot) = existing_slot {
        raw.id.clone_from(&slot.id);
        *slot = raw.clone();
    } else {
        let mut taken = builtins;
        for item in &custom {
            taken.insert(item.id.clone());
        }
        let seed = if raw.id.trim().is_empty() {
            raw.title.as_str()
        } else {
            raw.id.as_str()
        };
        raw.id = unique_slug(seed, &taken);
        custom.push(raw.clone());
    }

    let payload = serde_json::to_string_pretty(&LibraryFile { templates: custom })?;
    write_atomic(library_path, &payload)?;
    Ok(raw)
}

/// Maximum number of templates accepted in a single import request.
const MAX_IMPORT_TEMPLATES: usize = 128;

/// Imports a single template JSON object, a JSON array, or `{ "templates": [...] }`.
/// Every imported entry receives a non-colliding ID so existing templates are never overwritten.
pub fn import_templates(
    library_path: &Path,
    body: Value,
    raw_secrets: &[String],
) -> Result<Vec<LibraryTemplate>, UiError> {
    let raw_items: Vec<Value> = if let Value::Array(arr) = body {
        arr
    } else if let Some(list) = body.get("templates") {
        list.as_array()
            .cloned()
            .ok_or_else(|| UiError::BadRequest("`templates` must be a JSON array".to_owned()))?
    } else if body.is_object() {
        vec![body]
    } else {
        return Err(UiError::BadRequest(
            "expected a template object, array, or `{ \"templates\": [...] }`".to_owned(),
        ));
    };
    if raw_items.is_empty() {
        return Err(UiError::BadRequest(
            "no templates found in the imported JSON".to_owned(),
        ));
    }
    if raw_items.len() > MAX_IMPORT_TEMPLATES {
        return Err(UiError::BadRequest(format!(
            "too many templates in one import (max {MAX_IMPORT_TEMPLATES})"
        )));
    }
    let mut items = Vec::new();
    for entry in raw_items {
        if !entry.is_object() {
            return Err(UiError::BadRequest(
                "each imported template must be a JSON object".to_owned(),
            ));
        }
        items.push(serde_json::from_value::<LibraryTemplate>(entry)?);
    }
    import_library_templates(library_path, items, raw_secrets)
}

/// Validates batch bounds and saves already-deserialized imported templates.
pub(crate) fn import_library_templates(
    library_path: &Path,
    items: Vec<LibraryTemplate>,
    raw_secrets: &[String],
) -> Result<Vec<LibraryTemplate>, UiError> {
    if items.is_empty() {
        return Err(UiError::BadRequest(
            "no templates found in the imported JSON".to_owned(),
        ));
    }
    if items.len() > MAX_IMPORT_TEMPLATES {
        return Err(UiError::BadRequest(format!(
            "too many templates in one import (max {MAX_IMPORT_TEMPLATES})"
        )));
    }
    let mut saved = Vec::new();
    for item in items {
        saved.push(upsert_custom_template(
            library_path,
            item,
            None,
            raw_secrets,
        )?);
    }
    Ok(saved)
}

/// Deletes a custom template from `library_path`; refuses built-in IDs.
pub fn delete_custom_template(library_path: &Path, id: &str) -> Result<(), UiError> {
    let clean = sanitize_identifier(id)?;
    if builtin_ids().contains(&clean) {
        return Err(UiError::BadRequest(
            "built-in templates cannot be removed".to_owned(),
        ));
    }
    let _guard = library_writes();
    let mut custom = read_custom_unlocked(library_path)?;
    let before = custom.len();
    custom.retain(|t| t.id != clean);
    if custom.len() == before {
        return Err(UiError::NotFound(format!(
            "saved template `{clean}` not found"
        )));
    }
    let payload = serde_json::to_string_pretty(&LibraryFile { templates: custom })?;
    write_atomic(library_path, &payload)?;
    Ok(())
}

fn agent_blueprint_from_profile(agent: &AgentProfile) -> AgentBlueprint {
    AgentBlueprint {
        slug: agent.id.clone(),
        name: agent.name.clone(),
        role: agent.role.clone(),
        system_focus: agent.system_focus.clone(),
        kind: agent.kind,
        default_tier: agent.default_tier,
        model: agent.choice.model.clone(),
        effort: agent.choice.effort,
        budget_usd: agent.budget_usd,
        icon: agent.icon.clone(),
        allowed_write_paths: agent.allowed_write_paths.clone(),
    }
}

/// Converts a live [`AgentProfile`] into a portable [`LibraryTemplate`] (no provider/parent/actor).
#[must_use]
pub fn template_from_agent(agent: &AgentProfile, req: &SaveFromEntityReq) -> LibraryTemplate {
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&agent.name)
        .to_owned();
    let summary = req
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&agent.role)
        .to_owned();
    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Saved agents")
        .to_owned();
    LibraryTemplate {
        id: req.id.clone().unwrap_or_else(|| agent.id.clone()),
        title,
        summary,
        category,
        origin: TemplateOrigin::Custom,
        skills: req.skills.clone(),
        custom_skills: Vec::new(),
        routine: None,
        starters: Vec::new(),
        payload: TemplatePayload::Agent(agent_blueprint_from_profile(agent)),
    }
}

/// Converts a live [`TeamProfile`] and its member agents into a portable [`LibraryTemplate`].
/// Folder, worktree, and team-level model override are stripped; member agent definitions are snapshotted.
#[must_use]
pub fn template_from_team(
    team: &TeamProfile,
    all_agents: &[AgentProfile],
    req: &SaveFromEntityReq,
) -> LibraryTemplate {
    let members: Vec<AgentBlueprint> = if team.member_ids.is_empty() {
        all_agents
            .iter()
            .filter(|a| a.parent_id.is_none())
            .map(agent_blueprint_from_profile)
            .collect()
    } else {
        team.member_ids
            .iter()
            .filter_map(|id| all_agents.iter().find(|a| &a.id == id))
            .map(agent_blueprint_from_profile)
            .collect()
    };
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&team.name)
        .to_owned();
    let summary = req
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&team.description)
        .to_owned();
    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Saved teams")
        .to_owned();
    LibraryTemplate {
        id: req.id.clone().unwrap_or_else(|| team.id.clone()),
        title,
        summary,
        category,
        origin: TemplateOrigin::Custom,
        skills: req.skills.clone(),
        custom_skills: Vec::new(),
        routine: None,
        starters: Vec::new(),
        payload: TemplatePayload::Team(TeamBlueprint {
            name: team.name.clone(),
            description: team.description.clone(),
            goal: team.goal.clone(),
            soul: team.soul.clone(),
            rules: team.rules.clone(),
            members,
        }),
    }
}

/// Converts a saved [`Routine`] into a reusable Workflow template carrying a paused schedule.
#[must_use]
pub fn template_from_routine(routine: &Routine, req: &SaveFromEntityReq) -> LibraryTemplate {
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&routine.name)
        .to_owned();
    let summary = req
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Scheduled workflow ({})", routine.cron));
    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Saved workflows")
        .to_owned();
    LibraryTemplate {
        id: req.id.clone().unwrap_or_else(|| routine.name.clone()),
        title,
        summary,
        category,
        origin: TemplateOrigin::Custom,
        skills: req.skills.clone(),
        custom_skills: Vec::new(),
        routine: Some(RoutineBlueprint {
            name: routine.name.clone(),
            cron: routine.cron.clone(),
            task: routine.task.clone(),
            budget_usd: routine.budget_usd,
        }),
        starters: Vec::new(),
        payload: TemplatePayload::Workflow(WorkflowBlueprint {
            format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
            target: Some(routine.target.clone()),
            steps: vec![WorkflowStep {
                title: routine.name.clone(),
                actor: None,
                instruction: routine.task.clone(),
                mode: String::new(),
                review: false,
                ..WorkflowStep::default()
            }],
        }),
    }
}

/// Snapshots an installed Cell plugin (manifest + source files) into a portable Library template.
#[must_use]
pub fn template_from_plugin(
    manifest: &crate::roam::PluginManifest,
    files: std::collections::HashMap<String, String>,
    opts: &SaveFromEntityReq,
) -> LibraryTemplate {
    let title = opts
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&manifest.title)
        .to_owned();
    let summary = opts
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&manifest.description)
        .to_owned();
    let category = opts
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Plugins")
        .to_owned();
    LibraryTemplate {
        id: slugify_template_id(&title),
        title,
        summary,
        category,
        origin: TemplateOrigin::Custom,
        skills: Vec::new(),
        custom_skills: Vec::new(),
        routine: None,
        starters: Vec::new(),
        payload: TemplatePayload::Plugin(PluginBlueprint {
            slug: manifest.id.clone(),
            entry: manifest.entry.clone(),
            mount: manifest.mount.clone(),
            kind: manifest.kind.clone(),
            files,
        }),
    }
}

/// Installs built-in skills directly and custom skills strictly into quarantined `skills/drafts/`.
pub(crate) fn install_template_skills(
    cell: &Path,
    builtin_slugs: &[String],
    custom_skills: &[BundledSkill],
) -> Result<(Vec<String>, Vec<String>), UiError> {
    let mut installed = Vec::new();
    for slug in builtin_slugs {
        if let Some(text) = skill_template(slug) {
            let dir = cell.join("skills").join(slug);
            let path = dir.join("SKILL.md");
            if !path.exists() {
                fs::create_dir_all(&dir)?;
                fs::write(path, text)?;
                installed.push(slug.clone());
            }
        }
    }
    let mut drafted = Vec::new();
    let skill_tool = SkillTool::new(cell);
    for custom in custom_skills {
        let slug = slugify_template_id(&custom.name);
        let active_path = cell.join("skills").join(&slug).join("SKILL.md");
        if !active_path.exists() {
            skill_tool.propose_draft(&slug, &custom.description, &custom.instructions)?;
            drafted.push(slug);
        }
    }
    Ok((installed, drafted))
}

fn install_paused_routine(
    cell: &Path,
    target: &str,
    rt: &RoutineBlueprint,
) -> Result<String, UiError> {
    let cron = CronExpr::parse(rt.cron.trim())?;
    let mut config = load_cell_config(cell)?;
    let id = format!("r-{}", &Uuid::new_v4().simple().to_string()[..8]);
    config.routines.push(Routine {
        id: id.clone(),
        name: rt.name.clone(),
        cron: cron.as_str().to_owned(),
        target: target.to_owned(),
        task: rt.task.clone(),
        enabled: false,
        budget_usd: rt.budget_usd,
        paused_reason: Some(PAUSED_FROM_LIBRARY.to_owned()),
        check_script: None,
        ends_at: None,
        choice: None,
    });
    save_cell_config(cell, &config)?;
    Ok(id)
}

/// Extracts unique `{{placeholder}}` names in order of first appearance.
#[must_use]
pub fn extract_placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let token = after[..end].trim();
        if !token.is_empty()
            && !token.starts_with("SECRET:")
            && !found.iter().any(|existing: &String| existing == token)
        {
            found.push(token.to_owned());
        }
        rest = &after[end + 2..];
    }
    found
}

/// Compiles a [`WorkflowBlueprint`] into a single readable multi-step prompt.
#[must_use]
pub fn compile_workflow_prompt(title: &str, bp: &WorkflowBlueprint) -> String {
    let mut lines = vec![format!("Workflow: {title}")];
    for (idx, step) in bp.steps.iter().enumerate() {
        let mode_tag = if step.mode == "plan" {
            " [plan first]"
        } else {
            ""
        };
        if !step.tasks.is_empty() {
            let mentions = step
                .tasks
                .iter()
                .map(|t| format!("@{}", t.actor))
                .collect::<Vec<_>>()
                .join(" ");
            let body = step
                .tasks
                .iter()
                .map(|t| format!("For @{}: {}", t.actor, t.instruction))
                .collect::<Vec<_>>()
                .join(" | ");
            let lead = step.instruction.trim();
            let full_body = if lead.is_empty() {
                body
            } else {
                format!("{lead} | {body}")
            };
            lines.push(format!(
                "{}. {} {mentions}{mode_tag}: {full_body}",
                idx + 1,
                step.title
            ));
        } else {
            let actor_tag = step
                .actor
                .as_deref()
                .map(|a| format!(" @{a}"))
                .unwrap_or_default();
            lines.push(format!(
                "{}. {}{}{}: {}",
                idx + 1,
                step.title,
                actor_tag,
                mode_tag,
                step.instruction
            ));
        }
    }
    lines.join("\n")
}

/// Creates a live [`AgentProfile`] from a blueprint, ignoring any provider pin.
#[must_use]
pub fn agent_profile_from_blueprint(id: String, name: String, bp: &AgentBlueprint) -> AgentProfile {
    AgentProfile {
        id,
        name,
        role: bp.role.clone(),
        default_tier: bp.default_tier,
        system_focus: bp.system_focus.clone(),
        budget_usd: bp.budget_usd.max(0.05),
        kind: bp.kind,
        icon: bp.icon.clone(),
        parent_id: None,
        created_by: Some("library".to_owned()),
        choice: ModelChoice {
            provider: None,
            model: bp.model.clone(),
            effort: bp.effort,
        },
        skills: None,
        allowed_write_paths: bp.allowed_write_paths.clone(),
        backup_models: Vec::new(),
    }
}

/// Instantiates a library template inside `cell` without leaking provider pins, paths, or active schedules.
pub fn apply_template(
    cell: &Path,
    library_path: &Path,
    id: &str,
    req: ApplyTemplateReq,
) -> Result<ApplyTemplateResp, UiError> {
    let clean_id = sanitize_identifier(id)?;
    let template = load_all_templates(library_path)?
        .into_iter()
        .find(|t| t.id == clean_id)
        .ok_or_else(|| UiError::NotFound(format!("library template `{clean_id}` not found")))?;
    if is_template_read_only(&template) {
        let v = workflow_format_version(&template).unwrap_or(CURRENT_WORKFLOW_FORMAT_VERSION);
        return Err(UiError::BadRequest(format!(
            "template `{clean_id}` uses newer format_version {v} (supported: {CURRENT_WORKFLOW_FORMAT_VERSION}) and is opened read-only"
        )));
    }

    let (installed_skills, drafted_skills) =
        install_template_skills(cell, &template.skills, &template.custom_skills)?;

    match &template.payload {
        TemplatePayload::Agent(bp) => {
            let clean_name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&bp.name)
                .to_owned();
            let agent_id = if req.name.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                slugify_template_id(&clean_name)
            } else if !bp.slug.is_empty() {
                sanitize_identifier(&bp.slug)?
            } else {
                slugify_template_id(&clean_name)
            };
            if agent_id == "crew" {
                return Err(UiError::BadRequest(
                    "`crew` is reserved for the shared multi-agent room".to_owned(),
                ));
            }

            let _roster = roster_writes();
            let teams = load_teams(cell)?;
            if teams.iter().any(|t| t.id == agent_id) {
                return Err(UiError::BadRequest(format!(
                    "`{agent_id}` is already used by a team; choose a different name"
                )));
            }
            let mut agents = load_agents(cell)?;
            if agents.iter().any(|a| a.id == agent_id) {
                return Err(UiError::BadRequest(format!(
                    "an agent `{agent_id}` already exists in this folder; choose a different name"
                )));
            }
            agents.push(agent_profile_from_blueprint(
                agent_id.clone(),
                clean_name.clone(),
                bp,
            ));
            save_agents(cell, &agents)?;

            let installed_routine_id = if req.install_routine {
                if let Some(rt) = &template.routine {
                    Some(install_paused_routine(cell, &agent_id, rt)?)
                } else {
                    None
                }
            } else {
                None
            };

            let message = match installed_routine_id {
                Some(_) => format!("Added {clean_name} with a paused routine."),
                None => format!("Added {clean_name} to this folder."),
            };
            Ok(ApplyTemplateResp {
                kind: TemplateKind::Agent,
                channel_id: Some(agent_id),
                message,
                installed_skills,
                drafted_skills,
                installed_routine_id,
                composer: None,
                workflow: None,
            })
        }
        TemplatePayload::Team(bp) => {
            let clean_name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&bp.name)
                .to_owned();
            let base_id = slugify_template_id(&clean_name);

            let _roster = roster_writes();
            let mut agents = load_agents(cell)?;
            let mut teams = load_teams(cell)?;
            let team_id = if agents.iter().any(|a| a.id == base_id) {
                format!("{base_id}-team")
            } else {
                base_id
            };
            if teams.iter().any(|t| t.id == team_id) {
                return Err(UiError::BadRequest(format!(
                    "a team `{team_id}` already exists in this folder; choose a different name"
                )));
            }

            let mut agents_changed = false;
            let mut member_ids = Vec::new();
            let mut created_members = 0_usize;
            for member_bp in &bp.members {
                let wanted_slug = if member_bp.slug.trim().is_empty() {
                    slugify_template_id(&member_bp.name)
                } else {
                    slugify_template_id(&member_bp.slug)
                };
                if wanted_slug == "crew" || wanted_slug == team_id {
                    continue;
                }
                if teams.iter().any(|t| t.id == wanted_slug) {
                    continue;
                }
                if !agents.iter().any(|a| a.id == wanted_slug) {
                    agents.push(agent_profile_from_blueprint(
                        wanted_slug.clone(),
                        member_bp.name.clone(),
                        member_bp,
                    ));
                    agents_changed = true;
                    created_members += 1;
                }
                if !member_ids.contains(&wanted_slug) {
                    member_ids.push(wanted_slug);
                }
            }
            if agents_changed {
                save_agents(cell, &agents)?;
            }

            teams.push(TeamProfile {
                id: team_id.clone(),
                name: clean_name.clone(),
                description: bp.description.clone(),
                goal: bp.goal.clone(),
                soul: bp.soul.clone(),
                rules: bp.rules.clone(),
                member_ids,
                created_by: Some("library".to_owned()),
                folder: None,
                worktree: None,
                choice: ModelChoice::default(),
            });
            save_teams(cell, &teams)?;

            let installed_routine_id = if req.install_routine {
                if let Some(rt) = &template.routine {
                    Some(install_paused_routine(cell, &team_id, rt)?)
                } else {
                    None
                }
            } else {
                None
            };

            let message = if created_members > 0 {
                format!(
                    "Added team {clean_name} and {created_members} missing {}.",
                    if created_members == 1 {
                        "agent"
                    } else {
                        "agents"
                    }
                )
            } else {
                format!("Added team {clean_name}.")
            };
            Ok(ApplyTemplateResp {
                kind: TemplateKind::Team,
                channel_id: Some(team_id),
                message,
                installed_skills,
                drafted_skills,
                installed_routine_id,
                composer: None,
                workflow: None,
            })
        }
        TemplatePayload::Goal(bp) => {
            let agents = load_agents(cell)?;
            let teams = load_teams(cell)?;
            let channel_id = bp.target.as_ref().and_then(|t| {
                (agents.iter().any(|a| &a.id == t) || teams.iter().any(|tm| &tm.id == t))
                    .then(|| t.clone())
            });
            let mut prompt = bp.prompt.clone();
            if !bp.success_criteria.is_empty() {
                prompt.push_str("\n\nDone when:");
                for criterion in &bp.success_criteria {
                    prompt.push_str("\n- ");
                    prompt.push_str(criterion);
                }
            }
            let placeholders = extract_placeholders(&bp.prompt);
            Ok(ApplyTemplateResp {
                kind: TemplateKind::Goal,
                channel_id,
                message: format!("Loaded goal “{}” into the message box.", template.title),
                installed_skills,
                drafted_skills,
                installed_routine_id: None,
                composer: Some(ComposerPrefill {
                    prompt,
                    plan_first: bp.plan_first,
                    second_opinion: bp.second_opinion,
                    placeholders,
                }),
                workflow: None,
            })
        }
        TemplatePayload::Workflow(bp) => {
            let agents = load_agents(cell)?;
            let teams = load_teams(cell)?;
            let fallback_team = teams
                .first()
                .map(|t| t.id.clone())
                .unwrap_or_else(|| "crew".to_owned());
            let channel_id = bp
                .target
                .as_ref()
                .filter(|t| {
                    teams.iter().any(|tm| &tm.id == *t) || agents.iter().any(|a| &a.id == *t)
                })
                .cloned()
                .unwrap_or(fallback_team);
            let compiled_prompt = compile_workflow_prompt(&template.title, bp);

            let installed_routine_id = if req.install_routine {
                let rt = template
                    .routine
                    .clone()
                    .unwrap_or_else(|| RoutineBlueprint {
                        name: template.title.clone(),
                        cron: "0 9 * * 1-5".to_owned(),
                        task: compiled_prompt.clone(),
                        budget_usd: None,
                    });
                Some(install_paused_routine(cell, &channel_id, &rt)?)
            } else {
                None
            };

            let message = match installed_routine_id {
                Some(_) => format!(
                    "Added paused routine for “{}” in Settings, Routines.",
                    template.title
                ),
                None => format!("Prepared workflow “{}”.", template.title),
            };
            Ok(ApplyTemplateResp {
                kind: TemplateKind::Workflow,
                channel_id: Some(channel_id),
                message,
                installed_skills,
                drafted_skills,
                installed_routine_id,
                composer: None,
                workflow: Some(WorkflowRunPlan {
                    steps: bp.steps.clone(),
                    compiled_prompt,
                }),
            })
        }
        TemplatePayload::Plugin(bp) => {
            let slug = if bp.slug.trim().is_empty() {
                slugify_template_id(&template.title)
            } else {
                sanitize_identifier(&bp.slug)?
            };
            // Built-in templates shipped in saydo.exe install ready to enable;
            // custom/imported templates require human approval in Roam first.
            let approved = template.origin == TemplateOrigin::BuiltIn;
            let manifest = crate::roam::save_plugin_with_kind(
                cell,
                &slug,
                Some(&template.title),
                Some(&template.summary),
                Some(&bp.entry),
                Some(&bp.mount),
                Some(&bp.kind),
                &bp.files,
                "library",
                approved,
            )?;
            let message = if approved {
                format!(
                    "Added plugin “{}” (mount: {}). Open or enable it in Roam.",
                    manifest.title, manifest.mount
                )
            } else {
                format!(
                    "Added plugin “{}” — review and approve it in Roam before running.",
                    manifest.title
                )
            };
            Ok(ApplyTemplateResp {
                kind: TemplateKind::Plugin,
                channel_id: Some(manifest.id),
                message,
                installed_skills,
                drafted_skills,
                installed_routine_id: None,
                composer: None,
                workflow: None,
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn agent_bp(
    slug: &str,
    name: &str,
    role: &str,
    system_focus: &str,
    kind: AgentKind,
    default_tier: Option<ElementTier>,
    budget_usd: f64,
    icon: &str,
) -> AgentBlueprint {
    AgentBlueprint {
        slug: slug.to_owned(),
        name: name.to_owned(),
        role: role.to_owned(),
        system_focus: system_focus.to_owned(),
        kind,
        default_tier,
        model: None,
        effort: None,
        budget_usd,
        icon: icon.to_owned(),
        allowed_write_paths: Vec::new(),
    }
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|v| (*v).to_owned()).collect()
}

/// Curated catalog of 31 built-in templates across agents, teams, goals, workflows, and plugins.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn builtin_templates() -> Vec<LibraryTemplate> {
    let apify_scraper = agent_bp(
        "apify-scraper",
        "Apify Scraper",
        "Runs Apify Actors via the Apify MCP server and structures extracted data",
        "Use a connected direct Server Actor MCP (`apify-google-maps`, `apify-youtube-emails`, `apify-threads`, `apify-instagram`) when available, or the `apify` MCP server. Always pass exact schema keys (`query`/`searchLocation`/`maxPlaces` for Google Maps, `startUrls`/`maxCrawlPages` for Website Crawler, `searchQueries`/`channels`/`maxChannelsPerQuery` for YouTube Emails, `usernames`/`keywords`/`maxItems` for Threads, `directUrls`/`resultsLimit` for Instagram). Never start a second Actor run while an earlier run is still in progress.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        1.0,
        "s-explorer",
    );
    let saydo_n8n = agent_bp(
        "saydo-n8n",
        "SaydoN8n",
        "n8n workflow automation specialist",
        "You are SaydoN8n, the workflow automation specialist for n8n.\n- Inspect available n8n MCP tools before proposing changes or runs.\n- For any state-changing workflow trigger or edit, present a brief plan first (target workflow, payload summary, expected side effect).\n- Never invent workflow IDs, webhook URLs, or execution results.\n- Report run status, errors, and returned fields concisely.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        1.0,
        "s-n8n",
    );
    let saydo_z = agent_bp(
        "saydo-z",
        "SaydoZ",
        "Zapier automation specialist",
        "You are SaydoZ, the Zapier automation specialist.\n- List available Zapier MCP actions before running anything.\n- Treat external writes (sending emails, updating CRM records, posting messages) as requiring explicit plan approval first.\n- Confirm exact parameters and target record IDs; never fabricate tool outputs.\n- Summarize completed actions in one or two lines.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        1.0,
        "s-zapier",
    );
    let coordinator_bp = agent_bp(
        "coordinator",
        "Coordinator",
        "Coordinates the team and routes tasks",
        "Break work into clear steps, assign the right specialist, and synthesize results concisely.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        1.0,
        "s-star",
    );
    let advisor_bp = agent_bp(
        "advisor",
        "Advisor",
        "Read-only advisor for second opinions and plan checks",
        "Review plans and outputs for risks, missing details, and simpler approaches. Read only.",
        AgentKind::Advisor,
        Some(ElementTier::Neon),
        0.75,
        "s-helper",
    );
    let security_auditor = agent_bp(
        "security-auditor",
        "Security Auditor",
        "Audits auth, path jails, secrets, and unsafe input paths",
        "Inspect trust boundaries, input validation, path handling, command execution, and secret exposure. Report concrete risks ordered by severity with exact file lines. Do not change files.",
        AgentKind::Advisor,
        Some(ElementTier::Neon),
        1.0,
        "s-shield",
    );
    let test_engineer = agent_bp(
        "test-engineer",
        "Test Engineer",
        "Writes focused regression tests in small red-green cycles",
        "Work test-first through public interfaces. Write one failing test for the next behaviour, confirm why it fails, apply the smallest change to pass it, and run the module tests.",
        AgentKind::Coder,
        Some(ElementTier::Carbon),
        1.0,
        "s-coder",
    );
    let bug_hunter = agent_bp(
        "bug-hunter",
        "Bug Hunter",
        "Reproduces defects and isolates root causes before editing",
        "Trace the exact failing path from symptom to root cause. State the evidence, test one narrow hypothesis at a time, then make the smallest verified fix with a regression test.",
        AgentKind::Coder,
        Some(ElementTier::Carbon),
        1.0,
        "s-explorer",
    );
    let chief_of_staff = agent_bp(
        "chief-of-staff",
        "Chief of Staff",
        "Organizes status, open plans, and daily priorities",
        "Summarize recent activity, waiting approvals, notes, and open threads into a crisp briefing with up to three concrete next actions. Flag anything blocked or missing evidence.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        0.75,
        "s-star",
    );
    let domain_modeler = agent_bp(
        "domain-modeler",
        "Domain Modeler",
        "Sharpens terminology, GLOSSARY.md, and architectural decisions",
        "Challenge overloaded terms, test edge cases with concrete scenarios, cross-reference code against GLOSSARY.md, and propose crisp canonical names. Do not change files unless asked.",
        AgentKind::Advisor,
        Some(ElementTier::Neon),
        1.0,
        "s-planner",
    );
    let release_scribe = agent_bp(
        "release-scribe",
        "Release Scribe",
        "Drafts changelogs, release notes, and plain-language docs",
        "Turn verified commits, diffs, and test results into calm, exact release notes and documentation in sentence case. Never claim checks ran unless tool output shows them.",
        AgentKind::Coworker,
        Some(ElementTier::Hydrogen),
        0.50,
        "s-analyst",
    );
    let grill_master = agent_bp(
        "grill-master",
        "Design Stress-Tester",
        "Questions assumptions and finds missing edge cases before coding",
        "Stress-test proposals by surfacing hidden trade-offs, failure modes, and unresolved choices. Ask focused questions until every risky branch is decided. Read only.",
        AgentKind::Advisor,
        Some(ElementTier::Neon),
        0.75,
        "s-helper",
    );
    let repo_watchdog = agent_bp(
        "repo-watchdog",
        "Repo Watchdog",
        "Reviews recent diffs and activity logs for drift or regressions",
        "Inspect git/jj status, recent diffs, and the activity log. Highlight unexpected edits, failing invariants, or unverified changes in a short status note. Read only.",
        AgentKind::Advisor,
        Some(ElementTier::Carbon),
        0.75,
        "s-shield",
    );

    // Core roster blueprints used inside built-in team templates so a team works in any folder.
    let architect_bp = agent_bp(
        "architect",
        "Architect",
        "Thinks hard design problems through",
        "Work through design questions: module boundaries, data flow, and trade-offs. Recommend one option.",
        AgentKind::Coworker,
        Some(ElementTier::Neon),
        1.50,
        "layers",
    );
    let researcher_bp = agent_bp(
        "researcher",
        "Researcher",
        "Finds things in the folder and the notes",
        "Find and quote what the folder, notes, and skills say. Cite sources; do not change files.",
        AgentKind::Coworker,
        Some(ElementTier::Hydrogen),
        0.50,
        "search",
    );
    let verifier_bp = agent_bp(
        "verifier",
        "Verifier",
        "Checks the work and runs the tests",
        "Check claims against files and command output; run the tests and report what passed or failed.",
        AgentKind::Coworker,
        Some(ElementTier::Carbon),
        0.75,
        "shield",
    );
    let coder_bp = agent_bp(
        "coder",
        "Coder",
        "Embedded coding agent: edits, runs, verifies",
        "Explore with `fs` (`list`, `search`, `read` with line ranges). Make small, exact changes with `fs` (`edit` before `write`). Use `vcs` (`status`, `diff`, `log`, `restore`) for git/jj inspection or single-file undo. After editing, run an allowlisted `shell` check or test to verify, or state plainly if no check is allowlisted. Never repeat an unchanged failing call; change approach. Report exact files changed and command results.",
        AgentKind::Coder,
        None,
        1.0,
        "s-coder",
    );

    vec![
        // ---- 8 Agent Templates ----
        LibraryTemplate {
            id: "security-auditor".to_owned(),
            title: "Security Auditor".to_owned(),
            summary: "Read-only advisor focused on trust boundaries, path jails, and secret safety."
                .to_owned(),
            category: "Review & Security".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["code-review"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Review recent changes for security or boundary risks.",
                "Audit secret handling and file-path checks in this folder.",
            ]),
            payload: TemplatePayload::Agent(security_auditor.clone()),
        },
        LibraryTemplate {
            id: "test-engineer".to_owned(),
            title: "Test Engineer".to_owned(),
            summary: "Coding agent that builds features and fixes test-first in small cycles."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Add regression tests for the most fragile module.",
                "Propose the public seams to test before editing.",
            ]),
            payload: TemplatePayload::Agent(test_engineer.clone()),
        },
        LibraryTemplate {
            id: "bug-hunter".to_owned(),
            title: "Bug Hunter".to_owned(),
            summary: "Coding agent that reproduces bugs and isolates root causes before patching."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["diagnosing-bugs"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Find the root cause of the latest failing test.",
                "Trace where this error originates and propose the smallest fix.",
            ]),
            payload: TemplatePayload::Agent(bug_hunter.clone()),
        },
        LibraryTemplate {
            id: "chief-of-staff".to_owned(),
            title: "Chief of Staff".to_owned(),
            summary: "Prepares daily briefings from notes, activity, and pending plans."
                .to_owned(),
            category: "Operations".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["research"]),
            custom_skills: Vec::new(),
            routine: Some(RoutineBlueprint {
                name: "Morning briefing".to_owned(),
                cron: "0 9 * * 1-5".to_owned(),
                task: "Review recent notes, pending plans, and workspace status. Summarize what changed and list up to three concrete next steps.".to_owned(),
                budget_usd: Some(0.50),
            }),
            starters: s(&[
                "Give me today's briefing and the top three priorities.",
                "What is waiting on my approval or stuck right now?",
            ]),
            payload: TemplatePayload::Agent(chief_of_staff),
        },
        LibraryTemplate {
            id: "domain-modeler".to_owned(),
            title: "Domain Modeler".to_owned(),
            summary: "Read-only advisor that sharpens vocabulary, GLOSSARY.md, and decision records."
                .to_owned(),
            category: "Planning & Strategy".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["domain-modeling"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Check GLOSSARY.md against the current code for term drift.",
                "Help name the concepts in this new feature clearly.",
            ]),
            payload: TemplatePayload::Agent(domain_modeler.clone()),
        },
        LibraryTemplate {
            id: "release-scribe".to_owned(),
            title: "Release Scribe".to_owned(),
            summary: "Turns verified diffs and test results into plain, accurate release notes."
                .to_owned(),
            category: "Operations".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Draft release notes from the recent git log.",
                "Check README.md for outdated claims or commands.",
            ]),
            payload: TemplatePayload::Agent(release_scribe),
        },
        LibraryTemplate {
            id: "grill-master".to_owned(),
            title: "Design Stress-Tester".to_owned(),
            summary: "Read-only advisor that probes weak assumptions and edge cases before work starts."
                .to_owned(),
            category: "Planning & Strategy".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["grilling"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Stress-test this plan before I approve it.",
                "What edge cases or failure modes are we missing?",
            ]),
            payload: TemplatePayload::Agent(grill_master.clone()),
        },
        LibraryTemplate {
            id: "repo-watchdog".to_owned(),
            title: "Repo Watchdog".to_owned(),
            summary: "Read-only reviewer that checks working-tree diffs and audit-log health."
                .to_owned(),
            category: "Review & Security".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["code-review"]),
            custom_skills: Vec::new(),
            routine: Some(RoutineBlueprint {
                name: "Daily diff & log check".to_owned(),
                cron: "0 17 * * 1-5".to_owned(),
                task: "Inspect vcs status and diff, check recent notes, and report any risky or unverified changes.".to_owned(),
                budget_usd: Some(0.50),
            }),
            starters: s(&[
                "Summarize uncommitted changes and flag anything surprising.",
                "Check whether the latest changes have tests.",
            ]),
            payload: TemplatePayload::Agent(repo_watchdog),
        },
        // ---- 4 Team Templates ----
        LibraryTemplate {
            id: "team-red-blue".to_owned(),
            title: "Red & Blue Review".to_owned(),
            summary: "Security Auditor, Coder, and Verifier reviewing and hardening changes together."
                .to_owned(),
            category: "Review & Security".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["code-review", "tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Team(TeamBlueprint {
                name: "Red & Blue Review".to_owned(),
                description: "Security review paired with targeted fixes and verification"
                    .to_owned(),
                goal: String::new(),
                soul: String::new(),
                rules: String::new(),
                members: vec![security_auditor, coder_bp.clone(), verifier_bp.clone()],
            }),
        },
        LibraryTemplate {
            id: "team-feature-pod".to_owned(),
            title: "Feature Delivery Pod".to_owned(),
            summary: "Architect, Test Engineer, Coder, and Verifier shipping changes end to end."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Team(TeamBlueprint {
                name: "Feature Delivery Pod".to_owned(),
                description: "Designs, tests, builds, and verifies one feature together".to_owned(),
                goal: String::new(),
                soul: String::new(),
                rules: String::new(),
                members: vec![
                    architect_bp.clone(),
                    test_engineer,
                    coder_bp.clone(),
                    verifier_bp.clone(),
                ],
            }),
        },
        LibraryTemplate {
            id: "team-design-council".to_owned(),
            title: "Design & Domain Council".to_owned(),
            summary: "Researcher, Architect, Domain Modeler, and Design Stress-Tester refining plans."
                .to_owned(),
            category: "Planning & Strategy".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["research", "domain-modeling", "grilling"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Team(TeamBlueprint {
                name: "Design & Domain Council".to_owned(),
                description: "Sharpens architecture, terminology, and edge cases before coding"
                    .to_owned(),
                goal: String::new(),
                soul: String::new(),
                rules: String::new(),
                members: vec![
                    researcher_bp.clone(),
                    architect_bp,
                    domain_modeler,
                    grill_master,
                ],
            }),
        },
        LibraryTemplate {
            id: "saydo-n8n".to_owned(),
            title: "SaydoN8n".to_owned(),
            summary: "n8n workflow automation specialist.".to_owned(),
            category: "Automation".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "List available n8n MCP tools and active workflows.",
                "Plan a workflow run before triggering it.",
            ]),
            payload: TemplatePayload::Agent(saydo_n8n.clone()),
        },
        LibraryTemplate {
            id: "saydo-z".to_owned(),
            title: "SaydoZ".to_owned(),
            summary: "Zapier automation specialist.".to_owned(),
            category: "Automation".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "List available Zapier MCP actions.",
                "Propose an action plan with exact parameters before sending external writes.",
            ]),
            payload: TemplatePayload::Agent(saydo_z),
        },
        LibraryTemplate {
            id: "team-lead-team".to_owned(),
            title: "Lead Team".to_owned(),
            summary: "Qualify leads, draft outreach, and route updates via n8n or Zapier."
                .to_owned(),
            category: "Automation".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "@all review these leads and propose a follow-up plan →",
                "@Researcher enrich this contact list and flag duplicates →",
                "@SaydoN8n sync approved leads to the CRM →",
            ]),
            payload: TemplatePayload::Team(TeamBlueprint {
                name: "Lead Team".to_owned(),
                description: "Qualify leads, draft outreach, and route updates via n8n or Zapier."
                    .to_owned(),
                goal: String::new(),
                soul: String::new(),
                rules: String::new(),
                members: vec![coordinator_bp, researcher_bp, saydo_n8n, advisor_bp],
            }),
        },
        LibraryTemplate {
            id: "team-incident-crew".to_owned(),
            title: "Incident Response".to_owned(),
            summary: "Bug Hunter, Coder, and Verifier isolating, fixing, and guarding against defects."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["diagnosing-bugs"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Team(TeamBlueprint {
                name: "Incident Response".to_owned(),
                description: "Finds root cause, applies the smallest fix, and verifies it"
                    .to_owned(),
                goal: String::new(),
                soul: String::new(),
                rules: String::new(),
                members: vec![bug_hunter, coder_bp, verifier_bp],
            }),
        },
        // ---- 4 Goal Templates ----
        LibraryTemplate {
            id: "goal-ship-tdd".to_owned(),
            title: "Ship a feature test-first".to_owned(),
            summary: "Plan, test, implement, and verify one bounded feature in Plan Mode first."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Implement {{feature}} using small test-first steps. Inspect the existing modules and propose the plan before editing.".to_owned(),
                success_criteria: s(&[
                    "Public seams are confirmed before writing tests",
                    "Focused tests cover the new behaviour and edge cases",
                    "Formatting, lints, and workspace tests pass with receipts",
                ]),
                target: Some("coder".to_owned()),
                plan_first: true,
                second_opinion: true,
            }),
        },
        LibraryTemplate {
            id: "goal-security-audit".to_owned(),
            title: "Audit security boundaries".to_owned(),
            summary: "Read-only audit of input handling, permissions, and secret paths."
                .to_owned(),
            category: "Review & Security".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["code-review"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Audit {{scope}} for security and safety issues, focusing on file paths, command execution, network access, and secret handling.".to_owned(),
                success_criteria: s(&[
                    "Every finding cites exact file paths and line numbers",
                    "Risks are ranked from highest to lowest impact",
                    "Each finding includes a concrete remediation",
                    "No files are modified during the audit",
                ]),
                target: Some("security-auditor".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        LibraryTemplate {
            id: "goal-fix-bug".to_owned(),
            title: "Diagnose and fix a bug".to_owned(),
            summary: "Reproduce a defect, isolate the root cause, and ship a verified regression fix."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["diagnosing-bugs"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Diagnose and fix: {{symptom}}. Reproduce the failure first and explain the root cause before proposing edits.".to_owned(),
                success_criteria: s(&[
                    "Root cause is backed by file or command evidence",
                    "A regression test fails before the fix and passes after",
                    "Changes are minimal and unrelated code stays untouched",
                ]),
                target: Some("coder".to_owned()),
                plan_first: true,
                second_opinion: true,
            }),
        },
        LibraryTemplate {
            id: "goal-release-readiness".to_owned(),
            title: "Check release readiness".to_owned(),
            summary: "Verify tests, lints, docs, and activity-log integrity before tagging a release."
                .to_owned(),
            category: "Operations".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Check whether this folder is ready for release. Inspect git/jj status, run the allowlisted checks, and review documentation accuracy.".to_owned(),
                success_criteria: s(&[
                    "Working tree status and recent changes are summarized",
                    "Formatting, lints, and tests are verified or marked unavailable",
                    "README and CHANGELOG match what the code actually does",
                    "Open risks or blockers are listed plainly",
                ]),
                target: Some("verifier".to_owned()),
                plan_first: true,
                second_opinion: true,
            }),
        },
        LibraryTemplate {
            id: "apify-scraper".to_owned(),
            title: "Apify Scraper".to_owned(),
            summary: "Runs Apify Actors via MCP for Google Maps, Instagram, YouTube, Threads, and web crawling."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: s(&[
                "Scrape Google Maps leads with solutionssmart/turbo-google-map-scraper.",
                "Crawl a site into clean markdown with solutionssmart/turbo-website-content-crawler.",
                "Extract public emails from YouTube channels with solutionssmart/fast-youtube-email-scraper.",
            ]),
            payload: TemplatePayload::Agent(apify_scraper),
        },
        LibraryTemplate {
            id: "goal-apify-google-maps".to_owned(),
            title: "Scrape Google Maps leads".to_owned(),
            summary: "Extract local businesses and contact details via solutionssmart/turbo-google-map-scraper."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Run `solutionssmart/turbo-google-map-scraper` (use the `apify-google-maps` Server Actor MCP if connected, otherwise `apify` MCP) with exact input keys `{\"query\": \"{{query}}\", \"searchLocation\": \"{{search_location}}\", \"maxPlaces\": {{max_places}}}`. Do not rename `searchLocation` to `location`, and do not start a duplicate run if one is already running. Fetch the dataset items when done and return a clean summary table.".to_owned(),
                success_criteria: s(&[
                    "Uses exact keys `query`, `searchLocation`, and `maxPlaces` on the first run",
                    "Results include name, address, rating, website, and phone when available",
                    "Output is deduplicated and summarized cleanly",
                ]),
                target: Some("apify-scraper".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        LibraryTemplate {
            id: "goal-apify-instagram".to_owned(),
            title: "Scrape Instagram profiles & posts".to_owned(),
            summary: "Collect Instagram profile or post data via solutionssmart/fast-instagram-scraper."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Run `solutionssmart/fast-instagram-scraper` (use the `apify-instagram` Server Actor MCP if connected, otherwise `apify` MCP) with exact input keys `{\"directUrls\": [\"{{profile_or_post_url}}\"], \"resultsLimit\": {{results_limit}}}` (or `search` for keyword search). Fetch the results and summarize the key profile and post metrics.".to_owned(),
                success_criteria: s(&[
                    "Uses exact keys `directUrls` (or `search`) and `resultsLimit` on the first run",
                    "Key profile and engagement metrics are extracted cleanly",
                    "Total items collected are reported",
                ]),
                target: Some("apify-scraper".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        LibraryTemplate {
            id: "goal-apify-youtube-emails".to_owned(),
            title: "Extract YouTube channel emails".to_owned(),
            summary: "Find public creator contact emails via solutionssmart/fast-youtube-email-scraper."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Run `solutionssmart/fast-youtube-email-scraper` (use the `apify-youtube-emails` Server Actor MCP if connected, otherwise `apify` MCP) with exact input keys `{\"searchQueries\": [\"{{search_query}}\"], \"maxChannelsPerQuery\": {{max_channels}}}` (or `channels` for explicit channel URLs/handles). Return a deduplicated list of channels with their public contact emails.".to_owned(),
                success_criteria: s(&[
                    "Uses exact keys `searchQueries` (or `channels`) and `maxChannelsPerQuery` on the first run",
                    "Extracted channels are listed with subscriber count and public email when present",
                    "Duplicate channels or emails are removed",
                ]),
                target: Some("apify-scraper".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        LibraryTemplate {
            id: "goal-apify-website-crawler".to_owned(),
            title: "Crawl website content".to_owned(),
            summary: "Turn a website into clean text/markdown via solutionssmart/turbo-website-content-crawler."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Use the `apify` MCP server to run `solutionssmart/turbo-website-content-crawler` with exact input keys `{\"startUrls\": [{\"url\": \"{{start_url}}\"}], \"maxCrawlPages\": {{max_crawl_pages}}}`. Fetch the dataset items when done and summarize the extracted pages.".to_owned(),
                success_criteria: s(&[
                    "Uses exact keys `startUrls` and `maxCrawlPages` on the first run",
                    "Extracted content is clean and linked to source URLs",
                    "Key findings or saved output path are summarized",
                ]),
                target: Some("apify-scraper".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        LibraryTemplate {
            id: "goal-apify-threads".to_owned(),
            title: "Scrape Threads profiles & posts".to_owned(),
            summary: "Collect Threads posts and engagement data via solutionssmart/fast-threads-scraper."
                .to_owned(),
            category: "Apify & Scraping".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Goal(GoalBlueprint {
                prompt: "Run `solutionssmart/fast-threads-scraper` (use the `apify-threads` Server Actor MCP if connected, otherwise `apify` MCP) with exact input keys `{\"usernames\": [\"{{username}}\"], \"maxItems\": {{max_items}}}` (or `keywords` / `hashtags`). Fetch the results and summarize the posts and engagement metrics.".to_owned(),
                success_criteria: s(&[
                    "Uses exact keys `usernames` (or `keywords`/`hashtags`) and `maxItems` on the first run",
                    "Posts, timestamps, and engagement counts are summarized",
                    "Total items collected are reported",
                ]),
                target: Some("apify-scraper".to_owned()),
                plan_first: true,
                second_opinion: false,
            }),
        },
        // ---- 4 Workflow Templates ----
        LibraryTemplate {
            id: "workflow-plan-build-verify".to_owned(),
            title: "Plan, Build & Verify".to_owned(),
            summary: "Three-step delivery loop: map the code, propose a plan, then verify."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![
                    WorkflowStep {
                        title: "Map affected files".to_owned(),
                        actor: Some("researcher".to_owned()),
                        instruction: "Find the relevant files, types, and callers for the current task. Cite exact paths; change nothing.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Propose edit plan".to_owned(),
                        actor: Some("coder".to_owned()),
                        instruction: "Using the findings above, propose a short numbered plan for the smallest safe edit and its tests.".to_owned(),
                        mode: "plan".to_owned(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Verify result".to_owned(),
                        actor: Some("verifier".to_owned()),
                        instruction: "Run the allowlisted checks and tests, then summarize what passed, failed, or could not run.".to_owned(),
                        mode: String::new(),
                        review: true,
                        ..WorkflowStep::default()
                    },
                ],
            }),
        },
        LibraryTemplate {
            id: "workflow-pr-review".to_owned(),
            title: "Multi-Angle Diff Review".to_owned(),
            summary: "Reviews current changes across summary, architecture seams, and test coverage."
                .to_owned(),
            category: "Review & Security".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["code-review"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![
                    WorkflowStep {
                        title: "Summarize changed files".to_owned(),
                        actor: Some("researcher".to_owned()),
                        instruction: "Use vcs status and diff to summarize what changed and which modules were touched. Do not edit files.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Check module seams".to_owned(),
                        actor: Some("architect".to_owned()),
                        instruction: "Review the diff for coupling, missing boundaries, or simpler designs. Recommend concrete improvements.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Check tests and failure paths".to_owned(),
                        actor: Some("verifier".to_owned()),
                        instruction: "Look for untested edge cases, error paths, and regressions, and run any allowlisted tests.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                ],
            }),
        },
        LibraryTemplate {
            id: "workflow-daily-briefing".to_owned(),
            title: "Morning Folder Briefing".to_owned(),
            summary: "Summarizes recent changes and notes, with an optional paused weekday schedule."
                .to_owned(),
            category: "Operations".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["research"]),
            custom_skills: Vec::new(),
            routine: Some(RoutineBlueprint {
                name: "Morning folder briefing".to_owned(),
                cron: "0 9 * * 1-5".to_owned(),
                task: "Summarize recent git/jj status, pending plans, and shared notes, then list the top three next actions.".to_owned(),
                budget_usd: Some(0.50),
            }),
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![
                    WorkflowStep {
                        title: "Gather folder status".to_owned(),
                        actor: Some("researcher".to_owned()),
                        instruction: "Summarize recent commits, uncommitted changes, waiting plans, and recent notes.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Rank next actions".to_owned(),
                        actor: Some("coordinator".to_owned()),
                        instruction: "Based on the summary above, list the top three concrete next actions in priority order.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                ],
            }),
        },
        LibraryTemplate {
            id: "workflow-bug-triage".to_owned(),
            title: "Reproduce, Fix & Guard".to_owned(),
            summary: "Traces a failing path, adds a regression test and minimal fix, then verifies."
                .to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: s(&["diagnosing-bugs", "tdd"]),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![
                    WorkflowStep {
                        title: "Trace failing call path".to_owned(),
                        actor: Some("researcher".to_owned()),
                        instruction: "Locate where the reported error originates and trace its callers with exact file lines.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Fix with regression test".to_owned(),
                        actor: Some("coder".to_owned()),
                        instruction: "Add a focused failing test reproducing the root cause, then apply the smallest fix to make it pass.".to_owned(),
                        mode: String::new(),
                        review: false,
                        ..WorkflowStep::default()
                    },
                    WorkflowStep {
                        title: "Verify fix and receipt".to_owned(),
                        actor: Some("verifier".to_owned()),
                        instruction: "Run the relevant test suite and verify the fix with exact command output.".to_owned(),
                        mode: String::new(),
                        review: true,
                        ..WorkflowStep::default()
                    },
                ],
            }),
        },
        LibraryTemplate {
            id: "codeburn".to_owned(),
            title: "CodeBurn".to_owned(),
            summary: "Live itemized AI bill & token tracker read from Saydo's real EventLedger (/api/ledger).".to_owned(),
            category: "Extensions".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Plugin(PluginBlueprint {
                slug: "codeburn".to_owned(),
                entry: "index.html".to_owned(),
                mount: "sidebar".to_owned(),
                kind: "html".to_owned(),
                files: std::collections::HashMap::from([(
                    "index.html".to_owned(),
                    crate::roam::CODEBURN_PLUGIN_HTML.to_owned(),
                )]),
            }),
        },
        LibraryTemplate {
            id: "proxywatch".to_owned(),
            title: "ProxyWatch".to_owned(),
            summary: "Live PASS / WARN / FLAG / BLOCK verdict histogram and call feed read from /api/ledger.".to_owned(),
            category: "Extensions".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Plugin(PluginBlueprint {
                slug: "proxywatch".to_owned(),
                entry: "index.html".to_owned(),
                mount: "sidebar".to_owned(),
                kind: "html".to_owned(),
                files: std::collections::HashMap::from([(
                    "index.html".to_owned(),
                    crate::roam::PROXYWATCH_PLUGIN_HTML.to_owned(),
                )]),
            }),
        },
        LibraryTemplate {
            id: "snow-overlay".to_owned(),
            title: "Snow Overlay".to_owned(),
            summary: "Real transparent snowfall extension drawn directly over the live Saydo UI.".to_owned(),
            category: "Extensions".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Plugin(PluginBlueprint {
                slug: "snow-overlay".to_owned(),
                entry: "index.html".to_owned(),
                mount: "overlay".to_owned(),
                kind: "html".to_owned(),
                files: std::collections::HashMap::from([(
                    "index.html".to_owned(),
                    crate::roam::SNOW_OVERLAY_PLUGIN_HTML.to_owned(),
                )]),
            }),
        },
        LibraryTemplate {
            id: "santa-mode".to_owned(),
            title: "Santa mode".to_owned(),
            summary: "String lights, snow and a passing sleigh over the Saydo UI.".to_owned(),
            category: "Extensions".to_owned(),
            origin: TemplateOrigin::BuiltIn,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Plugin(PluginBlueprint {
                slug: "santa-mode".to_owned(),
                entry: "index.html".to_owned(),
                mount: "overlay".to_owned(),
                kind: "html".to_owned(),
                files: std::collections::HashMap::from([(
                    "index.html".to_owned(),
                    crate::roam::SANTA_MODE_PLUGIN_HTML.to_owned(),
                )]),
            }),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ensure_cell_initialized;
    use tempfile::tempdir;

    #[test]
    fn every_builtin_template_is_valid_and_has_unique_id() {
        let builtins = builtin_templates();
        assert_eq!(builtins.len(), 33);
        let mut seen = HashSet::new();
        for mut tpl in builtins {
            assert!(seen.insert(tpl.id.clone()), "duplicate id {}", tpl.id);
            assert_eq!(tpl.origin, TemplateOrigin::BuiltIn);
            validate_template(&mut tpl).expect("built-in template must validate");
            for slug in &tpl.skills {
                assert!(skill_template(slug).is_some(), "missing skill {slug}");
            }
            if let Some(rt) = &tpl.routine {
                assert!(
                    CronExpr::parse(&rt.cron).is_ok(),
                    "invalid cron {}",
                    rt.cron
                );
            }
        }
    }

    #[test]
    fn custom_templates_crud_collision_disambiguation_and_secret_scrubbing() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library.json");
        let secret = "sk-super-secret-value-999".to_owned();

        // Saving a custom template with a built-in id gets disambiguated instead of clobbering.
        let saved = upsert_custom_template(
            &lib,
            LibraryTemplate {
                id: "security-auditor".to_owned(),
                title: "Security Auditor".to_owned(),
                summary: format!("Uses token {secret}"),
                category: "Review".to_owned(),
                origin: TemplateOrigin::BuiltIn,
                skills: vec!["code-review".to_owned()],
                custom_skills: Vec::new(),
                routine: None,
                starters: Vec::new(),
                payload: TemplatePayload::Agent(agent_bp(
                    "custom-sec",
                    "Custom Sec",
                    "Checks endpoints",
                    &format!("Never print {secret}, use {{{{SECRET:api_token}}}}"),
                    AgentKind::Advisor,
                    Some(ElementTier::Neon),
                    0.8,
                    "s-shield",
                )),
            },
            None,
            std::slice::from_ref(&secret),
        )
        .unwrap();
        assert_eq!(saved.id, "security-auditor-custom");
        assert_eq!(saved.origin, TemplateOrigin::Custom);
        assert!(!saved.summary.contains(&secret));
        assert!(saved.summary.contains("[REDACTED]"));
        if let TemplatePayload::Agent(bp) = &saved.payload {
            assert!(!bp.system_focus.contains(&secret));
            assert!(bp.system_focus.contains("{{SECRET:api_token}}"));
        } else {
            panic!("expected agent payload");
        }

        // Built-ins cannot be overwritten or deleted.
        assert!(
            upsert_custom_template(&lib, saved.clone(), Some("security-auditor"), &[]).is_err()
        );
        assert!(delete_custom_template(&lib, "security-auditor").is_err());

        // JSON import accepts single object, array, and `{ templates: [...] }` without clobbering.
        let imported = import_templates(
            &lib,
            serde_json::json!({
                "templates": [
                    {
                        "id": "goal-custom",
                        "title": "Check API",
                        "kind": "goal",
                        "spec": {
                            "prompt": "Verify {{endpoint}}",
                            "success_criteria": ["Returns 200"],
                            "plan_first": true,
                            "second_opinion": false
                        }
                    }
                ]
            }),
            &[],
        )
        .unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].id, "goal-custom");

        let reimported =
            import_templates(&lib, serde_json::to_value(&imported[0]).unwrap(), &[]).unwrap();
        assert_eq!(reimported[0].id, "goal-custom-custom");

        delete_custom_template(&lib, &saved.id).unwrap();
        assert!(
            load_custom_templates(&lib)
                .unwrap()
                .iter()
                .all(|t| t.id != saved.id)
        );
    }

    #[test]
    fn applying_templates_provisions_agents_team_members_paused_routines_and_quarantined_custom_skills()
     {
        let cell_a = tempdir().unwrap();
        let cell_b = tempdir().unwrap();
        ensure_cell_initialized(cell_a.path()).unwrap();
        ensure_cell_initialized(cell_b.path()).unwrap();
        let lib = cell_a.path().join(".saydo").join("library.json");

        // Apply built-in agent with skill + paused routine.
        let applied = apply_template(
            cell_a.path(),
            &lib,
            "chief-of-staff",
            ApplyTemplateReq {
                name: None,
                install_routine: true,
            },
        )
        .unwrap();
        assert_eq!(applied.channel_id.as_deref(), Some("chief-of-staff"));
        assert!(applied.installed_skills.contains(&"research".to_owned()));
        assert!(cell_a.path().join("skills/research/SKILL.md").exists());
        assert!(applied.installed_routine_id.is_some());
        let cfg = load_cell_config(cell_a.path()).unwrap();
        assert_eq!(cfg.routines.len(), 1);
        assert!(!cfg.routines[0].enabled);

        // Save a team with a custom member agent in Folder A, then apply in fresh Folder B.
        let mut agents_a = load_agents(cell_a.path()).unwrap();
        agents_a.push(AgentProfile {
            id: "risk-owl".to_owned(),
            name: "Risk Owl".to_owned(),
            role: "Spots edge-case risks".to_owned(),
            default_tier: Some(ElementTier::Neon),
            system_focus: "Name risks first.".to_owned(),
            budget_usd: 0.9,
            kind: AgentKind::Advisor,
            icon: "s-shield".to_owned(),
            parent_id: None,
            created_by: Some("operator".to_owned()),
            choice: ModelChoice {
                provider: Some(saydo_core::Provider::Anthropic),
                model: Some("claude-sonnet-4-5".to_owned()),
                effort: Some(ThinkingLevel::High),
            },
            skills: None,
            allowed_write_paths: Vec::new(),
            backup_models: Vec::new(),
        });
        save_agents(cell_a.path(), &agents_a).unwrap();
        let team_a = TeamProfile {
            id: "owl-squad".to_owned(),
            name: "Owl Squad".to_owned(),
            description: "Risk review room".to_owned(),
            member_ids: vec!["risk-owl".to_owned(), "verifier".to_owned()],
            created_by: Some("operator".to_owned()),
            folder: Some(cell_a.path().to_path_buf()),
            worktree: Some(cell_a.path().join("wt")),
            choice: ModelChoice::default(),
            ..TeamProfile::default()
        };
        let saved_team = upsert_custom_template(
            &lib,
            template_from_team(&team_a, &agents_a, &SaveFromEntityReq::default()),
            None,
            &[],
        )
        .unwrap();

        let applied_team = apply_template(
            cell_b.path(),
            &lib,
            &saved_team.id,
            ApplyTemplateReq::default(),
        )
        .unwrap();
        assert_eq!(applied_team.channel_id.as_deref(), Some("owl-squad"));
        let agents_b = load_agents(cell_b.path()).unwrap();
        let owl_b = agents_b
            .iter()
            .find(|a| a.id == "risk-owl")
            .expect("missing custom member agent must be auto-created");
        assert!(owl_b.choice.provider.is_none());
        assert_eq!(owl_b.choice.model.as_deref(), Some("claude-sonnet-4-5"));
        let teams_b = load_teams(cell_b.path()).unwrap();
        let squad_b = teams_b.iter().find(|t| t.id == "owl-squad").unwrap();
        assert!(squad_b.folder.is_none());
        assert!(squad_b.worktree.is_none());

        // Goal template extracts placeholders and appends `Done when:`.
        let goal = apply_template(
            cell_b.path(),
            &lib,
            "goal-ship-tdd",
            ApplyTemplateReq::default(),
        )
        .unwrap();
        let composer = goal.composer.unwrap();
        assert!(composer.plan_first);
        assert!(composer.second_opinion);
        assert_eq!(composer.placeholders, vec!["feature"]);
        assert!(composer.prompt.contains("Done when:\n- "));

        // Workflow with custom skill quarantines the skill and installs routine paused.
        let wf = upsert_custom_template(
            &lib,
            LibraryTemplate {
                id: "my-wf".to_owned(),
                title: "My Workflow".to_owned(),
                summary: "Test workflow".to_owned(),
                category: "Engineering".to_owned(),
                origin: TemplateOrigin::Custom,
                skills: Vec::new(),
                custom_skills: vec![BundledSkill {
                    name: "custom-check".to_owned(),
                    description: "Run custom check".to_owned(),
                    instructions: "1. Check everything.".to_owned(),
                }],
                routine: Some(RoutineBlueprint {
                    name: "Nightly check".to_owned(),
                    cron: "0 2 * * *".to_owned(),
                    task: "Run nightly check".to_owned(),
                    budget_usd: None,
                }),
                starters: Vec::new(),
                payload: TemplatePayload::Workflow(WorkflowBlueprint {
                    format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                    target: Some("crew".to_owned()),
                    steps: vec![WorkflowStep {
                        title: "Inspect".to_owned(),
                        actor: Some("researcher".to_owned()),
                        instruction: "Inspect folder".to_owned(),
                        mode: "plan".to_owned(),
                        review: false,
                        ..WorkflowStep::default()
                    }],
                }),
            },
            None,
            &[],
        )
        .unwrap();
        let applied_wf = apply_template(
            cell_b.path(),
            &lib,
            &wf.id,
            ApplyTemplateReq {
                name: None,
                install_routine: true,
            },
        )
        .unwrap();
        assert_eq!(applied_wf.drafted_skills, vec!["custom-check"]);
        assert!(
            cell_b
                .path()
                .join("skills/drafts/custom-check/SKILL.md")
                .exists()
        );
        assert!(!cell_b.path().join("skills/custom-check/SKILL.md").exists());
        let cfg_b = load_cell_config(cell_b.path()).unwrap();
        assert_eq!(cfg_b.routines.len(), 1);
        assert!(!cfg_b.routines[0].enabled);
    }

    #[test]
    fn plugin_templates_round_trip_scrub_secrets_and_gate_custom_approval() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library.json");
        let cell_a = tempdir().unwrap();
        let cell_b = tempdir().unwrap();
        ensure_cell_initialized(cell_a.path()).unwrap();
        ensure_cell_initialized(cell_b.path()).unwrap();

        let files = std::collections::HashMap::from([(
            "index.html".to_owned(),
            "<p>token=sk-live-secret-9999</p>".to_owned(),
        )]);
        let saved = crate::roam::save_plugin(
            cell_a.path(),
            "my-widget",
            Some("My Widget"),
            Some("Custom widget"),
            Some("index.html"),
            Some("widget"),
            &files,
            "coder",
            true,
        )
        .unwrap();
        let tpl = template_from_plugin(&saved, files, &SaveFromEntityReq::default());
        let stored =
            upsert_custom_template(&lib, tpl, None, &["sk-live-secret-9999".to_owned()]).unwrap();
        if let TemplatePayload::Plugin(bp) = &stored.payload {
            assert!(!bp.files["index.html"].contains("sk-live-secret-9999"));
        } else {
            panic!("expected plugin payload");
        }

        // Custom plugin template installs unapproved into another Cell.
        let applied =
            apply_template(cell_b.path(), &lib, &stored.id, ApplyTemplateReq::default()).unwrap();
        assert_eq!(applied.kind, TemplateKind::Plugin);
        let installed = crate::roam::load_plugin(cell_b.path(), "my-widget").unwrap();
        assert!(!installed.approved);
        assert!(!installed.enabled);
        assert_eq!(installed.mount, "widget");
        assert_eq!(installed.kind, "html");

        // Declarative A2UI plugins preserve `kind: "a2ui"` across Library save/apply.
        let a2ui_files = std::collections::HashMap::from([(
            "surface.jsonl".to_owned(),
            r#"{"version":"1.0","createSurface":{"surfaceId":"lib_a2ui","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Text","text":"ok"}]}}"#.to_owned(),
        )]);
        let a2ui_saved = crate::roam::save_plugin_with_kind(
            cell_a.path(),
            "lib-a2ui",
            Some("Library A2UI"),
            Some("Declarative card"),
            Some("surface.jsonl"),
            Some("sidebar"),
            Some("a2ui"),
            &a2ui_files,
            "coder",
            false,
        )
        .unwrap();
        let a2ui_tpl = template_from_plugin(&a2ui_saved, a2ui_files, &SaveFromEntityReq::default());
        let a2ui_stored = upsert_custom_template(&lib, a2ui_tpl, None, &[]).unwrap();
        apply_template(
            cell_b.path(),
            &lib,
            &a2ui_stored.id,
            ApplyTemplateReq::default(),
        )
        .unwrap();
        let a2ui_installed = crate::roam::load_plugin(cell_b.path(), "lib-a2ui").unwrap();
        assert_eq!(a2ui_installed.kind, "a2ui");
        assert_eq!(a2ui_installed.entry, "surface.jsonl");
        assert_eq!(a2ui_installed.mount, "sidebar");

        // Built-in plugin template installs approved and ready to enable.
        let bi =
            apply_template(cell_b.path(), &lib, "codeburn", ApplyTemplateReq::default()).unwrap();
        assert_eq!(bi.kind, TemplateKind::Plugin);
        let cb = crate::roam::load_plugin(cell_b.path(), "codeburn").unwrap();
        assert!(cb.approved);
        assert!(!cb.enabled);
        assert_eq!(cb.mount, "sidebar");

        let pw_res = apply_template(
            cell_b.path(),
            &lib,
            "proxywatch",
            ApplyTemplateReq::default(),
        )
        .unwrap();
        assert_eq!(pw_res.kind, TemplateKind::Plugin);
        let pw = crate::roam::load_plugin(cell_b.path(), "proxywatch").unwrap();
        assert!(pw.approved);
        assert!(!pw.enabled);
        assert_eq!(pw.mount, "sidebar");
    }

    #[test]
    fn saving_same_plugin_twice_updates_in_place_without_duplicating() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library.json");
        let manifest = crate::roam::PluginManifest {
            id: "my-widget".to_owned(),
            title: "My Widget".to_owned(),
            description: "First description".to_owned(),
            entry: "index.html".to_owned(),
            kind: "html".to_owned(),
            mount: "widget".to_owned(),
            created_by: "coder".to_owned(),
            collaborators: Vec::new(),
            approved: true,
            enabled: false,
            updated_at_ms: 0,
        };

        let mut files_v1 = std::collections::HashMap::new();
        files_v1.insert("index.html".to_owned(), "<h1>v1</h1>".to_owned());
        let first = upsert_plugin_template(
            &lib,
            template_from_plugin(&manifest, files_v1, &SaveFromEntityReq::default()),
            &[],
        )
        .unwrap();

        let mut files_v2 = std::collections::HashMap::new();
        files_v2.insert("index.html".to_owned(), "<h1>v2</h1>".to_owned());
        let second = upsert_plugin_template(
            &lib,
            template_from_plugin(&manifest, files_v2, &SaveFromEntityReq::default()),
            &[],
        )
        .unwrap();

        assert_eq!(first.id, second.id);
        let custom = load_custom_templates(&lib).unwrap();
        assert_eq!(custom.len(), 1);
        match &custom[0].payload {
            TemplatePayload::Plugin(bp) => assert_eq!(bp.files["index.html"], "<h1>v2</h1>"),
            other => panic!("expected plugin payload, got {other:?}"),
        }
    }

    #[test]
    fn team_and_agent_templates_preserve_write_limits_goal_soul_and_rules() {
        let dir = tempfile::tempdir().unwrap();
        let cell_a = dir.path().join("cell-a");
        let cell_b = dir.path().join("cell-b");
        std::fs::create_dir_all(&cell_a).unwrap();
        std::fs::create_dir_all(&cell_b).unwrap();
        let lib = dir.path().join("library.json");

        let coder = AgentProfile {
            id: "scoped-coder".to_owned(),
            name: "Scoped Coder".to_owned(),
            role: "Builds src only".to_owned(),
            system_focus: "Stay in src/.".to_owned(),
            kind: AgentKind::Coder,
            allowed_write_paths: vec!["src/**".to_owned(), "index.html".to_owned()],
            ..AgentProfile::default()
        };
        let team = TeamProfile {
            id: "guarded-team".to_owned(),
            name: "Guarded Team".to_owned(),
            description: "Ships safely".to_owned(),
            goal: "Ship clean code".to_owned(),
            soul: "Be direct and honest.".to_owned(),
            rules: "Never touch .env.".to_owned(),
            member_ids: vec!["scoped-coder".to_owned()],
            ..TeamProfile::default()
        };

        let saved = upsert_custom_template(
            &lib,
            template_from_team(&team, &[coder], &SaveFromEntityReq::default()),
            None,
            &[],
        )
        .unwrap();

        apply_template(&cell_b, &lib, &saved.id, ApplyTemplateReq::default()).unwrap();
        let loaded_teams = load_teams(&cell_b).unwrap();
        let loaded_team = loaded_teams
            .iter()
            .find(|t| t.id == "guarded-team")
            .unwrap();
        assert_eq!(loaded_team.goal, "Ship clean code");
        assert_eq!(loaded_team.soul, "Be direct and honest.");
        assert_eq!(loaded_team.rules, "Never touch .env.");

        let loaded_agents = load_agents(&cell_b).unwrap();
        let loaded_coder = loaded_agents
            .iter()
            .find(|a| a.id == "scoped-coder")
            .unwrap();
        assert_eq!(
            loaded_coder.allowed_write_paths,
            vec!["src/**".to_owned(), "index.html".to_owned()]
        );

        // Path traversal / absolute write paths are rejected by validation.
        assert!(sanitize_write_paths(&["../escape".to_owned()]).is_err());
        assert!(sanitize_write_paths(&["/etc/passwd".to_owned()]).is_err());
    }

    #[test]
    fn workflow_step_supports_multiple_parallel_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library.json");
        let tpl = LibraryTemplate {
            id: "parallel-wf".to_owned(),
            title: "Parallel Build".to_owned(),
            summary: "Two builders run side by side.".to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::Custom,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![WorkflowStep {
                    title: "Build modules".to_owned(),
                    actor: None,
                    instruction: "Keep exports ESM-compatible.".to_owned(),
                    tasks: vec![
                        WorkflowTask {
                            actor: "@builder-a".to_owned(),
                            instruction: "Write a.js".to_owned(),
                        },
                        WorkflowTask {
                            actor: "builder-b".to_owned(),
                            instruction: "Write b.js".to_owned(),
                        },
                    ],
                    ..WorkflowStep::default()
                }],
            }),
        };
        let saved = upsert_custom_template(&lib, tpl, None, &[]).unwrap();
        let TemplatePayload::Workflow(bp) = saved.payload else {
            panic!("expected workflow");
        };
        assert_eq!(bp.steps[0].tasks.len(), 2);
        assert_eq!(bp.steps[0].tasks[0].actor, "builder-a");
        let compiled = compile_workflow_prompt("Parallel Build", &bp);
        assert!(compiled.contains("Keep exports ESM-compatible."));
        assert!(compiled.contains("@builder-a"));
        assert!(compiled.contains("@builder-b"));
        assert!(compiled.contains("Write a.js"));
        assert!(compiled.contains("Write b.js"));
    }

    #[test]
    fn workflow_typed_outputs_interpolation_export_secrets_and_format_version_guard() {
        let dir = tempfile::tempdir().unwrap();
        let cell = dir.path().join("cell");
        std::fs::create_dir_all(&cell).unwrap();
        let lib = dir.path().join("library.json");

        // Typed output validation is fail-closed.
        let schema = vec![
            WorkflowOutputField {
                name: "verdict".to_owned(),
                field_type: WorkflowFieldType::String,
                required: true,
                allowed_values: vec!["SHIP".to_owned(), "HOLD".to_owned()],
            },
            WorkflowOutputField {
                name: "score".to_owned(),
                field_type: WorkflowFieldType::Number,
                required: true,
                allowed_values: Vec::new(),
            },
        ];
        assert!(
            validate_workflow_outputs(&schema, &serde_json::json!({"verdict": "SHIP", "score": 9}))
                .is_ok()
        );
        let errs = validate_workflow_outputs(
            &schema,
            &serde_json::json!({"verdict": "MAYBE", "score": "high"}),
        )
        .unwrap_err();
        assert_eq!(errs.len(), 2);

        // Fail-closed {{step.field}} interpolation.
        let outputs = std::collections::HashMap::from([(
            "audit".to_owned(),
            serde_json::json!({"verdict": "SHIP", "score": 9}),
        )]);
        assert_eq!(
            interpolate_workflow_template("Result: {{audit.verdict}} ({{audit.score}})", &outputs)
                .unwrap(),
            "Result: SHIP (9)"
        );
        assert!(interpolate_workflow_template("{{audit.missing}}", &outputs).is_err());
        assert!(interpolate_workflow_template("{{unknown.field}}", &outputs).is_err());

        // Export refuses secrets and names the offending field.
        let secret_tpl = LibraryTemplate {
            id: "secret-wf".to_owned(),
            title: "Secret Workflow".to_owned(),
            summary: "Safe summary".to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::Custom,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION,
                target: Some("crew".to_owned()),
                steps: vec![WorkflowStep {
                    title: "Deploy".to_owned(),
                    instruction: "Use token sk-proj-1234567890abcdefghijklmnop".to_owned(),
                    ..WorkflowStep::default()
                }],
            }),
        };
        let err = export_template_json(&secret_tpl, &[]).unwrap_err();
        assert!(err.to_string().contains("spec.steps[0].instruction"));

        // Newer format_version opens read-only and refuses apply/overwrite.
        let future_tpl = LibraryTemplate {
            id: "future-wf".to_owned(),
            title: "Future Workflow".to_owned(),
            summary: "From newer app".to_owned(),
            category: "Engineering".to_owned(),
            origin: TemplateOrigin::Custom,
            skills: Vec::new(),
            custom_skills: Vec::new(),
            routine: None,
            starters: Vec::new(),
            payload: TemplatePayload::Workflow(WorkflowBlueprint {
                format_version: CURRENT_WORKFLOW_FORMAT_VERSION + 1,
                target: Some("crew".to_owned()),
                steps: vec![WorkflowStep {
                    title: "Future step".to_owned(),
                    instruction: "Run future action".to_owned(),
                    ..WorkflowStep::default()
                }],
            }),
        };
        upsert_custom_template(&lib, future_tpl, None, &[]).unwrap();
        let views = list_library_views(&cell, &lib).unwrap();
        let view = views.iter().find(|v| v.template.id == "future-wf").unwrap();
        assert!(view.read_only);
        let apply_err = apply_template(&cell, &lib, "future-wf", ApplyTemplateReq::default())
            .unwrap_err();
        assert!(apply_err.to_string().contains("read-only"));
    }
}
