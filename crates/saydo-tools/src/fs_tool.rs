use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// Largest file `read` returns and `search` scans.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Maximum number of `search` matches returned.
const MAX_MATCHES: usize = 100;

/// Unified jailed filesystem tool (`read`, `write`, `edit`, `list`, `search`).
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
                "edit".to_owned(),
                "list".to_owned(),
                "search".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "fs".to_owned(),
            description: "Perform jailed filesystem actions (`read`, `write`, `edit`, `list`, `search`). Prefer `edit` over `write` for targeted changes to existing files."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["read", "write", "edit", "list", "search"] },
                    "path": { "type": "string", "description": "Workspace-relative path" },
                    "content": { "type": "string", "description": "Content for write action" },
                    "old_text": { "type": "string", "description": "Edit action: exact text to replace (must match uniquely unless `replace_all` is true)" },
                    "new_text": { "type": "string", "description": "Edit action: replacement text" },
                    "replace_all": { "type": "boolean", "description": "Edit action: replace every occurrence of `old_text` instead of requiring a unique match" },
                    "query": { "type": "string", "description": "Substring query for search action; `path` may be a folder or one file" },
                    "start_line": { "type": "integer", "description": "Read action: first line to return (1-based). Use with search hits to read long files in parts" },
                    "end_line": { "type": "integer", "description": "Read action: last line to return (inclusive)" }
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
                    let line_arg = |key| args.get(key).and_then(Value::as_u64);
                    let (start, end) = (line_arg("start_line"), line_arg("end_line"));
                    if start.is_none() && end.is_none() {
                        return Ok(ToolOutput::ok(content));
                    }
                    let total = content.lines().count();
                    let first = start.unwrap_or(1).max(1) as usize;
                    let last = end.map_or(total, |e| (e as usize).min(total));
                    let body: Vec<String> = content
                        .lines()
                        .enumerate()
                        .skip(first - 1)
                        .take((last + 1).saturating_sub(first))
                        .map(|(idx, line)| format!("{}: {line}", idx + 1))
                        .collect();
                    Ok(ToolOutput::ok(format!(
                        "{raw_path} lines {first}-{last} of {total}:\n{}",
                        body.join("\n")
                    )))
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
                    if let (Some(bytes), Some(hash)) = (old.as_deref(), before.as_deref()) {
                        save_blob(sentinel.workspace_root(), hash, bytes);
                    }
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
                "edit" => {
                    let raw_path = required_str(&args, "fs", "path")?;
                    let old_text = required_str(&args, "fs", "old_text")?;
                    let new_text = required_str(&args, "fs", "new_text")?;
                    if old_text.is_empty() {
                        return Err(ToolError::InvalidArgs {
                            tool: "fs".to_owned(),
                            reason: "`old_text` must not be empty".to_owned(),
                        });
                    }
                    let replace_all = args
                        .get("replace_all")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let safe_path = sentinel.authorize_path_write(raw_path)?;
                    if !safe_path.exists() {
                        return Ok(ToolOutput::err(format!(
                            "{raw_path} does not exist; use `write` to create a new file"
                        )));
                    }
                    let size = fs::metadata(&safe_path)?.len();
                    if size > MAX_FILE_BYTES {
                        return Ok(ToolOutput::err(format!(
                            "{raw_path} is {size} bytes, over the {MAX_FILE_BYTES} byte edit limit"
                        )));
                    }
                    let current = fs::read_to_string(&safe_path)?;
                    // LLM tool calls use LF (`\n`), while Windows files often use CRLF (`\r\n`).
                    // Fall back to CRLF-normalized matching when exact match misses so edits
                    // succeed and preserve the file's original line endings.
                    let (effective_old, effective_new);
                    let (needle, replacement): (&str, &str) = if current.contains(old_text) {
                        (old_text, new_text)
                    } else if current.contains("\r\n")
                        && !old_text.contains("\r\n")
                        && old_text.contains('\n')
                    {
                        effective_old = old_text.replace('\n', "\r\n");
                        effective_new = new_text.replace("\r\n", "\n").replace('\n', "\r\n");
                        (&effective_old, &effective_new)
                    } else {
                        (old_text, new_text)
                    };
                    let count = current.matches(needle).count();
                    if count == 0 {
                        return Ok(ToolOutput::err(format!(
                            "`old_text` was not found in {raw_path}; read the relevant lines first and match them exactly"
                        )));
                    }
                    if !replace_all && count > 1 {
                        return Ok(ToolOutput::err(format!(
                            "`old_text` matches {count} places in {raw_path}; include more surrounding lines to match uniquely, or pass `replace_all: true`"
                        )));
                    }
                    let updated = if replace_all {
                        current.replace(needle, replacement)
                    } else {
                        current.replacen(needle, replacement, 1)
                    };
                    let before = sha256_hex(current.as_bytes());
                    save_blob(sentinel.workspace_root(), &before, current.as_bytes());
                    let diff = change_diff(&current, &updated);
                    fs::write(&safe_path, &updated)?;
                    let receipt = json!({
                        "kind": "file",
                        "path": raw_path,
                        "before_sha256": before,
                        "after_sha256": sha256_hex(updated.as_bytes()),
                        "bytes": updated.len(),
                        "diff": diff,
                    });
                    Ok(ToolOutput::ok(format!(
                        "edited {raw_path} ({count} {})",
                        if count == 1 { "match" } else { "matches" }
                    ))
                    .with_receipt(receipt))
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
                    let root = sentinel.workspace_root();
                    let run = |fold: bool| {
                        let mut found = Vec::new();
                        if safe_path.is_file() {
                            search_file(&safe_path, root, query, fold, &mut found);
                        } else {
                            search_dir(&safe_path, root, query, fold, &mut found);
                        }
                        found
                    };
                    // An exact-case miss retries ignoring case, so "dream" finds "Dream".
                    let mut matches = run(false);
                    let mut note = "";
                    if matches.is_empty() {
                        matches = run(true);
                        note = "no exact-case matches; ignoring case:\n";
                    }
                    if matches.is_empty() {
                        return Ok(ToolOutput::ok(format!(
                            "no matches for {query:?} in {raw_path}, even ignoring case; try a shorter or different query"
                        )));
                    }
                    let more = if matches.len() >= MAX_MATCHES {
                        format!("\n[stopped at {MAX_MATCHES} matches; narrow `path` or `query`]")
                    } else {
                        String::new()
                    };
                    Ok(ToolOutput::ok(format!(
                        "{note}{}{more}",
                        matches.join("\n")
                    )))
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
pub(crate) fn change_diff(old: &str, new: &str) -> String {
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

/// Saves pre-edit bytes to `.saydo/blobs/<hash>` when within `MAX_FILE_BYTES`.
/// Skips if the blob already exists or exceeds the limit.
fn save_blob(workspace_root: &Path, hash: &str, bytes: &[u8]) {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return;
    }
    let blobs_dir = workspace_root.join(".saydo").join("blobs");
    let blob_path = blobs_dir.join(hash);
    if blob_path.exists() {
        return;
    }
    if fs::create_dir_all(&blobs_dir).is_ok() {
        let _ = fs::write(&blob_path, bytes);
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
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
fn search_dir(dir: &Path, root: &Path, query: &str, fold: bool, out: &mut Vec<String>) {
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
                search_dir(&path, root, query, fold, out);
            }
            continue;
        }
        search_file(&path, root, query, fold, out);
    }
}

