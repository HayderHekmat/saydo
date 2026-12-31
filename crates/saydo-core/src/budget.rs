use crate::domain::{ElementTier, TokenUsage};
use crate::error::CoreError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Hard USD and token limits enforced by a `BudgetBreaker`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BudgetLimit {
    /// Maximum cumulative USD spend permitted.
    pub max_usd: f64,
    /// Maximum cumulative tokens permitted.
    pub max_total_tokens: u64,
}

impl Default for BudgetLimit {
    fn default() -> Self {
        Self {
            max_usd: 2.0,
            max_total_tokens: 2_000_000,
        }
    }
}

/// Point-in-time expenditure summary across the orchestrator and per worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetSnapshot {
    /// Total USD consumed so far.
    pub total_usd: f64,
    /// Remaining USD before tripping.
    pub remaining_usd: f64,
    /// Total tokens consumed so far.
    pub total_tokens: u64,
    /// Remaining tokens before tripping.
    pub remaining_tokens: u64,
    /// Per-actor USD breakdown.
    pub per_actor_usd: BTreeMap<String, f64>,
}

/// Circuit breaker enforcing per-actor and global expenditure limits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetBreaker {
    global_limit: BudgetLimit,
    per_actor_limits: BTreeMap<String, BudgetLimit>,
    total_usd: f64,
    total_tokens: u64,
    per_actor_usd: BTreeMap<String, f64>,
    per_actor_tokens: BTreeMap<String, u64>,
}

impl BudgetBreaker {
    /// Creates a new `BudgetBreaker` with a global expenditure limit.
    #[must_use]
    pub fn new(global_limit: BudgetLimit) -> Self {
        Self {
            global_limit,
            per_actor_limits: BTreeMap::new(),
            total_usd: 0.0,
            total_tokens: 0,
            per_actor_usd: BTreeMap::new(),
            per_actor_tokens: BTreeMap::new(),
        }
    }

    /// Assigns an optional tighter budget ceiling to a specific actor or subagent.
    pub fn set_actor_limit(&mut self, actor: impl Into<String>, limit: BudgetLimit) {
        self.per_actor_limits.insert(actor.into(), limit);
    }

    /// Checks whether a given actor can proceed before issuing a model request.
    pub fn check_can_proceed(&self, actor: &str) -> Result<(), CoreError> {
        if !self.total_usd.is_finite()
            || self.total_usd >= self.global_limit.max_usd
            || self.total_tokens >= self.global_limit.max_total_tokens
        {
            return Err(CoreError::BudgetExceeded {
                scope: "total".to_owned(),
                spent_usd: self.total_usd,
                limit_usd: self.global_limit.max_usd,
                spent_tokens: self.total_tokens,
                limit_tokens: self.global_limit.max_total_tokens,
            });
        }

        if let Some(actor_limit) = self.per_actor_limits.get(actor) {
            let spent_usd = self.per_actor_usd.get(actor).copied().unwrap_or(0.0);
            let spent_tokens = self.per_actor_tokens.get(actor).copied().unwrap_or(0);
            if !spent_usd.is_finite()
                || spent_usd >= actor_limit.max_usd
                || spent_tokens >= actor_limit.max_total_tokens
            {
                return Err(CoreError::BudgetExceeded {
                    scope: actor.to_owned(),
                    spent_usd,
                    limit_usd: actor_limit.max_usd,
                    spent_tokens,
                    limit_tokens: actor_limit.max_total_tokens,
                });
            }
        }
        Ok(())
    }

    /// Records usage from a completed model call and verifies ceilings were not breached.
    pub fn record_usage(
        &mut self,
        actor: &str,
        tier: ElementTier,
        usage: &TokenUsage,
    ) -> Result<BudgetSnapshot, CoreError> {
        self.record_cost(
            actor,
            usage.cost_usd(tier.default_rates()),
            usage.total_tokens(),
        )
    }

