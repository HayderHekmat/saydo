//! Built-in skill templates that can be copied into a workspace as `skills/<slug>/SKILL.md`.

/// One built-in skill template: `(slug, SKILL.md text)`.
pub const SKILL_TEMPLATES: &[(&str, &str)] = &[
    ("tdd", include_str!("../templates/tdd.md")),
    (
        "diagnosing-bugs",
        include_str!("../templates/diagnosing-bugs.md"),
    ),
    ("grilling", include_str!("../templates/grilling.md")),
    ("code-review", include_str!("../templates/code-review.md")),
    (
        "domain-modeling",
        include_str!("../templates/domain-modeling.md"),
    ),
    ("research", include_str!("../templates/research.md")),
    ("a2ui", include_str!("../templates/a2ui.md")),
];

/// Returns the template text for `slug`, if it exists.
#[must_use]
pub fn skill_template(slug: &str) -> Option<&'static str> {
    SKILL_TEMPLATES
        .iter()
        .find(|(name, _)| *name == slug)
        .map(|(_, text)| *text)
}

#[cfg(test)]
mod tests {
    use super::{SKILL_TEMPLATES, skill_template};

    #[test]
    fn every_template_has_valid_frontmatter_and_fits_the_line_budget() {
        assert!(!SKILL_TEMPLATES.is_empty());
        for (slug, text) in SKILL_TEMPLATES {
            let mut lines = text.lines();
            assert_eq!(lines.next(), Some("---"), "{slug}: must start with ---");
            assert_eq!(
                lines.next(),
                Some(format!("name: {slug}").as_str()),
                "{slug}: line 2 must be the name"
            );
            let description = lines
                .next()
                .and_then(|line| line.strip_prefix("description:"))
                .map_or("", str::trim);
            assert!(!description.is_empty(), "{slug}: description missing");
            assert!(
                description.chars().count() <= 160,
                "{slug}: description longer than 160 characters"
            );
            assert_eq!(
                lines.next(),
                Some("---"),
                "{slug}: frontmatter must be name and description only"
            );
            assert!(text.lines().count() <= 70, "{slug}: more than 70 lines");
            assert_eq!(skill_template(slug), Some(*text));
        }
        assert_eq!(skill_template("no-such-template"), None);
    }

    #[test]
    fn every_builtin_template_passes_skill_security_scan() {
        for (slug, text) in SKILL_TEMPLATES {
            let report = saydo_sentinel::scan_skill_markdown(text);
            assert_eq!(
                report.verdict,
                saydo_sentinel::SkillScanVerdict::Pass,
                "{slug}: built-in template triggered unexpected security findings: {:?}",
                report.findings
            );
            assert_eq!(report.risk_score, 0, "{slug}: expected 0 risk score");
        }
    }
}
