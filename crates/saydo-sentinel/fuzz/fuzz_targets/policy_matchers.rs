#![no_main]

use libfuzzer_sys::fuzz_target;
use saydo_sentinel::policy::{host_matches_domain, write_glob_matches};

fuzz_target!(|data: &[u8]| {
    let Some(split) = data.iter().position(|&b| b == 0) else {
        return;
    };
    let a = String::from_utf8_lossy(&data[..split]);
    let b = String::from_utf8_lossy(&data[split + 1..]);

    if host_matches_domain(&a, &b) {
        let host = a.trim().to_ascii_lowercase();
        let domain = b.trim().to_ascii_lowercase();
        assert!(!domain.is_empty());
        assert!(host == domain || host.ends_with(&format!(".{domain}")));
    }

    let _ = write_glob_matches(&a, &b);
});
