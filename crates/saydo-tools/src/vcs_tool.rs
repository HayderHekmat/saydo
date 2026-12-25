use crate::error::ToolError;
use crate::fs_tool::{change_diff, sha256_hex};
use crate::registry::{Tool, ToolFuture, ToolOutput};
use crate::shell_tool::remove_model_keys;
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use serde::Serialize;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

const VCS_TIMEOUT_SECS: u64 = 10;
const MAX_UI_DIFF_CHARS: usize = 12_000;
const MAX_UI_TEXT_CHARS: usize = 4_000;

/// Detected VCS backend in a folder (uses installed `jj` or `git`, zero extra dependencies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VcsKind {
    Jj,
    Git,
}

impl VcsKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Jj => "jj",
            Self::Git => "git",
        }
    }
}

/// Compact VCS badge data returned on `/api/state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VcsSummary {
    /// `"jj"` or `"git"`.
    pub kind: &'static str,
    /// Current branch name, detached SHA, or `"@"` for `jj`.
    pub head: String,
    /// Number of modified/untracked entries reported by status.
    pub changed: usize,
}

/// Full status, working-tree diff, and recent log for `/api/vcs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VcsDetails {
    /// Compact badge metadata.
    pub summary: VcsSummary,
    /// Short status output.
    pub status: String,
    /// Working-tree diff output (clipped for UI display).
    pub diff: String,
    /// Recent commits/changes.
    pub log: String,
}

/// Lightweight VCS tool (`status`, `diff`, `log`, `restore`) supporting `jj` and `git` without
/// bundling `jj-lib` or `gitoxide`.
#[derive(Debug, Default, Clone, Copy)]
pub struct VcsTool;

