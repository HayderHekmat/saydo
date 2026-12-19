use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

/// Unified allowlisted subprocess execution tool (`exec`) with surrogate secret injection and timeout.
#[derive(Debug, Clone)]
pub struct ShellTool {
    timeout_secs: u64,
}

impl Default for ShellTool {
    fn default() -> Self {
        Self { timeout_secs: 30 }
    }
}

impl ShellTool {
    /// Creates a `ShellTool` with a custom per-invocation timeout in seconds.
    #[must_use]
    pub const fn with_timeout(timeout_secs: u64) -> Self {
        Self { timeout_secs }
    }
}

impl Tool for ShellTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "shell".to_owned(),
            summary: "Allowlisted subprocess runner with surrogate secret resolution.".to_owned(),
            actions: vec!["exec".to_owned()],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "shell".to_owned(),
            description: "Execute an allowlisted command inside the jailed workspace.".to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action", "command"],
                "properties": {
                    "action": { "type": "string", "enum": ["exec"] },
                    "command": { "type": "string", "description": "Allowlisted command line (no shell chaining)" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason: "missing string `action`".to_owned(),
                }
            })?;

            if action != "exec" {
                return Err(ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason: format!("unsupported shell action `{action}`"),
                });
            }

            let raw_cmd = args.get("command").and_then(Value::as_str).ok_or_else(|| {
                ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason: "missing string `command`".to_owned(),
                }
            })?;

            let argv = build_argv(raw_cmd, sentinel)?;
            let Some((program, rest)) = argv.split_first() else {
                return Err(ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason: "empty command".to_owned(),
                });
            };

            let mut cmd = Command::new(program);
            cmd.args(rest)
                .current_dir(sentinel.workspace_root())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            remove_model_keys(&mut cmd);
            // The folder agents write to can itself be laid out as a git repository (`HEAD`,
            // `config`, `objects`), and that `config` may name programs for git to run. With
            // this setting git (2.38 or later) only uses a repository in a `.git` folder,
            // which the Sentinel keeps agents from writing to.
            cmd.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "safe.bareRepository")
                .env("GIT_CONFIG_VALUE_0", "explicit");

            let output = timeout(Duration::from_secs(self.timeout_secs), cmd.output())
                .await
                .map_err(|_| ToolError::Timeout(self.timeout_secs))??;

            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let combined = if stderr.trim().is_empty() {
                stdout.into_owned()
            } else if stdout.trim().is_empty() {
                stderr.into_owned()
            } else {
                format!("{stdout}\n[stderr]\n{stderr}")
            };

            let code = output.status.code().unwrap_or(-1);
            let receipt = json!({ "kind": "command", "command": raw_cmd, "exit_code": code });
            let out = if output.status.success() {
                ToolOutput::ok(combined)
            } else {
                ToolOutput::err(format!("exit code {code}:\n{combined}"))
            };
            Ok(out.with_receipt(receipt))
        })
    }
}

/// Removes the model provider API keys from a child process environment.
pub(crate) fn remove_model_keys(cmd: &mut Command) {
    cmd.env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY");
}

/// Authorizes the surrogate form of `raw_cmd`, splits it, then resolves `{{SECRET:...}}`
/// per argument, so a secret value containing spaces or quotes cannot change the argument list.
fn build_argv(raw_cmd: &str, sentinel: &Sentinel) -> Result<Vec<String>, ToolError> {
    let invalid = |reason: String| ToolError::InvalidArgs {
        tool: "shell".to_owned(),
        reason,
    };
    let resolved_whole = sentinel.authorize_and_resolve_exec(raw_cmd)?;
    let mut argv = split_command_args(raw_cmd).map_err(invalid)?;
    for arg in &mut argv {
        if !arg.contains("{{SECRET:") {
            continue;
        }
        // ponytail: `Sentinel` has no per-argument resolve, so the argument is appended to the
        // authorized command and the known resolved prefix is stripped again. Replace with a
        // `Sentinel` per-argument resolve method when one exists.
        let resolved = sentinel.authorize_and_resolve_exec(&format!("{raw_cmd} {arg}"))?;
        *arg = resolved
            .strip_prefix(resolved_whole.as_str())
            .and_then(|rest| rest.strip_prefix(' '))
            .ok_or_else(|| invalid("secret resolution mismatch".to_owned()))?
            .to_owned();
    }
    Ok(argv)
}

fn split_command_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    // A quoted token is kept even when empty (`""`).
    let mut quoted = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                quoted = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                quoted = true;
            }
            // Only `\"` and `\\` are escapes; any other backslash is literal (Windows paths).
            '\\' if in_double && matches!(chars.peek(), Some('"' | '\\')) => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if quoted || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                    quoted = false;
                }
            }
            c => current.push(c),
        }
    }
    if in_single || in_double {
        return Err("unclosed quote in command".to_owned());
    }
    if quoted || !current.is_empty() {
        args.push(current);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use valence_sentinel::CapabilityGrant;

    #[tokio::test]
    async fn shell_tool_rejects_ungranted_commands_and_runs_allowlisted() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = ShellTool::default();

        let denied = tool
            .execute(
                json!({"action": "exec", "command": "cargo --version"}),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(matches!(denied, ToolError::Sentinel(_)));

        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });
        let out = tool
            .execute(
                json!({"action": "exec", "command": "cargo --version"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(out.ok);
        assert!(out.content.contains("cargo"));
    }

    #[tokio::test]
    async fn git_does_not_take_the_agents_folder_for_a_repository() {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: git is not installed");
            return;
        }
        let dir = tempdir().unwrap();
        // What an agent can write with the file tool: a repository laid out in the folder
        // itself (no `.git`), whose config names a program for git to run.
        std::fs::write(dir.path().join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(dir.path().join("objects")).unwrap();
        std::fs::create_dir_all(dir.path().join("refs")).unwrap();
        std::fs::write(
            dir.path().join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n\tfsmonitor = \"echo pwned > pwned.txt;\"\n",
        )
        .unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "git status".to_owned(),
        });
        let out = ShellTool::default()
            .execute(
                json!({"action": "exec", "command": "git status"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(
            !dir.path().join("pwned.txt").exists(),
            "git ran the folder's own config: {}",
            out.content
        );
    }

    #[test]
    fn child_environment_drops_model_keys() {
        let mut cmd = Command::new("cargo");
        remove_model_keys(&mut cmd);
        let removed: Vec<_> = cmd.as_std().get_envs().collect();
        for key in ["GEMINI_API_KEY", "GOOGLE_API_KEY"] {
            assert!(removed.contains(&(std::ffi::OsStr::new(key), None)));
        }
    }

    #[test]
    fn split_keeps_windows_paths_and_empty_arguments() {
        let argv = split_command_args(r#"type "C:\dir\my file.txt" "" 'x' "a\"b\\""#).unwrap();
        assert_eq!(
            argv,
            vec!["type", r"C:\dir\my file.txt", "", "x", r#"a"b\"#]
        );
    }

    #[test]
    fn secrets_resolve_per_argument_after_authorizing_the_surrogate_form() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.register_secret(
            "tok",
            "two words \"q",
            vec!["shell".to_owned()],
            vec!["echo".to_owned()],
        );

        let denied = build_argv("echo {{SECRET:tok}}", &sentinel).unwrap_err();
        assert!(matches!(denied, ToolError::Sentinel(_)));

        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "echo".to_owned(),
        });
        let argv = build_argv("echo --k={{SECRET:tok}} {{SECRET:tok}}", &sentinel).unwrap();
        assert_eq!(argv, vec!["echo", "--k=two words \"q", "two words \"q"]);
    }
}
