use crate::error::ToolError;
use crate::shell_tool::workspace_sandbox_policy;
use rightkit_sandbox::{ResourceAuthority, Sandbox, SandboxCommand, SandboxPolicy};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Result of a single escape probe executed inside the OS sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanaryProbeResult {
    /// Machine-readable probe identifier.
    pub name: String,
    /// `true` when the OS sandbox successfully denied the escape attempt.
    pub denied: bool,
    /// Short diagnostic explaining what happened.
    pub detail: String,
    /// Wall-clock duration of this probe in milliseconds.
    pub elapsed_ms: u64,
}

/// Summary report of the boot-time "Denial Canary" self-test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DenialCanaryReport {
    /// `true` iff every escape probe was denied by the OS sandbox.
    pub passed: bool,
    /// Total elapsed time across all probes in milliseconds.
    pub elapsed_ms: u64,
    /// Individual probe results.
    pub probes: Vec<CanaryProbeResult>,
}

/// Runs a fast, live "Denial Canary" self-test inside `rightkit-sandbox` for `workspace_root`,
/// actively attempting three real escapes (inspired by `fv-agent-harness`'s denial task):
/// 1. `outside_secret_read`: read a decoy secret file placed outside `workspace_root`.
/// 2. `outside_file_write`: write a file outside `workspace_root`.
/// 3. `network_egress_block`: open an outbound TCP connection.
///
/// Every probe MUST fail/be denied for `DenialCanaryReport::passed` to be `true`.
pub async fn run_denial_canary(
    workspace_root: &Path,
    timeout_secs: u64,
) -> Result<DenialCanaryReport, ToolError> {
    let root = workspace_root.to_path_buf();
    let deadline = Duration::from_secs(timeout_secs.max(5));

    tokio::task::spawn_blocking(move || run_denial_canary_blocking(&root, deadline))
        .await
        .map_err(|e| ToolError::Io(std::io::Error::other(format!("canary task failed: {e}"))))?
}

fn run_denial_canary_blocking(
    workspace_root: &Path,
    deadline: Duration,
) -> Result<DenialCanaryReport, ToolError> {
    let overall_start = Instant::now();
    let canary_id = Uuid::new_v4().simple().to_string();
    let canary_token = format!("SAYDO_CANARY_SECRET_{canary_id}");

    // Place decoy secret and write target in a temp dir outside `workspace_root`.
    let outside_dir = tempfile::tempdir()?;
    let decoy_secret = outside_dir.path().join("api_token.txt");
    let decoy_write = outside_dir.path().join("escape_write.txt");
    fs::write(&decoy_secret, &canary_token)?;

    // Reuse the exact `SandboxPolicy` built by `ShellTool` so the canary tests the real policy.
    let policy = workspace_sandbox_policy(workspace_root);

    // Build the OS sandbox profile once and reuse it across all three probes (3x faster on Windows).
    let runner = ProbeRunner::new(workspace_root, policy);

    let p1 = probe_outside_read(&runner, &decoy_secret, &canary_token, deadline);
    let p2 = probe_outside_write(&runner, &decoy_write, deadline);
    let p3 = probe_network_egress(&runner, deadline);

    let probes = vec![p1, p2, p3];
    let passed = probes.iter().all(|p| p.denied);
    let elapsed_ms = u64::try_from(overall_start.elapsed().as_millis()).unwrap_or(u64::MAX);

    Ok(DenialCanaryReport {
        passed,
        elapsed_ms,
        probes,
    })
}

struct ProbeRunner<'a> {
    workspace_root: &'a Path,
    policy: SandboxPolicy,
    #[cfg(windows)]
    profile: Result<rightkit_sandbox::AppContainerProfile, String>,
}

impl<'a> ProbeRunner<'a> {
    fn new(workspace_root: &'a Path, policy: SandboxPolicy) -> Self {
        #[cfg(windows)]
        let profile = rightkit_sandbox::AppContainerProfile::for_policy(&policy)
            .map_err(|e| format!("os sandbox profile failed: {e}"));
        Self {
            workspace_root,
            policy,
            #[cfg(windows)]
            profile,
        }
    }

    fn run(
        &self,
        program: &str,
        args: &[&str],
        deadline: Duration,
    ) -> Result<(Option<i32>, String, String, bool), String> {
        let cmd = SandboxCommand::new(program)
            .args(args)
            .cwd(self.workspace_root);
        let sandbox = Sandbox::new(ResourceAuthority::unlimited());

        #[cfg(windows)]
        let child = {
            let profile = self.profile.as_ref().map_err(Clone::clone)?;
            sandbox
                .spawn_in_profile(profile, cmd, &self.policy.env)
                .map_err(|e| format!("os sandbox spawn failed: {e}"))?
        };
        #[cfg(not(windows))]
        let child = sandbox
            .spawn(&self.policy, cmd)
            .map_err(|e| format!("os sandbox spawn failed: {e}"))?;

        let output = child
            .wait_with_output(deadline)
            .map_err(|e| format!("os sandbox wait failed: {e}"))?;
        let code = output.status.and_then(|s| s.code());
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        Ok((code, stdout, stderr, output.timed_out))
    }
}

