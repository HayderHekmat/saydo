use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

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
}

/// Unified `SKILL.md` loader and quarantined draft creator (`list`, `load`, `propose_draft`).
#[derive(Debug, Clone)]
pub struct SkillTool {
    skills_dir: PathBuf,
}

impl SkillTool {
    /// Creates a `SkillTool` rooted at `workspace_root/skills`.
    #[must_use]
    pub fn new(workspace_root: &Path) -> Self {
        Self {
            skills_dir: workspace_root.join("skills"),
        }
    }

    /// Scans `skills/` and `skills/drafts/` for valid `SKILL.md` capsules.
    pub fn discover(&self) -> Result<Vec<SkillCapsule>, ToolError> {
        let mut capsules = Vec::new();
        if !self.skills_dir.exists() {
            return Ok(capsules);
        }
        collect_skills(&self.skills_dir, false, &mut capsules)?;
        capsules.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(capsules)
    }

    /// Loads a single skill by `name`.
    pub fn load_by_name(&self, name: &str) -> Result<Option<SkillCapsule>, ToolError> {
        let all = self.discover()?;
        Ok(all.into_iter().find(|s| s.name == name))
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

    fn execute<'a>(&'a self, args: Value, _sentinel: &'a Sentinel) -> ToolFuture<'a> {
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
                        Some(cap) => Ok(ToolOutput::ok(cap.body)),
                        None => Ok(ToolOutput::err(format!("skill `{name}` not found"))),
                    }
                }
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
                    Ok(ToolOutput::ok(format!(
                        "drafted quarantined skill at {}",
                        path.display()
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
    out: &mut Vec<SkillCapsule>,
) -> Result<(), ToolError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            let is_draft_dir =
                in_drafts || path.file_name().and_then(|n| n.to_str()) == Some("drafts");
            collect_skills(&path, is_draft_dir, out)?;
        } else if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md")
            && let Some(cap) = parse_skill_md(&path, in_drafts)?
        {
            out.push(cap);
        }
    }
    Ok(())
}

fn parse_skill_md(path: &Path, quarantined: bool) -> Result<Option<SkillCapsule>, ToolError> {
    let raw = fs::read_to_string(path)?;
    let normalized = raw.replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return Ok(None);
    };
    let Some((frontmatter, body)) = rest.split_once("\n---\n") else {
        return Ok(None);
    };

    let mut name = None;
    let mut description = String::new();
    for line in frontmatter.lines() {
        if let Some(val) = line.strip_prefix("name:") {
            name = Some(val.trim().trim_matches('"').to_owned());
        } else if let Some(val) = line.strip_prefix("description:") {
            description = val.trim().trim_matches('"').to_owned();
        }
    }

    let Some(skill_name) = name else {
        return Ok(None);
    };

    Ok(Some(SkillCapsule {
        name: skill_name,
        description,
        quarantined,
        body: body.trim().to_owned(),
        path: path.to_path_buf(),
    }))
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
}
