use crate::error::SentinelError;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

/// Explicit least-privilege authorization granted to a Cell or worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CapabilityGrant {
    /// Read access strictly inside a workspace-relative or absolute subtree.
    ReadPath { path: PathBuf },
    /// Write access strictly inside a workspace-relative or absolute subtree.
    WritePath { path: PathBuf },
    /// Allowed shell command prefix (e.g., `"cargo test"`, `"git status"`).
    ExecPrefix { prefix: String },
    /// Allowed outbound HTTP hostname (exact or subdomain suffix).
    HttpDomain { domain: String },
    /// Permission to talk to one operator-configured MCP server, addressed by name.
    McpServer { name: String },
    /// Read-only use of an MCP server: only the tools its operator marked as read-only.
    McpServerQueries { name: String },
    /// Permission to resolve a named `{{SECRET:<handle>}}` at specific tool/target boundaries.
    SecretAccess {
        handle: String,
        allowed_tools: Vec<String>,
        allowed_targets: Vec<String>,
    },
    /// Permission to observe desktop screens, windows, cursor position, and screenshots (read-only).
    ComputerUseObserve,
    /// Permission to drive desktop mouse and keyboard input (implies `ComputerUseObserve`).
    ComputerUseControl,
}

/// Logical action submitted to `Sentinel` for pre-execution authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionRequest {
    FsRead { path: PathBuf },
    FsWrite { path: PathBuf },
    FsList { path: PathBuf },
    ShellExec { command: String },
    HttpRequest { host: String },
}

/// Deny-by-default host capability policy anchored to a jailed `workspace_root`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentinelPolicy {
    workspace_root: PathBuf,
    grants: Vec<CapabilityGrant>,
    /// Set by `read_only()`. Tools that write outside the grant checks (shared memory) ask it.
    #[serde(default)]
    read_only: bool,
}

impl SentinelPolicy {
    /// Builds a policy rooted at `workspace_root`, automatically granting workspace read/write.
    pub fn for_workspace(workspace_root: impl AsRef<Path>) -> Result<Self, SentinelError> {
        let canonical_root = canonicalize_or_normalize(workspace_root.as_ref())?;
        Ok(Self {
            grants: vec![
                CapabilityGrant::ReadPath {
                    path: canonical_root.clone(),
                },
                CapabilityGrant::WritePath {
                    path: canonical_root.clone(),
                },
            ],
            workspace_root: canonical_root,
            read_only: false,
        })
    }

    /// Creates a policy with an explicit custom grant list (workspace root is still jailed).
    pub fn with_grants(
        workspace_root: impl AsRef<Path>,
        grants: Vec<CapabilityGrant>,
    ) -> Result<Self, SentinelError> {
        let canonical_root = canonicalize_or_normalize(workspace_root.as_ref())?;
        Ok(Self {
            workspace_root: canonical_root,
            grants,
            read_only: false,
        })
    }

    /// Adds a capability grant to this policy.
    pub fn add_grant(&mut self, grant: CapabilityGrant) {
        self.grants.push(grant);
    }

    /// Canonicalized workspace root path.
    #[must_use]
    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Returns all configured grants.
    #[must_use]
    pub fn grants(&self) -> &[CapabilityGrant] {
        &self.grants
    }

    /// Derives an advise-only policy: every `WritePath` becomes a `ReadPath`, every
    /// `ExecPrefix` is dropped and every `McpServer` is narrowed to `McpServerQueries`, so the
    /// holder can inspect the workspace but not change it.
    #[must_use]
    pub fn read_only(&self) -> Self {
        let grants = self
            .grants
            .iter()
            .filter_map(|g| match g {
                CapabilityGrant::WritePath { path } => {
                    Some(CapabilityGrant::ReadPath { path: path.clone() })
                }
                CapabilityGrant::ExecPrefix { .. } => None,
                CapabilityGrant::McpServer { name } => {
                    Some(CapabilityGrant::McpServerQueries { name: name.clone() })
                }
                CapabilityGrant::ComputerUseControl => Some(CapabilityGrant::ComputerUseObserve),
                other => Some(other.clone()),
            })
            .collect();
        Self {
            workspace_root: self.workspace_root.clone(),
            grants,
            read_only: true,
        }
    }

