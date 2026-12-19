use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

/// Largest file `read` returns and `search` scans.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Maximum number of `search` matches returned.
const MAX_MATCHES: usize = 100;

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
                    let size = fs::metadata(&safe_path)?.len();
                    if size > MAX_FILE_BYTES {
                        return Ok(ToolOutput::err(format!(
                            "{raw_path} is {size} bytes, over the {MAX_FILE_BYTES} byte read limit; use `search` or a narrower request"
                        )));
                    }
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
                    // Hash of the file as it was (none for a new file) and as it is now, and
                    // the lines that changed. A file that was not text gets no diff.
                    let old = fs::read(&safe_path).ok();
                    let before = old.as_deref().map(sha256_hex);
                    let diff = std::str::from_utf8(old.as_deref().unwrap_or_default())
                        .ok()
                        .map(|old_text| change_diff(old_text, body));
                    fs::write(&safe_path, body)?;
                    let receipt = json!({
                        "kind": "file",
                        "path": raw_path,
                        "before_sha256": before,
                        "after_sha256": sha256_hex(body.as_bytes()),
                        "bytes": body.len(),
                        "diff": diff,
                    });
                    Ok(
                        ToolOutput::ok(format!("wrote {} bytes to {}", body.len(), raw_path))
                            .with_receipt(receipt),
                    )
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
                    search_dir(&safe_path, sentinel.workspace_root(), query, &mut matches);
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

/// The change from `old` to `new` as one block in unified-diff style: removed lines start
/// with `-`, added lines with `+`, and up to three unchanged lines on each side with a space.
/// Empty when no line changed.
/// ponytail: one block from the first changed line to the last. Two edits far apart show the
/// lines between them as removed and added again; use an LCS line diff if that reads badly.
fn change_diff(old: &str, new: &str) -> String {
    const CONTEXT: usize = 3;
    const MAX_LINES: usize = 200;
    const MAX_LINE_CHARS: usize = 300;
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (gone, added) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if gone.is_empty() && added.is_empty() {
        return String::new();
    }
    let before = &a[head.saturating_sub(CONTEXT)..head];
    let after = &b[b.len() - tail..(b.len() - tail + CONTEXT).min(b.len())];
    let start = head - before.len() + 1;
    let mut lines = vec![format!(
        "@@ -{start},{} +{start},{} @@",
        before.len() + gone.len() + after.len(),
        before.len() + added.len() + after.len()
    )];
    let marked = |mark: char, part: &[&str]| -> Vec<String> {
        part.iter()
            .map(|line| {
                let short: String = line.chars().take(MAX_LINE_CHARS).collect();
                format!("{mark}{short}")
            })
            .collect()
    };
    lines.extend(marked(' ', before));
    lines.extend(marked('-', gone));
    lines.extend(marked('+', added));
    lines.extend(marked(' ', after));
    if lines.len() > MAX_LINES {
        let more = lines.len() - MAX_LINES;
        lines.truncate(MAX_LINES);
        lines.push(format!("… {more} more lines"));
    }
    lines.join("\n")
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn required_str<'a>(args: &'a Value, tool: &str, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArgs {
            tool: tool.to_owned(),
            reason: format!("missing string `{key}`"),
        })
}

/// Best-effort recursive substring search: unreadable entries, symlinks, files over
/// `MAX_FILE_BYTES`, and `target/` / `.git/` directories are skipped.
fn search_dir(dir: &Path, root: &Path, query: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        if out.len() >= MAX_MATCHES {
            return;
        }
        let Ok(entry) = entry else { continue };
        // `DirEntry::file_type` does not follow symlinks.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if !matches!(entry.file_name().to_str(), Some(".git" | "target")) {
                search_dir(&path, root, query, out);
            }
            continue;
        }
        if entry.metadata().map_or(true, |m| m.len() > MAX_FILE_BYTES) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path.strip_prefix(root).unwrap_or(&path);
        for (idx, line) in text.lines().enumerate() {
            if line.contains(query) {
                out.push(format!("{}:{}: {}", rel.display(), idx + 1, line.trim()));
                if out.len() >= MAX_MATCHES {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn diff_shows_the_changed_block_with_three_lines_around_it() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\n";
        let new = "a\nb\nc\nd\nE\nE2\nf\ng\nh\ni\n";
        assert_eq!(
            super::change_diff(old, new),
            "@@ -2,7 +2,8 @@\n b\n c\n d\n-e\n+E\n+E2\n f\n g\n h"
        );
        // A new file is all additions; an unchanged file has no diff.
        assert_eq!(super::change_diff("", "x\ny\n"), "@@ -1,0 +1,2 @@\n+x\n+y");
        assert_eq!(super::change_diff("same\n", "same\n"), "");
        // A line removed at the very end, and a long change, stay within the limits.
        assert_eq!(
            super::change_diff("a\nb\n", "a\n"),
            "@@ -1,2 +1,1 @@\n a\n-b"
        );
        let long = "x\n".repeat(500);
        let cut = super::change_diff("", &long);
        assert_eq!(cut.lines().count(), 201);
        assert!(cut.ends_with("… 301 more lines"));
    }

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

    #[tokio::test]
    async fn search_skips_build_dirs_and_large_files_and_read_refuses_large_files() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let fs_tool = FsTool::new();
        let big = format!("needle\n{}", "x".repeat(1024 * 1024));
        fs::create_dir_all(dir.path().join("target")).unwrap();
        fs::write(dir.path().join("target").join("built.txt"), "needle").unwrap();
        fs::write(dir.path().join("big.txt"), big).unwrap();
        fs::write(dir.path().join("many.txt"), "needle\n".repeat(150)).unwrap();

        let found = fs_tool
            .execute(json!({"action": "search", "query": "needle"}), &sentinel)
            .await
            .unwrap();
        assert_eq!(found.content.lines().count(), 100);
        assert!(found.content.lines().all(|l| l.starts_with("many.txt:")));

        let read = fs_tool
            .execute(json!({"action": "read", "path": "big.txt"}), &sentinel)
            .await
            .unwrap();
        assert!(!read.ok);
        assert!(read.content.contains("use `search`"));
    }
}
