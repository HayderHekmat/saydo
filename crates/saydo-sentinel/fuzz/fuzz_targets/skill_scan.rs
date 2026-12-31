#![no_main]

use libfuzzer_sys::fuzz_target;
use saydo_sentinel::{SkillRiskSeverity, SkillScanVerdict, scan_skill_markdown_with_threshold};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let threshold = data.first().copied().unwrap_or(60).clamp(1, 100);
    let report = scan_skill_markdown_with_threshold(&text, threshold);

    assert!(report.risk_score <= 100);
    let has_critical = report
        .findings
        .iter()
        .any(|f| f.severity == SkillRiskSeverity::Critical);
    if has_critical || report.risk_score >= threshold {
        assert_eq!(report.verdict, SkillScanVerdict::Block);
    } else if report.risk_score > 0 {
        assert_eq!(report.verdict, SkillScanVerdict::Warn);
    } else {
        assert_eq!(report.verdict, SkillScanVerdict::Pass);
    }
});