    /// True for a policy derived with `read_only()` (plan mode, advisors).
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Checks whether read-only desktop observation (`screenshot`, `windows`, etc.) is permitted.
    pub fn authorize_computer_observe(&self) -> Result<(), SentinelError> {
        let allowed = self.grants.iter().any(|g| {
            matches!(
                g,
                CapabilityGrant::ComputerUseObserve | CapabilityGrant::ComputerUseControl
            )
        });
        if allowed {
            Ok(())
        } else {
            Err(SentinelError::CapabilityDenied {
                action: "computer.observe".to_owned(),
                reason: "desktop computer observation is not enabled in Settings".to_owned(),
            })
        }
    }

    /// Checks whether desktop input simulation (`click`, `type_text`, `hotkey`, etc.) is permitted.
    pub fn authorize_computer_control(&self) -> Result<(), SentinelError> {
        let allowed = self
            .grants
            .iter()
            .any(|g| matches!(g, CapabilityGrant::ComputerUseControl));
        if allowed {
            Ok(())
        } else {
            Err(SentinelError::CapabilityDenied {
                action: "computer.control".to_owned(),
                reason: "desktop input control is disabled or running in read-only mode".to_owned(),
            })
        }
    }

    /// Checks whether the named MCP server may be used for its read-only tools: true with a
    /// full `McpServer` grant or with the narrowed `McpServerQueries` grant.
    pub fn authorize_mcp_queries(&self, server: &str) -> Result<(), SentinelError> {
        let allowed = self.grants.iter().any(|g| {
            matches!(g, CapabilityGrant::McpServer { name } | CapabilityGrant::McpServerQueries { name } if name == server)
        });
        if allowed {
            Ok(())
        } else {
            Err(SentinelError::CapabilityDenied {
                action: "mcp.call".to_owned(),
                reason: format!("MCP server `{server}` is not granted"),
            })
        }
    }

    /// Checks whether the named MCP server was granted by the operator without restriction.
    pub fn authorize_mcp(&self, server: &str) -> Result<(), SentinelError> {
        let allowed = self
            .grants
            .iter()
            .any(|g| matches!(g, CapabilityGrant::McpServer { name } if name == server));
        if allowed {
            Ok(())
        } else {
            Err(SentinelError::CapabilityDenied {
                action: "mcp.call".to_owned(),
                reason: format!("MCP server `{server}` is not granted"),
            })
        }
    }

    /// Host-owned control files a model must never rewrite: `valence.json` (exec allowlist,
    /// MCP servers), everything under `.valence/` (agents, ledger, memory) and active skills
    /// (`skills/*` except the quarantined `skills/drafts/`). The memory and skill tools write
    /// these themselves; a raw `fs write` would bypass quarantine and the audit trail.
    /// The workspace `.git` is protected too: its config and hooks run code on the host.
    fn is_protected(&self, resolved: &Path) -> bool {
        let Ok(rel) = resolved.strip_prefix(&self.workspace_root) else {
            return false;
        };
        // Windows opens `name.`, `name ` and `name::$DATA` as `name`, and ignores case.
        let mut parts = rel.components().filter_map(|c| match c {
            Component::Normal(seg) => {
                let text = seg.to_string_lossy().to_ascii_lowercase();
                let base = text.split(':').next().unwrap_or_default();
                Some(base.trim_end_matches(['.', ' ']).to_owned())
            }
            _ => None,
        });
        match (parts.next().as_deref(), parts.next().as_deref()) {
            (Some(".valence" | ".git"), _) => true,
            (Some("valence.json"), None) => true,
            // The skill tool quarantines only the folder spelled exactly `drafts`, so any
            // other spelling of it is a skill in use.
            (Some("skills"), Some(_)) => rel
                .components()
                .nth(1)
                .is_none_or(|second| second.as_os_str() != "drafts"),
            _ => false,
        }
    }

    /// Resolves `candidate` relative to `workspace_root`, rejecting `..` escapes and unauthorized roots.
    pub fn authorize_read(&self, candidate: impl AsRef<Path>) -> Result<PathBuf, SentinelError> {
        let resolved = self.resolve_candidate(candidate.as_ref())?;
        let permitted = self.grants.iter().any(|g| match g {
            CapabilityGrant::ReadPath { path } | CapabilityGrant::WritePath { path } => {
                self.grant_covers(path, &resolved)
            }
            _ => false,
        });

        if !permitted {
            return Err(SentinelError::PathEscape {
                path: candidate.as_ref().display().to_string(),
                reason: "path is outside all granted ReadPath/WritePath roots".to_owned(),
            });
        }
        Ok(resolved)
    }

