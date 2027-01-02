#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Host-side Sentinel capability firewall, canonical path-traversal jail,
//! surrogate secret substitution, and bidirectional observation scrubbing.

pub mod command_pipe;
pub mod desktop_guard;
pub mod error;
pub mod execution_gate;
pub mod guard;
pub mod policy;
#[cfg(kani)]
mod proofs;
pub mod skill_scan;
pub mod taint;
pub mod vault;

pub use command_pipe::{
    CommandAuthority, CommandVerifier, CoreToToolsFrame, DEFAULT_EGRESS_BYTES,
    DEFAULT_EGRESS_REQUESTS, EgressQuota, MAX_SESSION_CALLS, SessionKey, SignedToolCall,
    ToolsToCoreFrame, hmac_sha256_hex,
};
pub use desktop_guard::{
    DENIED_DESKTOP_APPS, DENIED_WINDOW_TOKENS, DesktopActionContext, DesktopRiskClass,
    DesktopVerdict, evaluate_desktop_action, is_denied_desktop_window,
};
pub use error::SentinelError;
pub use execution_gate::{ExecutionGate, GateConfig, GateVerdict, TargetClass};
pub use guard::Sentinel;
pub use policy::{
    ActionRequest, CapabilityGrant, SentinelPolicy, is_protected_workspace_path,
    is_skills_root_dir, write_glob_matches,
};
pub use skill_scan::{
    DEFAULT_SKILL_BLOCK_THRESHOLD, SkillFinding, SkillRiskSeverity, SkillScanReport,
    SkillScanVerdict, scan_skill_file, scan_skill_file_with_threshold, scan_skill_markdown,
    scan_skill_markdown_with_threshold, scan_skill_parts, scan_skill_parts_with_threshold,
};
pub use taint::{
    DEFAULT_TAINT_SINKS, DEFAULT_TAINT_SOURCES, TaintAuditEvent, TaintAuditKind, TaintConfig,
    TaintDecisionRecord, TaintLabel, TaintMode, TaintOutcome, TaintSourceRecord, TaintState,
    call_touched_secret, classify_search_output_taint, classify_shell_pre_exec_taint,
    classify_taint_sink, classify_taint_source,
    clear_taint, evaluate_taint, init_clean_taint, ledger_has_taint_history, load_or_init_taint,
    load_taint, payload_contains_secret, record_taint_decision, record_taint_source, save_taint,
    taint_file_path,
};
pub use vault::{
    BUILTIN_SECRET_RULES, SecretVault, is_secret_env_name, scan_builtin_secret_patterns,
};
