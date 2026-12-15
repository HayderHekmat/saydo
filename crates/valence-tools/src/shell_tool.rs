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

            let resolved_cmd = sentinel.authorize_and_resolve_exec(raw_cmd)?;
            let argv =
                split_command_args(&resolved_cmd).map_err(|reason| ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason,
                })?;
            let Some((program, rest)) = argv.split_first() else {
                return Err(ToolError::InvalidArgs {
                    tool: "shell".to_owned(),
                    reason: "empty command".to_owned(),
                });
            };

            let mut cmd = Command::new(program);
            cmd.args(rest)
                .current_dir(sentinel.workspace_root())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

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

            if output.status.success() {
                Ok(ToolOutput::ok(combined))
            } else {
                let code = output.status.code().unwrap_or(-1);
                Ok(ToolOutput::err(format!("exit code {code}:\n{combined}")))
            }
        })
    }
}

fn split_command_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '\\' if in_double => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if in_single || in_double {
        return Err("unclosed quote in command".to_owned());
    }
    if !current.is_empty() {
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
}
