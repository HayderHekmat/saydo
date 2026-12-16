use serde::{Deserialize, Serialize};
use std::fmt;

/// The three Gemini 4 reasoning tiers orchestrated by Valence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElementTier {
    /// Fast, high-throughput, 1M-context tier for routine execution and parallel worker fans.
    Hydrogen,
    /// Intermediate analytical tier for verification, complex schemas, and error recovery.
    Carbon,
    /// Frontier reasoning tier for architectural planning, deadlocks, and high-stakes review.
    Neon,
}

impl ElementTier {
    /// Canonical Gemini 4 API model identifier for this tier.
    #[must_use]
    pub const fn model_id(self) -> &'static str {
        match self {
            Self::Hydrogen => "gemini-4-hydrogen",
            Self::Carbon => "gemini-4-carbon",
            Self::Neon => "gemini-4-neon",
        }
    }

    /// Next higher reasoning tier, if any.
    #[must_use]
    pub const fn escalate(self) -> Option<Self> {
        match self {
            Self::Hydrogen => Some(Self::Carbon),
            Self::Carbon => Some(Self::Neon),
            Self::Neon => None,
        }
    }

    /// Default per-million-token pricing model reflecting Gemini 4's 95% implicit cache discount.
    #[must_use]
    pub const fn default_rates(self) -> CostRates {
        match self {
            Self::Hydrogen => CostRates::with_cache_discount(0.25, 1.00),
            Self::Carbon => CostRates::with_cache_discount(1.25, 5.00),
            Self::Neon => CostRates::with_cache_discount(2.50, 12.00),
        }
    }
}

impl fmt::Display for ElementTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.model_id())
    }
}

/// Token pricing in USD per 1,000,000 tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostRates {
    /// Cost per 1M uncached input tokens.
    pub input_per_million: f64,
    /// Cost per 1M cached input tokens (5% of uncached rate under 95% Gemini 4 implicit caching).
    pub cached_input_per_million: f64,
    /// Cost per 1M output (and thinking) tokens.
    pub output_per_million: f64,
}

impl CostRates {
    /// Constructs rates applying Gemini 4's 95% implicit prefix cache discount (`0.05 * input`).
    #[must_use]
    pub const fn with_cache_discount(input_per_million: f64, output_per_million: f64) -> Self {
        Self {
            input_per_million,
            cached_input_per_million: input_per_million * 0.05,
            output_per_million,
        }
    }
}

/// Token accounting metrics reported by a model turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Total prompt tokens evaluated (includes cached prefix tokens when provider reports total).
    pub input_tokens: u64,
    /// Subset of `input_tokens` served from Gemini 4 implicit/explicit KV cache.
    pub cached_input_tokens: u64,
    /// Generated candidate output tokens.
    pub output_tokens: u64,
    /// Internal reasoning tokens emitted by the tier.
    pub thinking_tokens: u64,
}

impl TokenUsage {
    /// Fraction of prompt tokens served from cache (`0.0..=1.0`).
    #[must_use]
    pub fn cache_hit_ratio(&self) -> f64 {
        if self.input_tokens == 0 {
            return 0.0;
        }
        let cached = self.cached_input_tokens.min(self.input_tokens);
        (cached as f64) / (self.input_tokens as f64)
    }

    /// Total tokens billed across prompt, output, and thinking.
    #[must_use]
    pub const fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.thinking_tokens)
    }

    /// Computes USD cost given tier rates, billing cached prefix tokens at 5% rate.
    #[must_use]
    pub fn cost_usd(&self, rates: CostRates) -> f64 {
        let cached = self.cached_input_tokens.min(self.input_tokens);
        let uncached = self.input_tokens.saturating_sub(cached);
        let output_total = self.output_tokens.saturating_add(self.thinking_tokens);

        let uncached_cost = (uncached as f64 / 1_000_000.0) * rates.input_per_million;
        let cached_cost = (cached as f64 / 1_000_000.0) * rates.cached_input_per_million;
        let output_cost = (output_total as f64 / 1_000_000.0) * rates.output_per_million;
        uncached_cost + cached_cost + output_cost
    }

    /// Accumulates another turn's usage into `self`.
    pub fn add_assign(&mut self, other: &Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.thinking_tokens = self.thinking_tokens.saturating_add(other.thinking_tokens);
    }
}