impl VcsTool {
    /// Creates a new `VcsTool`.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Tool for VcsTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "vcs".to_owned(),
            summary: "Lightweight version control via installed git (`status`, `diff`, `log`, `restore`).".to_owned(),
            actions: vec![
                "status".to_owned(),
                "diff".to_owned(),
                "log".to_owned(),
                "restore".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "vcs".to_owned(),
            description: "Inspect repository status, diffs, and history, or restore a single modified file using installed `git`. Read actions work in read-only modes.".to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["status", "diff", "log", "restore"] },
                    "path": { "type": "string", "description": "Workspace-relative file path (optional for `diff`, required for `restore`)" },
                    "staged": { "type": "boolean", "description": "Diff action (git only): show staged changes" },
                    "limit": { "type": "integer", "description": "Log action: entries to return (1-50, default 10)" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "vcs".to_owned(),
                    reason: "missing string `action`".to_owned(),
                }
            })?;
            let root = sentinel.workspace_root();
            let Some(kind) = detect_vcs(root) else {
                return Ok(ToolOutput::err(
                    "this folder is not inside a git repository",
                ));
            };

            match action {
                "status" => {
                    let cmd_args: &[&str] = match kind {
                        VcsKind::Jj => &["--ignore-working-copy", "status"],
                        VcsKind::Git => &["status", "--short", "--branch"],
                    };
                    let (ok, out) = run_vcs(kind, root, cmd_args).await?;
                    Ok(if ok {
                        ToolOutput::ok(empty_note(out, "clean working tree"))
                    } else {
                        ToolOutput::err(out)
                    })
                }
                "diff" => {
                    let staged = args.get("staged").and_then(Value::as_bool).unwrap_or(false);
                    let mut cmd_args: Vec<String> = match kind {
                        VcsKind::Jj => vec![
                            "--ignore-working-copy".to_owned(),
                            "diff".to_owned(),
                            "--git".to_owned(),
                        ],
                        VcsKind::Git => {
                            let mut a = vec![
                                "diff".to_owned(),
                                "--no-ext-diff".to_owned(),
                                "--no-textconv".to_owned(),
                            ];
                            if staged {
                                a.push("--cached".to_owned());
                            }
                            a
                        }
                    };
                    if let Some(raw_path) = args.get("path").and_then(Value::as_str) {
                        let clean = check_rel_path(raw_path)?;
                        sentinel.authorize_path_read(clean)?;
                        cmd_args.push("--".to_owned());
                        cmd_args.push(clean.to_owned());
                    }
                    let refs: Vec<&str> = cmd_args.iter().map(String::as_str).collect();
                    let (ok, out) = run_vcs(kind, root, &refs).await?;
                    Ok(if ok {
                        ToolOutput::ok(empty_note(out, "no diff"))
                    } else {
                        ToolOutput::err(out)
                    })
                }
                "log" => {
                    let limit = args
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(10)
                        .clamp(1, 50)
                        .to_string();
                    let cmd_args: Vec<&str> = match kind {
                        VcsKind::Jj => {
                            vec!["--ignore-working-copy", "log", "--no-graph", "-n", &limit]
                        }
                        VcsKind::Git => vec!["log", "--oneline", "-n", &limit],
                    };
                    let (ok, out) = run_vcs(kind, root, &cmd_args).await?;
                    Ok(if ok {
                        ToolOutput::ok(empty_note(out, "no history yet"))
                    } else {
                        ToolOutput::err(out)
                    })
                }
                "restore" => {
                    let raw_path = args.get("path").and_then(Value::as_str).ok_or_else(|| {
                        ToolError::InvalidArgs {
                            tool: "vcs".to_owned(),
                            reason: "`restore` requires string `path` (one file at a time)"
                                .to_owned(),
                        }
                    })?;
                    let clean = check_rel_path(raw_path)?;
                    let safe_path = sentinel.authorize_path_write(clean)?;
                    let old = fs::read(&safe_path).ok();
                    let before_sha = old.as_deref().map(sha256_hex);

                    let cmd_args: Vec<&str> = match kind {
                        VcsKind::Jj => vec!["restore", "--", clean],
                        VcsKind::Git => vec!["restore", "--", clean],
                    };
                    let (ok, out) = run_vcs(kind, root, &cmd_args).await?;
                    if !ok {
                        return Ok(ToolOutput::err(out));
                    }
                    let new = fs::read(&safe_path).ok();
                    let after_sha = new.as_deref().map(sha256_hex);
                    let diff = match (
                        old.as_deref().and_then(|b| std::str::from_utf8(b).ok()),
                        new.as_deref().and_then(|b| std::str::from_utf8(b).ok()),
                    ) {
                        (Some(a), Some(b)) => Some(change_diff(a, b)),
                        _ => None,
                    };
                    let bytes = new.as_deref().map_or(0, <[u8]>::len);
                    Ok(
                        ToolOutput::ok(format!("restored {clean} via {}", kind.as_str()))
                            .with_receipt(json!({
                                "kind": "file",
                                "path": clean,
                                "before_sha256": before_sha,
                                "after_sha256": after_sha,
                                "bytes": bytes,
                                "diff": diff,
                            })),
                    )
                }
                other => Err(ToolError::InvalidArgs {
                    tool: "vcs".to_owned(),
                    reason: format!("unsupported vcs action `{other}`"),
                }),
            }
        })
    }
}

/// Returns compact VCS badge metadata for `dir`, or `None` outside a git/jj repo.
pub async fn vcs_summary(dir: &Path) -> Option<VcsSummary> {
    let kind = detect_vcs(dir)?;
    match kind {
        VcsKind::Jj => {
            let (ok, out) = run_vcs(kind, dir, &["--ignore-working-copy", "diff", "--name-only"])
                .await
                .ok()?;
            if !ok {
                return None;
            }
            let changed = out.lines().filter(|l| !l.trim().is_empty()).count();
            Some(VcsSummary {
                kind: kind.as_str(),
                head: "@".to_owned(),
                changed,
            })
        }
        VcsKind::Git => {
            let (ok, out) = run_vcs(kind, dir, &["status", "--porcelain=v1", "--branch"])
                .await
                .ok()?;
            ok.then(|| parse_git_summary(&out))
        }
    }
}

