use crate::error::SentinelError;
use crate::policy::{command_has_prefix, host_matches_domain};
use std::collections::BTreeMap;
use std::fmt;
use std::hint::black_box;

/// Owned secret string whose backing bytes are explicitly overwritten with zeroes on drop
/// (zero-unsafe equivalent of `zeroize::Zeroizing<String>`).
#[derive(Clone)]
pub(crate) struct SecretBytes(Vec<u8>);

impl SecretBytes {
    #[must_use]
    pub(crate) fn new(value: String) -> Self {
        Self(value.into_bytes())
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        // Constructed exclusively from valid UTF-8 `String`s.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Overwrites every byte in the buffer with zero and prevents dead-store elimination.
    pub(crate) fn wipe(&mut self) {
        self.0.fill(0);
        black_box(&self.0);
        self.0.clear();
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone)]
struct SecretEntry {
    value: SecretBytes,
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
    /// Empty `allowed_targets` denies all target resolution (fail-closed), and so does an empty
    /// entry. For the `shell` tool a target is a command prefix (whole leading tokens, like
    /// `ExecPrefix`); for every other tool it is a host (exact or `.suffix`, like `HttpDomain`).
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
                value: SecretBytes::new(value.into()),
                allowed_tools,
                allowed_targets,
            },
        );
    }

    /// Wipes every stored secret buffer in memory and empties the vault.
    pub fn clear(&mut self) {
        self.entries.clear();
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

            if !target_is_authorized(tool, target, &entry.allowed_tools, &entry.allowed_targets) {
                return Err(SentinelError::SecretDenied {
                    handle: handle.to_owned(),
                    reason: format!(
                        "tool `{tool}` or target `{target}` is not authorized for this secret"
                    ),
                });
            }

            result.push_str(entry.value.as_str());
            cursor = &after_prefix[end + "}}".len()..];
        }
        result.push_str(cursor);
        Ok(result)
    }

    /// Returns `true` if `text` contains any registered vault secret or built-in secret pattern.
    #[must_use]
    pub fn contains_secret(&self, text: &str) -> bool {
        self.scrub(text) != text
    }

    /// Scrubs every registered non-empty secret value from `observation`, replacing with `[REDACTED:<handle>]`.
    #[must_use]
    pub fn scrub(&self, observation: &str) -> String {
        let mut sanitized = observation.to_owned();
        // Longest first: a secret that is a prefix of another must not eat the longer one's head.
        let mut entries: Vec<_> = self.entries.iter().collect();
        entries.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.value.len()));
        for (handle, entry) in entries {
            let secret = entry.value.as_str();
            if !secret.is_empty() && sanitized.contains(secret) {
                sanitized = sanitized.replace(secret, &format!("[REDACTED:{handle}]"));
            }
        }
        redact_builtin_secrets(&sanitized)
    }
}

/// Built-in credential prefix detectors: `(prefix, min_suffix_len, rule_name, description)`.
pub const BUILTIN_SECRET_RULES: &[(&str, usize, &str, &str)] = &[
    ("sk-ant-api", 20, "anthropic_api_key", "Anthropic API key"),
    ("sk-proj-", 20, "openai_api_key", "OpenAI project API key"),
    ("sk_live_", 16, "stripe_live_key", "Stripe live secret key"),
    (
        "rk_live_",
        16,
        "stripe_restricted_key",
        "Stripe restricted live key",
    ),
    ("ghp_", 20, "github_pat", "GitHub personal access token"),
    ("gho_", 20, "github_oauth", "GitHub OAuth token"),
    ("ghs_", 20, "github_server_token", "GitHub server token"),
    (
        "github_pat_",
        24,
        "github_fine_grained_pat",
        "GitHub fine-grained PAT",
    ),
    ("AIza", 35, "google_api_key", "Google API key"),
    ("xoxb-", 20, "slack_bot_token", "Slack bot token"),
    ("xoxp-", 20, "slack_user_token", "Slack user token"),
    ("hf_", 24, "huggingface_token", "Hugging Face access token"),
];

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn has_token_with_prefix(text: &str, prefix: &str, min_suffix_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text[offset..].find(prefix) {
        let abs = offset + pos;
        let boundary_ok = abs == 0 || !is_token_char(bytes[abs - 1]);
        let suffix_start = abs + prefix.len();
        let suffix_len = bytes[suffix_start..]
            .iter()
            .take_while(|&&b| is_token_char(b))
            .count();
        if boundary_ok && suffix_len >= min_suffix_len {
            return true;
        }
        offset = suffix_start;
    }
    false
}

fn has_aws_access_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text[offset..].find("AKIA") {
        let abs = offset + pos;
        let start_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let end = abs + 20;
        if start_ok
            && end <= bytes.len()
            && bytes[abs + 4..end]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (end == bytes.len() || !bytes[end].is_ascii_alphanumeric())
        {
            return true;
        }
        offset = abs + 4;
    }
    false
}

/// Scans `text` for built-in secret patterns, returning `(rule, detail)` pairs without raw values.
#[must_use]
pub fn scan_builtin_secret_patterns(text: &str) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
        out.push((
            "private_key_pem",
            "PEM private key header detected in outbound payload",
        ));
    }
    for &(prefix, min_suffix, rule, desc) in BUILTIN_SECRET_RULES {
        if has_token_with_prefix(text, prefix, min_suffix) {
            out.push((rule, desc));
        }
    }
    if has_aws_access_key(text) {
        out.push((
            "aws_access_key_id",
            "AWS Access Key ID pattern detected in outbound payload",
        ));
    }
    out
}

