#![no_main]

use libfuzzer_sys::fuzz_target;
use saydo_sentinel::{SecretVault, scan_builtin_secret_patterns};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = scan_builtin_secret_patterns(&text);

    let mut vault = SecretVault::new();
    vault.register(
        "fuzz_key",
        "saydo-fuzz-secret-value-1234567890",
        vec!["shell".to_owned()],
        vec!["cargo test".to_owned()],
    );
    let scrubbed = vault.scrub(&text);
    assert!(!scrubbed.contains("saydo-fuzz-secret-value-1234567890"));
});
