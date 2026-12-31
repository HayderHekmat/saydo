use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use rightkit_sandbox::{
    EnvPolicy, NetworkPolicy, ResourceAuthority, Sandbox, SandboxCommand, SandboxPolicy,
};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

/// One live output event emitted while a `shell.exec` command runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellStreamEvent {
    /// Scrubbed command line.
    pub command: String,
    /// Event phase: `"start"`, `"stdout"`, `"stderr"`, or `"exit"`.
    pub stream: &'static str,
    /// Scrubbed output chunk (empty for `"start"` / `"exit"`).
    pub chunk: String,
    /// Exit status code on `"exit"`.
    pub exit_code: Option<i32>,
}

/// Callback receiving live scrubbed output chunks from `ShellTool`.
pub type ShellOutputSink = Arc<dyn Fn(ShellStreamEvent) + Send + Sync>;

/// Unified allowlisted subprocess execution tool (`exec`) with surrogate secret injection,
/// timeout, and optional OS-level confinement (`rightkit-sandbox`).
#[derive(Clone)]
pub struct ShellTool {
    timeout_secs: u64,
    os_sandbox: bool,
    output_sink: Option<ShellOutputSink>,
}

impl std::fmt::Debug for ShellTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellTool")
            .field("timeout_secs", &self.timeout_secs)
            .field("os_sandbox", &self.os_sandbox)
            .field("has_output_sink", &self.output_sink.is_some())
            .finish()
    }
}

impl Default for ShellTool {
    fn default() -> Self {
        Self {
            timeout_secs: 30,
            os_sandbox: cfg!(any(windows, target_os = "linux", target_os = "macos")),
            output_sink: None,
        }
    }
}

impl ShellTool {
    /// Creates a `ShellTool` with a custom per-invocation timeout in seconds.
    #[must_use]
    pub const fn with_timeout(timeout_secs: u64) -> Self {
        Self {
            timeout_secs,
            os_sandbox: false,
            output_sink: None,
        }
    }

    /// Enables or disables OS-level child process confinement (Windows AppContainer + kill-on-close
    /// Job Object, Linux Landlock + seccomp, macOS Seatbelt).
    #[must_use]
    pub const fn with_os_sandbox(mut self, enabled: bool) -> Self {
        self.os_sandbox = enabled;
        self
    }

