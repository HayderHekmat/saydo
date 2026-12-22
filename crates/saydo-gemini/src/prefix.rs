use crate::types::{
    Message, ModelRequest, Role, SystemSteering, ThinkingLevel, ToolDescriptor, ToolSchema,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use saydo_core::{ElementTier, ModelChoice};

/// Minimum prefix threshold for Gemini 4 implicit KV caching.
pub const GEMINI4_MIN_CACHE_PREFIX_TOKENS: u64 = 4_096;
/// Minimum incremental delta tokens recommended for optimal implicit cache continuation.
pub const GEMINI4_MIN_DELTA_TOKENS: u64 = 2_050;

/// Immutable leading prompt frame shared across turns and forked parallel workers.
/// Serialized in canonical sorted order so its SHA-256 `prefix_fingerprint` never drifts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixFrame {
    /// Core constitutional rules and role contract.
    pub constitution: String,
    /// Sorted list of `(skill_name, summary)` digests loaded in the Cell.
    pub skills_digest: Vec<(String, String)>,
    /// Sorted Stage-1 compact tool descriptors.
    pub compact_tool_catalog: Vec<ToolDescriptor>,
    /// Deterministic SHA-256 hex digest of the canonical prefix content.
    pub fingerprint: String,
}

impl PrefixFrame {
    /// Builds a canonically sorted, fingerprinted `PrefixFrame`.
    #[must_use]
    pub fn new(
        constitution: impl Into<String>,
        mut skills_digest: Vec<(String, String)>,
        mut compact_tool_catalog: Vec<ToolDescriptor>,
    ) -> Self {
        let constitution_str = constitution.into();
        skills_digest.sort();
        compact_tool_catalog.sort();

        let canonical_text =
            render_canonical_prefix(&constitution_str, &skills_digest, &compact_tool_catalog);
        let fingerprint = sha256_hex(canonical_text.as_bytes());

        Self {
            constitution: constitution_str,
            skills_digest,
            compact_tool_catalog,
            fingerprint,
        }
    }

    /// Renders the exact deterministic system prompt string hashed by `fingerprint`.
    #[must_use]
    pub fn render_system_prefix(&self) -> String {
        render_canonical_prefix(
            &self.constitution,
            &self.skills_digest,
            &self.compact_tool_catalog,
        )
    }
}

fn render_canonical_prefix(
    constitution: &str,
    skills_digest: &[(String, String)],
    compact_tool_catalog: &[ToolDescriptor],
) -> String {
    let mut out = String::new();
    out.push_str("[SAYDO_CONSTITUTION]\n");
    out.push_str(constitution.trim());
    out.push_str("\n\n[SKILLS_CATALOG]\n");
    if skills_digest.is_empty() {
        out.push_str("(none)\n");
    } else {
        for (name, summary) in skills_digest {
            out.push_str("- ");
            out.push_str(name);
            out.push_str(": ");
            out.push_str(summary);
            out.push('\n');
        }
    }
    out.push_str("\n[TOOLS_STAGE1_INDEX]\n");
    for tool in compact_tool_catalog {
        out.push_str("- ");
        out.push_str(&tool.name);
        out.push_str(" (actions: ");
        out.push_str(&tool.actions.join(", "));
        out.push_str("): ");
        out.push_str(&tool.summary);
        out.push('\n');
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Volatile per-turn telemetry placed strictly in the trailing message suffix
/// so timestamps and changing budgets never invalidate the leading KV cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolatileSuffix {
    /// Current wall-clock timestamp.
    pub timestamp: DateTime<Utc>,
    /// Remaining budget in USD.
    pub budget_remaining_usd: f64,
    /// Active Gemini 4 Element Tier.
    pub active_tier: ElementTier,
}

/// Cache-physics advisory emitted by `PrefixCompiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheAdvisory {
    /// Estimated token count of the immutable prefix (`~chars/4`).
    pub estimated_prefix_tokens: u64,
    /// Estimated token count of the latest turn delta.
    pub estimated_delta_tokens: u64,
    /// Whether the prefix crosses Gemini 4's 4,096-token implicit cache threshold.
    pub prefix_meets_threshold: bool,
    /// Human-readable advisory note.
    pub note: String,
}

