use crate::error::SentinelError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::hint::black_box;

/// Maximum number of distinct tool calls authorized in a single session
/// (mirrors `fv-agent-harness`'s 4,096 distinct tool-call ID bound).
pub const MAX_SESSION_CALLS: u64 = 4_096;

/// Default hard outbound byte quota per session (32 MiB, matching `fv-agent-harness`).
pub const DEFAULT_EGRESS_BYTES: u64 = 32 * 1024 * 1024;

/// Default hard outbound request count quota per session.
pub const DEFAULT_EGRESS_REQUESTS: u64 = 1_024;

/// Ephemeral 32-byte HMAC session key wiped deterministically on drop.
#[derive(Clone)]
pub struct SessionKey([u8; 32]);

impl SessionKey {
    /// Wraps a 32-byte key.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Parses a 64-character lowercase/uppercase hex string into a 32-byte key.
    pub fn from_hex(hex: &str) -> Result<Self, SentinelError> {
        let trimmed = hex.trim();
        if trimmed.len() != 64 {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.key".to_owned(),
                reason: "session key hex must be exactly 64 hex characters (32 bytes)".to_owned(),
            });
        }
        let mut bytes = [0_u8; 32];
        for (i, slot) in bytes.iter_mut().enumerate() {
            let chunk = &trimmed[i * 2..i * 2 + 2];
            *slot = u8::from_str_radix(chunk, 16).map_err(|_| SentinelError::CapabilityDenied {
                action: "command_pipe.key".to_owned(),
                reason: "invalid hex byte in session key".to_owned(),
            })?;
        }
        Ok(Self(bytes))
    }

    /// Encodes the key as 64 lowercase hex characters (for private startup-pipe handoff only).
    #[must_use]
    pub fn to_hex(&self) -> String {
        encode_hex(&self.0)
    }

    /// Borrows the raw key bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Drop for SessionKey {
    fn drop(&mut self) {
        self.0.fill(0);
        black_box(&self.0);
    }
}

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey([REDACTED])")
    }
}

/// Cryptographically bound tool-call capability minted when an authentic model response
/// emits a tool call (`OrderedCommands` invariant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedToolCall {
    /// Session identifier binding the call to one run/session.
    pub session_id: String,
    /// Strictly monotonic 1-based call sequence number (`1..=MAX_SESSION_CALLS`).
    pub seq: u64,
    /// Tool name authorized by the upstream model response.
    pub tool_name: String,
    /// Lowercase hex SHA-256 of the canonical JSON arguments.
    pub args_sha256: String,
    /// Lowercase hex RFC 2104 HMAC-SHA256 over `session_id|seq|tool_name|args_sha256`.
    pub mac_hex: String,
}

/// Typed IPC frame sent from `saydo-core` -> `saydo __privsep-tools` over stdin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreToToolsFrame {
    /// Capability minted by `CommandAuthority`.
    pub capability: SignedToolCall,
    /// Canonical JSON arguments matching `capability.args_sha256`.
    pub args_canonical: String,
}

/// Typed IPC frame sent from `saydo __privsep-tools` -> `saydo-core` over stdout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsToCoreFrame {
    /// Sequence number echoed back for correlation.
    pub seq: u64,
    /// Whether execution succeeded.
    pub ok: bool,
    /// Scrubbed tool observation or error text.
    pub output: String,
}

/// Mints strictly monotonic `SignedToolCall` capabilities.
#[derive(Debug, Clone)]
pub struct CommandAuthority {
    session_id: String,
    key: SessionKey,
    next_seq: u64,
    max_calls: u64,
}

impl CommandAuthority {
    /// Creates a new authority for `session_id` with an ephemeral 32-byte key.
    #[must_use]
    pub fn new(session_id: impl Into<String>, key: SessionKey) -> Self {
        Self {
            session_id: session_id.into(),
            key,
            next_seq: 1,
            max_calls: MAX_SESSION_CALLS,
        }
    }

