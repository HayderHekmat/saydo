use crate::error::SentinelError;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone)]
struct SecretEntry {
    value: String,
    allowed_tools: Vec<String>,
    allowed_targets: Vec<String>,
}

impl fmt::Debug for SecretEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretEntry")
            .field("value", &"[REDACTED]")
            .field("allowed_tools", &self.allowed_tools)
            .field("allowed_targets", &self.allowed_targets)
            .finish()
    }
}

/// Host-side credential store mediating `{{SECRET:<handle>}}` surrogates.
/// Raw secret values are never printed in `Debug` output or returned to LLM prompts.
#[derive(Default, Clone)]
pub struct SecretVault {
    entries: BTreeMap<String, SecretEntry>,
}

impl fmt::Debug for SecretVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretVault")
            .field("handles", &self.entries.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl SecretVault {
    /// Creates an empty host-side vault.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a secret under `handle`, restricted to `allowed_tools` and `allowed_targets`.
    /// Empty `allowed_targets` denies all target resolution (fail-closed).
    pub fn register(
        &mut self,
        handle: impl Into<String>,
        value: impl Into<String>,
        allowed_tools: Vec<String>,
        allowed_targets: Vec<String>,
    ) {
        self.entries.insert(
            handle.into(),
            SecretEntry {
                value: value.into(),
                allowed_tools,
                allowed_targets,
            },
        );
    }

    /// Resolves every `{{SECRET:<handle>}}` placeholder in `input` strictly if `(tool, target)` is authorized.
    pub fn resolve_placeholders(
        &self,
        tool: &str,
        target: &str,
        input: &str,
    ) -> Result<String, SentinelError> {
        let mut result = String::with_capacity(input.len());
        let mut cursor = input;

        while let Some(start) = cursor.find("{{SECRET:") {
            result.push_str(&cursor[..start]);
            let after_prefix = &cursor[start + "{{SECRET:".len()..];
            let Some(end) = after_prefix.find("}}") else {
                return Err(SentinelError::SecretDenied {
                    handle: "<malformed>".to_owned(),
                    reason: "unclosed surrogate secret placeholder".to_owned(),
                });
            };
            let handle = &after_prefix[..end];
            let entry = self
                .entries
                .get(handle)
                .ok_or_else(|| SentinelError::SecretDenied {
                    handle: handle.to_owned(),
                    reason: "unknown surrogate handle".to_owned(),
                })?;

            if !entry.allowed_tools.iter().any(|t| t == tool) {
                return Err(SentinelError::SecretDenied {
                    handle: handle.to_owned(),
                    reason: format!("tool `{tool}` is not authorized for this secret"),
                });
            }

            if !entry
                .allowed_targets
                .iter()
                .any(|allowed| target.contains(allowed))
            {
                return Err(SentinelError::SecretDenied {
                    handle: handle.to_owned(),
                    reason: format!("target `{target}` is not authorized for this secret"),
                });
            }

            result.push_str(&entry.value);
            cursor = &after_prefix[end + "}}".len()..];
        }
        result.push_str(cursor);
        Ok(result)
    }

    /// Scrubs every registered non-empty secret value from `observation`, replacing with `[REDACTED:<handle>]`.
    #[must_use]
    pub fn scrub(&self, observation: &str) -> String {
        let mut sanitized = observation.to_owned();
        for (handle, entry) in &self.entries {
            if !entry.value.is_empty() && sanitized.contains(&entry.value) {
                sanitized = sanitized.replace(&entry.value, &format!("[REDACTED:{handle}]"));
            }
        }
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_resolves_authorized_targets_and_scrubs_outputs() {
        let mut vault = SecretVault::new();
        vault.register(
            "api_token",
            "sk-super-secret-999",
            vec!["shell".to_owned()],
            vec!["api.example.com".to_owned()],
        );

        let resolved = vault
            .resolve_placeholders(
                "shell",
                "curl -H Auth:{{SECRET:api_token}} https://api.example.com",
                "curl -H Auth:{{SECRET:api_token}} https://api.example.com",
            )
            .unwrap();
        assert!(resolved.contains("sk-super-secret-999"));

        // Unauthorized target is blocked
        let denied = vault
            .resolve_placeholders(
                "shell",
                "echo {{SECRET:api_token}}",
                "echo {{SECRET:api_token}}",
            )
            .unwrap_err();
        assert!(matches!(denied, SentinelError::SecretDenied { .. }));

        // Bidirectional scrub eliminates any leaked secret value
        let scrubbed = vault.scrub("leaked token: sk-super-secret-999 in logs");
        assert!(!scrubbed.contains("sk-super-secret-999"));
        assert!(scrubbed.contains("[REDACTED:api_token]"));
    }
}
