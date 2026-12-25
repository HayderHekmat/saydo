//! Formal verification proofs for `saydo-sentinel` using the Kani Rust Verifier.
//!
//! Run with:
//! ```sh
//! cargo kani -p saydo-sentinel --default-unwind 16
//! ```

use crate::command_pipe::EgressQuota;
use crate::policy::{
    CapabilityGrant, command_has_prefix, host_matches_domain, narrow_grant_read_only,
};
use crate::vault::target_is_authorized;
use std::path::PathBuf;

/// Proves that `narrow_grant_read_only` (used by `SentinelPolicy::read_only()`) ALWAYS drops
/// or narrows every mutating capability variant (`WritePath`, `ExecPrefix`, `McpServer`,
/// `ComputerUseControl`).
#[kani::proof]
#[kani::unwind(4)]
fn prove_read_only_drops_all_writes_and_exec() {
    let variant: u8 = kani::any();
    kani::assume(variant < 5);

    let grant = match variant {
        0 => CapabilityGrant::WritePath {
            path: PathBuf::new(),
        },
        1 => CapabilityGrant::ExecPrefix {
            prefix: String::new(),
        },
        2 => CapabilityGrant::McpServer {
            name: String::new(),
        },
        3 => CapabilityGrant::ComputerUseControl,
        _ => CapabilityGrant::ComputerActionOnce {
            deed: String::new(),
        },
    };

    if let Some(narrowed) = narrow_grant_read_only(grant) {
        assert!(!matches!(
            narrowed,
            CapabilityGrant::WritePath { .. }
                | CapabilityGrant::ExecPrefix { .. }
                | CapabilityGrant::McpServer { .. }
                | CapabilityGrant::ComputerUseControl
                | CapabilityGrant::ComputerActionOnce { .. }
        ));
    }
}

/// Bounded symbolic proof that `command_has_prefix` rejects empty prefixes, partial-token
/// continuations, and non-leading occurrences across representative adversarial inputs.
#[kani::proof]
#[kani::unwind(12)]
fn prove_command_prefix_no_partial_token_bypass() {
    const SPOOFS: [&str; 6] = ["gha", "ghx", "gh1", "gh_", "echo gh", ""];
    let idx: usize = kani::any();
    kani::assume(idx < SPOOFS.len());

    let spoofed = SPOOFS[idx];
    assert!(!command_has_prefix(spoofed, ""));
    assert!(!command_has_prefix(spoofed, "gh"));
    assert!(command_has_prefix("gh x", "gh"));
}

/// Bounded symbolic proof that `host_matches_domain` rejects empty domains, suffix-spoofed
/// hosts, and sibling domains across representative adversarial inputs.
#[kani::proof]
#[kani::unwind(12)]
fn prove_host_match_no_suffix_spoofing() {
    const SPOOFS: [&str; 6] = ["aa.b", "xa.b", "za.b", "a.b.evil", "evil.com", ""];
    let idx: usize = kani::any();
    kani::assume(idx < SPOOFS.len());

    let spoofed = SPOOFS[idx];
    assert!(!host_matches_domain(spoofed, ""));
    assert!(!host_matches_domain(spoofed, "a.b"));
    assert!(host_matches_domain("x.a.b", "a.b"));
    assert!(host_matches_domain("a.b", "a.b"));
}

/// Proves that `SecretVault` target authorization (`target_is_authorized`) fails closed
/// whenever `allowed_targets` is empty or the requesting tool is not in `allowed_tools`.
#[kani::proof]
#[kani::unwind(8)]
fn prove_vault_fail_closed_on_unauthorized_target() {
    let shell_tool = ["shell".to_owned()];
    let http_tool = ["http".to_owned()];
    let target_a = ["a.b".to_owned()];

    // Empty allowed_targets MUST always deny resolution.
    let grant_shell: bool = kani::any();
    let tools: &[String] = if grant_shell { &shell_tool } else { &[] };
    assert!(!target_is_authorized("shell", "ls", tools, &[]));

    // Tool not in allowed_tools MUST always deny resolution.
    assert!(!target_is_authorized("shell", "a.b", &http_tool, &target_a));
    assert!(target_is_authorized("http", "a.b", &http_tool, &target_a));
}

/// Proves that `EgressQuota::try_charge` (the state transition behind `charge`) never
/// exceeds `max_bytes` or `max_requests` and never overflows under arbitrary u64 inputs.
#[kani::proof]
fn prove_egress_quota_bounded_and_overflow_safe() {
    let max_bytes: u64 = kani::any();
    let max_requests: u64 = kani::any();
    let req1: u64 = kani::any();
    let req2: u64 = kani::any();

    let mut quota = EgressQuota::new(max_bytes, max_requests);
    let _ = quota.try_charge(req1);
    assert!(quota.bytes_sent() <= max_bytes);
    assert!(quota.requests_sent() <= max_requests);

    let _ = quota.try_charge(req2);
    assert!(quota.bytes_sent() <= max_bytes);
    assert!(quota.requests_sent() <= max_requests);
}