    /// Mints the next monotonic `SignedToolCall` for `(tool_name, args_canonical)`.
    pub fn mint(
        &mut self,
        tool_name: &str,
        args_canonical: &str,
    ) -> Result<SignedToolCall, SentinelError> {
        if self.next_seq > self.max_calls {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.mint".to_owned(),
                reason: format!("session tool-call cap ({}) exhausted", self.max_calls),
            });
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let args_sha256 = sha256_hex(args_canonical.as_bytes());
        let mac_hex = compute_call_mac(&self.key, &self.session_id, seq, tool_name, &args_sha256);
        Ok(SignedToolCall {
            session_id: self.session_id.clone(),
            seq,
            tool_name: tool_name.to_owned(),
            args_sha256,
            mac_hex,
        })
    }
}

/// Verifies and consumes `SignedToolCall` capabilities in strict monotonic order.
/// Forged, replayed, out-of-order, or argument-tampered calls are rejected fail-closed.
#[derive(Debug, Clone)]
pub struct CommandVerifier {
    session_id: String,
    key: SessionKey,
    expected_seq: u64,
    max_calls: u64,
}

impl CommandVerifier {
    /// Creates a verifier paired with a `CommandAuthority` for `session_id`.
    #[must_use]
    pub fn new(session_id: impl Into<String>, key: SessionKey) -> Self {
        Self {
            session_id: session_id.into(),
            key,
            expected_seq: 1,
            max_calls: MAX_SESSION_CALLS,
        }
    }

    /// Next sequence number this verifier expects.
    #[must_use]
    pub const fn expected_seq(&self) -> u64 {
        self.expected_seq
    }

    /// Verifies `call` against `(tool_name, args_canonical)` and advances the monotonic counter.
    pub fn verify_and_consume(
        &mut self,
        call: &SignedToolCall,
        tool_name: &str,
        args_canonical: &str,
    ) -> Result<(), SentinelError> {
        if self.expected_seq > self.max_calls {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: format!("session tool-call cap ({}) exhausted", self.max_calls),
            });
        }
        if call.session_id != self.session_id {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: "tool call session_id mismatch".to_owned(),
            });
        }
        if call.seq != self.expected_seq {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: format!(
                    "out-of-order or replayed tool call seq {} (expected {})",
                    call.seq, self.expected_seq
                ),
            });
        }
        if call.tool_name != tool_name {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: format!(
                    "tool name mismatch: capability signed `{}` but `{tool_name}` requested",
                    call.tool_name
                ),
            });
        }
        let actual_args_sha256 = sha256_hex(args_canonical.as_bytes());
        if !ct_eq_str(&call.args_sha256, &actual_args_sha256) {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: "tool call arguments tampered (SHA-256 mismatch)".to_owned(),
            });
        }
        let expected_mac = compute_call_mac(
            &self.key,
            &self.session_id,
            call.seq,
            tool_name,
            &actual_args_sha256,
        );
        if !ct_eq_str(&call.mac_hex, &expected_mac) {
            return Err(SentinelError::CapabilityDenied {
                action: "command_pipe.verify".to_owned(),
                reason: "invalid HMAC capability signature".to_owned(),
            });
        }
        self.expected_seq = self.expected_seq.saturating_add(1);
        Ok(())
    }
}

/// Hard per-session outbound egress quota (`ENOSPC`-style cap on bytes and request count).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressQuota {
    max_bytes: u64,
    max_requests: u64,
    bytes_sent: u64,
    requests_sent: u64,
}

impl Default for EgressQuota {
    fn default() -> Self {
        Self::new(DEFAULT_EGRESS_BYTES, DEFAULT_EGRESS_REQUESTS)
    }
}

impl EgressQuota {
    /// Creates an egress quota with explicit byte and request limits.
    #[must_use]
    pub const fn new(max_bytes: u64, max_requests: u64) -> Self {
        Self {
            max_bytes,
            max_requests,
            bytes_sent: 0,
            requests_sent: 0,
        }
    }

    /// Bytes consumed so far.
    #[must_use]
    pub const fn bytes_sent(&self) -> u64 {
        self.bytes_sent
    }

    /// Requests consumed so far.
    #[must_use]
    pub const fn requests_sent(&self) -> u64 {
        self.requests_sent
    }

