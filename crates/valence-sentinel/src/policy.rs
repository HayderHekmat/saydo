use crate::error::SentinelError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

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
    /// Permission to resolve a named `{{SECRET:<handle>}}` at specific tool/target boundaries.
    SecretAccess {
        handle: String,
        allowed_tools: Vec<String>,
        allowed_targets: Vec<String>,
    },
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

    /// Resolves `candidate` relative to `workspace_root`, rejecting `..` escapes and unauthorized roots.
    pub fn authorize_read(&self, candidate: impl AsRef<Path>) -> Result<PathBuf, SentinelError> {
        let resolved = self.resolve_candidate(candidate.as_ref())?;
        let permitted = self.grants.iter().any(|g| match g {
            CapabilityGrant::ReadPath { path } | CapabilityGrant::WritePath { path } => {
                canonicalize_or_normalize(path)
                    .map(|allowed| resolved.starts_with(&allowed))
                    .unwrap_or(false)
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
            CapabilityGrant::WritePath { path } => canonicalize_or_normalize(path)
                .map(|allowed| resolved.starts_with(&allowed))
                .unwrap_or(false),
            _ => false,
        });

        if !permitted {
            return Err(SentinelError::PathEscape {
                path: candidate.as_ref().display().to_string(),
                reason: "path is outside all granted WritePath roots".to_owned(),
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
            CapabilityGrant::ExecPrefix { prefix } => {
                let p = prefix.trim();
                !p.is_empty()
                    && (trimmed == p
                        || trimmed
                            .strip_prefix(p)
                            .is_some_and(|rest| rest.starts_with(char::is_whitespace)))
            }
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
            CapabilityGrant::HttpDomain { domain } => {
                let d = domain.trim().to_ascii_lowercase();
                normalized == d || normalized.ends_with(&format!(".{d}"))
            }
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

    fn resolve_candidate(&self, raw: &Path) -> Result<PathBuf, SentinelError> {
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            self.workspace_root.join(raw)
        };
        let resolved = canonicalize_or_normalize(&joined)?;
        if !resolved.starts_with(&self.workspace_root)
            && !self.grants.iter().any(|g| match g {
                CapabilityGrant::ReadPath { path } | CapabilityGrant::WritePath { path } => {
                    canonicalize_or_normalize(path)
                        .map(|allowed| resolved.starts_with(&allowed))
                        .unwrap_or(false)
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

/// Canonicalizes an existing path or canonicalizes the deepest existing ancestor
/// and cleanly normalizes remaining relative segments without permitting `..` escapes.
fn canonicalize_or_normalize(path: &Path) -> Result<PathBuf, SentinelError> {
    if path.exists() {
        return fs::canonicalize(path).map_err(SentinelError::Io);
    }

    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = path.to_path_buf();
    while !cursor.exists() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        suffix.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent.to_path_buf();
    }

    let base = if cursor.exists() {
        fs::canonicalize(&cursor)?
    } else {
        cursor
    };

    let mut normalized = base;
    for part in suffix.into_iter().rev() {
        let part_path = Path::new(&part);
        for comp in part_path.components() {
            match comp {
                Component::Normal(seg) => normalized.push(seg),
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(SentinelError::PathEscape {
                        path: path.display().to_string(),
                        reason:
                            "parent directory traversal (`..`) into non-existent path is forbidden"
                                .to_owned(),
                    });
                }
                Component::RootDir | Component::Prefix(_) => {}
            }
        }
    }
    Ok(normalized)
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
}
