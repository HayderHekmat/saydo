use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

/// Unified jailed filesystem tool (`read`, `write`, `list`, `search`).
#[derive(Debug, Default, Clone, Copy)]
pub struct FsTool;

impl FsTool {
    /// Creates a new `FsTool`.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Tool for FsTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "fs".to_owned(),
            summary: "Workspace-jailed file operations via action dispatch.".to_owned(),
            actions: vec![
                "read".to_owned(),
                "write".to_owned(),
                "list".to_owned(),
                "search".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "fs".to_owned(),
            description: "Perform jailed filesystem actions (`read`, `write`, `list`, `search`)."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["read", "write", "list", "search"] },
                    "path": { "type": "string", "description": "Workspace-relative path" },
                    "content": { "type": "string", "description": "Content for write action" },
                    "query": { "type": "string", "description": "Substring query for search action" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "fs".to_owned(),
                    reason: "missing string `action`".to_owned(),
                }
            })?;

            match action {
                "read" => {
                    let raw_path = required_str(&args, "fs", "path")?;
                    let safe_path = sentinel.authorize_path_read(raw_path)?;
                    let content = fs::read_to_string(&safe_path)?;
                    Ok(ToolOutput::ok(content))
                }
                "write" => {
                    let raw_path = required_str(&args, "fs", "path")?;
                    let body = required_str(&args, "fs", "content")?;
                    let safe_path = sentinel.authorize_path_write(raw_path)?;
                    if let Some(parent) = safe_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&safe_path, body)?;
                    Ok(ToolOutput::ok(format!(
                        "wrote {} bytes to {}",
                        body.len(),
                        raw_path
                    )))
                }
                "list" => {
                    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
                    let safe_path = sentinel.authorize_path_read(raw_path)?;
                    let mut names = Vec::new();
                    for entry in fs::read_dir(&safe_path)? {
                        let entry = entry?;
                        let file_name = entry.file_name().to_string_lossy().into_owned();
                        let suffix = if entry.file_type()?.is_dir() { "/" } else { "" };
                        names.push(format!("{file_name}{suffix}"));
                    }
                    names.sort();
                    Ok(ToolOutput::ok(names.join("\n")))
                }
                "search" => {
                    let query = required_str(&args, "fs", "query")?;
                    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
                    let safe_path = sentinel.authorize_path_read(raw_path)?;
                    let mut matches = Vec::new();
                    search_dir(&safe_path, sentinel.workspace_root(), query, &mut matches)?;
                    Ok(ToolOutput::ok(if matches.is_empty() {
                        "no matches".to_owned()
                    } else {
                        matches.join("\n")
                    }))
                }
                other => Err(ToolError::InvalidArgs {
                    tool: "fs".to_owned(),
                    reason: format!("unsupported fs action `{other}`"),
                }),
            }
        })
    }
}

fn required_str<'a>(args: &'a Value, tool: &str, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArgs {
            tool: tool.to_owned(),
            reason: format!("missing string `{key}`"),
        })
}

fn search_dir(
    dir: &Path,
    root: &Path,
    query: &str,
    out: &mut Vec<String>,
) -> Result<(), ToolError> {
    if out.len() >= 100 || !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some(".git") {
            continue;
        }
        if path.is_dir() {
            search_dir(&path, root, query, out)?;
        } else if let Ok(text) = fs::read_to_string(&path) {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            for (idx, line) in text.lines().enumerate() {
                if line.contains(query) {
                    out.push(format!("{}:{}: {}", rel.display(), idx + 1, line.trim()));
                    if out.len() >= 100 {
                        return Ok(());
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn fs_tool_writes_lists_searches_and_blocks_escapes() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let fs_tool = FsTool::new();

        fs_tool
            .execute(
                json!({"action": "write", "path": "notes/alpha.txt", "content": "Valence rocks"}),
                &sentinel,
            )
            .await
            .unwrap();

        let found = fs_tool
            .execute(json!({"action": "search", "query": "Valence"}), &sentinel)
            .await
            .unwrap();
        assert!(found.content.contains("alpha.txt:1: Valence rocks"));

        let err = fs_tool
            .execute(
                json!({"action": "read", "path": "../../secret.txt"}),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::Sentinel(_)));
    }
}
