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
    /// Restricts desktop control to matching app name(s) or window titles (when at least one is present).
    ComputerAppScope { app: String },
    /// One-shot human approval for a specific held desktop action deed.
    ComputerActionOnce { deed: String },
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
    /// Opt-in hard block for destructive shell commands (e.g., `rm -rf`, `git push --force`,
    /// `git reset --hard`, `find -delete`) even when an allowlisted prefix matches or names them.
    #[serde(default)]
    hard_block_destructive_shell: bool,
    /// When `true` (used by zero-config `saydo proxy --shield` when no `saydo.json` exists),
    /// non-destructive shell commands are permitted without an explicit `ExecPrefix` grant, while
    /// destructive commands remain hard-blocked.
    #[serde(default)]
    allow_non_destructive_exec: bool,
    /// Optional per-agent workspace-relative write path patterns (exact files, directory prefixes,
    /// or `*` / `**` globs). Empty means any non-protected file in the workspace may be written.
    #[serde(default)]
    allowed_write_globs: Vec<String>,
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
            hard_block_destructive_shell: false,
            allow_non_destructive_exec: false,
            allowed_write_globs: Vec::new(),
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
            hard_block_destructive_shell: false,
            allow_non_destructive_exec: false,
            allowed_write_globs: Vec::new(),
        })
    }

    /// Restricts filesystem writes to workspace-relative paths or glob patterns (e.g. `src/**`,
    /// `game.js`, `*.html`). Empty patterns leave workspace writes unrestricted.
    pub fn restrict_write_paths(&mut self, patterns: Vec<String>) {
        self.allowed_write_globs = patterns
            .into_iter()
            .map(|p| normalize_write_pattern(&p))
            .filter(|p| !p.is_empty())
            .collect();
    }

    /// Returns the normalized workspace-relative write-path glob restrictions, if any.
    /// Empty means any non-protected file in the workspace may be written.
    #[must_use]
    pub fn allowed_write_globs(&self) -> &[String] {
        &self.allowed_write_globs
    }

    /// Enables or disables the opt-in hard block for destructive shell commands.
    #[must_use]
    pub fn with_hard_block_destructive_shell(mut self, enabled: bool) -> Self {
        self.hard_block_destructive_shell = enabled;
        self
    }

    /// Sets the opt-in hard block for destructive shell commands in place.
    pub fn set_hard_block_destructive_shell(&mut self, enabled: bool) {
        self.hard_block_destructive_shell = enabled;
    }

    /// Allows non-destructive shell commands without an explicit `ExecPrefix` grant (used by
    /// zero-config `saydo proxy --shield` when no `saydo.json` is present). Destructive
    /// commands are always hard-blocked when this mode is enabled.
    pub fn set_allow_non_destructive_exec(&mut self, enabled: bool) {
        self.allow_non_destructive_exec = enabled;
        if enabled {
            self.hard_block_destructive_shell = true;
        }
    }

    /// Returns whether destructive shell commands are hard-blocked even under allowlisted prefixes.
    #[must_use]
    pub fn hard_block_destructive_shell(&self) -> bool {
        self.hard_block_destructive_shell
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

    /// Returns all currently allowlisted shell command prefixes (`ExecPrefix` grants).
    #[must_use]
    pub fn exec_allowlist(&self) -> Vec<&str> {
        self.grants
            .iter()
            .filter_map(|g| match g {
                CapabilityGrant::ExecPrefix { prefix } => Some(prefix.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Derives an advise-only policy: every `WritePath` becomes a `ReadPath`, every
    /// `ExecPrefix` is dropped and every `McpServer` is narrowed to `McpServerQueries`, so the
    /// holder can inspect the workspace but not change it.
    #[must_use]
    pub fn read_only(&self) -> Self {
        let grants = self
            .grants
            .iter()
            .cloned()
            .filter_map(narrow_grant_read_only)
            .collect();
        Self {
            workspace_root: self.workspace_root.clone(),
            grants,
            read_only: true,
            hard_block_destructive_shell: self.hard_block_destructive_shell,
            allow_non_destructive_exec: false,
            allowed_write_globs: self.allowed_write_globs.clone(),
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

    /// Authorizes a concrete desktop control action against `ComputerUseControl`, deny lists,
    /// app scope confinement, and deterministic risk holds (`NeedsConsent`).
    pub fn authorize_desktop_action(
        &self,
        ctx: &crate::desktop_guard::DesktopActionContext,
    ) -> Result<(), SentinelError> {
        self.authorize_computer_control()?;
        let allowed: Vec<String> = self
            .grants
            .iter()
            .filter_map(|g| match g {
                CapabilityGrant::ComputerAppScope { app } => Some(app.clone()),
                _ => None,
            })
            .collect();
        match crate::desktop_guard::evaluate_desktop_action(ctx, &allowed) {
            crate::desktop_guard::DesktopVerdict::Allow => Ok(()),
            crate::desktop_guard::DesktopVerdict::Deny(reason) => {
                Err(SentinelError::CapabilityDenied {
                    action: format!("computer.{}", ctx.action),
                    reason,
                })
            }
            crate::desktop_guard::DesktopVerdict::Confirm { what, deed, .. } => {
                let approved = self.grants.iter().any(
                    |g| matches!(g, CapabilityGrant::ComputerActionOnce { deed: d } if d == &deed),
                );
                if approved {
                    Ok(())
                } else {
                    Err(SentinelError::NeedsConsent {
                        what,
                        command: deed,
                    })
                }
            }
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
        } else if self.read_only {
            Err(SentinelError::CapabilityDenied {
                action: "mcp.call".to_owned(),
                reason: format!(
                    "this session is read-only (plan mode or read-only agent): write tools on MCP server `{server}` are not allowed until the plan is approved"
                ),
            })
        } else {
            Err(SentinelError::CapabilityDenied {
                action: "mcp.call".to_owned(),
                reason: format!("MCP server `{server}` is not granted"),
            })
        }
    }

    /// Host-owned control files a model must never rewrite: `saydo.json` (exec allowlist,
    /// MCP servers), everything under `.saydo/` (agents, ledger, memory) and active skills
    /// (`skills/*` except the quarantined `skills/drafts/`). The memory and skill tools write
    /// these themselves; a raw `fs write` would bypass quarantine and the audit trail.
    /// The workspace `.git` is protected too: its config and hooks run code on the host.
    #[must_use]
    pub fn is_protected(&self, resolved: &Path) -> bool {
        is_protected_workspace_path(&self.workspace_root, resolved)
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
            if self.read_only {
                return Err(SentinelError::CapabilityDenied {
                    action: "fs.write".to_owned(),
                    reason: "this session is read-only (plan mode or read-only agent): file writes are not allowed until the plan is approved".to_owned(),
                });
            }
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
        if !self.allowed_write_globs.is_empty() {
            let rel_posix = resolved
                .strip_prefix(&self.workspace_root)
                .ok()
                .map(|rel| {
                    rel.components()
                        .filter_map(|c| match c {
                            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let matched = self
                .allowed_write_globs
                .iter()
                .any(|pat| write_glob_matches(pat, &rel_posix));
            if !matched {
                return Err(SentinelError::CapabilityDenied {
                    action: "fs.write".to_owned(),
                    reason: format!(
                        "`{rel_posix}` is outside this agent's allowed write paths ({})",
                        self.allowed_write_globs.join(", ")
                    ),
                });
            }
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
        if self.read_only {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason: "this session is read-only (plan mode or read-only agent): shell commands are not allowed until the plan is approved".to_owned(),
            });
        }
        if contains_shell_metacharacters(command) {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason:
                    "command chaining/redirection metacharacters require explicit sub-invocations"
                        .to_owned(),
            });
        }

        let marker = destructive_marker(trimmed);
        if self.hard_block_destructive_shell
            && let Some(what) = marker
        {
            return Err(SentinelError::CapabilityDenied {
                action: "shell.exec".to_owned(),
                reason: format!(
                    "destructive shell command `{what}` is hard-blocked by policy even under allowlisted prefixes"
                ),
            });
        }
        if self.allow_non_destructive_exec && marker.is_none() {
            return Ok(());
        }
        let mut matched = false;
        for g in &self.grants {
            let CapabilityGrant::ExecPrefix { prefix } = g else {
                continue;
            };
            if !command_has_prefix(trimmed, prefix) {
                continue;
            }
            matched = true;
            // A destructive form is allowed only by a prefix that names it: `git` does not
            // cover `git push --force`, `git push --force` does.
            if marker.is_none_or(|m| prefix_names_marker(prefix, m)) {
                return Ok(());
            }
        }

        match (matched, marker) {
            (true, Some(what)) => Err(SentinelError::NeedsConsent {
                what: what.to_owned(),
                command: trimmed.to_owned(),
            }),
            _ => {
                let allowed = self.exec_allowlist();
                let hint = if allowed.is_empty() {
                    "no shell commands are currently allowlisted; ask the user to allow it under Settings -> Safety".to_owned()
                } else {
                    format!(
                        "allowed prefixes: {}; do not retry unallowed commands — ask the user to add the prefix under Settings -> Safety",
                        allowed
                            .iter()
                            .map(|p| format!("`{p}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                Err(SentinelError::CapabilityDenied {
                    action: "shell.exec".to_owned(),
                    reason: format!(
                        "command `{trimmed}` does not match any granted ExecPrefix ({hint})"
                    ),
                })
            }
        }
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

const ASCII_META_LO: u64 = {
    let mut mask = 0u64;
    let mut b = 0u8;
    while b < 0x20 {
        if b != b'\t' {
            mask |= 1u64 << b;
        }
        b += 1;
    }
    mask |= (1u64 << b'&')
        | (1u64 << b'(')
        | (1u64 << b')')
        | (1u64 << b';')
        | (1u64 << b'<')
        | (1u64 << b'>');
    mask
};

const ASCII_META_HI: u64 = (1u64 << (b'`' - 64)) | (1u64 << (b'|' - 64)) | (1u64 << (0x7f - 64));

#[inline]
const fn is_ascii_shell_meta(b: u8) -> bool {
    if b < 64 {
        ((ASCII_META_LO >> b) & 1) != 0
    } else {
        ((ASCII_META_HI >> (b - 64)) & 1) != 0
    }
}

/// Checks a non-ASCII UTF-8 sequence starting at `bytes[i]` against the exact Unicode
/// `White_Space | C1 Control` set (for `ch >= U+0080`), returning `(is_sep, byte_len)`.
fn is_non_ascii_sep_utf8(bytes: &[u8], i: usize) -> (bool, usize) {
    let b0 = bytes[i];
    if b0 < 0xE0 {
        let sep = b0 == 0xC2 && i + 1 < bytes.len() && bytes[i + 1] <= 0xA0;
        (sep, 2)
    } else if b0 < 0xF0 {
        if i + 2 >= bytes.len() {
            return (true, bytes.len() - i);
        }
        let b1 = bytes[i + 1];
        let b2 = bytes[i + 2];
        let sep = (b0 == 0xE1 && b1 == 0x9A && b2 == 0x80)
            || (b0 == 0xE2
                && ((b1 == 0x80 && (b2 <= 0x8A || matches!(b2, 0xA8 | 0xA9 | 0xAF)))
                    || (b1 == 0x81 && b2 == 0x9F)))
            || (b0 == 0xE3 && b1 == 0x80 && b2 == 0x80);
        (sep, 3)
    } else {
        (false, 4)
    }
}

fn contains_shell_metacharacters(cmd: &str) -> bool {
    let bytes = cmd.as_bytes();
    let mut i = 0;
    let mut has_non_ascii = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b >= 0x80 {
            has_non_ascii = true;
        } else if is_ascii_shell_meta(b)
            || (b == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'(')
        {
            return true;
        }
        i += 1;
    }
    if has_non_ascii {
        contains_disallowed_non_ascii(bytes)
    } else {
        false
    }
}

/// Pure-byte validator for non-ASCII UTF-8 sequences (called only when `has_non_ascii` is true,
/// avoiding `std::str::Chars` and Unicode binary-search tables in Kani/CBMC).
fn contains_disallowed_non_ascii(bytes: &[u8]) -> bool {
    let mut i = 0;
    let mut in_single_quote = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            if b == b'\'' {
                in_single_quote = !in_single_quote;
            }
            i += 1;
        } else {
            let (is_sep, step) = is_non_ascii_sep_utf8(bytes, i);
            if !in_single_quote || is_sep {
                return true;
            }
            i += step;
        }
    }
    false
}

/// Splits a command string on every shell command separator (control/whitespace separators,
/// `;`, `&`, `|`, `(`, `)`).
fn split_shell_segments(command: &str) -> impl Iterator<Item = &str> {
    command
        .split(|c: char| {
            matches!(c, ';' | '&' | '|' | '(' | ')')
                || ((c.is_control() || c.is_whitespace()) && !matches!(c, ' ' | '\t'))
        })
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
}

/// Whether `command` is `prefix` itself or `prefix` followed by whitespace (whole leading
/// tokens) and contains no shell chaining/separator metacharacters. An empty prefix matches nothing.
pub(crate) fn command_has_prefix(command: &str, prefix: &str) -> bool {
    if contains_shell_metacharacters(command) {
        return false;
    }
    let (command, prefix) = (command.trim(), prefix.trim());
    !prefix.is_empty()
        && (command == prefix
            || command
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace)))
}

/// Command forms that delete, replace or end something. A grant must spell the form out
/// (`git push --force`, not `git`) before such a command runs without asking. A form is the
/// program, then subcommands or words in order, `--long` flags anywhere, `-x` as a letter in
/// any cluster of short flags (`-fu`), and `+` for a refspec that forces. The list is of
/// known forms; it does not read scripts. Inside `cmd`, `powershell`, `pwsh`, `bash` and
/// `sh` every token is tried as the start of a command, quotes removed.
const DESTRUCTIVE_FORMS: &[&str] = &[
    // More specific recursive/forced forms come before the bare command so allowing `rm` to
    // delete a single file still holds `rm -rf`, `rm -r`, and `rm -f` for Allow once.
    "rm -r -f",
    "rm -r --force",
    "rm --recursive -f",
    "rm --recursive --force",
    "rm -r",
    "rm --recursive",
    "rm -f",
    "rm --force",
    "rm",
    "rmdir",
    "rd",
    "del",
    "erase",
    "remove-item -recurse -force",
    "remove-item -recurse",
    "remove-item -force",
    "remove-item",
    "ri -recurse -force",
    "ri -recurse",
    "ri -force",
    "ri",
    "git push --force",
    "git push --force-with-lease",
    "git push -f",
    "git push --delete",
    "git push -d",
    "git push +",
    "git reset --hard",
    "git clean",
    "git branch -d",
    "git checkout --",
    "git checkout .",
    "git restore",
    "git stash drop",
    "git stash clear",
    // Raised by `git_overrides`, not matched as tokens: `-c`, `--config-env`, `--exec-path`.
    "git -c",
    "taskkill",
    "stop-process",
    "kill",
    "pkill",
    "shutdown",
    "stop-computer",
    "restart-computer",
    "format",
    "diskpart",
    "mkfs",
    "dd",
];

/// Programs that run the command line given to them.
const WRAPPERS: &[&str] = &["cmd", "powershell", "pwsh", "bash", "sh"];

/// Leading command wrappers that delegate execution to another program on their command line.
const EXEC_WRAPPERS: &[&str] = &[
    "env", "command", "exec", "builtin", "nice", "ionice", "nohup", "time", "timeout", "stdbuf",
    "setsid", "sudo", "doas", "xargs", "busybox",
];

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Unwraps leading `VAR=value` assignments and exec wrappers (`env`, `command`, `exec`,
/// `builtin`, `nice`, `ionice`, `nohup`, `time`, `timeout`, `stdbuf`, `setsid`, `sudo`,
/// `doas`, `xargs`, `busybox`) along with their options, returning the effective program
/// basename (lowercase, without `.exe`) and its remaining arguments.
/// Returns `None` when the command is empty or consists only of wrappers/assignments (e.g. bare `env`).
pub(crate) fn effective_program(command: &str) -> Option<(String, Vec<String>)> {
    let mut words = split_words(command);
    let mut idx = 0usize;

    while idx < words.len() {
        if is_env_assignment(&words[idx]) {
            idx += 1;
            continue;
        }
        let prog = program_name(&words[idx]);
        if !EXEC_WRAPPERS.contains(&prog.as_str()) {
            return Some((prog, words[idx + 1..].to_vec()));
        }
        idx += 1;
        match prog.as_str() {
            "env" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(w, "-u" | "-C" | "-P" | "-a" | "--unset" | "--chdir") {
                        idx += 2;
                        continue;
                    }
                    if w == "-S" || w == "--split-string" {
                        if let Some(split_arg) = words.get(idx + 1).cloned() {
                            let mut expanded = split_words(&split_arg);
                            expanded.extend_from_slice(&words[idx + 2..]);
                            words = expanded;
                            idx = 0;
                        } else {
                            idx += 1;
                        }
                        break;
                    }
                    if let Some(val) = w
                        .strip_prefix("-S")
                        .filter(|v| !v.is_empty())
                        .or_else(|| w.strip_prefix("--split-string="))
                    {
                        let mut expanded = split_words(val);
                        expanded.extend_from_slice(&words[idx + 1..]);
                        words = expanded;
                        idx = 0;
                        break;
                    }
                    if w.starts_with('-') || is_env_assignment(w) {
                        idx += 1;
                        continue;
                    }
                    break;
                }
            }
            "command" | "builtin" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "exec" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if w == "-a" {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "nice" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if w == "-n" || w == "--adjustment" {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "ionice" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(
                        w,
                        "-c" | "-n" | "-p" | "-P" | "-u" | "--class" | "--classdata"
                    ) {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "nohup" | "setsid" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "time" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(w, "-f" | "-o") {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "timeout" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(w, "-k" | "-s" | "--kill-after" | "--signal") {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
                // Skip the mandatory duration argument after timeout options.
                if idx < words.len() {
                    idx += 1;
                }
            }
            "stdbuf" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(w, "-i" | "-o" | "-e") {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "sudo" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(
                        w,
                        "-u" | "-g"
                            | "-h"
                            | "-p"
                            | "-r"
                            | "-t"
                            | "-C"
                            | "-D"
                            | "-R"
                            | "-U"
                            | "-T"
                            | "--user"
                            | "--group"
                            | "--host"
                            | "--prompt"
                            | "--role"
                            | "--type"
                            | "--close-from"
                            | "--chdir"
                            | "--chroot"
                            | "--other-user"
                            | "--command-timeout"
                    ) {
                        idx += 2;
                    } else if (w.starts_with('-') && w != "-") || is_env_assignment(w) {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "doas" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(w, "-u" | "-C" | "-a") {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "xargs" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(
                        w,
                        "-a" | "-d"
                            | "-E"
                            | "-e"
                            | "-I"
                            | "-i"
                            | "-L"
                            | "-l"
                            | "-n"
                            | "-P"
                            | "-s"
                            | "--arg-file"
                            | "--delimiter"
                            | "--eof"
                            | "--replace"
                            | "--max-lines"
                            | "--max-args"
                            | "--max-procs"
                            | "--max-chars"
                    ) {
                        idx += 2;
                    } else if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "busybox" => {
                while idx < words.len() {
                    let w = words[idx].as_str();
                    if w == "--" {
                        idx += 1;
                        break;
                    }
                    if w.starts_with('-') && w != "-" {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The program's base name, lowercase, without `.exe`.
fn program_name(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    base.strip_suffix(".exe").unwrap_or(base).to_owned()
}

/// Git's global options that take the next token as their value and change nothing: dropped,
/// so the subcommand is the first word after `git`.
const GIT_VALUE_OPTIONS: &[&str] = &["-C", "--git-dir", "--work-tree", "--namespace"];

/// Git's global options that can make any subcommand run something else (an alias, another
/// `git` binary). A command with one is held as the form `git -c`.
const GIT_OVERRIDE_OPTIONS: &[&str] = &["-c", "--config-env", "--exec-path"];

/// Splits a command line on whitespace outside quotes and drops the quotes, as the shell tool
/// does before it runs the command.
fn split_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in command.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Whole tokens of a command line, lowercase, quotes removed, the first reduced to the
/// program's base name, and git's value-taking global options dropped.
fn command_tokens_from_words(program: &str, rest: &[String]) -> Vec<String> {
    let mut tokens = vec![program.to_owned()];
    let mut skip_value = false;
    for word in rest {
        if skip_value {
            skip_value = false;
        } else if program == "git"
            && GIT_VALUE_OPTIONS.contains(&word.as_str())
            && tokens.len() == 1
        {
            skip_value = true;
        } else if program == "git"
            && GIT_VALUE_OPTIONS
                .iter()
                .any(|o| word.strip_prefix(o).is_some_and(|v| v.starts_with('=')))
        {
            // `--git-dir=.git`: one token, nothing to skip.
        } else {
            tokens.push(word.to_ascii_lowercase());
        }
    }
    tokens
}

/// Whether `program` + `args` is `git` with an option that can redirect what any subcommand does.
fn git_overrides_words(program: &str, args: &[String]) -> bool {
    program == "git"
        && args.iter().any(|w| {
            GIT_OVERRIDE_OPTIONS
                .iter()
                .any(|o| w == o || w.strip_prefix(o).is_some_and(|v| v.starts_with('=')))
        })
}

/// Whether `tokens` run `form` (see `DESTRUCTIVE_FORMS` for how a form reads).
fn tokens_run_form(tokens: &[String], form: &str) -> bool {
    let mut form = form.split_whitespace();
    let Some(program) = form.next() else {
        return false;
    };
    let Some(rest) = tokens
        .split_first()
        .filter(|(t, _)| *t == program)
        .map(|(_, r)| r)
    else {
        return false;
    };
    let is_flag = |t: &str| t.starts_with('-') || t.starts_with('+');
    let mut words = rest.iter().filter(|t| !is_flag(t));
    form.all(|f| {
        if f == "+" {
            rest.iter().any(|t| t.starts_with('+'))
        } else if f.starts_with("--") {
            rest.iter().any(|t| t.split('=').next() == Some(f))
        } else if let Some(letter) = f.strip_prefix('-') {
            rest.iter()
                .any(|t| t.starts_with('-') && !t.starts_with("--") && t[1..].contains(letter))
        } else {
            words.next().is_some_and(|w| w == f)
        }
    })
}

fn find_form(tokens: &[String]) -> Option<&'static str> {
    DESTRUCTIVE_FORMS
        .iter()
        .copied()
        .find(|form| tokens_run_form(tokens, form))
}

const FIND_DESTRUCTIVE_FLAGS: &[(&str, &str)] = &[
    ("-exec", "find -exec"),
    ("-execdir", "find -execdir"),
    ("-ok", "find -ok"),
    ("-okdir", "find -okdir"),
    ("-delete", "find -delete"),
];

/// The destructive `find` flag `tokens` runs, if any.
fn find_destructive_flag(tokens: &[String]) -> Option<&'static str> {
    let (program, rest) = tokens.split_first()?;
    if program != "find" {
        return None;
    }
    FIND_DESTRUCTIVE_FLAGS
        .iter()
        .find(|(flag, _)| rest.iter().any(|t| t == flag))
        .map(|(_, label)| *label)
}

/// The destructive form `command` runs, if any; checks every shell-separated segment and,
/// inside a wrapper, any command it names.
fn destructive_marker(command: &str) -> Option<&'static str> {
    let mut segments = split_shell_segments(command).peekable();
    let first = segments.next()?;
    if segments.peek().is_some() {
        return std::iter::once(first)
            .chain(segments)
            .find_map(destructive_marker_segment);
    }
    destructive_marker_segment(first)
}

fn destructive_marker_segment(command: &str) -> Option<&'static str> {
    let (program, args) = effective_program(command)?;
    if git_overrides_words(&program, &args) {
        return Some("git -c");
    }
    let tokens = command_tokens_from_words(&program, &args);
    if let Some(flag) = find_destructive_flag(&tokens) {
        return Some(flag);
    }
    if let Some(form) = find_form(&tokens) {
        return Some(form);
    }
    if !WRAPPERS.contains(&program.as_str()) {
        return None;
    }
    // A quoted inner command is one word here; joining re-splits it on its own spaces.
    (0..args.len()).find_map(|start| destructive_marker(&args[start..].join(" ")))
}

/// Whether a granted `prefix` names the destructive `marker` itself, so that whoever wrote
/// the grant saw the risk.
fn prefix_names_marker(prefix: &str, marker: &str) -> bool {
    destructive_marker(prefix) == Some(marker)
}

/// Narrows a single `CapabilityGrant` for read-only mode (drops `ExecPrefix`, narrows
/// `WritePath` -> `ReadPath`, `McpServer` -> `McpServerQueries`, `ComputerUseControl` -> `Observe`).
pub(crate) fn narrow_grant_read_only(grant: CapabilityGrant) -> Option<CapabilityGrant> {
    match grant {
        CapabilityGrant::WritePath { path } => Some(CapabilityGrant::ReadPath { path }),
        CapabilityGrant::ExecPrefix { .. } | CapabilityGrant::ComputerActionOnce { .. } => None,
        CapabilityGrant::McpServer { name } => Some(CapabilityGrant::McpServerQueries { name }),
        CapabilityGrant::ComputerUseControl => Some(CapabilityGrant::ComputerUseObserve),
        other => Some(other),
    }
}

/// Whether `host` is `domain` itself or a `.domain` subdomain, ignoring ASCII case. An empty
/// domain matches nothing.
pub fn host_matches_domain(host: &str, domain: &str) -> bool {
    let host = host.trim().as_bytes();
    let domain = domain.trim().as_bytes();
    if domain.is_empty() || host.len() < domain.len() {
        return false;
    }
    if host.len() == domain.len() {
        return host.eq_ignore_ascii_case(domain);
    }
    let split = host.len() - domain.len();
    host[split - 1] == b'.' && host[split..].eq_ignore_ascii_case(domain)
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

fn normalize_write_pattern(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    let mut s = trimmed.as_str();
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('/') {
            s = rest;
        } else {
            break;
        }
    }
    s.to_owned()
}

/// Normalizes workspace-relative path components the way Windows resolves names (lowercase,
/// stripping alternate data stream suffixes `::$DATA` and trailing dots/spaces).
fn normalized_workspace_parts(workspace_root: &Path, resolved: &Path) -> Option<Vec<String>> {
    let rel = resolved.strip_prefix(workspace_root).ok()?;
    Some(
        rel.components()
            .filter_map(|c| match c {
                Component::Normal(seg) => {
                    let text = seg.to_string_lossy().to_ascii_lowercase();
                    let base = text.split(':').next().unwrap_or_default();
                    Some(base.trim_end_matches(['.', ' ']).to_owned())
                }
                _ => None,
            })
            .collect(),
    )
}

/// Returns `true` when `resolved` is the top-level `skills` directory inside `workspace_root`
/// (whose children, except `skills/drafts`, are host-protected active skills).
#[must_use]
pub fn is_skills_root_dir(workspace_root: &Path, resolved: &Path) -> bool {
    let Some(parts) = normalized_workspace_parts(workspace_root, resolved) else {
        return false;
    };
    matches!(parts.as_slice(), [first] if first == "skills")
}

/// Returns `true` when `resolved` (inside `workspace_root`) is a host-owned control path
/// (`.saydo`, `.git`, `saydo.json`, or active `skills/*` outside `skills/drafts/`).
#[must_use]
pub fn is_protected_workspace_path(workspace_root: &Path, resolved: &Path) -> bool {
    let Ok(rel) = resolved.strip_prefix(workspace_root) else {
        return false;
    };
    let Some(parts) = normalized_workspace_parts(workspace_root, resolved) else {
        return false;
    };
    match (
        parts.first().map(String::as_str),
        parts.get(1).map(String::as_str),
    ) {
        (Some(".saydo" | ".git"), _) => true,
        (Some("saydo.json"), None) => true,
        // The skill tool quarantines only the folder spelled exactly `drafts`, so any
        // other spelling of it is a skill in use.
        (Some("skills"), Some(_)) => rel
            .components()
            .nth(1)
            .is_none_or(|second| second.as_os_str() != "drafts"),
        _ => false,
    }
}

/// Matches a normalized POSIX workspace-relative `path` against a pattern supporting exact
/// names, directory prefixes (`src/` or `src`), `*` (within one path segment), and `**` (across
/// segments).
#[must_use]
pub fn write_glob_matches(pattern: &str, path: &str) -> bool {
    let fold = |s: &str| {
        let norm = normalize_write_pattern(s);
        if cfg!(windows) {
            norm.to_ascii_lowercase()
        } else {
            norm
        }
    };
    let pat = fold(pattern);
    let target = fold(path);
    if pat.is_empty() {
        return false;
    }
    if let Some(prefix) = pat.strip_suffix('/') {
        return target == prefix || target.starts_with(&format!("{prefix}/"));
    }
    if !pat.contains('*') && !pat.contains('?') {
        return target == pat || target.starts_with(&format!("{pat}/"));
    }
    let pat_segs: Vec<&str> = pat.split('/').collect();
    let path_segs: Vec<&str> = target.split('/').collect();
    match_segments(&pat_segs, &path_segs)
}

fn match_segments(pat: &[&str], path: &[&str]) -> bool {
    match (pat.first(), path.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            match_segments(&pat[1..], path) || (!path.is_empty() && match_segments(pat, &path[1..]))
        }
        (Some(p), Some(s)) => {
            match_wildcard(p.as_bytes(), s.as_bytes()) && match_segments(&pat[1..], &path[1..])
        }
        _ => false,
    }
}

fn match_wildcard(pat: &[u8], text: &[u8]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < text.len() {
        if pi < pat.len() && (pat[pi] == b'?' || pat[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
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
        fs::create_dir_all(dir.path().join(".saydo")).unwrap();
        fs::write(dir.path().join("saydo.json"), "{}").unwrap();
        let policy = SentinelPolicy::for_workspace(dir.path()).unwrap();

        for denied in [
            "saydo.json",
            "SAYDO.JSON",
            "saydo.json.",
            "saydo.json::$DATA",
            ".saydo/agents.json",
            ".saydo/ledger.jsonl",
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
        assert!(policy.authorize_write("src/saydo.json").is_ok());
        assert!(policy.authorize_write(".gitignore").is_ok());
        assert!(policy.authorize_read(".saydo/agents.json").is_ok());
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
            r"\\saydo-test.invalid\share\x",
            "//saydo-test.invalid/share/x",
            r"\\?\UNC\saydo-test.invalid\share\x",
            r"\\.\pipe\saydo-test",
            r"\\?\GLOBALROOT\Device\Mup\saydo-test.invalid\share\x",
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
        let write_err = ro.authorize_write("notes.md").unwrap_err();
        assert!(
            matches!(write_err, SentinelError::CapabilityDenied { ref reason, .. } if reason.contains("read-only")),
            "expected read-only denial for write, got: {write_err:?}"
        );
        assert!(matches!(
            ro.authorize_write("../../etc/passwd"),
            Err(SentinelError::PathEscape { .. })
        ));
        let exec_err = ro.authorize_exec("cargo test").unwrap_err();
        assert!(
            matches!(exec_err, SentinelError::CapabilityDenied { ref reason, .. } if reason.contains("read-only")),
            "expected read-only denial for exec, got: {exec_err:?}"
        );
        let mcp_err = ro.authorize_mcp("codegraph").unwrap_err();
        assert!(
            matches!(mcp_err, SentinelError::CapabilityDenied { ref reason, .. } if reason.contains("read-only")),
            "expected read-only denial for mcp, got: {mcp_err:?}"
        );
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
    fn a_destructive_form_needs_a_grant_that_names_it() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo".to_owned(),
        });
        for cmd in [
            "git push origin main",
            "git commit -m restore",
            "git stash list",
            "git checkout feature",
            "git push -u origin main",
            "git log --format=%H",
            "cargo clean",
        ] {
            assert!(policy.authorize_exec(cmd).is_ok(), "{cmd}");
        }
        for (cmd, what) in [
            ("git push origin main --force", "git push --force"),
            ("git push -fu origin main", "git push -f"),
            (
                "git push --force-with-lease=origin/main",
                "git push --force-with-lease",
            ),
            ("git push origin +main", "git push +"),
            ("git push origin --delete topic", "git push --delete"),
            ("git reset --hard HEAD~1", "git reset --hard"),
            ("git clean -fdx", "git clean"),
            ("git branch -D topic", "git branch -d"),
            ("git checkout -- src/lib.rs", "git checkout --"),
            ("git checkout .", "git checkout ."),
            ("git stash drop", "git stash drop"),
        ] {
            match policy.authorize_exec(cmd) {
                Err(SentinelError::NeedsConsent { what: w, command }) => {
                    assert_eq!((w.as_str(), command.as_str()), (what, cmd));
                }
                other => panic!("{cmd}: {other:?}"),
            }
        }

        // The exact form, once allowed, runs; the program's name alone still does not.
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git push --force".to_owned(),
        });
        assert!(
            policy
                .authorize_exec("git push --force origin main")
                .is_ok()
        );
        assert!(policy.authorize_exec("git reset --hard").is_err());

        // Allowing bare `rm` permits single-file removal, but recursive or forced forms are
        // still held for Allow once unless the prefix names those flags.
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "rm".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: r"C:\Windows\System32\taskkill.exe".to_owned(),
        });
        assert!(policy.authorize_exec("rm temp.txt").is_ok());
        assert!(matches!(
            policy.authorize_exec("rm -rf target"),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "rm -r -f"
        ));
        assert!(matches!(
            policy.authorize_exec("rm -r target"),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "rm -r"
        ));
        assert!(matches!(
            policy.authorize_exec("rm -f temp.txt"),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "rm -f"
        ));
        assert!(
            policy
                .authorize_exec(r"C:\Windows\System32\taskkill.exe /F /IM notepad.exe")
                .is_ok()
        );
        // Once the recursive-forced prefix itself is granted, it runs without asking.
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "rm -rf".to_owned(),
        });
        assert!(policy.authorize_exec("rm -rf target").is_ok());
        // No prefix allows the program at all: refused, not asked.
        assert!(matches!(
            policy.authorize_exec("Remove-Item -Recurse x"),
            Err(SentinelError::CapabilityDenied { .. })
        ));

        // Quotes and git's global options hide nothing; a config or exec-path override is a
        // form of its own, because an alias can make any subcommand destructive.
        for (cmd, what) in [
            (r#"git "push" --force"#, "git push --force"),
            ("git -C . reset --hard", "git reset --hard"),
            ("git --git-dir .git reset --hard", "git reset --hard"),
            ("git --work-tree=. clean -fdx", "git clean"),
            ("git -c core.editor=true push --force", "git -c"),
            ("git -c alias.z=clean z -fdx", "git -c"),
            ("git --config-env=user.name=X status", "git -c"),
            ("git --exec-path=/tmp/x status", "git -c"),
        ] {
            match policy.authorize_exec(cmd) {
                Err(SentinelError::NeedsConsent { what: w, .. }) => assert_eq!(w, what, "{cmd}"),
                other => panic!("{cmd}: {other:?}"),
            }
        }
        assert!(policy.authorize_exec("git -C . status").is_ok());
        assert!(policy.authorize_exec("git --git-dir=.git status").is_ok());
        // A quoted program path is read as the shell tool runs it.
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: r#""C:\Program Files\Git\cmd\git.exe""#.to_owned(),
        });
        assert!(
            policy
                .authorize_exec(r#""C:\Program Files\Git\cmd\git.exe" status"#)
                .is_ok()
        );
        assert!(matches!(
            policy.authorize_exec(r#""C:\Program Files\Git\cmd\git.exe" reset --hard"#),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "git reset --hard"
        ));

        // A shell given a command line is looked into, quotes removed.
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "powershell -Command".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "cmd /c".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "bash -c".to_owned(),
        });
        assert!(
            policy
                .authorize_exec("powershell -Command Get-ChildItem")
                .is_ok()
        );
        assert!(matches!(
            policy.authorize_exec(r#"powershell -Command "Remove-Item -Recurse out""#),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "remove-item -recurse"
        ));
        assert!(matches!(
            policy.authorize_exec("cmd /c del out.txt"),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "del"
        ));
        assert!(matches!(
            policy.authorize_exec(r#"bash -c "rm -rf x""#),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "rm -r -f"
        ));
        // Git's option handling and a wrapper inside a wrapper hold too.
        assert!(matches!(
            policy.authorize_exec(r#"bash -c "git -C . reset --hard""#),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "git reset --hard"
        ));
        assert!(matches!(
            policy.authorize_exec(r#"cmd /c powershell -Command "Remove-Item x""#),
            Err(SentinelError::NeedsConsent { what, .. }) if what == "remove-item"
        ));
        // The whole command, allowed once, names the form it runs.
        assert!(prefix_names_marker("cmd /c del out.txt", "del"));

        // Read-only turns have no exec grant at all, so they are refused, never asked.
        assert!(matches!(
            policy.read_only().authorize_exec("git push --force"),
            Err(SentinelError::CapabilityDenied { .. })
        ));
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

    #[test]
    fn find_exec_and_delete_flags_require_consent_while_read_only_find_passes() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "find".to_owned(),
        });

        // Plain read-only find commands pass under the broad prefix.
        assert!(policy.authorize_exec("find . -name '*.rs'").is_ok());
        assert!(
            policy
                .authorize_exec("find src -type f -maxdepth 2")
                .is_ok()
        );

        // Execution and delete flags (including quoted forms) trigger NeedsConsent.
        for (cmd, expected) in [
            ("find . -exec rm {} +", "find -exec"),
            ("find . -execdir echo {} +", "find -execdir"),
            ("find . -ok rm {} +", "find -ok"),
            ("find . -okdir echo {} +", "find -okdir"),
            ("find . -name '*.tmp' -delete", "find -delete"),
            (r#"find . "-exec" echo {} +"#, "find -exec"),
            (r#"find . '-execdir' echo {} +"#, "find -execdir"),
            (r#"find . "-ok" echo {} +"#, "find -ok"),
            (r#"find . '-okdir' echo {} +"#, "find -okdir"),
            (r#"find . '-delete'"#, "find -delete"),
        ] {
            assert!(
                matches!(
                    policy.authorize_exec(cmd),
                    Err(SentinelError::NeedsConsent { what, .. }) if what == expected
                ),
                "expected NeedsConsent({expected}) for `{cmd}`"
            );
        }
    }

    #[test]
    fn exec_denial_lists_allowed_prefixes() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        let err = policy.authorize_exec("cargo test").unwrap_err();
        assert!(
            err.to_string()
                .contains("no shell commands are currently allowlisted")
        );

        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "cargo --version".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git status".to_owned(),
        });
        assert_eq!(
            policy.exec_allowlist(),
            vec!["cargo --version", "git status"]
        );
        let err = policy.authorize_exec("cargo test --no-run").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("does not match any granted ExecPrefix"));
        assert!(msg.contains("`cargo --version`, `git status`"));
    }

    #[test]
    fn hard_block_destructive_shell_blocks_even_explicitly_allowlisted_prefixes() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path())
            .unwrap()
            .with_hard_block_destructive_shell(true);
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git push --force".to_owned(),
        });
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "rm -rf".to_owned(),
        });

        // Safe allowlisted command still succeeds.
        assert!(policy.authorize_exec("git status").is_ok());

        // Destructive commands are hard-blocked (CapabilityDenied, not NeedsConsent),
        // even when an ExecPrefix explicitly names the destructive form.
        for cmd in [
            "git push --force origin main",
            "git reset --hard HEAD~1",
            "rm -rf ./tmp",
        ] {
            assert!(
                matches!(
                    policy.authorize_exec(cmd),
                    Err(SentinelError::CapabilityDenied { ref action, ref reason })
                        if action == "shell.exec" && reason.contains("hard-blocked")
                ),
                "expected CapabilityDenied hard-block for `{cmd}`"
            );
        }

        // Turning the opt-in off restores the default behavior.
        policy.set_hard_block_destructive_shell(false);
        assert!(
            policy
                .authorize_exec("git push --force origin main")
                .is_ok()
        );
    }

    #[test]
    fn restrict_write_paths_enforces_per_agent_file_ownership() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path()).unwrap();
        policy.restrict_write_paths(vec![
            "/src/**".to_owned(),
            "./index.html".to_owned(),
            "docs/".to_owned(),
        ]);

        // Allowed paths succeed.
        assert!(policy.authorize_write("src/game.js").is_ok());
        assert!(policy.authorize_write("src/nested/render.js").is_ok());
        assert!(policy.authorize_write("index.html").is_ok());
        assert!(policy.authorize_write("docs/notes.md").is_ok());

        // Peer-owned files are denied with an explanatory error.
        for blocked in ["game.test.js", "style.css", "src-other/app.js"] {
            let err = policy.authorize_write(blocked).unwrap_err();
            assert!(
                matches!(err, SentinelError::CapabilityDenied { ref action, ref reason }
                    if action == "fs.write" && reason.contains("allowed write paths")),
                "expected CapabilityDenied for `{blocked}`, got {err:?}"
            );
        }
    }

    #[test]
    fn exec_allowlist_and_destructive_block_reject_newline_cr_nul_and_single_ampersand() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path())
            .unwrap()
            .with_hard_block_destructive_shell(true);
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git status".to_owned(),
        });

        // Plain allowlisted command still succeeds.
        assert!(policy.authorize_exec("git status").is_ok());

        // Bypass attempts via \n, \r\n, \0, single &, and combinations must be rejected.
        for bypass in [
            "git status\nrm -rf src",
            "git status\r\nrm -rf src",
            "git status\0rm -rf src",
            "git status & rm -rf src",
            "git status\rrm -rf src",
            "git status & echo hi\nrm -rf src",
            "git status\0",
        ] {
            assert!(
                matches!(
                    policy.authorize_exec(bypass),
                    Err(SentinelError::CapabilityDenied { ref action, .. }) if action == "shell.exec"
                ),
                "expected CapabilityDenied for bypass `{bypass:?}`"
            );
            assert!(
                !command_has_prefix(bypass, "git status"),
                "command_has_prefix must reject metacharacter bypass `{bypass:?}`"
            );
        }

        // destructive_marker also inspects every separated segment, not just the first program token.
        assert_eq!(
            destructive_marker("git status\nrm -rf src"),
            Some("rm -r -f")
        );
        assert_eq!(
            destructive_marker("git status & rm -rf src"),
            Some("rm -r -f")
        );
        assert_eq!(
            destructive_marker("sh -c \"git status\nrm -rf src\""),
            Some("rm -r -f")
        );
    }

    #[test]
    fn exec_wrappers_cannot_bypass_destructive_block() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path())
            .unwrap()
            .with_hard_block_destructive_shell(true);
        policy.set_allow_non_destructive_exec(true);

        for wrapped in [
            "env rm -rf src",
            "/usr/bin/env -i rm -rf src",
            "FOO=1 rm -rf src",
            "nice -n 5 rm -rf src",
            "timeout 5 rm -rf src",
            "command rm -rf src",
            "sudo rm -rf src",
            "busybox rm -rf src",
            "env -S \"rm -rf src\"",
            "env -u PATH FOO=1 ionice -c 3 nohup stdbuf -o0 setsid doas xargs rm -rf src",
        ] {
            assert!(
                matches!(
                    policy.authorize_exec(wrapped),
                    Err(SentinelError::CapabilityDenied { ref action, ref reason })
                        if action == "shell.exec" && reason.contains("hard-blocked")
                ),
                "expected hard-block CapabilityDenied for `{wrapped}`"
            );
            assert!(
                destructive_marker(wrapped).is_some(),
                "expected destructive_marker for `{wrapped}`"
            );
        }

        // Bare `env` and wrapped non-destructive commands remain allowed.
        assert_eq!(effective_program("env"), None);
        assert_eq!(destructive_marker("env"), None);
        assert!(policy.authorize_exec("env").is_ok());

        let git_status = effective_program("env FOO=1 git status").unwrap();
        assert_eq!(git_status.0, "git");
        assert_eq!(destructive_marker("env FOO=1 git status"), None);
        assert!(policy.authorize_exec("env FOO=1 git status").is_ok());

        // Strict allowlist still rejects arbitrary env overrides on a `git status`-only grant.
        policy.set_allow_non_destructive_exec(false);
        policy.add_grant(CapabilityGrant::ExecPrefix {
            prefix: "git status".to_owned(),
        });
        assert!(policy.authorize_exec("git status").is_ok());
        assert!(policy.authorize_exec("env rm -rf src").is_err());
    }

    #[test]
    fn metacharacters_reject_parens_control_chars_and_unicode_separators() {
        let dir = tempdir().unwrap();
        let mut policy = SentinelPolicy::for_workspace(dir.path())
            .unwrap()
            .with_hard_block_destructive_shell(true);
        for prefix in ["git status", "git log", "ls", "echo"] {
            policy.add_grant(CapabilityGrant::ExecPrefix {
                prefix: prefix.to_owned(),
            });
        }

        // Plain allowlisted ASCII commands remain allowed.
        for allowed in [
            "git status",
            "git log --oneline -5",
            "ls -la",
            "echo 'café'",
        ] {
            assert!(
                policy.authorize_exec(allowed).is_ok(),
                "expected `{allowed}` to remain allowed"
            );
            assert!(
                !contains_shell_metacharacters(allowed),
                "expected no metacharacters in `{allowed}`"
            );
        }

        // Parentheses, vertical tab, form feed, Unicode line breaks/controls, and unquoted non-ASCII are rejected.
        for bypass in [
            "git status (rm -rf src)",
            "git status\x0brm -rf src",
            "git status\x0crm -rf src",
            "git status\u{2028}rm -rf src",
            "git status\u{2029}rm -rf src",
            "git status\u{0085}rm -rf src",
            "git status\u{00a0}rm -rf src",
            "echo café",
            "echo 'a\u{2028}b'",
        ] {
            assert!(
                matches!(
                    policy.authorize_exec(bypass),
                    Err(SentinelError::CapabilityDenied { ref action, .. }) if action == "shell.exec"
                ),
                "expected CapabilityDenied for bypass `{bypass:?}`"
            );
            assert!(
                contains_shell_metacharacters(bypass),
                "expected contains_shell_metacharacters to reject `{bypass:?}`"
            );
        }

        // Leading/trailing control or Unicode separators are not hidden by trim().
        assert!(policy.authorize_exec("\u{2028}git status").is_err());
        assert!(policy.authorize_exec("git status\x0c").is_err());

        // split_shell_segments also isolates destructive segments separated by parens/Unicode breaks.
        assert_eq!(
            destructive_marker("git status (rm -rf src)"),
            Some("rm -r -f")
        );
        assert_eq!(
            destructive_marker("git status\u{2028}rm -rf src"),
            Some("rm -r -f")
        );

        // Exhaustively confirm our compact non-ASCII UTF-8 matcher matches std Unicode tables.
        let mut buf = [0u8; 4];
        for ch in '\u{0080}'..=char::MAX {
            let encoded = ch.encode_utf8(&mut buf);
            let (is_sep, step) = is_non_ascii_sep_utf8(encoded.as_bytes(), 0);
            assert_eq!(step, encoded.len(), "step mismatch for U+{:04X}", ch as u32);
            assert_eq!(
                is_sep,
                ch.is_whitespace() || ch.is_control(),
                "mismatch for U+{:04X}",
                ch as u32
            );
        }
    }
}