/// Output of `PrefixCompiler::compile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledPrompt {
    /// Fingerprint of the immutable `PrefixFrame`.
    pub prefix_fingerprint: String,
    /// Cache-physics telemetry for logging and optimization.
    pub cache_advisory: CacheAdvisory,
    /// Ready-to-send `ModelRequest`.
    pub request: ModelRequest,
}

/// Compiles prompts according to Gemini 4 Cache Physics:
/// `PrefixFrame (immutable)` + `Turns` + `Append-Only SystemSteering` + `VolatileSuffix (tail)`.
#[derive(Debug, Clone)]
pub struct PrefixCompiler {
    frame: PrefixFrame,
}

impl PrefixCompiler {
    /// Creates a compiler bound to an immutable `PrefixFrame`.
    #[must_use]
    pub fn new(frame: PrefixFrame) -> Self {
        Self { frame }
    }

    /// Exposes the immutable `PrefixFrame`.
    #[must_use]
    pub fn frame(&self) -> &PrefixFrame {
        &self.frame
    }

    /// Compiles a turn without ever mutating `PrefixFrame` or `prefix_fingerprint`.
    #[must_use]
    pub fn compile(
        &self,
        tier: ElementTier,
        thinking_level: ThinkingLevel,
        turns: &[Message],
        steering: &[SystemSteering],
        hydrated_tools: Vec<ToolSchema>,
        volatile: &VolatileSuffix,
    ) -> CompiledPrompt {
        let system_prefix = self.frame.render_system_prefix();
        let mut messages = Vec::with_capacity(turns.len() + steering.len() + 1);
        messages.extend(turns.iter().cloned());

        for steer in steering {
            messages.push(Message::text(
                Role::User,
                format!(
                    "[SYSTEM_STEERING reason={}] {}",
                    steer.reason, steer.directive
                ),
            ));
        }

        messages.push(Message::text(
            Role::User,
            format!(
                "[RUNTIME_TAIL tier={} budget_remaining_usd={:.4} timestamp={}]",
                volatile.active_tier,
                volatile.budget_remaining_usd,
                volatile.timestamp.to_rfc3339()
            ),
        ));

        let estimated_prefix_tokens = estimate_tokens(&system_prefix);
        let delta_chars: usize = messages.last().map_or(0, |m| m.text.len())
            + steering.iter().map(|s| s.directive.len()).sum::<usize>();
        let estimated_delta_tokens = (delta_chars as u64).div_ceil(4);
        let prefix_meets_threshold = estimated_prefix_tokens >= GEMINI4_MIN_CACHE_PREFIX_TOKENS;

        let note = if !prefix_meets_threshold {
            format!(
                "Prefix ~{estimated_prefix_tokens} tok (< {GEMINI4_MIN_CACHE_PREFIX_TOKENS}); implicit caching activates once prefix + early turns cross 4096 tok."
            )
        } else if estimated_delta_tokens < GEMINI4_MIN_DELTA_TOKENS {
            format!(
                "Prefix pinned ({estimated_prefix_tokens} tok); trailing delta ~{estimated_delta_tokens} tok (< {GEMINI4_MIN_DELTA_TOKENS} soft floor)."
            )
        } else {
            format!(
                "Optimal cache alignment: prefix {estimated_prefix_tokens} tok, delta {estimated_delta_tokens} tok."
            )
        };

        CompiledPrompt {
            prefix_fingerprint: self.frame.fingerprint.clone(),
            cache_advisory: CacheAdvisory {
                estimated_prefix_tokens,
                estimated_delta_tokens,
                prefix_meets_threshold,
                note,
            },
            request: ModelRequest {
                tier,
                thinking_level,
                system_prefix,
                prefix_fingerprint: self.frame.fingerprint.clone(),
                messages,
                hydrated_tools,
                tools_disabled: false,
                choice: ModelChoice::default(),
            },
        }
    }
}

fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}

/// Result of checking a request's leading prefix against the previous turn in a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixDrift {
    /// Fingerprint of the current request's leading prefix (`system` + `tools`).
    pub fingerprint: String,
    /// Previous fingerprint when the session had a prior turn with a different prefix.
    pub drifted_from: Option<String>,
}

/// Tracks per-session leading prefix fingerprints to flag silent KV-cache busts.
// ponytail: single Mutex map; fine for local proxy sessions, bound/evict if long-running with many IDs.
#[derive(Debug, Default)]
pub struct PrefixDriftGuard {
    last: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl PrefixDriftGuard {
    /// Creates an empty drift tracker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Computes a deterministic SHA-256 fingerprint for `prefix_bytes` and reports drift
    /// if `session` previously sent a different leading prefix.
    pub fn check(&self, session: &str, prefix_bytes: &[u8]) -> PrefixDrift {
        let fingerprint = sha256_hex(prefix_bytes);
        let mut map = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let drifted_from = map
            .insert(session.to_owned(), fingerprint.clone())
            .filter(|prev| prev != &fingerprint);
        PrefixDrift {
            fingerprint,
            drifted_from,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_fingerprint_remains_identical_across_turns_steering_and_volatile_suffix() {
        let frame = PrefixFrame::new(
            "You are Saydo.",
            vec![
                ("zeta".to_owned(), "last".to_owned()),
                ("alpha".to_owned(), "first".to_owned()),
            ],
            vec![ToolDescriptor {
                name: "fs".to_owned(),
                summary: "Jailed filesystem".to_owned(),
                actions: vec!["read".to_owned(), "write".to_owned()],
            }],
        );
        let compiler = PrefixCompiler::new(frame.clone());

        let turn1 = compiler.compile(
            ElementTier::Hydrogen,
            ThinkingLevel::Medium,
            &[Message::text(Role::User, "Hello")],
            &[],
            Vec::new(),
            &VolatileSuffix {
                timestamp: Utc::now(),
                budget_remaining_usd: 2.0,
                active_tier: ElementTier::Hydrogen,
            },
        );

        let turn2 = compiler.compile(
            ElementTier::Neon,
            ThinkingLevel::High,
            &[
                Message::text(Role::User, "Hello"),
                Message::text(Role::Model, "Inspecting..."),
            ],
            &[SystemSteering {
                reason: "tier_escalation".to_owned(),
                directive: "Switch to deep root-cause analysis.".to_owned(),
            }],
            Vec::new(),
            &VolatileSuffix {
                timestamp: Utc::now(),
                budget_remaining_usd: 1.42,
                active_tier: ElementTier::Neon,
            },
        );

        assert_eq!(turn1.prefix_fingerprint, frame.fingerprint);
        assert_eq!(turn2.prefix_fingerprint, turn1.prefix_fingerprint);
        assert_eq!(turn1.request.system_prefix, turn2.request.system_prefix);
        assert!(
            turn2
                .request
                .messages
                .iter()
                .any(|m| m.text.contains("SYSTEM_STEERING"))
        );
    }

    #[test]
    fn prefix_drift_guard_detects_changed_leading_prefix_per_session() {
        let guard = PrefixDriftGuard::new();
        let a1 = guard.check("s1", br#"{"system":"stable"}"#);
        let a2 = guard.check("s1", br#"{"system":"stable"}"#);
        let b1 = guard.check("s2", br#"{"system":"other"}"#);
        let a3 = guard.check("s1", br#"{"system":"stable 2026-12-22"}"#);

        assert_eq!(a1.drifted_from, None);
        assert_eq!(a2.drifted_from, None);
        assert_eq!(a2.fingerprint, a1.fingerprint);
        assert_eq!(b1.drifted_from, None);
        assert_eq!(a3.drifted_from, Some(a1.fingerprint));
    }
}