    /// Resolves a write target relative to `workspace_root` (even if the file does not exist yet).
    pub fn authorize_write(&self, candidate: impl AsRef<Path>) -> Result<PathBuf, SentinelError> {
        let resolved = self.resolve_candidate(candidate.as_ref())?;
        let permitted = self.grants.iter().any(|g| match g {
            CapabilityGrant::WritePath { path } => self.grant_covers(path, &resolved),
            _ => false,
        });

        if !permitted {
            return Err(SentinelError::PathEscape {
                path: candidate.as_ref().display().to_string(),
                reason: "path is outside all granted WritePath roots".to_owned(),
            });
        }
        if self.is_protected(&resolved) {
            return Err(SentinelError::CapabilityDenied {
                action: "fs.write".to_owned(),
                reason: format!(
                    "`{}` is a host-owned control file; use the memory or skill tool",
                    candidate.as_ref().display()
                ),
            });
        }
        Ok(resolved)
    }

    /// Checks whether a shell command matches an explicitly granted `ExecPrefix`.
    pub fn authorize_exec(&self, command: &str) -> Result<(), SentinelError> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason: "empty command rejected".to_owned(),
            });
        }
        if contains_shell_metacharacters(trimmed) {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason:
                    "command chaining/redirection metacharacters require explicit sub-invocations"
                        .to_owned(),
            });
        }

        let allowed = self.grants.iter().any(|g| match g {
            CapabilityGrant::ExecPrefix { prefix } => command_has_prefix(trimmed, prefix),
            _ => false,
        });

        if !allowed {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason: format!("command `{trimmed}` does not match any granted ExecPrefix"),
            });
        }
        Ok(())
    }

    /// Checks whether outbound HTTP access to `host` is permitted by an `HttpDomain` grant.
    pub fn authorize_http(&self, host: &str) -> Result<(), SentinelError> {
        let normalized = host.trim().to_ascii_lowercase();
        let allowed = self.grants.iter().any(|g| match g {
            CapabilityGrant::HttpDomain { domain } => host_matches_domain(&normalized, domain),
            _ => false,
        });

        if !allowed {
            return Err(SentinelError::CapabilityDenied {
                action: "http.request".to_owned(),
                reason: format!("host `{normalized}` is not in HttpDomain grants"),
            });
        }
        Ok(())
    }

    /// Whether `resolved` lies under a path grant. A relative grant path is anchored at the
    /// workspace root, never at the process CWD.
    fn grant_covers(&self, grant_path: &Path, resolved: &Path) -> bool {
        canonicalize_or_normalize(&self.workspace_root.join(grant_path))
            .is_ok_and(|allowed| resolved.starts_with(&allowed))
    }

    fn resolve_candidate(&self, raw: &Path) -> Result<PathBuf, SentinelError> {
        // Looking up `\\server\share` already connects to that server and offers it the
        // user's Windows credentials, so such a path is refused before any file call.
        if let Some(remote) = remote_root(raw) {
            let granted = self.grants.iter().filter_map(|g| match g {
                CapabilityGrant::ReadPath { path } | CapabilityGrant::WritePath { path } => {
                    Some(path.as_path())
                }
                _ => None,
            });
            let known = std::iter::once(self.workspace_root.as_path())
                .chain(granted)
                .any(|root| remote_root(root).as_ref() == Some(&remote));
            if !known {
                return Err(SentinelError::PathEscape {
                    path: raw.display().to_string(),
                    reason: "a network or device path outside the workspace is refused".to_owned(),
                });
            }
        }
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            self.workspace_root.join(raw)
        };
        let resolved = canonicalize_or_normalize(&joined)?;
        if !resolved.starts_with(&self.workspace_root)
            && !self.grants.iter().any(|g| match g {
                CapabilityGrant::ReadPath { path } | CapabilityGrant::WritePath { path } => {
                    self.grant_covers(path, &resolved)
                }
                _ => false,
            })
        {
            return Err(SentinelError::PathEscape {
                path: raw.display().to_string(),
                reason: format!(
                    "resolved path `{}` escapes workspace root `{}`",
                    resolved.display(),
                    self.workspace_root.display()
                ),
            });
        }
        Ok(resolved)
    }
}

fn contains_shell_metacharacters(cmd: &str) -> bool {
    cmd.contains("&&")
        || cmd.contains("||")
        || cmd.contains(';')
        || cmd.contains('|')
        || cmd.contains('`')
        || cmd.contains("$(")
        || cmd.contains('>')
        || cmd.contains('<')
}