    /// Attaches a sink receiving live scrubbed stdout/stderr chunks while commands run.
    #[must_use]
    pub fn with_output_sink(mut self, sink: ShellOutputSink) -> Self {
        self.output_sink = Some(sink);
        self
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

            let scrubbed_cmd = sentinel.scrub_observation(raw_cmd);
            if self.os_sandbox {
                if let Some(sink) = &self.output_sink {
                    sink(ShellStreamEvent {
                        command: scrubbed_cmd.clone(),
                        stream: "start",
                        chunk: String::new(),
                        exit_code: None,
                    });
                }
                let out = run_os_sandboxed(
                    program,
                    rest,
                    raw_cmd,
                    sentinel.workspace_root(),
                    sentinel.allowed_write_globs(),
                    self.timeout_secs,
                )
                .await?;
                if let Some(sink) = &self.output_sink {
                    if !out.content.is_empty() {
                        sink(ShellStreamEvent {
                            command: scrubbed_cmd.clone(),
                            stream: if out.ok { "stdout" } else { "stderr" },
                            chunk: sentinel.scrub_observation(&out.content),
                            exit_code: None,
                        });
                    }
                    let code = out
                        .receipt
                        .as_ref()
                        .and_then(|r| r.get("exit_code"))
                        .and_then(Value::as_i64)
                        .map(|c| c as i32);
                    sink(ShellStreamEvent {
                        command: scrubbed_cmd,
                        stream: "exit",
                        chunk: String::new(),
                        exit_code: code,
                    });
                }
                return Ok(out);
            }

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

            let (stdout, stderr, code, success) = if let Some(sink) = &self.output_sink {
                sink(ShellStreamEvent {
                    command: scrubbed_cmd.clone(),
                    stream: "start",
                    chunk: String::new(),
                    exit_code: None,
                });
                let mut child = cmd.spawn()?;
                let out_pipe = child.stdout.take();
                let err_pipe = child.stderr.take();
                let run = async {
                    let read_out = drain_bounded_pipe(out_pipe, |bytes, truncated| {
                        let chunk = if truncated {
                            "\n[... stdout truncated at 1 MiB; draining remaining output ...]\n"
                                .to_owned()
                        } else {
                            sentinel.scrub_observation(&String::from_utf8_lossy(bytes))
                        };
                        sink(ShellStreamEvent {
                            command: scrubbed_cmd.clone(),
                            stream: "stdout",
                            chunk,
                            exit_code: None,
                        });
                    });
                    let read_err = drain_bounded_pipe(err_pipe, |bytes, truncated| {
                        let chunk = if truncated {
                            "\n[... stderr truncated at 1 MiB; draining remaining output ...]\n"
                                .to_owned()
                        } else {
                            sentinel.scrub_observation(&String::from_utf8_lossy(bytes))
                        };
                        sink(ShellStreamEvent {
                            command: scrubbed_cmd.clone(),
                            stream: "stderr",
                            chunk,
                            exit_code: None,
                        });
                    });
                    let (so, se, status) = tokio::join!(read_out, read_err, child.wait());
                    let status = status?;
                    Ok::<_, std::io::Error>((so, se, status.code().unwrap_or(-1), status.success()))
                };
                match timeout(Duration::from_secs(self.timeout_secs), run).await {
                    Ok(res) => {
                        let (so, se, code, ok) = res?;
                        sink(ShellStreamEvent {
                            command: scrubbed_cmd,
                            stream: "exit",
                            chunk: String::new(),
                            exit_code: Some(code),
                        });
                        (so, se, code, ok)
                    }
                    Err(_) => {
                        sink(ShellStreamEvent {
                            command: scrubbed_cmd,
                            stream: "stderr",
                            chunk: format!("\n[timed out after {} s]", self.timeout_secs),
                            exit_code: None,
                        });
                        sink(ShellStreamEvent {
                            command: sentinel.scrub_observation(raw_cmd),
                            stream: "exit",
                            chunk: String::new(),
                            exit_code: Some(-1),
                        });
                        return Err(ToolError::Timeout(self.timeout_secs));
                    }
                }
            } else {
                let mut child = cmd.spawn()?;
                let out_pipe = child.stdout.take();
                let err_pipe = child.stderr.take();
                let run = async {
                    let read_out = drain_bounded_pipe(out_pipe, |_, _| {});
                    let read_err = drain_bounded_pipe(err_pipe, |_, _| {});
                    let (so, se, status) = tokio::join!(read_out, read_err, child.wait());
                    let status = status?;
                    Ok::<_, std::io::Error>((so, se, status.code().unwrap_or(-1), status.success()))
                };
                timeout(Duration::from_secs(self.timeout_secs), run)
                    .await
                    .map_err(|_| ToolError::Timeout(self.timeout_secs))??
            };

            let combined = if stderr.trim().is_empty() {
                stdout
            } else if stdout.trim().is_empty() {
                stderr
            } else {
                format!("{stdout}\n[stderr]\n{stderr}")
            };

            let receipt = json!({ "kind": "command", "command": raw_cmd, "exit_code": code });
            let out = if success {
                ToolOutput::ok(combined)
            } else {
                ToolOutput::err(format!("exit code {code}:\n{combined}"))
            };
            Ok(out.with_receipt(receipt))
        })
    }
}

const MAX_SHELL_STREAM_BYTES: usize = 1024 * 1024;

/// Head+tail bounded byte buffer for child stdout/stderr pipes. Keeps up to `head_cap + tail_cap`
/// bytes while allowing the reader to keep draining the pipe until EOF so the child never blocks.
struct BoundedStreamBuf {
    head_cap: usize,
    tail_cap: usize,
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    dropped: usize,
}

impl BoundedStreamBuf {
    fn new(max_bytes: usize) -> Self {
        let head_cap = max_bytes / 2;
        let tail_cap = max_bytes.saturating_sub(head_cap);
        Self {
            head_cap,
            tail_cap,
            head: Vec::new(),
            tail: std::collections::VecDeque::new(),
            dropped: 0,
        }
    }

    fn push(&mut self, mut chunk: &[u8]) {
        if self.head.len() < self.head_cap {
            let take = (self.head_cap - self.head.len()).min(chunk.len());
            self.head.extend_from_slice(&chunk[..take]);
            chunk = &chunk[take..];
        }
        if chunk.is_empty() {
            return;
        }
        if self.tail_cap == 0 {
            self.dropped = self.dropped.saturating_add(chunk.len());
            return;
        }
        if chunk.len() >= self.tail_cap {
            let overflow = self.tail.len().saturating_add(chunk.len() - self.tail_cap);
            self.dropped = self.dropped.saturating_add(overflow);
            self.tail.clear();
            self.tail.extend(&chunk[chunk.len() - self.tail_cap..]);
            return;
        }
        let excess = self
            .tail
            .len()
            .saturating_add(chunk.len())
            .saturating_sub(self.tail_cap);
        if excess > 0 {
            self.tail.drain(..excess);
            self.dropped = self.dropped.saturating_add(excess);
        }
        self.tail.extend(chunk);
    }

    const fn is_truncated(&self) -> bool {
        self.dropped > 0
    }

