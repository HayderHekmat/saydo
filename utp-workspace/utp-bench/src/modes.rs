use std::fmt;

use serde::{Deserialize, Serialize};
use utp_core::Role;

pub const UTP_SYSTEM_PROMPT: &str = "\
You are a UTP v0.2 protocol agent. Reply ONLY with a single valid UTP v0.2 5-field tablet frame:
T#<id>
H: <FROM>-><TO> OP:<00..59>
B: Q:<01..60>/60 PRI:<01..60>/60
R: <#ref1 #ref2[start..end] | NONE>
P:
  1. <@ | ~#<ref> | ?> <UPPER_VERB> [args]
S: <check_1> + <check_2>
Roles: P,C,R,T,V,X. OP:00..59. Q,PRI:01..60/60. Stance: @ (assert), ~#<ref> (attribute), ? (open). Verbs: ASCII UPPER_CASE only. >=1 step, >=1 check.";

pub const JSON_SYSTEM_PROMPT: &str = "\
You are a multi-agent software engineering assistant. Respond with a valid JSON object containing fields: \
tablet_id, from_role, to_role, operation, token_budget, priority, context_files, instructions, and verification_checks.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BenchMode {
    #[serde(rename = "B1_JSON_INLINE")]
    B1JsonInline,
    #[serde(rename = "B2_JSON_MIN")]
    B2JsonMin,
    #[serde(rename = "UTP_FULL")]
    UtpFull,
    #[serde(rename = "UTP_NO_REF")]
    UtpNoRef,
    #[serde(rename = "UTP_NO_PROC")]
    UtpNoProc,
}

impl BenchMode {
    pub const ALL: [Self; 5] = [
        Self::B1JsonInline,
        Self::B2JsonMin,
        Self::UtpFull,
        Self::UtpNoRef,
        Self::UtpNoProc,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::B1JsonInline => "B1_JSON_INLINE",
            Self::B2JsonMin => "B2_JSON_MIN",
            Self::UtpFull => "UTP_FULL",
            Self::UtpNoRef => "UTP_NO_REF",
            Self::UtpNoProc => "UTP_NO_PROC",
        }
    }
}