/// Redacts common unregistered credential formats (PEM keys, provider API tokens, AWS keys).
fn redact_builtin_secrets(input: &str) -> String {
    let mut out = input.to_owned();

    // Redact PEM private key blocks.
    while let Some(start) = out.find("-----BEGIN ") {
        let Some(header_end) = out[start..].find("PRIVATE KEY-----") else {
            break;
        };
        let body_start = start + header_end + "PRIVATE KEY-----".len();
        let end = out[body_start..]
            .find("-----END ")
            .and_then(|rel| {
                let tail = body_start + rel;
                out[tail..]
                    .find("-----")
                    .and_then(|_| out[tail + 9..].find("-----").map(|e| tail + 9 + e + 5))
            })
            .unwrap_or(out.len());
        out.replace_range(start..end, "[REDACTED:private_key_pem]");
    }

    for &(prefix, min_suffix, rule, _) in BUILTIN_SECRET_RULES {
        let replacement = format!("[REDACTED:{rule}]");
        let mut cursor = 0;
        while let Some(rel) = out[cursor..].find(prefix) {
            let abs = cursor + rel;
            let bytes = out.as_bytes();
            let boundary_ok = abs == 0 || !is_token_char(bytes[abs - 1]);
            let suffix_start = abs + prefix.len();
            let suffix_len = bytes[suffix_start..]
                .iter()
                .take_while(|&&b| is_token_char(b))
                .count();
            if boundary_ok && suffix_len >= min_suffix {
                let end = suffix_start + suffix_len;
                out.replace_range(abs..end, &replacement);
                cursor = abs + replacement.len();
            } else {
                cursor = suffix_start;
            }
        }
    }

    // AWS Access Key ID: AKIA followed by 16 uppercase alphanumerics.
    let mut cursor = 0;
    while let Some(rel) = out[cursor..].find("AKIA") {
        let abs = cursor + rel;
        let bytes = out.as_bytes();
        let start_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let end = abs + 20;
        if start_ok
            && end <= bytes.len()
            && bytes[abs + 4..end]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (end == bytes.len() || !bytes[end].is_ascii_alphanumeric())
        {
            const REPL: &str = "[REDACTED:aws_access_key_id]";
            out.replace_range(abs..end, REPL);
            cursor = abs + REPL.len();
        } else {
            cursor = abs + 4;
        }
    }

    out
}

/// Fail-closed authorization check for a secret's `(allowed_tools, allowed_targets)` policy.
/// Empty `allowed_tools` or `allowed_targets` always denies access.
pub(crate) fn target_is_authorized(
    tool: &str,
    target: &str,
    allowed_tools: &[String],
    allowed_targets: &[String],
) -> bool {
    if !allowed_tools.iter().any(|t| t == tool) {
        return false;
    }
    allowed_targets.iter().any(|allowed| {
        if tool == "shell" {
            command_has_prefix(target, allowed)
        } else {
            host_matches_domain(target, allowed)
        }
    })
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
            vec!["curl -H".to_owned()],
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

    #[test]
    fn secret_targets_match_command_prefix_or_host_not_substring() {
        let mut vault = SecretVault::new();
        vault.register(
            "tok",
            "s3cret",
            vec!["shell".to_owned(), "http".to_owned()],
            vec![
                String::new(),
                "gh api".to_owned(),
                "api.example.com".to_owned(),
            ],
        );
        let resolve = |tool: &str, target: &str| {
            vault
                .resolve_placeholders(tool, target, "{{SECRET:tok}}")
                .is_ok()
        };

        assert!(resolve("shell", "gh api user"));
        assert!(!resolve("shell", "gh apix user"));
        assert!(!resolve("shell", "echo gh api"));
        assert!(resolve("http", "api.example.com"));
        assert!(resolve("http", "v2.API.example.com"));
        assert!(!resolve("http", "api.example.com.evil.net"));
        assert!(!resolve("http", "evilapi.example.com"));
    }

    #[test]
    fn scrub_replaces_longer_secret_before_its_prefix() {
        let mut vault = SecretVault::new();
        vault.register("a_short", "sk-abc", Vec::new(), Vec::new());
        vault.register("b_long", "sk-abc-def-123", Vec::new(), Vec::new());

        assert_eq!(
            vault.scrub("token sk-abc-def-123"),
            "token [REDACTED:b_long]"
        );
    }

    #[test]
    fn scrub_redacts_unregistered_builtin_secret_patterns() {
        let vault = SecretVault::new();
        let openai = "sk-proj-1234567890abcdefghijklmnop";
        let aws = "AKIAIOSFODNN7EXAMPLE";
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----";
        let out = vault.scrub(&format!("k={openai} a={aws} p={pem}"));
        assert!(!out.contains(openai));
        assert!(!out.contains(aws));
        assert!(!out.contains("BEGIN RSA PRIVATE KEY"));
        assert!(out.contains("[REDACTED:openai_api_key]"));
        assert!(out.contains("[REDACTED:aws_access_key_id]"));
        assert!(out.contains("[REDACTED:private_key_pem]"));
    }
}