    fn into_string(mut self) -> String {
        let tail_bytes = self.tail.make_contiguous();
        if self.dropped == 0 {
            let mut combined = self.head;
            combined.extend_from_slice(tail_bytes);
            String::from_utf8_lossy(&combined).into_owned()
        } else {
            format!(
                "{}\n[... output truncated: {} bytes omitted ...]\n{}",
                String::from_utf8_lossy(&self.head),
                self.dropped,
                String::from_utf8_lossy(tail_bytes)
            )
        }
    }
}

async fn drain_bounded_pipe<R, F>(pipe: Option<R>, mut on_chunk: F) -> String
where
    R: tokio::io::AsyncRead + Unpin,
    F: FnMut(&[u8], bool),
{
    let mut acc = BoundedStreamBuf::new(MAX_SHELL_STREAM_BYTES);
    let mut sent_truncated_notice = false;
    if let Some(mut reader) = pipe {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let was_truncated = acc.is_truncated();
            acc.push(&buf[..n]);
            if !acc.is_truncated() {
                on_chunk(&buf[..n], false);
            } else if !was_truncated && !sent_truncated_notice {
                sent_truncated_notice = true;
                on_chunk(&[], true);
            }
        }
    }
    acc.into_string()
}

/// Builds the canonical workspace-jailed `SandboxPolicy` shared by `ShellTool` and the
/// boot-time Denial Canary so both enforce the exact same filesystem, network, and env policy.
pub(crate) fn workspace_sandbox_policy(workspace_root: &Path) -> SandboxPolicy {
    workspace_sandbox_policy_with_writes(workspace_root, &[])
}

/// Builds a workspace-jailed `SandboxPolicy` that optionally restricts writes to concrete
/// paths matching `allowed_write_globs` while keeping the rest of `workspace_root` read-only.
pub(crate) fn workspace_sandbox_policy_with_writes(
    workspace_root: &Path,
    allowed_write_globs: &[String],
) -> SandboxPolicy {
    let mut policy = SandboxPolicy::new()
        .allow_read(workspace_root)
        .allow_exec(workspace_root)
        .network(NetworkPolicy::Deny)
        .seccomp(rightkit_sandbox::SeccompMode::NetworkOnly)
        .exec_any(true);

    if allowed_write_globs.is_empty() {
        policy = policy.allow_write(workspace_root);
    } else {
        for path in resolve_sandbox_write_paths(workspace_root, allowed_write_globs) {
            policy = policy.allow_write(&path);
        }
    }

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut env = EnvPolicy::default();
    #[cfg(windows)]
    {
        for var in [
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "PATHEXT",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "CARGO_HOME",
            "RUSTUP_HOME",
        ] {
            if !env.keep.iter().any(|k| k.eq_ignore_ascii_case(var)) {
                env.keep.push(var.to_owned());
            }
        }
    }
    policy = policy.env(env);
    policy
}

const MAX_SANDBOX_WRITE_PATHS: usize = 1024;