impl fmt::Display for BenchMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchRow {
    pub mode: String,
    pub task_id: String,
    pub n_steps: usize,
    pub payload_bytes: usize,
    pub total_input_tokens: usize,
    pub total_output_tokens: usize,
    pub total_tokens: usize,
    pub compression_vs_b1_pct: f64,
    pub parse_latency_us: f64,
    pub wall_clock_ms: u64,
    pub first_pass_valid_rate: f64,
    pub retry_count: u32,
    pub pass_at_1: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeSummary {
    pub mode: String,
    pub runs: usize,
    pub avg_input_tokens: f64,
    pub avg_output_tokens: f64,
    pub avg_total_tokens: f64,
    pub compression_vs_b1_pct: f64,
    pub avg_parse_latency_us: f64,
    pub avg_wall_clock_ms: f64,
    pub first_pass_valid_rate: f64,
    pub total_retries: u32,
    pub pass_at_1: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BreakEvenPoint {
    pub payload_bytes: usize,
    pub system_prompt_overhead_tokens: isize,
    pub break_even_turn: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScalingPoint {
    pub payload_bytes: usize,
    pub n_steps: usize,
    pub b1_total_tokens: usize,
    pub utp_full_total_tokens: usize,
    pub ratio_b1_to_utp: f64,
    pub compression_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchSummary {
    pub execution_mode: String,
    pub tokenizer: String,
    pub utp_system_prompt_tokens: usize,
    pub json_system_prompt_tokens: usize,
    pub modes: Vec<ModeSummary>,
    pub break_even_turns: Vec<BreakEvenPoint>,
    pub scaling_verification: Vec<ScalingPoint>,
}

/// Generates deterministic, realistic Rust-like source text of approximately `target_bytes` bytes.
#[must_use]
pub fn generate_synthetic_payload(target_bytes: usize, seed: usize) -> String {
    let mut out = String::with_capacity(target_bytes + 128);
    let mut line_idx = 1usize;
    while out.len() < target_bytes {
        let line = format!(
            "pub fn process_frame_{seed}_{line_idx:03}(quota: u8, pool: u32) -> u32 {{ ((pool as u64 * quota as u64) / 60) as u32 }}\n"
        );
        out.push_str(&line);
        line_idx += 1;
    }
    out
}

/// Returns `(start_line, end_line, slice_text)` representing an ~15% targeted line slice (`alpha ≈ 0.15`).
#[must_use]
pub fn extract_targeted_slice(payload: &str, turn: usize) -> (usize, usize, String) {
    let lines: Vec<&str> = payload.lines().collect();
    let total = lines.len().max(1);
    let span = ((total as f64) * 0.15).ceil() as usize;
    let span = span.clamp(1, total);
    let start_zero = (turn * 2) % total;
    let end_zero = (start_zero + span).min(total);
    let actual_start = end_zero.saturating_sub(span);
    let slice = lines[actual_start..end_zero].join("\n");
    (actual_start + 1, end_zero, slice)
}

#[must_use]
pub const fn turn_roles(turn: usize) -> (Role, Role) {
    match turn % 4 {
        0 => (Role::P, Role::C),
        1 => (Role::C, Role::R),
        2 => (Role::R, Role::T),
        _ => (Role::T, Role::P),
    }
}

/// Builds a verbose natural-language + inline-payload JSON message (B1_JSON_INLINE).
#[must_use]
pub fn build_b1_json_message(
    turn: usize,
    from: Role,
    to: Role,
    payload: &str,
    history_payloads: &[String],
) -> String {
    let msg = serde_json::json!({
        "message_id": format!("tablet-{turn:03}"),
        "sender_agent_role": from.as_str(),
        "recipient_agent_role": to.as_str(),
        "operation_code": (turn % 50) + 1,
        "resource_allocation": {
            "token_quota_fraction": "15/60",
            "scheduling_priority_fraction": "40/60"
        },
        "natural_language_instructions": format!(
            "Please carefully review the attached source code context from turn {turn}, inspect the token budget calculation logic for any integer overflow or off-by-one boundary defects, apply a minimal safe patch without introducing unsafe code, and verify that all unit tests and clippy lints pass cleanly."
        ),
        "inline_current_file_context": payload,
        "accumulated_conversation_history": history_payloads,
        "verification_requirements": [
            "Ensure cargo test succeeds across all workspace crates without failures.",
            "Ensure cargo clippy produces zero warnings under -D warnings."
        ]
    });
    serde_json::to_string_pretty(&msg).unwrap_or_default()
}

/// Builds a minified JSON message with shortened keys, still carrying inline history (B2_JSON_MIN).
#[must_use]
pub fn build_b2_json_min_message(
    turn: usize,
    from: Role,
    to: Role,
    payload: &str,
    history_payloads: &[String],
) -> String {
    let msg = serde_json::json!({
        "id": format!("t{turn:03}"),
        "f": from.as_str(),
        "t": to.as_str(),
        "op": (turn % 50) + 1,
        "q": 15,
        "p": 40,
        "ins": format!("Inspect turn {turn} quota math, patch overflow edge cases, run tests and clippy."),
        "ctx": payload,
        "hist": history_payloads,
        "chk": ["cargo_test", "clippy_clean"]
    });
    serde_json::to_string(&msg).unwrap_or_default()
}

/// Builds a full UTP v0.1 canonical tablet frame (`UTP_FULL`) with Pass-by-Reference line slice.
#[must_use]
pub fn build_utp_full_tablet(
    turn: usize,
    from: Role,
    to: Role,
    ref_id: &str,
    start_line: usize,
    end_line: usize,
    prev_handle: Option<&str>,
) -> String {
    let sig_suffix = prev_handle.map(|h| format!(" SIG:{h}")).unwrap_or_default();
    format!(
        "T#{turn:03}\n\
         H: {from}->{to} OP:{op:02}\n\
         B: Q:15/60 PRI:40/60\n\
         R: {ref_id}[{start_line}..{end_line}]\n\
         P:\n\
           1. ~{ref_id}[{start_line}..{end_line}] INSPECT_SLICE\n\
           2. @ PATCH_QUOTA_GUARD overflow_safe=true\n\
         S: cargo_test_pass + clippy_clean{sig_suffix}",
        op = (turn % 50) + 1
    )
}

/// Builds a UTP frame with inline payloads (`UTP_NO_REF` ablation).
#[must_use]
pub fn build_utp_no_ref_message(
    turn: usize,
    from: Role,
    to: Role,
    payload: &str,
    history_payloads: &[String],
    prev_handle: Option<&str>,
) -> String {
    let sig_suffix = prev_handle.map(|h| format!(" SIG:{h}")).unwrap_or_default();
    let frame = format!(
        "T#{turn:03}\n\
         H: {from}->{to} OP:{op:02}\n\
         B: Q:15/60 PRI:40/60\n\
         R: NONE\n\
         P:\n\
           1. ? INSPECT_INLINE turn={turn}\n\
           2. @ PATCH_QUOTA_GUARD overflow_safe=true\n\
         S: cargo_test_pass + clippy_clean{sig_suffix}",
        op = (turn % 50) + 1
    );
    let mut full = frame;
    full.push_str("\n--- INLINE_PAYLOAD ---\n");
    full.push_str(payload);
    for (idx, h) in history_payloads.iter().enumerate() {
        full.push_str(&format!("\n--- HISTORY_{idx} ---\n"));
        full.push_str(h);
    }
    full
}

/// Builds a UTP frame with Pass-by-Reference slices but verbose prose in `P:` (`UTP_NO_PROC` ablation).
#[must_use]
pub fn build_utp_no_proc_tablet(
    turn: usize,
    from: Role,
    to: Role,
    ref_id: &str,
    start_line: usize,
    end_line: usize,
    prev_handle: Option<&str>,
) -> String {
    let sig_suffix = prev_handle.map(|h| format!(" SIG:{h}")).unwrap_or_default();
    format!(
        "T#{turn:03}\n\
         H: {from}->{to} OP:{op:02}\n\
         B: Q:15/60 PRI:40/60\n\
         R: {ref_id}[{start_line}..{end_line}]\n\
         P:\n\
           1. ~{ref_id}[{start_line}..{end_line}] EXECUTE Please carefully inspect the referenced code slice from turn {turn} and check every integer arithmetic path for overflow or rounding discrepancies.\n\
           2. @ APPLY After identifying any boundary issues, apply a minimal memory-safe Rust patch without introducing unsafe code and confirm full compatibility with workspace tests and clippy.\n\
         S: cargo_test_pass + clippy_clean{sig_suffix}",
        op = (turn % 50) + 1
    )
}