/// Paperclip-inspired hierarchical alignment connecting a task to its overarching mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalLineage {
    /// Identifier of the top-level mission.
    pub mission_id: String,
    /// Human-readable mission statement.
    pub mission_title: String,
    /// Identifier of the parent goal.
    pub goal_id: String,
    /// Human-readable goal description.
    pub goal_title: String,
    /// Identifier of this specific bounded task.
    pub task_id: String,
    /// Human-readable task title.
    pub task_title: String,
    /// Optional parent task identifier when spawned by a coordinator or subagent fork.
    pub parent_task_id: Option<String>,
}

impl GoalLineage {
    /// Convenience constructor for standalone CLI or single-mission tasks.
    #[must_use]
    pub fn standalone(task_id: impl Into<String>, task_title: impl Into<String>) -> Self {
        let tid = task_id.into();
        let title = task_title.into();
        Self {
            mission_id: "mission-default".to_owned(),
            mission_title: "Local Cell Execution".to_owned(),
            goal_id: "goal-default".to_owned(),
            goal_title: title.clone(),
            task_id: tid,
            task_title: title,
            parent_task_id: None,
        }
    }
}

/// Unit of work submitted to the Valence orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSpec {
    /// Unique task identifier.
    pub id: String,
    /// User or scheduler prompt instructing the task.
    pub prompt: String,
    /// Alignment chain back to mission and goal.
    pub lineage: GoalLineage,
    /// Optional forced starting tier (`None` defaults to `ElementTier::Hydrogen`).
    pub initial_tier: Option<ElementTier>,
    /// Signals that verification is required, starting or escalating to at least Carbon.
    pub requires_verification: bool,
    /// Maximum model turns permitted for this task before halting cleanly.
    pub max_turns: usize,
    /// Earlier conversation turns replayed before `prompt` (chat memory), oldest first.
    #[serde(default)]
    pub prior_turns: Vec<PriorTurn>,
}

/// One earlier conversation turn carried into a new task as chat memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorTurn {
    /// `true` for a human message, `false` for an agent reply.
    pub from_user: bool,
    /// Message text.
    pub text: String,
}

impl TaskSpec {
    /// Builds a default task specification with sensible limits (`max_turns = 12`).
    #[must_use]
    pub fn new(id: impl Into<String>, prompt: impl Into<String>) -> Self {
        let id_str = id.into();
        let prompt_str = prompt.into();
        Self {
            lineage: GoalLineage::standalone(id_str.clone(), prompt_str.clone()),
            id: id_str,
            prompt: prompt_str,
            initial_tier: None,
            requires_verification: false,
            max_turns: 12,
            prior_turns: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_tokens_receive_95_percent_discount() {
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            cached_input_tokens: 900_000,
            output_tokens: 0,
            thinking_tokens: 0,
        };
        let rates = ElementTier::Hydrogen.default_rates();
        // 100k uncached * $0.25/M = $0.025
        // 900k cached * ($0.25 * 0.05)/M = 0.9 * 0.0125 = $0.01125
        let cost = usage.cost_usd(rates);
        assert!((cost - 0.03625).abs() < 1e-9);
        assert!((usage.cache_hit_ratio() - 0.9).abs() < 1e-9);
    }

    #[test]
    fn element_tiers_order_and_escalate_cleanly() {
        assert_eq!(ElementTier::Hydrogen.escalate(), Some(ElementTier::Carbon));
        assert_eq!(ElementTier::Carbon.escalate(), Some(ElementTier::Neon));
        assert_eq!(ElementTier::Neon.escalate(), None);
        assert!(ElementTier::Hydrogen < ElementTier::Neon);
    }
}