/// Resolves workspace-relative `allowed_write_globs` to existing files and subdirectories that
/// the OS sandbox may mount writable while leaving the rest of `workspace_root` read-only.
///
/// Fails closed: when no concrete path exists yet or matches, returns an empty list so commands
/// run with the entire workspace mounted read-only (never falling back to whole-folder write).
pub(crate) fn resolve_sandbox_write_paths(
    workspace_root: &Path,
    allowed_write_globs: &[String],
) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut needs_walk = false;
    let canon_root =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let push_unique = |out: &mut Vec<std::path::PathBuf>, path: std::path::PathBuf| {
        if out.len() >= MAX_SANDBOX_WRITE_PATHS {
            return;
        }
        let Ok(canon) = std::fs::canonicalize(&path) else {
            return;
        };
        if !canon.starts_with(&canon_root) || canon == canon_root {
            return;
        }
        if saydo_sentinel::is_protected_workspace_path(&canon_root, &canon)
            || saydo_sentinel::is_skills_root_dir(&canon_root, &canon)
        {
            return;
        }
        if !out.contains(&canon) {
            out.push(canon);
        }
    };

    for raw in allowed_write_globs {
        let pat = raw.trim().replace('\\', "/");
        let pat = pat.strip_prefix("./").unwrap_or(&pat);
        if pat.is_empty() {
            continue;
        }
        if pat == "**" {
            return vec![canon_root];
        }
        if let Some(dir_prefix) = pat.strip_suffix("/**").or_else(|| pat.strip_suffix('/'))
            && !dir_prefix.is_empty()
            && !dir_prefix.contains('*')
            && !dir_prefix.contains('?')
            && !dir_prefix.split('/').any(|seg| seg == "..")
        {
            let dir_path = workspace_root.join(dir_prefix);
            if dir_path.is_dir() {
                if saydo_sentinel::is_skills_root_dir(workspace_root, &dir_path) {
                    needs_walk = true;
                } else {
                    push_unique(&mut out, dir_path);
                }
                continue;
            }
        }
        if !pat.contains('*') && !pat.contains('?') {
            if !pat.split('/').any(|seg| seg == "..") {
                let literal = workspace_root.join(pat);
                if literal.exists() {
                    if literal.is_dir()
                        && saydo_sentinel::is_skills_root_dir(workspace_root, &literal)
                    {
                        needs_walk = true;
                    } else {
                        push_unique(&mut out, literal);
                    }
                }
            }
        } else {
            needs_walk = true;
        }
    }

    if needs_walk && out.len() < MAX_SANDBOX_WRITE_PATHS {
        let mut stack = vec![workspace_root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if out.len() >= MAX_SANDBOX_WRITE_PATHS {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                if out.len() >= MAX_SANDBOX_WRITE_PATHS {
                    break;
                }
                let path = entry.path();
                let Ok(rel) = path.strip_prefix(workspace_root) else {
                    continue;
                };
                if saydo_sentinel::is_protected_workspace_path(workspace_root, &path) {
                    continue;
                }
                // Never follow directory symlinks during workspace traversal (avoids symlink loops).
                let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
                if let Some(first) = rel.components().next() {
                    let top = first.as_os_str().to_string_lossy();
                    if matches!(top.as_ref(), "node_modules" | "target")
                        && !allowed_write_globs
                            .iter()
                            .any(|g| g.starts_with(top.as_ref()))
                    {
                        continue;
                    }
                }
                if is_dir && saydo_sentinel::is_skills_root_dir(workspace_root, &path) {
                    stack.push(path);
                    continue;
                }
                let rel_posix = rel
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                if allowed_write_globs
                    .iter()
                    .any(|pat| saydo_sentinel::write_glob_matches(pat, &rel_posix))
                {
                    push_unique(&mut out, path.clone());
                    if is_dir {
                        continue;
                    }
                }
                if is_dir {
                    stack.push(path);
                }
            }
        }
    }
    out
}