fn is_saydo_internal_untracked(porcelain_line: &str) -> bool {
    let Some(raw) = porcelain_line.strip_prefix("?? ") else {
        return false;
    };
    let path = raw.trim().trim_matches('"').replace('\\', "/");
    let first = path.split('/').next().unwrap_or_default();
    matches!(first, ".saydo" | "saydo.json" | "skills")
}

fn parse_git_summary(out: &str) -> VcsSummary {
    let mut head = "HEAD".to_owned();
    let mut changed = 0_usize;
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            head = rest
                .split("...")
                .next()
                .unwrap_or("HEAD")
                .trim_start_matches("No commits yet on ")
                .trim()
                .to_owned();
        } else if !line.trim().is_empty() && !is_saydo_internal_untracked(line) {
            changed += 1;
        }
    }
    VcsSummary {
        kind: VcsKind::Git.as_str(),
        head,
        changed,
    }
}

/// Returns status, working-tree diff, and recent log for `dir` (clipped for UI display).
pub async fn vcs_details(dir: &Path) -> Option<VcsDetails> {
    let kind = detect_vcs(dir)?;
    let (status_args, diff_args, log_args): (&[&str], &[&str], &[&str]) = match kind {
        VcsKind::Jj => (
            &["--ignore-working-copy", "status"],
            &["--ignore-working-copy", "diff", "--git"],
            &["--ignore-working-copy", "log", "--no-graph", "-n", "10"],
        ),
        VcsKind::Git => (
            &["status", "--porcelain=v1", "--branch"],
            &["diff", "--no-ext-diff", "--no-textconv"],
            &["log", "--oneline", "-n", "10"],
        ),
    };
    let (status_res, diff_res, log_res) = tokio::join!(
        run_vcs(kind, dir, status_args),
        run_vcs(kind, dir, diff_args),
        run_vcs(kind, dir, log_args),
    );
    let (_, status) = status_res.ok()?;
    let (_, diff) = diff_res.ok()?;
    let (_, log) = log_res.ok()?;
    let summary = match kind {
        VcsKind::Git => parse_git_summary(&status),
        VcsKind::Jj => vcs_summary(dir).await?,
    };
    Some(VcsDetails {
        summary,
        status: clip_chars(&status, MAX_UI_TEXT_CHARS),
        diff: clip_chars(&diff, MAX_UI_DIFF_CHARS),
        log: clip_chars(&log, MAX_UI_TEXT_CHARS),
    })
}

/// Walks up from `dir` looking for `.jj` (when `jj` is on `PATH`) or `.git` (dir or worktree file).
fn detect_vcs(dir: &Path) -> Option<VcsKind> {
    let mut has_git = false;
    let mut has_jj = false;
    for ancestor in dir.ancestors() {
        if ancestor.join(".jj").is_dir() {
            has_jj = true;
            break;
        }
        if ancestor.join(".git").exists() {
            has_git = true;
            break;
        }
    }
    if has_jj && binary_on_path("jj") {
        return Some(VcsKind::Jj);
    }
    if (has_git || has_jj)
        && dir.ancestors().any(|p| p.join(".git").exists())
        && binary_on_path("git")
    {
        return Some(VcsKind::Git);
    }
    None
}

fn binary_on_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ""]
    } else {
        &[""]
    };
    std::env::split_paths(&paths).any(|dir| {
        exts.iter()
            .any(|ext| dir.join(format!("{name}{ext}")).is_file())
    })
}

fn check_rel_path(raw: &str) -> Result<&str, ToolError> {
    let clean = raw.trim();
    if clean.is_empty() || clean.starts_with('-') {
        return Err(ToolError::InvalidArgs {
            tool: "vcs".to_owned(),
            reason: format!("invalid path `{raw}`: expected a non-empty relative path"),
        });
    }
    Ok(clean)
}

