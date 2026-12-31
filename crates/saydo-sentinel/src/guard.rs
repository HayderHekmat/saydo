use crate::error::SentinelError;
use crate::policy::{CapabilityGrant, SentinelPolicy};
use crate::vault::SecretVault;
use std::path::{Path, PathBuf};

/// Deep host-side Sentinel mediating capabilities, path jailing, surrogate secret resolution,
/// and observation scrubbing behind one small interface.
#[derive(Debug, Clone)]
pub struct Sentinel {
    policy: SentinelPolicy,
    vault: SecretVault,
}

impl Sentinel {
    /// Creates a `Sentinel` governing a jailed workspace policy and host-side `SecretVault`.
    #[must_use]
    pub fn new(policy: SentinelPolicy, vault: SecretVault) -> Self {
        Self { policy, vault }
    }

    /// Creates a default workspace-jailed `Sentinel`, loading workspace `.env*` and
    /// secret-named process environment variables into the vault as scrub-only secrets.
    pub fn for_workspace(workspace_root: impl AsRef<Path>) -> Result<Self, SentinelError> {
        let policy = SentinelPolicy::for_workspace(workspace_root)?;
        let mut vault = SecretVault::new();
        vault.load_dotenv_secrets(policy.workspace_root());
        vault.load_process_env_secrets();
        Ok(Self { policy, vault })
    }

    /// Reloads workspace `.env*` files and secret-named process env vars into the vault's
    /// scrub-only list so newly written `.env` secrets are redacted from ledgers and outputs.
    pub fn refresh_env_secrets(&mut self) {
        self.vault.load_dotenv_secrets(self.policy.workspace_root());
        self.vault.load_process_env_secrets();
    }

    /// Exposes the canonicalized workspace root.
    #[must_use]
    pub fn workspace_root(&self) -> &Path {
        self.policy.workspace_root()
    }

    /// Exposes the underlying `SentinelPolicy` for unified pre-tool gating.
    #[must_use]
    pub fn policy(&self) -> &SentinelPolicy {
        &self.policy
    }

    /// Exposes the underlying `SecretVault` for taint/DLP checks (never returns raw secret values).
    #[must_use]
    pub fn vault(&self) -> &SecretVault {
        &self.vault
    }

    /// Adds a capability grant dynamically (e.g., during Cell initialization).
    pub fn grant(&mut self, grant: CapabilityGrant) {
        self.policy.add_grant(grant);
    }

    /// Restricts filesystem writes to the given workspace-relative paths or glob patterns.
    pub fn restrict_write_paths(&mut self, patterns: Vec<String>) {
        self.policy.restrict_write_paths(patterns);
    }

    /// Returns the normalized workspace-relative write-path glob restrictions, if any.
    /// Empty means any non-protected file in the workspace may be written.
    #[must_use]
    pub fn allowed_write_globs(&self) -> &[String] {
        self.policy.allowed_write_globs()
    }

    /// Enables or disables the opt-in hard block for destructive shell commands even under
    /// allowlisted prefixes.
    pub fn set_hard_block_destructive_shell(&mut self, enabled: bool) {
        self.policy.set_hard_block_destructive_shell(enabled);
    }

    /// Returns whether destructive shell commands are hard-blocked even under allowlisted prefixes.
    #[must_use]
    pub fn hard_block_destructive_shell(&self) -> bool {
        self.policy.hard_block_destructive_shell()
    }

    /// Derives an advise-only `Sentinel` (no writes, no exec) sharing the same secret vault.
    #[must_use]
    pub fn read_only(&self) -> Self {
        Self {
            policy: self.policy.read_only(),
            vault: self.vault.clone(),
        }
    }

    /// True for a `Sentinel` derived with `read_only()` (plan mode, advisors).
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.policy.is_read_only()
    }

    /// Returns all currently allowlisted shell command prefixes (`ExecPrefix` grants).
    #[must_use]
    pub fn exec_allowlist(&self) -> Vec<&str> {
        self.policy.exec_allowlist()
    }

    /// Authorizes a call to an operator-configured MCP server.
    pub fn authorize_mcp(&self, server: &str) -> Result<(), SentinelError> {
        self.policy.authorize_mcp(server)
    }

    /// Authorizes read-only use of an operator-configured MCP server.
    pub fn authorize_mcp_queries(&self, server: &str) -> Result<(), SentinelError> {
        self.policy.authorize_mcp_queries(server)
    }

    /// Registers a secret into the host-side vault.
    pub fn register_secret(
        &mut self,
        handle: impl Into<String>,
        value: impl Into<String>,
        allowed_tools: Vec<String>,
        allowed_targets: Vec<String>,
    ) {
        self.vault
            .register(handle, value, allowed_tools, allowed_targets);
    }

    /// Authorizes a filesystem read or list within policy bounds and returns the canonicalized path.
    pub fn authorize_path_read(&self, path: impl AsRef<Path>) -> Result<PathBuf, SentinelError> {
        self.policy.authorize_read(path)
    }

    /// Authorizes a filesystem write within policy bounds and returns the canonicalized path.
    pub fn authorize_path_write(&self, path: impl AsRef<Path>) -> Result<PathBuf, SentinelError> {
        self.policy.authorize_write(path)
    }

    /// Authorizes read-only desktop observation (`screenshot`, `windows`, etc.).
    pub fn authorize_computer_observe(&self) -> Result<(), SentinelError> {
        self.policy.authorize_computer_observe()
    }

    /// Authorizes active desktop mouse/keyboard input (`click`, `type_text`, `hotkey`, etc.).
    pub fn authorize_computer_control(&self) -> Result<(), SentinelError> {
        self.policy.authorize_computer_control()
    }

    /// Evaluates a concrete desktop control action against sensitive-app deny lists, optional
    /// single-app confinement, and deterministic risk holds (`NeedsConsent`).
    pub fn authorize_desktop_action(
        &self,
        ctx: &crate::desktop_guard::DesktopActionContext,
    ) -> Result<(), SentinelError> {
        self.policy.authorize_desktop_action(ctx)
    }

    /// Authorizes shell command execution and resolves any authorized `{{SECRET:...}}` surrogates.
    pub fn authorize_and_resolve_exec(&self, command: &str) -> Result<String, SentinelError> {
        self.policy.authorize_exec(command)?;
        self.vault.resolve_placeholders("shell", command, command)
    }

    /// Authorizes outbound HTTP request to `host` and resolves any authorized `{{SECRET:...}}` surrogates.
    pub fn authorize_http_with_payload(
        &self,
        host: &str,
        payload: &str,
    ) -> Result<String, SentinelError> {
        self.policy.authorize_http(host)?;
        self.vault.resolve_placeholders("http", host, payload)
    }

    /// Scrubs all registered secret values from any tool output or error string before it reaches context or logs.
    #[must_use]
    pub fn scrub_observation(&self, observation: &str) -> String {
        self.vault.scrub(observation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn sentinel_combines_exec_policy_secret_resolution_and_scrubbing() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ExecPrefix {
            prefix: "gh api".to_owned(),
        });
        sentinel.register_secret(
            "gh_token",
            "ghp_real_secret_value",
            vec!["shell".to_owned()],
            vec!["gh api".to_owned()],
        );

        let cmd = sentinel
            .authorize_and_resolve_exec("gh api user --header {{SECRET:gh_token}}")
            .unwrap();
        assert!(cmd.contains("ghp_real_secret_value"));

        let cleaned = sentinel.scrub_observation("Header echoed: ghp_real_secret_value");
        assert!(!cleaned.contains("ghp_real_secret_value"));
        assert!(cleaned.contains("[REDACTED:gh_token]"));
    }
}