/// Runs an allowlisted command inside an OS sandbox (`rightkit-sandbox`):
/// Windows AppContainer + kill-on-close Job Object, Linux Landlock + seccomp, macOS Seatbelt.
async fn run_os_sandboxed(
    program: &str,
    rest: &[String],
    raw_cmd: &str,
    workspace_root: &Path,
    allowed_write_globs: &[String],
    timeout_secs: u64,
) -> Result<ToolOutput, ToolError> {
    let program_owned = program.to_owned();
    let args_owned = rest.to_vec();
    let root = workspace_root.to_path_buf();
    let write_globs = allowed_write_globs.to_vec();
    let deadline = Duration::from_secs(timeout_secs);

    let output = tokio::task::spawn_blocking(move || {
        let policy = workspace_sandbox_policy_with_writes(&root, &write_globs);

        let cmd = SandboxCommand::new(&program_owned)
            .args(&args_owned)
            .cwd(&root)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "safe.bareRepository")
            .env("GIT_CONFIG_VALUE_0", "explicit");

        let sandbox = Sandbox::new(ResourceAuthority::unlimited());
        #[cfg(windows)]
        let child = {
            let env_for_spawn = policy.env.clone();
            let mut profile = rightkit_sandbox::AppContainerProfile::for_policy(&policy)
                .map_err(|e| std::io::Error::other(format!("os sandbox profile failed: {e}")))?;
            // Best-effort read-only grant on a user-owned interpreter/tool directory (e.g.
            // `%USERPROFILE%\.cargo\bin`, `%LOCALAPPDATA%\Programs\Python`). System directories
            // like `C:\Windows\System32` or `Program Files` already allow ALL APPLICATION PACKAGES
            // read/execute on stock Windows, so a denied re-ACL safely keeps the base profile.
            if let Ok(resolved) = rightkit_sandbox::resolve_program(&program_owned)
                && let Some(dir) = resolved.parent()
                && !dir.starts_with(&root)
            {
                profile = match profile.with_grant(dir, false) {
                    Ok(updated) => updated,
                    Err(err) => err.profile,
                };
                // Cargo/rustc/rustup proxies in `CARGO_HOME\bin` read toolchain config and
                // binaries from `RUSTUP_HOME` (default `%USERPROFILE%\.rustup`).
                if dir
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
                    && let Some(parent) = dir.parent()
                {
                    let is_cargo_home = parent
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(".cargo"))
                        || std::env::var_os("CARGO_HOME")
                            .map(std::path::PathBuf::from)
                            .is_some_and(|ch| ch == parent);
                    if is_cargo_home
                        && let Some(rustup_home) = std::env::var_os("RUSTUP_HOME")
                            .map(std::path::PathBuf::from)
                            .or_else(|| {
                                std::env::var_os("USERPROFILE")
                                    .map(|h| std::path::PathBuf::from(h).join(".rustup"))
                            })
                        && rustup_home.is_dir()
                        && !rustup_home.starts_with(&root)
                    {
                        profile = match profile.with_grant(&rustup_home, false) {
                            Ok(updated) => updated,
                            Err(err) => err.profile,
                        };
                    }
                }
            }
            sandbox
                .spawn_in_profile(&profile, cmd, &env_for_spawn)
                .map_err(|e| std::io::Error::other(format!("os sandbox spawn failed: {e}")))?
        };
        #[cfg(not(windows))]
        let child = {
            let mut policy = policy;
            let resolved_exe = resolve_unix_program(&program_owned);
            if let Some(ref resolved) = resolved_exe {
                for dir in extra_tool_sandbox_roots(resolved, &root) {
                    policy = policy.allow_read(&dir).allow_exec(&dir);
                }
            }
            sandbox.spawn(&policy, cmd).map_err(|e| {
                let target = resolved_exe
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| program_owned.clone());
                std::io::Error::other(format!("os sandbox spawn failed for `{target}`: {e}"))
            })?
        };
        child.wait_with_output(deadline)
    })
    .await
    .map_err(|e| ToolError::Io(std::io::Error::other(format!("sandbox task failed: {e}"))))??;

    if output.timed_out {
        return Err(ToolError::Timeout(timeout_secs));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut combined = if stderr.trim().is_empty() {
        stdout.into_owned()
    } else if stdout.trim().is_empty() {
        stderr.into_owned()
    } else {
        format!("{stdout}\n[stderr]\n{stderr}")
    };
    let mut process_spawn_blocked = combined.contains("spawn EPERM");
    if let Some(denial) = &output.denial {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&format!("[os sandbox denied: {:?}]", denial.category));
        if matches!(
            denial.category,
            rightkit_sandbox::DenialCategory::ProcessSpawn
        ) {
            process_spawn_blocked = true;
        }
    }
    if process_spawn_blocked {
        combined.push_str(
            "\n[os sandbox note: child process spawning was blocked by the OS sandbox; do not retry the same command unchanged—run individual test files directly or disable the OS sandbox for this folder in Settings]",
        );
    }

    let code = output.status.and_then(|s| s.code()).unwrap_or(-1);
    let ok = output.status.is_some_and(|s| s.success());
    let receipt = json!({
        "kind": "command",
        "command": raw_cmd,
        "exit_code": code,
        "sandbox": "os",
    });
    let out = if ok {
        ToolOutput::ok(combined)
    } else {
        ToolOutput::err(format!("exit code {code}:\n{combined}"))
    };
    Ok(out.with_receipt(receipt))
}

/// Resolves a Unix command name or path to its canonical executable path via `PATH`
/// (`rightkit_sandbox::resolve_program` is Windows-only).
#[cfg_attr(windows, allow(dead_code))]
fn resolve_unix_program(program: &str) -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH");
    resolve_unix_program_in_path(program, path_var.as_deref())
}

#[cfg_attr(windows, allow(dead_code))]
fn resolve_unix_program_in_path(
    program: &str,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if program.is_empty() {
        return None;
    }
    let is_executable_file = |p: &Path| -> bool {
        let Ok(meta) = std::fs::metadata(p) else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            meta.is_file()
        }
    };
    let direct = Path::new(program);
    if program.contains('/') || direct.components().count() > 1 {
        return is_executable_file(direct)
            .then(|| std::fs::canonicalize(direct).unwrap_or_else(|_| direct.to_path_buf()));
    }
    let path_var = path_var?;
    for dir in std::env::split_paths(path_var) {
        let candidate = dir.join(program);
        if is_executable_file(&candidate) {
            return Some(std::fs::canonicalize(&candidate).unwrap_or(candidate));
        }
    }
    None
}