/// Appends `path:line: text` for each line of one file containing `query` (ignoring case when
/// `fold`). Files over `MAX_FILE_BYTES` or not valid UTF-8 are skipped.
fn search_file(path: &Path, root: &Path, query: &str, fold: bool, out: &mut Vec<String>) {
    if fs::metadata(path).map_or(true, |m| m.len() > MAX_FILE_BYTES) {
        return;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let rel = path.strip_prefix(root).unwrap_or(path);
    let lower = query.to_lowercase();
    for (idx, line) in text.lines().enumerate() {
        let hit = if fold {
            line.to_lowercase().contains(&lower)
        } else {
            line.contains(query)
        };
        if hit {
            out.push(format!("{}:{}: {}", rel.display(), idx + 1, line.trim()));
            if out.len() >= MAX_MATCHES {
                return;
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
                json!({"action": "write", "path": "notes/alpha.txt", "content": "Saydo rocks"}),
                &sentinel,
            )
            .await
            .unwrap();

        let found = fs_tool
            .execute(json!({"action": "search", "query": "Saydo"}), &sentinel)
            .await
            .unwrap();
        assert!(found.content.contains("alpha.txt:1: Saydo rocks"));

        // A file path searches that one file instead of finding nothing.
        let in_file = fs_tool
            .execute(
                json!({"action": "search", "path": "notes/alpha.txt", "query": "rocks"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(in_file.content.contains("alpha.txt:1: Saydo rocks"));

        // An exact-case miss retries ignoring case; a total miss names the query and path.
        let folded = fs_tool
            .execute(json!({"action": "search", "query": "SAYDO"}), &sentinel)
            .await
            .unwrap();
        assert!(
            folded
                .content
                .starts_with("no exact-case matches; ignoring case:")
        );
        assert!(folded.content.contains("alpha.txt:1: Saydo rocks"));
        let none = fs_tool
            .execute(
                json!({"action": "search", "path": "notes", "query": "zebra"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(none.content.contains("no matches for \"zebra\" in notes"));

        // A line range returns only those lines, numbered; an end past the file is clamped.
        fs_tool
            .execute(
                json!({"action": "write", "path": "lines.txt", "content": "one\ntwo\nthree\nfour"}),
                &sentinel,
            )
            .await
            .unwrap();
        let part = fs_tool
            .execute(
                json!({"action": "read", "path": "lines.txt", "start_line": 2, "end_line": 9}),
                &sentinel,
            )
            .await
            .unwrap();
        assert_eq!(
            part.content,
            "lines.txt lines 2-4 of 4:\n2: two\n3: three\n4: four"
        );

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
        let lines: Vec<&str> = found.content.lines().collect();
        assert_eq!(lines.len(), 101);
        assert!(lines[..100].iter().all(|l| l.starts_with("many.txt:")));
        assert!(lines[100].contains("stopped at 100 matches"));

        let read = fs_tool
            .execute(json!({"action": "read", "path": "big.txt"}), &sentinel)
            .await
            .unwrap();
        assert!(!read.ok);
        assert!(read.content.contains("use `search`"));
    }

    #[tokio::test]
    async fn fs_edit_applies_unique_replacement_reports_diff_and_respects_read_only() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let fs_tool = FsTool::new();
        fs::write(
            dir.path().join("code.rs"),
            "let a = 1;\nlet b = 1;\nlet c = 2;\n",
        )
        .unwrap();

        let miss = fs_tool
            .execute(
                json!({"action": "edit", "path": "code.rs", "old_text": "missing", "new_text": "x"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!miss.ok);

        let ambig = fs_tool
            .execute(
                json!({"action": "edit", "path": "code.rs", "old_text": "= 1;", "new_text": "= 9;"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!ambig.ok);
        assert!(ambig.content.contains("2 places"));

        let edited = fs_tool
            .execute(
                json!({"action": "edit", "path": "code.rs", "old_text": "let b = 1;", "new_text": "let b = 42;"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(edited.ok);
        let receipt = edited.receipt.unwrap();
        assert_eq!(receipt["kind"], "file");
        let before_hash = receipt["before_sha256"].as_str().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(".saydo").join("blobs").join(before_hash)).unwrap(),
            "let a = 1;\nlet b = 1;\nlet c = 2;\n"
        );
        assert!(receipt["diff"].as_str().unwrap().contains("-let b = 1;"));
        assert!(receipt["diff"].as_str().unwrap().contains("+let b = 42;"));
        assert_eq!(
            fs::read_to_string(dir.path().join("code.rs")).unwrap(),
            "let a = 1;\nlet b = 42;\nlet c = 2;\n"
        );

        // Overwriting via write saves the pre-edit bytes; creating a new file saves no blob.
        let overwritten = fs_tool
            .execute(
                json!({"action": "write", "path": "code.rs", "content": "replaced\n"}),
                &sentinel,
            )
            .await
            .unwrap()
            .receipt
            .unwrap();
        let ow_before = overwritten["before_sha256"].as_str().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(".saydo").join("blobs").join(ow_before)).unwrap(),
            "let a = 1;\nlet b = 42;\nlet c = 2;\n"
        );
        let created = fs_tool
            .execute(
                json!({"action": "write", "path": "fresh.txt", "content": "hi"}),
                &sentinel,
            )
            .await
            .unwrap()
            .receipt
            .unwrap();
        assert!(created["before_sha256"].is_null());
        assert_eq!(
            fs::read_dir(dir.path().join(".saydo").join("blobs"))
                .unwrap()
                .count(),
            2
        );

        let ro = fs_tool
            .execute(
                json!({"action": "edit", "path": "code.rs", "old_text": "let c = 2;", "new_text": "let c = 3;"}),
                &sentinel.read_only(),
            )
            .await
            .unwrap_err();
        assert!(matches!(ro, ToolError::Sentinel(_)));
    }

    #[tokio::test]
    async fn fs_edit_matches_crlf_file_with_lf_old_text_and_preserves_crlf() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let fs_tool = FsTool;
        fs::write(
            dir.path().join("Dockerfile"),
            "FROM rust:1.88\r\nCOPY Cargo.toml ./\r\nRUN cargo build --release\r\n",
        )
        .unwrap();

        let edited = fs_tool
            .execute(
                json!({
                    "action": "edit",
                    "path": "Dockerfile",
                    "old_text": "COPY Cargo.toml ./\nRUN cargo build --release",
                    "new_text": "COPY Cargo.toml ./\nCOPY report-template.html ./\nRUN cargo build --release"
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(edited.ok, "unexpected error: {}", edited.content);
        assert_eq!(
            fs::read_to_string(dir.path().join("Dockerfile")).unwrap(),
            "FROM rust:1.88\r\nCOPY Cargo.toml ./\r\nCOPY report-template.html ./\r\nRUN cargo build --release\r\n"
        );
    }
}