    /// Records an already-priced spend (e.g. a worker whose turns ran on several tiers)
    /// and verifies ceilings were not breached.
    pub fn record_cost(
        &mut self,
        actor: &str,
        turn_usd: f64,
        turn_tokens: u64,
    ) -> Result<BudgetSnapshot, CoreError> {
        if !turn_usd.is_finite() || turn_usd < 0.0 {
            return Err(CoreError::BudgetExceeded {
                scope: actor.to_owned(),
                spent_usd: self.total_usd,
                limit_usd: self.global_limit.max_usd,
                spent_tokens: self.total_tokens,
                limit_tokens: self.global_limit.max_total_tokens,
            });
        }

        self.total_usd += turn_usd;
        self.total_tokens = self.total_tokens.saturating_add(turn_tokens);

        let actor_usd = self.per_actor_usd.entry(actor.to_owned()).or_insert(0.0);
        *actor_usd += turn_usd;

        let actor_tokens = self.per_actor_tokens.entry(actor.to_owned()).or_insert(0);
        *actor_tokens = actor_tokens.saturating_add(turn_tokens);

        if !self.total_usd.is_finite()
            || self.total_usd > self.global_limit.max_usd
            || self.total_tokens > self.global_limit.max_total_tokens
        {
            return Err(CoreError::BudgetExceeded {
                scope: "total".to_owned(),
                spent_usd: self.total_usd,
                limit_usd: self.global_limit.max_usd,
                spent_tokens: self.total_tokens,
                limit_tokens: self.global_limit.max_total_tokens,
            });
        }

        if let Some(actor_limit) = self.per_actor_limits.get(actor) {
            let spent_usd = *actor_usd;
            let spent_tokens = *actor_tokens;
            if !spent_usd.is_finite()
                || spent_usd > actor_limit.max_usd
                || spent_tokens > actor_limit.max_total_tokens
            {
                return Err(CoreError::BudgetExceeded {
                    scope: actor.to_owned(),
                    spent_usd,
                    limit_usd: actor_limit.max_usd,
                    spent_tokens,
                    limit_tokens: actor_limit.max_total_tokens,
                });
            }
        }

        Ok(self.snapshot())
    }

    /// Returns current expenditure snapshot.
    #[must_use]
    pub fn snapshot(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            total_usd: self.total_usd,
            remaining_usd: (self.global_limit.max_usd - self.total_usd).max(0.0),
            total_tokens: self.total_tokens,
            remaining_tokens: self
                .global_limit
                .max_total_tokens
                .saturating_sub(self.total_tokens),
            per_actor_usd: self.per_actor_usd.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_breaker_trips_when_ceiling_exceeded() {
        let mut breaker = BudgetBreaker::new(BudgetLimit {
            max_usd: 0.01,
            max_total_tokens: 1_000_000,
        });
        assert!(breaker.check_can_proceed("worker-1").is_ok());

        let heavy_turn = TokenUsage {
            input_tokens: 100_000,
            cached_input_tokens: 0,
            output_tokens: 10_000,
            thinking_tokens: 0,
            ..TokenUsage::default()
        };
        // On Neon ($2.50/M in + $12/M out), 100k in = $0.25, 10k out = $0.12 -> trips $0.01 limit.
        let err = breaker
            .record_usage("worker-1", ElementTier::Neon, &heavy_turn)
            .unwrap_err();
        assert!(matches!(err, CoreError::BudgetExceeded { .. }));
        assert!(breaker.check_can_proceed("worker-1").is_err());
    }

    #[test]
    fn nan_infinite_or_negative_cost_is_rejected_and_cannot_bypass_budget() {
        let mut breaker = BudgetBreaker::new(BudgetLimit {
            max_usd: 1.0,
            max_total_tokens: 1_000_000,
        });
        breaker.record_cost("worker-1", 0.60, 100).unwrap();

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.50] {
            let err = breaker.record_cost("worker-1", bad, 10).unwrap_err();
            assert!(matches!(err, CoreError::BudgetExceeded { .. }));
            assert!((breaker.snapshot().total_usd - 0.60).abs() < 1e-12);
        }

        // Valid spend continues to enforce the original max_usd ceiling.
        let tripped = breaker.record_cost("worker-1", 0.50, 100).unwrap_err();
        assert!(matches!(tripped, CoreError::BudgetExceeded { .. }));
        assert!(breaker.check_can_proceed("worker-1").is_err());
    }
}