/// Resolves extra read+exec directories needed by a tool installed outside `/usr` (such as
/// `/opt/node22/bin/node`, nvm, pyenv, or `.cargo/bin`) without ever granting `/` or `$HOME`.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn extra_tool_sandbox_roots(
    resolved_exe: &Path,
    workspace_root: &Path,
) -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from);
    let is_too_broad = |dir: &Path| {
        dir.parent().is_none()
            || home.as_deref().is_some_and(|h| {
                dir == h
                    || dir == h.join(".local")
                    || dir == h.join(".config")
                    || dir == h.join(".cache")
            })
            || matches!(
                dir.to_str(),
                Some("/" | "/home" | "/Users" | "/opt" | "/var" | "/etc")
            )
    };
    let mut push_if_valid = |dir: std::path::PathBuf| {
        if !dir.starts_with(workspace_root) && !is_too_broad(&dir) && !roots.contains(&dir) {
            roots.push(dir);
        }
    };

    let Some(exe_dir) = resolved_exe.parent() else {
        return roots;
    };
    push_if_valid(exe_dir.to_path_buf());

    // For `<prefix>/bin/<tool>` (e.g., `/opt/node22/bin/node`, `~/.nvm/versions/node/v22/bin/node`),
    // also grant existing sibling runtime/library directories (`lib`, `lib64`, `libexec`, `share`).
    if exe_dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        && let Some(prefix) = exe_dir.parent()
        && !is_too_broad(prefix)
    {
        for sub in ["lib", "lib64", "libexec", "share", "node_modules"] {
            let candidate = prefix.join(sub);
            if candidate.is_dir() {
                push_if_valid(candidate);
            }
        }
        // Cargo/rustc shims under `.cargo/bin` also read toolchains from `RUSTUP_HOME`.
        let is_cargo = prefix
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(".cargo"))
            || std::env::var_os("CARGO_HOME")
                .map(std::path::PathBuf::from)
                .is_some_and(|ch| ch == prefix);
        if is_cargo
            && let Some(rustup) = std::env::var_os("RUSTUP_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| home.as_deref().map(|h| h.join(".rustup")))
            && rustup.is_dir()
        {
            push_if_valid(rustup);
        }
    }
    roots
}

