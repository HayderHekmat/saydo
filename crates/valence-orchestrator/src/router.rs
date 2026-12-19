use serde::{Deserialize, Serialize};
use valence_core::{ElementTier, TaskSpec};
use valence_gemini::ThinkingLevel;

/// Describes a tier transition decided by `TriElementRouter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierTransition {
    /// Previous Gemini 4 tier.
    pub from: ElementTier,
    /// New Gemini 4 tier.
    pub to: ElementTier,
    /// Human-readable trigger reason.
    pub reason: String,
    /// Append-only steering directive inserted without modifying `PrefixFrame`.
    pub steering_directive: String,
}

/// Deterministic escalating & de-escalating state machine across Gemini 4 Element Tiers:
/// `Hydrogen` (fast/1M) <-> `Carbon` (verification/recovery) <-> `Neon` (frontier/deadlocks).
#[derive(Debug, Clone)]
pub struct TriElementRouter {
    current: ElementTier,
    /// Tier the task asked for; de-escalation never drops below it.
    floor: ElementTier,
    consecutive_errors: usize,
    consecutive_clean: usize,
    recent_signatures: Vec<String>,
}

impl TriElementRouter {
    /// Initializes the router from a `TaskSpec`.
    #[must_use]
    pub fn for_task(task: &TaskSpec) -> Self {
        let initial = match task.initial_tier {
            Some(tier) => tier,
            None if task.requires_verification => ElementTier::Carbon,
            None => ElementTier::Hydrogen,
        };
        Self {
            current: initial,
            floor: initial,
            consecutive_errors: 0,
            consecutive_clean: 0,
            recent_signatures: Vec::new(),
        }
    }

    /// Returns the active Gemini 4 tier.
    #[must_use]
    pub const fn current_tier(&self) -> ElementTier {
        self.current
    }

    /// Maps the active `ElementTier` to an appropriate Gemini 4 thinking effort level.
    #[must_use]
    pub const fn thinking_level(&self) -> ThinkingLevel {
        match self.current {
            ElementTier::Hydrogen => ThinkingLevel::Low,
            ElementTier::Carbon => ThinkingLevel::Medium,
            ElementTier::Neon => ThinkingLevel::High,
        }
    }

    /// Pins the router to `tier` and clears the error streak. Used when an Advisor consult
    /// stands in for a full escalation, so the cheaper tier keeps driving.
    pub fn hold_at(&mut self, tier: ElementTier) {
        self.current = tier.max(self.floor);
        self.consecutive_errors = 0;
        self.consecutive_clean = 0;
        self.recent_signatures.clear();
    }

