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
    /// Extra values (e.g., from workspace `.env` files or secret-named process env vars) that
    /// are scrubbed from observations/ledgers but can NEVER be resolved via `{{SECRET:...}}`.
    scrub_only: Vec<SecretBytes>,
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

    /// Registers a secret value solely for scrubbing from observations and ledgers.
    /// Scrub-only values can NEVER be resolved via `{{SECRET:<handle>}}` placeholders.
    pub fn register_scrub_only(&mut self, value: impl Into<String>) {
        let value = value.into();
        if !is_scrubbable_env_value(&value, 6) {
            return;
        }
        if self.scrub_only.iter().any(|s| s.as_str() == value) {
            return;
        }
        self.scrub_only.push(SecretBytes::new(value));
    }

    /// Scans `<dir>/.env` and `<dir>/.env.*` (skipping example/sample/template files) and
    /// registers values of variables matching `*KEY*|*TOKEN*|*SECRET*|*PASSWORD*` for scrubbing.
    pub fn load_dotenv_secrets(&mut self, dir: &std::path::Path) {
        const MAX_DOTENV_BYTES: u64 = 256 * 1024;
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name != ".env" && !name.starts_with(".env.") {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".example")
                || lower.ends_with(".sample")
                || lower.ends_with(".template")
                || lower.ends_with(".dist")
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() > MAX_DOTENV_BYTES {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (k, v) in parse_dotenv_entries(&contents) {
                if is_secret_env_name(&k) {
                    self.register_scrub_only(v);
                }
            }
        }
    }

    /// Scans current process environment variables matching `*KEY*|*TOKEN*|*SECRET*|*PASSWORD*`
    /// and registers their values (length >= 8) solely for scrubbing.
    pub fn load_process_env_secrets(&mut self) {
        for (k, v) in std::env::vars() {
            if is_secret_env_name(&k) && is_scrubbable_env_value(&v, 8) {
                self.register_scrub_only(v);
            }
        }
    }

    /// Wipes every stored secret buffer in memory and empties the vault.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.scrub_only.clear();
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

    /// Returns `true` if `text` contains any registered vault secret or scrub-only `.env`/env value
    /// (excluding built-in pattern detectors).
    #[must_use]
    pub fn contains_registered_secret(&self, text: &str) -> bool {
        self.entries
            .values()
            .any(|e| !e.value.as_str().is_empty() && text.contains(e.value.as_str()))
            || self
                .scrub_only
                .iter()
                .any(|s| !s.as_str().is_empty() && text.contains(s.as_str()))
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
        if !self.scrub_only.is_empty() {
            let mut extras: Vec<&SecretBytes> = self.scrub_only.iter().collect();
            extras.sort_by_key(|s| std::cmp::Reverse(s.len()));
            for secret_bytes in extras {
                let secret = secret_bytes.as_str();
                if !secret.is_empty() && sanitized.contains(secret) {
                    sanitized = sanitized.replace(secret, "[REDACTED:env_secret]");
                }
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

/// Returns `true` if `bytes[pos]` is immediately preceded by an escaped JSON whitespace sequence
/// (`\n`, `\r`, or `\t`, with an odd count of preceding backslashes so `\\n` is excluded).
fn is_escaped_json_whitespace_before(bytes: &[u8], pos: usize) -> bool {
    if pos < 2 || !matches!(bytes[pos - 1], b'n' | b'r' | b't') {
        return false;
    }
    let mut backslashes = 0usize;
    let mut idx = pos - 1;
    while idx > 0 && bytes[idx - 1] == b'\\' {
        backslashes += 1;
        idx -= 1;
    }
    backslashes % 2 == 1
}

fn has_token_with_prefix(text: &str, prefix: &str, min_suffix_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text[offset..].find(prefix) {
        let abs = offset + pos;
        let boundary_ok = abs == 0
            || !is_token_char(bytes[abs - 1])
            || is_escaped_json_whitespace_before(bytes, abs);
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
        let start_ok = abs == 0
            || !bytes[abs - 1].is_ascii_alphanumeric()
            || is_escaped_json_whitespace_before(bytes, abs);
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

/// Generic credential prefixes redacted when total token length >= 20 chars.
const GENERIC_TOKEN_PREFIXES: &[&str] = &[
    "sk-", "pk-", "sk_", "pk_", "ghp_", "gho_", "ghs_", "ghu_", "ghr_", "xoxb-", "xoxp-", "xoxa-",
    "xoxr-", "xoxs-",
];

/// Returns `true` if `name` is an env-var identifier matching `*KEY*|*TOKEN*|*SECRET*|*PASSWORD*`
/// (excluding common non-secret metadata suffixes like `_PATH`, `_DIR`, `_COUNT`, `_HOST`).
#[must_use]
pub fn is_secret_env_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase();
    const NON_SECRET_SUFFIXES: &[&str] = &[
        "_PATH", "_DIR", "_FILE", "_BIN", "_EXE", "_CMD", "_MODE", "_COUNT", "_LIMIT", "_MAX",
        "_MIN", "_TIMEOUT", "_ENABLED", "_HOST", "_PORT",
    ];
    if NON_SECRET_SUFFIXES.iter().any(|s| upper.ends_with(s)) {
        return false;
    }
    upper.contains("KEY")
        || upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
}

fn is_scrubbable_env_value(val: &str, min_len: usize) -> bool {
    let v = val.trim();
    if v.len() < min_len {
        return false;
    }
    if v.starts_with("[REDACTED") || v.starts_with("{{SECRET:") {
        return false;
    }
    if v.starts_with('$') || (v.starts_with('<') && v.ends_with('>')) {
        return false;
    }
    if v.bytes().all(|b| b.is_ascii_digit()) && v.len() <= 8 {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "true" | "false" | "null" | "none" | "empty" | "undefined" | "changeme" | "example"
    )
}

fn parse_dotenv_entries(contents: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw_line in contents.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export")
            && rest.starts_with(char::is_whitespace)
        {
            line = rest.trim_start();
        }
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let val = extract_dotenv_value(rest.trim());
        if !val.is_empty() {
            out.push((key.to_owned(), val));
        }
    }
    out
}

fn extract_dotenv_value(raw: &str) -> String {
    if let Some(inner) = raw.strip_prefix('"') {
        if let Some(end) = inner.find('"') {
            return inner[..end].to_owned();
        }
        return inner.to_owned();
    }
    if let Some(inner) = raw.strip_prefix('\'') {
        if let Some(end) = inner.find('\'') {
            return inner[..end].to_owned();
        }
        return inner.to_owned();
    }
    let no_comment = raw.find(" #").map_or(raw, |idx| &raw[..idx]).trim();
    no_comment.to_owned()
}

fn is_inside_redaction_or_placeholder(text: &str, start: usize) -> bool {
    // Markers (`[REDACTED:...]`, `{{SECRET:...}}`) are short; bounding the backward scan to
    // 128 bytes keeps scrubbing O(N) instead of O(N^2) on large prompts (e.g. 200 KB–2 MiB).
    let mut win_start = start.saturating_sub(128);
    while win_start > 0 && !text.is_char_boundary(win_start) {
        win_start -= 1;
    }
    let window = &text[win_start..start];
    if let Some(open) = window.rfind("[REDACTED:")
        && !window[open..].contains(']')
    {
        return true;
    }
    if let Some(open) = window.rfind("{{SECRET:")
        && !window[open..].contains("}}")
    {
        return true;
    }
    false
}

/// Redacts inline `NAME=VALUE` assignments whose variable name matches
/// `*KEY*|*TOKEN*|*SECRET*|*PASSWORD*` (e.g. `.env` contents or `env` output).
fn redact_secret_env_assignments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let (line, sep) = match rest.find('\n') {
            Some(idx) => (&rest[..idx], "\n"),
            None => (rest, ""),
        };
        out.push_str(&redact_secret_env_assignments_in_line(line));
        out.push_str(sep);
        rest = match rest.find('\n') {
            Some(idx) => &rest[idx + 1..],
            None => "",
        };
    }
    out
}

fn redact_secret_env_assignments_in_line(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        // Look for an identifier at start-of-line or preceded by whitespace/delimiter,
        // followed immediately by `=`.
        let at_boundary = i == 0
            || !matches!(
                bytes[i - 1],
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'
            );
        if at_boundary && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            let ident_start = i;
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j < bytes.len()
                && bytes[j] == b'='
                && !is_inside_redaction_or_placeholder(line, ident_start)
            {
                let ident = &line[ident_start..j];
                if ident != "key" && is_secret_env_name(ident) {
                    let val_start = j + 1;
                    if val_start < bytes.len() {
                        let (quote, inner_start, inner_end, after_val) = match bytes[val_start] {
                            q @ (b'"' | b'\'') => {
                                let content_start = val_start + 1;
                                if let Some(rel_end) = line[content_start..].find(q as char) {
                                    let content_end = content_start + rel_end;
                                    (Some(q as char), content_start, content_end, content_end + 1)
                                } else {
                                    (Some(q as char), content_start, bytes.len(), bytes.len())
                                }
                            }
                            _ => {
                                let mut k = val_start;
                                while k < bytes.len()
                                    && !bytes[k].is_ascii_whitespace()
                                    && !matches!(
                                        bytes[k],
                                        b',' | b';' | b'"' | b'\'' | b')' | b']' | b'}' | b'\\'
                                    )
                                {
                                    k += 1;
                                }
                                (None, val_start, k, k)
                            }
                        };
                        let val = &line[inner_start..inner_end];
                        if is_scrubbable_env_value(val, 4) {
                            out.push_str(&line[ident_start..=j]);
                            if let Some(q) = quote {
                                out.push(q);
                            }
                            out.push_str("[REDACTED:env_secret]");
                            if let Some(q) = quote
                                && after_val > inner_end
                            {
                                out.push(q);
                            }
                            i = after_val;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_uuid_segment(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 8 | 13 | 18 | 23) || c.is_ascii_hexdigit())
}

fn is_uuid_like(tok: &str) -> bool {
    if is_uuid_segment(tok) {
        return true;
    }
    // Prefixed UUIDs such as `task-550e8400-e29b-41d4-a716-446655440000`.
    if tok.len() > 37 {
        let suffix_start = tok.len() - 36;
        let sep = tok.as_bytes()[suffix_start - 1];
        if matches!(sep, b'-' | b'_') && is_uuid_segment(&tok[suffix_start..]) {
            return true;
        }
    }
    false
}

fn shannon_entropy_bits(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts = [0_u32; 256];
    let bytes = s.as_bytes();
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut entropy = 0.0_f64;
    for &c in &counts {
        if c > 0 {
            let p = f64::from(c) / len;
            entropy -= p * p.log2();
        }
    }
    entropy
}

fn is_high_entropy_secret_token(tok: &str) -> bool {
    if tok.len() < 32 {
        return false;
    }
    // Exclude pure hex digests (MD5 32-hex, SHA-1 40-hex, SHA-256 64-hex, SHA-512 128-hex).
    if tok.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    // Exclude UUIDs and prefixed UUIDs (e.g. `task-<uuid>`).
    if is_uuid_like(tok) {
        return false;
    }
    let has_lower = tok.bytes().any(|b| b.is_ascii_lowercase());
    let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
    let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
    if !has_digit || !(has_lower || has_upper) {
        return false;
    }
    // Reject multi-word lowercase kebab/snake identifiers (e.g. long package/flag/version names).
    if !has_upper && tok.split(['-', '_']).count() >= 4 {
        return false;
    }
    let entropy = shannon_entropy_bits(tok);
    let threshold = if has_lower && has_upper { 4.2 } else { 4.3 };
    entropy >= threshold
}

fn is_entropy_candidate_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+')
}

/// Redacts high-entropy tokens of length >= 32 chars while keeping false positives on
/// SHA-256/hex hashes, UUIDs, paths, and identifiers low.
fn redact_high_entropy_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if is_entropy_candidate_char(bytes[i]) {
            let start = i;
            let mut end = i;
            while end < bytes.len() && is_entropy_candidate_char(bytes[end]) {
                end += 1;
            }
            // Include optional trailing base64 `=` padding (up to 2 `=`).
            let mut padded_end = end;
            while padded_end < bytes.len() && padded_end - end < 2 && bytes[padded_end] == b'=' {
                padded_end += 1;
            }
            let tok = &input[start..padded_end];
            if !is_inside_redaction_or_placeholder(input, start)
                && is_high_entropy_secret_token(tok)
            {
                out.push_str("[REDACTED:high_entropy_secret]");
            } else {
                out.push_str(tok);
            }
            i = padded_end;
        } else {
            let ch = input[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Redacts unregistered credentials: PEM keys, known provider prefixes, AWS keys,
/// generic `sk-`/`pk-`/`ghp_`/`xox[bp]-` tokens (>= 20 chars), secret-named env assignments,
/// and high-entropy tokens (>= 32 chars, excluding hex hashes and UUIDs).
fn redact_builtin_secrets(input: &str) -> String {
    let mut out = input.to_owned();

    // 1. Redact PEM private key blocks.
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

    // 2. Known high-confidence provider prefix rules (keep exact rule labels).
    for &(prefix, min_suffix, rule, _) in BUILTIN_SECRET_RULES {
        let replacement = format!("[REDACTED:{rule}]");
        let mut cursor = 0;
        while let Some(rel) = out[cursor..].find(prefix) {
            let abs = cursor + rel;
            let bytes = out.as_bytes();
            let boundary_ok = abs == 0
                || !is_token_char(bytes[abs - 1])
                || is_escaped_json_whitespace_before(bytes, abs);
            let suffix_start = abs + prefix.len();
            let suffix_len = bytes[suffix_start..]
                .iter()
                .take_while(|&&b| is_token_char(b))
                .count();
            if boundary_ok
                && suffix_len >= min_suffix
                && !is_inside_redaction_or_placeholder(&out, abs)
            {
                let end = suffix_start + suffix_len;
                out.replace_range(abs..end, &replacement);
                cursor = abs + replacement.len();
            } else {
                cursor = suffix_start;
            }
        }
    }

    // 3. AWS Access Key ID: AKIA followed by 16 uppercase alphanumerics.
    let mut cursor = 0;
    while let Some(rel) = out[cursor..].find("AKIA") {
        let abs = cursor + rel;
        let bytes = out.as_bytes();
        let start_ok = abs == 0
            || !bytes[abs - 1].is_ascii_alphanumeric()
            || is_escaped_json_whitespace_before(bytes, abs);
        let end = abs + 20;
        if start_ok
            && end <= bytes.len()
            && bytes[abs + 4..end]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (end == bytes.len() || !bytes[end].is_ascii_alphanumeric())
            && !is_inside_redaction_or_placeholder(&out, abs)
        {
            const REPL: &str = "[REDACTED:aws_access_key_id]";
            out.replace_range(abs..end, REPL);
            cursor = abs + REPL.len();
        } else {
            cursor = abs + 4;
        }
    }

    // 4. Generic `sk-`/`pk-`/`ghp_`/`xox[bp]-` style tokens of >= 20 total chars.
    for &prefix in GENERIC_TOKEN_PREFIXES {
        const REPL: &str = "[REDACTED:secret_token]";
        let min_suffix = 20_usize.saturating_sub(prefix.len());
        let mut cursor = 0;
        while let Some(rel) = out[cursor..].find(prefix) {
            let abs = cursor + rel;
            let bytes = out.as_bytes();
            let boundary_ok = abs == 0
                || !is_token_char(bytes[abs - 1])
                || is_escaped_json_whitespace_before(bytes, abs);
            let suffix_start = abs + prefix.len();
            let suffix_len = bytes[suffix_start..]
                .iter()
                .take_while(|&&b| is_token_char(b))
                .count();
            if boundary_ok
                && suffix_len >= min_suffix
                && !is_inside_redaction_or_placeholder(&out, abs)
            {
                let end = suffix_start + suffix_len;
                out.replace_range(abs..end, REPL);
                cursor = abs + REPL.len();
            } else {
                cursor = suffix_start;
            }
        }
    }

    // 5. Inline `.env` / env-var assignments whose name matches *KEY*|*TOKEN*|*SECRET*|*PASSWORD*.
    out = redact_secret_env_assignments(&out);

    // 6. High-entropy tokens >= 32 chars (excluding hex hashes and UUIDs).
    redact_high_entropy_tokens(&out)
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

    #[test]
    fn scrub_redacts_generic_prefixes_env_secrets_and_high_entropy_while_preserving_hashes_and_uuids()
     {
        let dir = tempfile::tempdir().unwrap();
        let canary = "sk-canary-0123456789abcdef0123456789abcdef";
        let foo_token_val = "plain-foo-secret-value-42";
        let random_40 = "a9K2mP7xQ4wV8nB3zC6dF1gH5jL0rT9yE2uI4oW8";
        let sha256_hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let uuid = "550e8400-e29b-41d4-a716-446655440000";
        let prefixed_uuid = "task-550e8400-e29b-41d4-a716-446655440000";

        std::fs::write(
            dir.path().join(".env"),
            format!("FAKE_KEY={canary}\nFOO_TOKEN={foo_token_val}\nPUBLIC_NAME=hello-world\n"),
        )
        .unwrap();

        let mut vault = SecretVault::new();
        vault.load_dotenv_secrets(dir.path());

        // (a) .env value echoed standalone without key name, plus inline KEY/TOKEN/SECRET/PASSWORD assignments
        let out_dotenv = vault.scrub(&format!(
            "echoed={foo_token_val} inline: DB_PASSWORD=my_db_pass_99 MY_SECRET=\"s3cr3t_val\""
        ));
        assert!(!out_dotenv.contains(foo_token_val));
        assert!(!out_dotenv.contains("my_db_pass_99"));
        assert!(!out_dotenv.contains("s3cr3t_val"));

        // (b) generic sk-/pk-/ghp_/xox[bp]- tokens >= 20 chars
        let pk_tok = "pk-custom-1234567890abcdef";
        let ghp_20 = "ghp_1234567890abcdef";
        let xoxb_20 = "xoxb-1234567890abcde";
        let xoxp_20 = "xoxp-1234567890abcde";
        let out_prefixes = vault.scrub(&format!("{canary} {pk_tok} {ghp_20} {xoxb_20} {xoxp_20}"));
        for tok in [canary, pk_tok, ghp_20, xoxb_20, xoxp_20] {
            assert!(
                !out_prefixes.contains(tok),
                "failed to redact {tok}: {out_prefixes}"
            );
        }

        // (c) high-entropy >= 32 chars redacted; SHA-256 hex, UUIDs, prefixed UUIDs, and normal words untouched
        let out_entropy = vault.scrub(&format!(
            "tok={random_40} sha={sha256_hex} id={uuid} tid={prefixed_uuid} fn=run_acp_turn_completes_and_fails_with_stderr"
        ));
        assert!(!out_entropy.contains(random_40));
        assert!(out_entropy.contains("[REDACTED:high_entropy_secret]"));
        assert!(out_entropy.contains(sha256_hex));
        assert!(out_entropy.contains(uuid));
        assert!(out_entropy.contains(prefixed_uuid));
        assert!(out_entropy.contains("run_acp_turn_completes_and_fails_with_stderr"));

        // Scrub-only secrets from .env must NEVER be resolvable as vault placeholders
        assert!(
            vault
                .resolve_placeholders("shell", "echo", "{{SECRET:env_secret}}")
                .is_err()
        );
    }

    #[test]
    fn aws_and_prefix_keys_detected_after_json_escaped_newline() {
        let aws_fake = "AKIAIOSFODNN7EXAMPLE";
        let ant_fake = "sk-ant-api03-1234567890abcdefghijklmnop";
        for escaped in [
            format!(r#"{{"content":"FOO=1\n{aws_fake}"}}"#),
            format!(r#"{{"content":"FOO=1\r\n{aws_fake}"}}"#),
            format!(r#"{{"content":"FOO=1\t{aws_fake}"}}"#),
        ] {
            let hits = scan_builtin_secret_patterns(&escaped);
            assert!(
                hits.iter().any(|(r, _)| *r == "aws_access_key_id"),
                "expected aws_access_key_id hit for raw JSON `{escaped}`"
            );
            assert!(!redact_builtin_secrets(&escaped).contains(aws_fake));
        }

        // Prefix rule after JSON-escaped `\n` is also detected and redacted.
        let ant_json = format!(r#"{{"content":"header\n{ant_fake}"}}"#);
        let hits = scan_builtin_secret_patterns(&ant_json);
        assert!(hits.iter().any(|(r, _)| *r == "anthropic_api_key"));
        assert!(!redact_builtin_secrets(&ant_json).contains(ant_fake));

        // Escaped literal backslash + `n` (`\\n`) is not treated as a newline boundary.
        let escaped_backslash = format!(r#"path\\n{aws_fake}"#);
        assert!(
            !scan_builtin_secret_patterns(&escaped_backslash)
                .iter()
                .any(|(r, _)| *r == "aws_access_key_id")
        );
    }

    #[test]
    fn large_payload_scrubbing_scales_linearly() {
        let vault = SecretVault::new();
        let big = "alpha_beta_gamma=1234567890 ".repeat(8_000); // ~224 KB
        let start = std::time::Instant::now();
        let out = vault.scrub(&big);
        assert_eq!(out.len(), big.len());
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "scrubbing 224 KB took {:?} (expected linear < 2s even in debug)",
            start.elapsed()
        );
    }
}