/// Removes all supported model provider API keys from a non-sandboxed child process environment.
pub(crate) fn remove_model_keys(cmd: &mut Command) {
    for var in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "OPENROUTER_API_KEY",
        "OPENCODE_API_KEY",
        "KILO_API_KEY",
        "DEEPSEEK_API_KEY",
        "MISTRAL_API_KEY",
        "XAI_API_KEY",
        "VERCEL_AI_GATEWAY_API_KEY",
        "NVIDIA_API_KEY",
        "LMSTUDIO_API_KEY",
        "LLAMACPP_API_KEY",
    ] {
        cmd.env_remove(var);
    }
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
    use saydo_sentinel::CapabilityGrant;
    use tempfile::tempdir;

    #[tokio::test]
    async fn shell_tool_rejects_ungranted_commands_and_runs_allowlisted() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = ShellTool::default().with_os_sandbox(false);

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

    #[tokio::test]
    async fn os_sandbox_allows_inside_and_blocks_outside_writes() {
        let workspace = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let outside_target = outside.path().join("escaped_dir");

        let mut sentinel = Sentinel::for_workspace(workspace.path()).unwrap();
        let (allow_prefix, inside_cmd, outside_cmd) = if cfg!(windows) {
            (
                "cmd /c mkdir",
                "cmd /c mkdir inside_ok".to_owned(),
                format!("cmd /c mkdir \"{}\"", outside_target.display()),
            )
        } else {
            (
                "mkdir",
                "mkdir inside_ok".to_owned(),
                format!("mkdir \"{}\"", outside_target.display()),
            )
        };
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: allow_prefix.to_owned(),
        });

        let tool = ShellTool::default().with_os_sandbox(true);
        let inside_res = tool
            .execute(json!({"action": "exec", "command": inside_cmd}), &sentinel)
            .await
            .unwrap();
        assert!(
            inside_res.ok,
            "expected workspace write to succeed under OS sandbox, got: {}",
            inside_res.content
        );
        assert!(workspace.path().join("inside_ok").is_dir());
        assert_eq!(
            inside_res
                .receipt
                .as_ref()
                .and_then(|r| r.get("sandbox"))
                .and_then(Value::as_str),
            Some("os")
        );

        let outside_res = tool
            .execute(json!({"action": "exec", "command": outside_cmd}), &sentinel)
            .await
            .unwrap();
        assert!(
            !outside_res.ok,
            "expected write outside workspace to be blocked by OS sandbox, got: {}",
            outside_res.content
        );
        assert!(
            !outside_target.exists(),
            "OS sandbox must prevent creating directory outside workspace"
        );
    }

    #[tokio::test]
    async fn shell_tool_streams_scrubbed_chunks_to_output_sink() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });
        sentinel.register_secret(
            "tok",
            "cargo",
            vec!["shell".to_owned()],
            vec!["cargo".to_owned()],
        );

        let events = Arc::new(std::sync::Mutex::new(Vec::<ShellStreamEvent>::new()));
        let sink_events = Arc::clone(&events);
        let tool = ShellTool::default()
            .with_os_sandbox(false)
            .with_output_sink(Arc::new(move |ev| {
                sink_events.lock().unwrap().push(ev);
            }));

        let out = tool
            .execute(
                json!({"action": "exec", "command": "cargo --version"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(out.ok);

        let recorded = events.lock().unwrap();
        assert_eq!(recorded.first().map(|e| e.stream), Some("start"));
        assert_eq!(recorded.last().map(|e| e.stream), Some("exit"));
        assert_eq!(recorded.last().and_then(|e| e.exit_code), Some(0));
        assert!(
            recorded
                .iter()
                .any(|e| e.stream == "stdout" && !e.chunk.is_empty())
        );
        assert!(recorded.iter().all(|e| !e.chunk.contains("cargo")));
    }

    #[tokio::test]
    async fn os_sandbox_runs_cargo_version() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });

        let tool = ShellTool::default().with_os_sandbox(true);
        let out = tool
            .execute(
                json!({"action": "exec", "command": "cargo --version"}),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(
            out.ok,
            "expected cargo --version to succeed under OS sandbox, got: {}",
            out.content
        );
        assert!(
            out.content.contains("cargo "),
            "expected cargo version output, got: {}",
            out.content
        );
    }

    #[test]
    fn extra_tool_sandbox_roots_grants_bin_and_sibling_lib_for_opt_and_nvm_installs() {
        let dir = tempdir().unwrap();
        let ws = dir.path().join("workspace");
        let opt_node = dir.path().join("opt-node22");
        let bin = opt_node.join("bin");
        let lib = opt_node.join("lib");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        let exe = bin.join("node");
        std::fs::write(&exe, b"").unwrap();

        let roots = extra_tool_sandbox_roots(&exe, &ws);
        assert!(roots.contains(&bin), "expected bin dir in {roots:?}");
        assert!(
            roots.contains(&lib),
            "expected sibling lib dir in {roots:?}"
        );
        assert!(!roots.contains(&ws));

        // Tools under `$HOME/.local/bin` (like uv/pipx/ruff) must NOT expose `$HOME/.local/share`.
        if let Some(home) = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
        {
            let local_bin = home.join(".local").join("bin");
            let local_share = home.join(".local").join("share");
            let uv_exe = local_bin.join("uv");
            let local_roots = extra_tool_sandbox_roots(&uv_exe, &ws);
            assert!(
                !local_roots.contains(&local_share),
                "must never expose ~/.local/share: {local_roots:?}"
            );
        }
    }

    #[test]
    fn resolve_unix_program_in_path_finds_direct_and_path_entries() {
        let dir = tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("my-tool");
        std::fs::write(&exe, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let path_env = std::env::join_paths([&bin]).unwrap();
        let found = resolve_unix_program_in_path("my-tool", Some(path_env.as_os_str()));
        assert!(found.is_some(), "expected my-tool to resolve from PATH");

        let direct = resolve_unix_program_in_path(exe.to_str().unwrap(), None);
        assert!(direct.is_some(), "expected direct path to resolve");

        assert!(
            resolve_unix_program_in_path("nonexistent-tool-xyz", Some(path_env.as_os_str()))
                .is_none()
        );
    }

    #[test]
    fn workspace_sandbox_policy_with_writes_mounts_only_allowed_paths_writable() {
        let dir = tempdir().unwrap();
        let ws = dir.path();
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::create_dir_all(ws.join("data")).unwrap();
        std::fs::write(ws.join("t.test.js"), "console.log('ok');").unwrap();
        std::fs::write(ws.join("data/keep.txt"), "safe").unwrap();
        std::fs::write(ws.join("src/app.js"), "export const x = 1;").unwrap();

        let canon_ws = std::fs::canonicalize(ws).unwrap();
        let canon_test = std::fs::canonicalize(ws.join("t.test.js")).unwrap();
        let canon_src = std::fs::canonicalize(ws.join("src")).unwrap();
        let canon_keep = std::fs::canonicalize(ws.join("data/keep.txt")).unwrap();

        // Single allowed file: workspace itself and data/keep.txt must NOT be writable.
        let single = workspace_sandbox_policy_with_writes(ws, &["t.test.js".to_owned()]);
        assert_eq!(single.write_paths, vec![canon_test.clone()]);
        assert!(!single.write_paths.contains(&canon_ws));
        assert!(!single.write_paths.contains(&canon_keep));
        assert!(single.read_paths.iter().any(|p| p == ws));

        // Directory glob `src/**` grants the subdir without exposing data/keep.txt.
        let subdir = workspace_sandbox_policy_with_writes(ws, &["src/**".to_owned()]);
        assert_eq!(subdir.write_paths, vec![canon_src]);
        assert!(!subdir.write_paths.contains(&canon_ws));
        assert!(!subdir.write_paths.contains(&canon_keep));

        // Nonexistent target fails closed (whole workspace stays read-only).
        let missing = workspace_sandbox_policy_with_writes(ws, &["future.js".to_owned()]);
        assert!(
            missing.write_paths.is_empty(),
            "expected fail-closed read-only policy"
        );

        // Protected control paths (`saydo.json`, `.git`, `.saydo`, active `skills/*`) are never
        // mounted writable even when matched by a glob, while quarantined `skills/drafts` is allowed.
        std::fs::write(ws.join("saydo.json"), "{}").unwrap();
        std::fs::write(ws.join("ok.json"), "{}").unwrap();
        std::fs::create_dir_all(ws.join("skills/drafts")).unwrap();
        std::fs::write(ws.join("skills/active.md"), "# active").unwrap();
        std::fs::write(ws.join("skills/drafts/new.md"), "# draft").unwrap();

        let json_policy = workspace_sandbox_policy_with_writes(ws, &["*.json".to_owned()]);
        let canon_saydo = std::fs::canonicalize(ws.join("saydo.json")).unwrap();
        let canon_ok = std::fs::canonicalize(ws.join("ok.json")).unwrap();
        assert!(json_policy.write_paths.contains(&canon_ok));
        assert!(!json_policy.write_paths.contains(&canon_saydo));

        let skills_policy = workspace_sandbox_policy_with_writes(ws, &["skills/**".to_owned()]);
        let canon_skills = std::fs::canonicalize(ws.join("skills")).unwrap();
        let canon_active = std::fs::canonicalize(ws.join("skills/active.md")).unwrap();
        let canon_drafts = std::fs::canonicalize(ws.join("skills/drafts")).unwrap();
        assert!(!skills_policy.write_paths.contains(&canon_skills));
        assert!(!skills_policy.write_paths.contains(&canon_active));
        assert!(skills_policy.write_paths.contains(&canon_drafts));
    }

    #[tokio::test]
    async fn shell_streaming_caps_large_50m_output_and_drains_without_blocking() {
        // 1. Direct BoundedStreamBuf check with 50 MiB of data.
        let mut buf = BoundedStreamBuf::new(MAX_SHELL_STREAM_BYTES);
        buf.push(b"HEAD_MARKER\n");
        let block = vec![b'y'; 65_536];
        for _ in 0..800 {
            buf.push(&block);
        }
        buf.push(b"\nTAIL_MARKER");
        let rendered = buf.into_string();
        assert!(rendered.starts_with("HEAD_MARKER\n"));
        assert!(rendered.ends_with("\nTAIL_MARKER"));
        assert!(rendered.contains("output truncated:"));
        assert!(
            rendered.len() <= MAX_SHELL_STREAM_BYTES + 128,
            "capped output exceeded 1 MiB + marker: {}",
            rendered.len()
        );

        // 2. End-to-end ShellTool streaming path emitting ~50 MiB via child process finishes
        //    cleanly with output capped and truncation marked.
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        #[cfg(windows)]
        let command = {
            let script = dir.path().join("emit50m.ps1");
            std::fs::write(
                &script,
                r#"
[Console]::Out.WriteLine("HEAD_E2E")
$chunk = "y" * 65536
for ($i = 0; $i -lt 800; $i++) {
    [Console]::Out.Write($chunk)
}
[Console]::Out.WriteLine("TAIL_E2E")
"#,
            )
            .unwrap();
            sentinel.grant(CapabilityGrant::ExecPrefix {
                prefix: "powershell".to_owned(),
            });
            "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File emit50m.ps1"
        };
        #[cfg(not(windows))]
        let command = {
            let script = dir.path().join("emit50m.sh");
            std::fs::write(
                &script,
                "#!/bin/sh\necho HEAD_E2E\nyes | head -c 52428800\necho TAIL_E2E\n",
            )
            .unwrap();
            sentinel.grant(CapabilityGrant::ExecPrefix {
                prefix: "sh".to_owned(),
            });
            "sh emit50m.sh"
        };

        let sink_events = std::sync::Arc::new(std::sync::Mutex::new(0_usize));
        let sink_ref = std::sync::Arc::clone(&sink_events);
        let tool = ShellTool::default()
            .with_os_sandbox(false)
            .with_output_sink(std::sync::Arc::new(move |_| {
                if let Ok(mut c) = sink_ref.lock() {
                    *c += 1;
                }
            }));
        let out = tool
            .execute(json!({ "action": "exec", "command": command }), &sentinel)
            .await
            .unwrap();
        assert!(
            out.ok,
            "noisy command should exit 0 after pipe drain: {}",
            out.content
        );
        assert!(out.content.contains("HEAD_E2E"));
        assert!(out.content.contains("TAIL_E2E"));
        assert!(out.content.contains("output truncated:"));
        assert!(
            out.content.len() <= MAX_SHELL_STREAM_BYTES + 256,
            "tool output exceeded cap: {}",
            out.content.len()
        );
    }
}
