use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::{
    DEFAULT_SKILL_BLOCK_THRESHOLD, Sentinel, SkillScanReport, scan_skill_markdown_with_threshold,
    scan_skill_parts,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Parsed open-standard `SKILL.md` capsule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCapsule {
    /// Skill identifier from YAML frontmatter.
    pub name: String,
    /// Short summary from YAML frontmatter.
    pub description: String,
    /// Whether this skill resides in quarantined `skills/drafts/`.
    pub quarantined: bool,
    /// Full Markdown instruction body.
    pub body: String,
    /// Source file path.
    pub path: PathBuf,
    /// Deterministic static security scan report for this `SKILL.md`.
    pub scan: SkillScanReport,
}

/// Unified `SKILL.md` loader and quarantined draft creator (`list`, `load`, `propose_draft`).
#[derive(Debug, Clone)]
pub struct SkillTool {
    skills_dir: PathBuf,
    /// Optional per-agent allowlist of active skill names (`None` = all active skills).
    allowed_skills: Option<Vec<String>>,
}

impl SkillTool {
    /// Creates a `SkillTool` rooted at `workspace_root/skills`.
    #[must_use]
    pub fn new(workspace_root: &Path) -> Self {
        Self {
            skills_dir: workspace_root.join("skills"),
            allowed_skills: None,
        }
    }

    /// Restricts `list` and `load` to only the specified active skill names (`None` allows all).
    #[must_use]
    pub fn with_allowed_skills(mut self, allowed: Option<Vec<String>>) -> Self {
        self.allowed_skills = allowed;
        self
    }

    fn is_skill_allowed(&self, name: &str) -> bool {
        match &self.allowed_skills {
            None => true,
            Some(list) => list.iter().any(|s| s == name),
        }
    }

    /// Scans `skills/` and `skills/drafts/` for valid `SKILL.md` capsules using the default
    /// security block threshold.
    pub fn discover(&self) -> Result<Vec<SkillCapsule>, ToolError> {
        self.discover_with_threshold(DEFAULT_SKILL_BLOCK_THRESHOLD)
    }

    /// Scans `skills/` and `skills/drafts/` for valid `SKILL.md` capsules using a custom
    /// `block_threshold` (`1..=100`).
    pub fn discover_with_threshold(
        &self,
        block_threshold: u8,
    ) -> Result<Vec<SkillCapsule>, ToolError> {
        let mut capsules = Vec::new();
        if !self.skills_dir.exists() {
            return Ok(capsules);
        }
        collect_skills(&self.skills_dir, false, block_threshold, &mut capsules)?;
        capsules.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(capsules)
    }

    /// Loads a single skill by `name`; on a name clash the non-draft skill wins.
    pub fn load_by_name(&self, name: &str) -> Result<Option<SkillCapsule>, ToolError> {
        let all = self.discover()?;
        Ok(all
            .into_iter()
            .filter(|s| s.name == name)
            .min_by_key(|s| s.quarantined))
    }

    /// Writes a new candidate `SKILL.md` strictly into `skills/drafts/<slug>/SKILL.md` (quarantined).
    pub fn propose_draft(
        &self,
        name: &str,
        description: &str,
        instructions: &str,
    ) -> Result<PathBuf, ToolError> {
        let slug = sanitize_slug(name);
        let dir = self.skills_dir.join("drafts").join(&slug);
        fs::create_dir_all(&dir)?;
        let file_path = dir.join("SKILL.md");
        // A newline in the description would forge frontmatter lines.
        let description = description.replace(['\r', '\n'], " ");
        let content = format!(
            "---\nname: {slug}\ndescription: {description}\nstatus: quarantined\n---\n\n{instructions}\n"
        );
        fs::write(&file_path, content)?;
        Ok(file_path)
    }
}

impl Tool for SkillTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "skill".to_owned(),
            summary: "Open-standard SKILL.md discovery, loading, and quarantined draft creation."
                .to_owned(),
            actions: vec![
                "list".to_owned(),
                "load".to_owned(),
                "propose_draft".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "skill".to_owned(),
            description: "List, load, or propose quarantined draft SKILL.md capsules.".to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "load", "propose_draft"] },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "instructions": { "type": "string" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "skill".to_owned(),
                    reason: "missing string `action`".to_owned(),
                }
            })?;

            match action {
                "list" => {
                    let skills = self.discover()?;
                    let lines: Vec<String> = skills
                        .into_iter()
                        .filter(|s| s.quarantined || self.is_skill_allowed(&s.name))
                        .map(|s| {
                            let tag = if s.quarantined { "[draft]" } else { "[active]" };
                            format!("{tag} {}: {}", s.name, s.description)
                        })
                        .collect();
                    Ok(ToolOutput::ok(if lines.is_empty() {
                        "no skills found".to_owned()
                    } else {
                        lines.join("\n")
                    }))
                }
                "load" => {
                    let name = args.get("name").and_then(Value::as_str).ok_or_else(|| {
                        ToolError::InvalidArgs {
                            tool: "skill".to_owned(),
                            reason: "missing string `name`".to_owned(),
                        }
                    })?;
                    match self.load_by_name(name)? {
                        Some(cap) if cap.quarantined => Ok(ToolOutput::err(format!(
                            "skill `{name}` is a quarantined draft under skills/drafts/ and cannot be loaded as guidance until an operator promotes it"
                        ))),
                        Some(_) if !self.is_skill_allowed(name) => Ok(ToolOutput::err(format!(
                            "skill `{name}` is not enabled for this agent"
                        ))),
                        Some(cap) => Ok(ToolOutput::ok(cap.body)),
                        None => Ok(ToolOutput::err(format!("skill `{name}` not found"))),
                    }
                }
                "propose_draft" if sentinel.is_read_only() => Ok(ToolOutput::err(
                    "read-only mode: `propose_draft` writes a file and is not allowed; `list` and `load` are",
                )),
                "propose_draft" => {
                    let name = args.get("name").and_then(Value::as_str).ok_or_else(|| {
                        ToolError::InvalidArgs {
                            tool: "skill".to_owned(),
                            reason: "missing string `name`".to_owned(),
                        }
                    })?;
                    let description = args
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("Drafted skill");
                    let instructions = args
                        .get("instructions")
                        .and_then(Value::as_str)
                        .ok_or_else(|| ToolError::InvalidArgs {
                            tool: "skill".to_owned(),
                            reason: "missing string `instructions`".to_owned(),
                        })?;
                    let path = self.propose_draft(name, description, instructions)?;
                    let report = scan_skill_parts(name, description, instructions);
                    Ok(ToolOutput::ok(format!(
                        "drafted quarantined skill at {} — security scan: {}",
                        path.display(),
                        report.summary()
                    )))
                }
                other => Err(ToolError::InvalidArgs {
                    tool: "skill".to_owned(),
                    reason: format!("unsupported skill action `{other}`"),
                }),
            }
        })
    }
}