    /// Pure state-transition check used by `charge` (and verified directly by Kani without
    /// formatting symbolic integers). Returns `true` and updates counters iff within bounds.
    pub(crate) fn try_charge(&mut self, request_bytes: u64) -> bool {
        let Some(next_requests) = self.requests_sent.checked_add(1) else {
            return false;
        };
        if next_requests > self.max_requests {
            return false;
        }
        let Some(next_bytes) = self.bytes_sent.checked_add(request_bytes) else {
            return false;
        };
        if next_bytes > self.max_bytes {
            return false;
        }
        self.requests_sent = next_requests;
        self.bytes_sent = next_bytes;
        true
    }

    /// Reserves `request_bytes` for one outbound request, failing closed if either ceiling
    /// would be exceeded or overflow.
    pub fn charge(&mut self, request_bytes: u64) -> Result<(), SentinelError> {
        if self.try_charge(request_bytes) {
            return Ok(());
        }
        let reason = if self.requests_sent.checked_add(1).is_none() {
            "outbound request counter overflow".to_owned()
        } else if self.requests_sent >= self.max_requests {
            format!("outbound request quota ({}) exhausted", self.max_requests)
        } else if self.bytes_sent.checked_add(request_bytes).is_none() {
            "outbound byte counter overflow".to_owned()
        } else {
            format!(
                "outbound byte quota ({} bytes) would be exceeded by {} bytes",
                self.max_bytes, request_bytes
            )
        };
        Err(SentinelError::CapabilityDenied {
            action: "egress.quota".to_owned(),
            reason,
        })
    }
}

fn compute_call_mac(
    key: &SessionKey,
    session_id: &str,
    seq: u64,
    tool_name: &str,
    args_sha256: &str,
) -> String {
    let payload = format!("{session_id}|{seq}|{tool_name}|{args_sha256}");
    hmac_sha256_hex(key.as_bytes(), payload.as_bytes())
}

fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Computes RFC 2104 HMAC-SHA256 over `data` using `key`, returned as lowercase hex.
#[must_use]
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0_u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..digest.len()].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36_u8; BLOCK_SIZE];
    let mut opad = [0x5c_u8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    format!("{:x}", outer.finalize())
}

fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn ct_eq_str(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> SessionKey {
        SessionKey::from_bytes([0x42; 32])
    }

    #[test]
    fn ordered_commands_accepts_monotonic_and_rejects_replay_or_tamper() {
        let mut auth = CommandAuthority::new("sess-1", test_key());
        let mut verifier = CommandVerifier::new("sess-1", test_key());

        let c1 = auth
            .mint("fs", r#"{"action":"read","path":"a.rs"}"#)
            .unwrap();
        let c2 = auth
            .mint("shell", r#"{"action":"exec","command":"cargo test"}"#)
            .unwrap();

        assert!(
            verifier
                .verify_and_consume(&c2, "shell", r#"{"action":"exec","command":"cargo test"}"#)
                .is_err()
        );
        assert!(
            verifier
                .verify_and_consume(&c1, "fs", r#"{"action":"read","path":"../secret"}"#)
                .is_err()
        );

        let mut forged = c1.clone();
        forged.mac_hex = "0".repeat(64);
        assert!(
            verifier
                .verify_and_consume(&forged, "fs", r#"{"action":"read","path":"a.rs"}"#)
                .is_err()
        );

        verifier
            .verify_and_consume(&c1, "fs", r#"{"action":"read","path":"a.rs"}"#)
            .unwrap();
        verifier
            .verify_and_consume(&c2, "shell", r#"{"action":"exec","command":"cargo test"}"#)
            .unwrap();
        assert_eq!(verifier.expected_seq(), 3);

        assert!(
            verifier
                .verify_and_consume(&c1, "fs", r#"{"action":"read","path":"a.rs"}"#)
                .is_err()
        );
    }

    #[test]
    fn egress_quota_fails_closed_at_byte_and_request_ceilings() {
        let mut q = EgressQuota::new(100, 2);
        q.charge(60).unwrap();
        assert!(q.charge(50).is_err());
        assert_eq!(q.bytes_sent(), 60);
        assert_eq!(q.requests_sent(), 1);

        q.charge(40).unwrap();
        assert_eq!(q.bytes_sent(), 100);
        assert_eq!(q.requests_sent(), 2);
        assert!(q.charge(0).is_err());
    }
}