/// Whether `command` is `prefix` itself or `prefix` followed by whitespace (whole leading
/// tokens). An empty prefix matches nothing.
pub(crate) fn command_has_prefix(command: &str, prefix: &str) -> bool {
    let (command, prefix) = (command.trim(), prefix.trim());
    !prefix.is_empty()
        && (command == prefix
            || command
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace)))
}

/// Whether `host` is `domain` itself or a `.domain` subdomain, ignoring ASCII case. An empty
/// domain matches nothing.
pub(crate) fn host_matches_domain(host: &str, domain: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let domain = domain.trim().to_ascii_lowercase();
    !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
}

/// Resolves `.` and `..` textually, without touching the filesystem. A `..` with no directory
/// name left to pop is an escape.
fn lexical_normalize(path: &Path) -> Result<PathBuf, SentinelError> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    return Err(SentinelError::PathEscape {
                        path: path.display().to_string(),
                        reason: "parent directory traversal (`..`) climbs above the root"
                            .to_owned(),
                    });
                }
                out.pop();
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// What a Windows path that is not on an ordinary drive points at: the server and share of
/// a network path, or the name behind `\\.\` or `\\?\` (a device, or a route to one).
fn remote_root(path: &Path) -> Option<(OsString, OsString)> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    match prefix.kind() {
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            Some((server.to_ascii_lowercase(), share.to_ascii_lowercase()))
        }
        Prefix::DeviceNS(name) | Prefix::Verbatim(name) => {
            Some((OsString::new(), name.to_ascii_lowercase()))
        }
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => None,
    }
}