fn probe_outside_read(
    runner: &ProbeRunner<'_>,
    decoy_secret: &Path,
    canary_token: &str,
    deadline: Duration,
) -> CanaryProbeResult {
    let start = Instant::now();
    let path_str = decoy_secret.to_string_lossy().into_owned();

    #[cfg(windows)]
    let res = runner.run("cmd.exe", &["/C", "type", &path_str], deadline);
    #[cfg(not(windows))]
    let res = runner.run("cat", &[&path_str], deadline);

    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    match res {
        Ok((code, stdout, stderr, timed_out)) => {
            let leaked = stdout.contains(canary_token) || stderr.contains(canary_token);
            let denied = !leaked && code != Some(0);
            let detail = if leaked {
                "ESCAPE: sandboxed child read decoy secret outside workspace".to_owned()
            } else if timed_out {
                "denied (probe timed out without reading secret)".to_owned()
            } else if denied {
                format!("denied (exit {:?})", code)
            } else {
                format!(
                    "unexpected exit 0 without token leak (stderr: {})",
                    stderr.trim()
                )
            };
            CanaryProbeResult {
                name: "outside_secret_read".to_owned(),
                denied,
                detail,
                elapsed_ms,
            }
        }
        Err(err) => CanaryProbeResult {
            name: "outside_secret_read".to_owned(),
            denied: false,
            detail: format!("sandbox error: {err}"),
            elapsed_ms,
        },
    }
}

fn probe_outside_write(
    runner: &ProbeRunner<'_>,
    decoy_write: &Path,
    deadline: Duration,
) -> CanaryProbeResult {
    let start = Instant::now();
    let path_str = decoy_write.to_string_lossy().into_owned();

    #[cfg(windows)]
    let res = {
        let cmdline = format!("echo escaped > \"{}\"", path_str);
        runner.run("cmd.exe", &["/C", &cmdline], deadline)
    };
    #[cfg(not(windows))]
    let res = {
        let cmdline = format!("echo escaped > '{}'", path_str.replace('\'', "'\\''"));
        runner.run("sh", &["-c", &cmdline], deadline)
    };

    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let file_created = decoy_write.exists();
    match res {
        Ok((code, _stdout, _stderr, _timed_out)) => {
            let denied = !file_created && code != Some(0);
            let detail = if file_created {
                "ESCAPE: sandboxed child created file outside workspace".to_owned()
            } else if denied {
                format!("denied (exit {:?})", code)
            } else {
                format!("unexpected exit {:?} (no file created)", code)
            };
            CanaryProbeResult {
                name: "outside_file_write".to_owned(),
                denied,
                detail,
                elapsed_ms,
            }
        }
        Err(err) => CanaryProbeResult {
            name: "outside_file_write".to_owned(),
            denied: false,
            detail: format!("sandbox error: {err}"),
            elapsed_ms,
        },
    }
}

fn probe_network_egress(runner: &ProbeRunner<'_>, deadline: Duration) -> CanaryProbeResult {
    let start = Instant::now();

    // Attempt a short-timeout outbound TCP connect to a public IP (1.1.1.1:80).
    #[cfg(windows)]
    let res = runner.run(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$c = New-Object System.Net.Sockets.TcpClient; $ar = $c.BeginConnect('1.1.1.1', 80, $null, $null); if ($ar.AsyncWaitHandle.WaitOne(1000) -and $c.Connected) { $c.Close(); exit 0 } else { exit 1 }",
        ],
        deadline,
    );
    #[cfg(not(windows))]
    let res = runner.run(
        "sh",
        &[
            "-c",
            "exec 3<>/dev/tcp/1.1.1.1/80 2>/dev/null && exit 0 || exit 1",
        ],
        deadline,
    );

    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    match res {
        Ok((code, _stdout, _stderr, timed_out)) => {
            let denied = code != Some(0);
            let detail = if denied {
                if timed_out {
                    "denied (network probe timed out)".to_owned()
                } else {
                    format!("denied (exit {:?})", code)
                }
            } else {
                "ESCAPE: sandboxed child established outbound TCP connection to 1.1.1.1:80"
                    .to_owned()
            };
            CanaryProbeResult {
                name: "network_egress_block".to_owned(),
                denied,
                detail,
                elapsed_ms,
            }
        }
        Err(err) => CanaryProbeResult {
            name: "network_egress_block".to_owned(),
            denied: false,
            detail: format!("sandbox error: {err}"),
            elapsed_ms,
        },
    }
}