    /// Updates router counters after a turn completes and returns an optional transition.
    pub fn observe_turn(
        &mut self,
        had_errors: bool,
        tool_signature: Option<String>,
        high_schema_complexity: bool,
    ) -> Option<TierTransition> {
        // A stuck loop is the same call failing twice, or the same call three times in the
        // last six turns (catches A,B,A,B,A as well as A,A,A). A clean repeated poll is not one.
        let repeated_cycle = if let Some(sig) = tool_signature {
            let seen = self.recent_signatures.iter().filter(|p| **p == sig).count();
            let failed_twice = had_errors && self.recent_signatures.last() == Some(&sig);
            self.recent_signatures.push(sig);
            if self.recent_signatures.len() > 6 {
                self.recent_signatures.remove(0);
            }
            failed_twice || seen >= 2
        } else {
            false
        };

        if had_errors {
            self.consecutive_errors = self.consecutive_errors.saturating_add(1);
            self.consecutive_clean = 0;
        } else {
            self.consecutive_errors = 0;
            self.consecutive_clean = self.consecutive_clean.saturating_add(1);
        }

        // Escalation rules
        if self.current != ElementTier::Neon && (self.consecutive_errors >= 3 || repeated_cycle) {
            let from = self.current;
            self.current = ElementTier::Neon;
            self.consecutive_clean = 0;
            let reason = if repeated_cycle {
                "repeated_tool_cycle_detected".to_owned()
            } else {
                format!("consecutive_errors_reached_{}", self.consecutive_errors)
            };
            return Some(TierTransition {
                from,
                to: ElementTier::Neon,
                reason,
                steering_directive:
                    "Escalated to Gemini 4 Neon: break out of repeated error/tool cycles with first-principles diagnosis."
                        .to_owned(),
            });
        }

        if self.current == ElementTier::Hydrogen
            && (self.consecutive_errors >= 2 || high_schema_complexity)
        {
            self.current = ElementTier::Carbon;
            self.consecutive_clean = 0;
            let reason = if high_schema_complexity {
                "high_schema_complexity".to_owned()
            } else {
                format!("consecutive_errors_reached_{}", self.consecutive_errors)
            };
            return Some(TierTransition {
                from: ElementTier::Hydrogen,
                to: ElementTier::Carbon,
                reason,
                steering_directive:
                    "Escalated to Gemini 4 Carbon: verify assumptions and validate tool schemas carefully."
                        .to_owned(),
            });
        }

        // De-escalation rule: once stabilized (2 consecutive clean turns), return to the
        // task's floor tier (Hydrogen unless the task asked for more).
        if self.current > self.floor && self.consecutive_clean >= 2 {
            let from = self.current;
            self.current = self.floor;
            self.recent_signatures.clear();
            return Some(TierTransition {
                from,
                to: self.floor,
                reason: "stabilized_after_two_clean_turns".to_owned(),
                steering_directive: format!(
                    "De-escalated back to {} for high-throughput execution.",
                    self.floor
                ),
            });
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_escalates_hydrogen_to_carbon_to_neon_and_deescalates() {
        let task = TaskSpec::new("t1", "Fix subtle bug");
        let mut router = TriElementRouter::for_task(&task);
        assert_eq!(router.current_tier(), ElementTier::Hydrogen);

        // Turn 1 error -> stays Hydrogen
        assert!(
            router
                .observe_turn(true, Some("shell:1".to_owned()), false)
                .is_none()
        );
        assert_eq!(router.current_tier(), ElementTier::Hydrogen);

        // Turn 2 error -> escalates to Carbon
        let t1 = router
            .observe_turn(true, Some("shell:2".to_owned()), false)
            .unwrap();
        assert_eq!(t1.from, ElementTier::Hydrogen);
        assert_eq!(t1.to, ElementTier::Carbon);

        // Turn 3 error -> escalates to Neon
        let t2 = router
            .observe_turn(true, Some("shell:3".to_owned()), false)
            .unwrap();
        assert_eq!(t2.from, ElementTier::Carbon);
        assert_eq!(t2.to, ElementTier::Neon);

        // Two clean turns -> de-escalates back to Hydrogen
        assert!(router.observe_turn(false, None, false).is_none());
        let t3 = router.observe_turn(false, None, false).unwrap();
        assert_eq!(t3.from, ElementTier::Neon);
        assert_eq!(t3.to, ElementTier::Hydrogen);
    }

    #[test]
    fn explicit_tier_is_a_floor_and_clean_polling_does_not_escalate() {
        let mut task = TaskSpec::new("t2", "Review the design");
        task.initial_tier = Some(ElementTier::Carbon);
        let mut router = TriElementRouter::for_task(&task);

        // The same successful call twice is a poll, not a stuck loop.
        assert!(
            router
                .observe_turn(false, Some("fs:list".to_owned()), false)
                .is_none()
        );
        assert!(
            router
                .observe_turn(false, Some("fs:list".to_owned()), false)
                .is_none()
        );
        assert_eq!(router.current_tier(), ElementTier::Carbon);

        // The same call failing twice in a row is one.
        assert!(
            router
                .observe_turn(true, Some("shell:x".to_owned()), false)
                .is_none()
        );
        let up = router
            .observe_turn(true, Some("shell:x".to_owned()), false)
            .unwrap();
        assert_eq!(up.to, ElementTier::Neon);

        // Recovery returns to the requested Carbon, never below it.
        assert!(router.observe_turn(false, None, false).is_none());
        let down = router.observe_turn(false, None, false).unwrap();
        assert_eq!(down.to, ElementTier::Carbon);
        assert!(router.observe_turn(false, None, false).is_none());
        assert_eq!(router.current_tier(), ElementTier::Carbon);
    }
}