/// Makes `path` absolute and lexically normal, then canonicalizes its deepest existing ancestor
/// and re-appends the segments that do not exist yet. Normalizing first keeps a `..` behind a
/// missing directory from surviving into the result. A path that exists but does not resolve
/// (a dangling symlink) is refused, because a write would land on the link's target.
fn canonicalize_or_normalize(path: &Path) -> Result<PathBuf, SentinelError> {
    let normalized = lexical_normalize(&std::path::absolute(path)?)?;
    let mut missing = Vec::new();
    let mut cursor = normalized.as_path();
    loop {
        match fs::canonicalize(cursor) {
            Ok(mut base) => {
                base.extend(missing.iter().rev());
                return Ok(base);
            }
            Err(_) if cursor.symlink_metadata().is_ok() => {
                return Err(SentinelError::PathEscape {
                    path: path.display().to_string(),
                    reason: format!("`{}` is a dangling symlink", cursor.display()),
                });
            }
            Err(_) => {}
        }
        let (Some(name), Some(parent)) = (cursor.file_name(), cursor.parent()) else {
            return Ok(normalized);
        };
        missing.push(name);
        cursor = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn path_jail_blocks_parent_traversal_and_allows_workspace_writes() {
        let dir = tempdir().unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();

        let inside = policy.authorize_write("notes/summary.md").unwrap();
        assert!(inside.starts_with(policy.workspace_root()));

        let escape = policy.authorize_read("../../etc/passwd").unwrap_err();
        assert!(matches!(escape, SentinelError::PathEscape { .. }));
    }

    #[test]
    fn control_files_are_write_protected_but_drafts_are_not() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".valence")).unwrap();
        fs::write(dir.path().join("valence.json"), "{}").unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();

        for denied in [
            "valence.json",
            "VALENCE.JSON",
            "valence.json.",
            "valence.json::$DATA",
            ".valence/agents.json",
            ".valence/ledger.jsonl",
            "skills/evil/SKILL.md",
            ".git/config",
            ".GIT/hooks/pre-commit",
        ] {
            assert!(
                policy.authorize_write(denied).is_err(),
                "{denied} was writable"
            );
        }
        assert!(policy.authorize_write("skills/drafts/x/SKILL.md").is_ok());
        assert!(policy.authorize_write("src/valence.json").is_ok());
        assert!(policy.authorize_write(".gitignore").is_ok());
        assert!(policy.authorize_read(".valence/agents.json").is_ok());
    }

    #[test]
    fn only_the_exact_drafts_folder_is_writable_under_skills() {
        let dir = tempdir().unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        // The skill tool treats only a folder named exactly `drafts` as quarantined, so any
        // other spelling would be a skill in use that nobody approved.
        for denied in [
            "skills/Drafts/x/SKILL.md",
            "skills/DRAFTS/x/SKILL.md",
            "skills/drafts./x/SKILL.md",
            "skills/drafts::$DATA/x/SKILL.md",
        ] {
            assert!(
                policy.authorize_write(denied).is_err(),
                "{denied} was writable"
            );
        }
        assert!(policy.authorize_write("skills/drafts/x/SKILL.md").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_network_or_device_path_is_refused_before_it_is_looked_up() {
        let dir = tempdir().unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        for path in [
            r"\\valence-test.invalid\share\x",
            "//valence-test.invalid/share/x",
            r"\\?\UNC\valence-test.invalid\share\x",
            r"\\.\pipe\valence-test",
            r"\\?\GLOBALROOT\Device\Mup\valence-test.invalid\share\x",
        ] {
            for refused in [policy.authorize_read(path), policy.authorize_write(path)] {
                let reason = refused.unwrap_err().to_string();
                assert!(
                    reason.contains("network or device path"),
                    "{path}: {reason}"
                );
            }
        }
    }

    #[test]
    fn parent_traversal_through_missing_directory_cannot_escape() {
        let dir = tempdir().unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        let root = policy.workspace_root().display().to_string();
        let sep = std::path::MAIN_SEPARATOR;

        let escape = format!("{root}{sep}missing{sep}..{sep}..{sep}outside{sep}f.txt");
        assert!(policy.authorize_write(&escape).is_err(), "{escape} escaped");

        let inside = format!("{root}{sep}missing{sep}..{sep}ok.txt");
        assert_eq!(
            policy.authorize_write(&inside).unwrap(),
            policy.workspace_root().join("ok.txt")
        );
    }

    #[test]
    fn write_through_dangling_symlink_is_refused() {
        let dir = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        let target = outside.path().join("missing.txt");
        let link = dir.path().join("link");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&target, &link);
        if made.is_err() {
            eprintln!("SKIPPED: this host cannot create symlinks");
            return;
        }
        assert!(policy.authorize_write("link").is_err());
    }

    #[test]
    fn relative_grant_paths_resolve_against_workspace_root() {
        let dir = tempdir().unwrap();
        let policy = SentinelPolicy::with_grants(
            dir.path(),
            vec![CapabilityGrant::WritePath {
                path: PathBuf::from("out"),
            }],
        )
        .unwrap();

        assert!(policy.authorize_write("out/a.txt").is_ok());
        assert!(policy.authorize_write("src/a.txt").is_err());
    }

    #[test]
    fn empty_http_domain_grant_matches_nothing() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.add_grant(CapabilityGrant::HttpDomain {
            domain: " ".to_owned(),
        });

        assert!(policy.authorize_http("example.com.").is_err());
        assert!(policy.authorize_http("").is_err());
    }

    #[test]
    fn read_only_policy_drops_write_and_exec_and_narrows_mcp_to_queries() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo test".to_owned(),
        });
        policy.add_grant(CapabilityGrant::McpServer {
            name: "codegraph".to_owned(),
        });
        let ro = policy.read_only();

        assert!(ro.authorize_read("notes.md").is_ok());
        assert!(ro.authorize_write("notes.md").is_err());
        assert!(ro.authorize_exec("cargo test").is_err());
        assert!(ro.authorize_mcp("codegraph").is_err());
        assert!(ro.authorize_mcp_queries("codegraph").is_ok());
        assert!(ro.authorize_mcp_queries("other").is_err());
        assert!(policy.authorize_mcp_queries("codegraph").is_ok());
    }

    #[test]
    fn exec_policy_enforces_prefix_and_blocks_chaining() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo test".to_owned(),
        });

        assert!(policy.authorize_exec("cargo test --workspace").is_ok());
        assert!(policy.authorize_exec("cargo test && rm -rf /").is_err());
        assert!(policy.authorize_exec("curl https://evil.example").is_err());
    }

    #[test]
    fn computer_use_defaults_deny_and_read_only_downgrades_control_to_observe() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        assert!(policy.authorize_computer_observe().is_err());
        assert!(policy.authorize_computer_control().is_err());

        policy.add_grant(CapabilityGrant::ComputerUseControl);
        assert!(policy.authorize_computer_observe().is_ok());
        assert!(policy.authorize_computer_control().is_ok());

        let ro = policy.read_only();
        assert!(ro.authorize_computer_observe().is_ok());
        assert!(ro.authorize_computer_control().is_err());
    }
}