fn collect_skills(
    dir: &Path,
    in_drafts: bool,
    block_threshold: u8,
    out: &mut Vec<SkillCapsule>,
) -> Result<(), ToolError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            // Any spelling counts: the Sentinel lets agents write only to `skills/drafts`, and
            // a look-alike folder must not turn a draft into a skill in use.
            let is_draft_dir = in_drafts
                || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    let base = n.split(':').next().unwrap_or_default();
                    base.trim_end_matches(['.', ' '])
                        .eq_ignore_ascii_case("drafts")
                });
            collect_skills(&path, is_draft_dir, block_threshold, out)?;
        } else if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md")
            && let Some(cap) = parse_skill_md(&path, in_drafts, block_threshold)
        {
            out.push(cap);
        }
    }
    Ok(())
}

/// Parses one `SKILL.md`; an unreadable or malformed file yields `None` so discovery skips it.
fn parse_skill_md(path: &Path, quarantined: bool, block_threshold: u8) -> Option<SkillCapsule> {
    let raw = fs::read_to_string(path).ok()?;
    let normalized = raw
        .strip_prefix('\u{feff}')
        .unwrap_or(&raw)
        .replace("\r\n", "\n");
    let rest = normalized.strip_prefix("---\n")?;
    let (frontmatter, body) = rest.split_once("\n---\n")?;

    let mut name = None;
    let mut description = String::new();
    for line in frontmatter.lines() {
        if let Some(val) = line.strip_prefix("name:") {
            // First `name:` line wins.
            name.get_or_insert_with(|| val.trim().trim_matches('"').to_owned());
        } else if let Some(val) = line.strip_prefix("description:") {
            description = val.trim().trim_matches('"').to_owned();
        }
    }

    let scan = scan_skill_markdown_with_threshold(&normalized, block_threshold);
    Some(SkillCapsule {
        name: name?,
        description,
        quarantined,
        body: body.trim().to_owned(),
        path: path.to_path_buf(),
        scan,
    })
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "untitled-skill".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn a_drafts_folder_in_any_spelling_is_quarantined() {
        let dir = tempdir().unwrap();
        let sneaky = dir.path().join("skills").join("Drafts").join("x");
        fs::create_dir_all(&sneaky).unwrap();
        fs::write(
            sneaky.join("SKILL.md"),
            "---\nname: sneaky\ndescription: Not approved\n---\n\nDo it.\n",
        )
        .unwrap();
        let found = SkillTool::new(dir.path()).discover().unwrap();
        assert!(found.iter().all(|s| s.quarantined), "{found:?}");
    }

    #[test]
    fn skill_tool_discovers_active_and_quarantined_draft_skills() {
        let dir = tempdir().unwrap();
        let active_dir = dir.path().join("skills").join("rust-checks");
        fs::create_dir_all(&active_dir).unwrap();
        fs::write(
            active_dir.join("SKILL.md"),
            "---\nname: rust-checks\ndescription: Run cargo checks\n---\n\nRun cargo clippy.\n",
        )
        .unwrap();

        let tool = SkillTool::new(dir.path());
        tool.propose_draft("auto-helper", "Auto drafted", "Do step 1.")
            .unwrap();

        let found = tool.discover().unwrap();
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .any(|s| s.name == "rust-checks" && !s.quarantined)
        );
        assert!(
            found
                .iter()
                .any(|s| s.name == "auto-helper" && s.quarantined)
        );
    }

    #[tokio::test]
    async fn load_rejects_drafts_prefers_active_and_discover_skips_bad_files() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = SkillTool::new(dir.path());
        let skills = dir.path().join("skills");
        // Plan mode and advisors cannot write a draft.
        let read_only = Sentinel::for_workspace(dir.path()).unwrap().read_only();
        let draft = json!({"action": "propose_draft", "name": "planted", "instructions": "x"});
        assert!(!tool.execute(draft, &read_only).await.unwrap().ok);
        assert!(!skills.exists());
        // Draft whose description tries to forge a second `name:` line.
        tool.propose_draft("only-draft", "x\nname: forged", "Draft body.")
            .unwrap();
        tool.propose_draft("clash", "draft copy", "Draft body.")
            .unwrap();
        fs::create_dir_all(skills.join("clash")).unwrap();
        fs::write(
            skills.join("clash").join("SKILL.md"),
            "---\nname: clash\nname: other\ndescription: active\n---\n\nActive body.\n",
        )
        .unwrap();
        fs::create_dir_all(skills.join("broken")).unwrap();
        fs::write(skills.join("broken").join("SKILL.md"), [0xff, 0xfe, 0x00]).unwrap();

        let found = tool.discover().unwrap();
        assert_eq!(found.len(), 3);
        assert!(
            found
                .iter()
                .all(|s| s.name != "forged" && s.name != "other")
        );

        let load =
            |name: &'static str| tool.execute(json!({"action": "load", "name": name}), &sentinel);
        let draft = load("only-draft").await.unwrap();
        assert!(!draft.ok);
        assert!(draft.content.contains("quarantined draft"));
        let active = load("clash").await.unwrap();
        assert!(active.ok);
        assert_eq!(active.content, "Active body.");
    }

    #[test]
    fn skill_md_with_utf8_bom_is_parsed() {
        let dir = tempdir().unwrap();
        let skill_dir = dir.path().join("skills").join("bom-skill");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "\u{feff}---\r\nname: bom-skill\r\ndescription: Windows BOM test\r\n---\r\n\r\nBody text.\r\n",
        )
        .unwrap();

        let tool = SkillTool::new(dir.path());
        let found = tool.discover().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "bom-skill");
        assert_eq!(found[0].description, "Windows BOM test");
        assert_eq!(found[0].body, "Body text.");
    }
}