async fn run_vcs(kind: VcsKind, dir: &Path, args: &[&str]) -> Result<(bool, String), ToolError> {
    let mut cmd = Command::new(kind.as_str());
    if kind == VcsKind::Git {
        cmd.arg("--no-pager");
    }
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("NO_COLOR", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "safe.bareRepository")
        .env("GIT_CONFIG_VALUE_0", "explicit");
    remove_model_keys(&mut cmd);

    let output = timeout(Duration::from_secs(VCS_TIMEOUT_SECS), cmd.output())
        .await
        .map_err(|_| ToolError::Timeout(VCS_TIMEOUT_SECS))??;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = if stderr.trim().is_empty() {
        stdout.trim_end().to_owned()
    } else if stdout.trim().is_empty() {
        stderr.trim_end().to_owned()
    } else {
        format!("{}\n[stderr]\n{}", stdout.trim_end(), stderr.trim_end())
    };
    Ok((output.status.success(), text))
}

fn empty_note(text: String, fallback: &str) -> String {
    if text.trim().is_empty() {
        fallback.to_owned()
    } else {
        text
    }
}

fn clip_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str(&format!("\n… {} more chars", count - max));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn vcs_tool_handles_non_repo_and_git_status_diff_log_restore() {
        let plain = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(plain.path()).unwrap();
        let out = VcsTool::new()
            .execute(json!({"action": "status"}), &sentinel)
            .await
            .unwrap();
        assert!(!out.ok);
        assert!(out.content.contains("not inside a git"));

        if !binary_on_path("git") {
            return;
        }
        let dir = tempdir().unwrap();
        let run = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap()
        };
        assert!(run(&["init", "-b", "main"]).status.success());
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "core.autocrlf", "false"]);
        fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        assert!(run(&["add", "a.txt"]).status.success());
        assert!(run(&["commit", "-m", "init"]).status.success());

        fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        let s = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = VcsTool::new();

        let summary = vcs_summary(dir.path()).await.unwrap();
        assert_eq!(summary.kind, "git");
        assert_eq!(summary.head, "main");
        assert_eq!(summary.changed, 1);

        let diff = tool
            .execute(json!({"action": "diff", "path": "a.txt"}), &s)
            .await
            .unwrap();
        assert!(diff.ok && diff.content.contains("-one") && diff.content.contains("+two"));

        let log = tool
            .execute(json!({"action": "log", "limit": 5}), &s)
            .await
            .unwrap();
        assert!(log.ok && log.content.contains("init"));

        // Flag injection and read-only restore are both refused.
        let bad = tool
            .execute(json!({"action": "diff", "path": "--cached"}), &s)
            .await
            .unwrap_err();
        assert!(matches!(bad, ToolError::InvalidArgs { .. }));
        let ro = tool
            .execute(
                json!({"action": "restore", "path": "a.txt"}),
                &s.read_only(),
            )
            .await
            .unwrap_err();
        assert!(matches!(ro, ToolError::Sentinel(_)));

        let restored = tool
            .execute(json!({"action": "restore", "path": "a.txt"}), &s)
            .await
            .unwrap();
        assert!(restored.ok);
        assert_eq!(
            fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "one\n"
        );
        let receipt = restored.receipt.unwrap();
        assert_eq!(receipt["kind"], "file");
        assert!(receipt["diff"].as_str().unwrap().contains("+one"));
    }

    #[test]
    fn parse_git_summary_ignores_untracked_saydo_files() {
        let status = "\
## main...origin/main
?? .saydo/
?? saydo.json
?? skills/
";
        let summary = parse_git_summary(status);
        assert_eq!(summary.head, "main");
        assert_eq!(summary.changed, 0);

        let mixed = "\
## main
?? .saydo/
?? saydo.json
?? skills/
?? src/new.rs
 M src/lib.rs
";
        let summary = parse_git_summary(mixed);
        assert_eq!(summary.changed, 2);
    }
}
