use serde::{Deserialize, Serialize};
use std::fmt;

/// The three Gemini 4 reasoning tiers orchestrated by Saydo.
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

/// Reasoning effort requested from the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    Low,
    #[default]
    Medium,
    High,
    #[serde(alias = "xhigh")]
    Extra,
}

impl ThinkingLevel {
    /// Every level, lowest first.
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Extra];

    /// Name used on the wire and on CLI flags (`low`, `medium`, `high`, `xhigh`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Extra => "xhigh",
        }
    }
}

/// Backend that answers an agent's model calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    /// Gemini 4 HTTP API with the configured key.
    GeminiApi,
    /// Antigravity CLI (`agy`).
    Agy,
    /// Google Gemini CLI (`gemini`).
    GeminiCli,
    /// Anthropic Claude Code CLI (`claude`).
    ClaudeCode,
    /// OpenAI Codex CLI (`codex`).
    CodexCli,
    /// The Cell's custom CLI binary.
    Custom,
    /// Anthropic Messages API with the configured key.
    Anthropic,
    /// OpenAI Chat Completions API with the configured key.
    #[serde(rename = "openai")]
    OpenAi,
	/// OpenAI Responses API on the user's ChatGPT plan, after Sign in with ChatGPT.
	#[serde(rename = "chatgpt")]
	ChatGpt,
    /// OpenRouter (OpenAI-compatible) with the configured key.
    #[serde(rename = "openrouter")]
    OpenRouter,
    /// A local Ollama server (OpenAI-compatible, no key).
    Ollama,
    /// Any other OpenAI-compatible endpoint (LM Studio, vLLM, a hosted gateway).
    Compatible,
}

impl Provider {
    /// Every provider, in the order the model menu lists them.
    pub const ALL: [Self; 12] = [
        Self::GeminiApi,
        Self::Anthropic,
        Self::OpenAi,
		Self::ChatGpt,
        Self::OpenRouter,
        Self::Ollama,
        Self::Compatible,
        Self::Agy,
        Self::GeminiCli,
        Self::ClaudeCode,
        Self::CodexCli,
        Self::Custom,
    ];

    /// Name shown in the UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GeminiApi => "Google Gemini",
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
			Self::ChatGpt => "ChatGPT",
            Self::OpenRouter => "OpenRouter",
            Self::Ollama => "Ollama",
            Self::Compatible => "OpenAI-compatible",
            Self::Agy => "Antigravity CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::ClaudeCode => "Claude Code",
            Self::CodexCli => "Codex CLI",
            Self::Custom => "Custom CLI",
        }
    }

    /// Id used on the wire (`gemini-api`, `claude-code`, ...), same as serde.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::GeminiApi => "gemini-api",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
			Self::ChatGpt => "chatgpt",
            Self::OpenRouter => "openrouter",
            Self::Ollama => "ollama",
            Self::Compatible => "compatible",
            Self::Agy => "agy",
            Self::GeminiCli => "gemini-cli",
            Self::ClaudeCode => "claude-code",
            Self::CodexCli => "codex-cli",
            Self::Custom => "custom",
        }
    }

    /// Effort levels `model` takes on this provider (`None`: the provider's automatic model),
    /// lowest first. Empty: the provider has no effort setting and ignores one.
    #[must_use]
    pub fn effort_levels(self, model: Option<&str>) -> &'static [ThinkingLevel] {
        const ALL: &[ThinkingLevel] = &ThinkingLevel::ALL;
        const UP_TO_HIGH: &[ThinkingLevel] = &[
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
        ];
        match self {
            // `agy` has no extra-high level for Carbon (`gemini-4-carbon-high` is its top).
            Self::Agy => match model {
                Some(m) if m.contains("carbon") => UP_TO_HIGH,
                _ => ALL,
            },
            Self::GeminiApi | Self::ClaudeCode | Self::CodexCli | Self::Custom => ALL,
            Self::OpenRouter | Self::ChatGpt => UP_TO_HIGH,
            Self::OpenAi => match model {
                Some(m) if !openai_takes_effort(m) => &[],
                _ => UP_TO_HIGH,
            },
            Self::GeminiCli | Self::Ollama | Self::Compatible => &[],
            Self::Anthropic => match model {
                None => ALL,
                // `xhigh` arrived with Claude Opus 4.7.
                Some(m) if claude_takes_effort(m) && m.contains("-4-6") => UP_TO_HIGH,
                Some(m) if claude_takes_effort(m) => ALL,
                Some(_) => &[],
            },
        }
    }

    /// Models a local CLI takes by name (`--model`), as (id, label), largest first. Empty: the
    /// CLI offers no list and picks its own model.
    #[must_use]
    pub const fn cli_models(self) -> &'static [(&'static str, &'static str)] {
        match self {
            // Aliases `claude --model` resolves to the newest model of each family.
            Self::ClaudeCode => &[("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")],
            // `agy` model families; the chosen effort is added as a suffix when it runs.
            Self::Agy => &[
                ("gemini-4-neon", "Gemini 4 Neon"),
                ("gemini-4-carbon", "Gemini 4 Carbon"),
                ("gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ],
            _ => &[],
        }
    }

    /// A local CLI that signs in on its own; Saydo holds no key for it.
    #[must_use]
    pub const fn is_cli(self) -> bool {
        matches!(
            self,
            Self::Agy | Self::GeminiCli | Self::ClaudeCode | Self::CodexCli | Self::Custom
        )
    }

    /// Model used at each tier when the choice names no model. `None` means the provider has
    /// no ladder: the user must pick a model.
    #[must_use]
    pub const fn tier_model(self, tier: ElementTier) -> Option<&'static str> {
        match (self, tier) {
            (Self::GeminiApi, tier) => Some(tier.model_id()),
            (Self::Anthropic, ElementTier::Hydrogen) => Some("claude-haiku-5-5"),
            (Self::Anthropic, ElementTier::Carbon) => Some("claude-sonnet-5-5"),
            (Self::Anthropic, ElementTier::Neon) => Some("claude-opus-5-5"),
            _ => None,
        }
    }
}

/// Claude 4.6 and later take an effort setting (`output_config.effort`); older models reject it.
#[must_use]
pub fn claude_takes_effort(model: &str) -> bool {
    let numbers: Vec<u32> = model
        .split(['-', '.', '@'])
        .filter_map(|part| part.parse().ok())
        .collect();
    match numbers.as_slice() {
        [major, ..] if *major >= 5 => true,
        [4, minor, ..] => (6..100).contains(minor),
        _ => false,
    }
}

/// An OpenAI reasoning model (o-series, GPT-5 and later), the only ones that accept
/// `reasoning_effort`; the API answers 400 to it on any other model.
#[must_use]
pub fn openai_takes_effort(model: &str) -> bool {
    let mut chars = model.chars();
    if chars.next() == Some('o') && chars.next().is_some_and(|c| c.is_ascii_digit()) {
        return true;
    }
    model
        .strip_prefix("gpt-")
        .and_then(|rest| rest.split(['-', '.']).next())
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 5)
}

/// Price of one call of `model_id`. Gemini tier models and models without a known price use
/// the tier's rates, so the spending limit never runs blind. A local Ollama model and a model
/// behind a local CLI (`claude-code:...`, which runs on the user's plan) are free.
// ponytail: fixed table of the current Claude models; unknown hosted models are charged at the
// tier's Gemini rates as an estimate. Read prices from the provider's model list if that matters.
#[must_use]
pub fn rates_for_model(model_id: &str, tier: ElementTier) -> CostRates {
    // Anthropic: cache reads cost a tenth of the input price.
    let claude = |input: f64, output: f64| CostRates {
        input_per_million: input,
        cached_input_per_million: input * 0.1,
        output_per_million: output,
    };
    let id = model_id.rsplit('/').next().unwrap_or(model_id);
    // Ollama runs on this machine; a local CLI (`claude-code:...`) runs on the user's plan.
    let free = model_id.split_once(':').is_some_and(|(owner, _)| {
        owner == "ollama" || owner == "chatgpt" || Provider::ALL.iter().any(|p| p.is_cli() && p.id() == owner)
    });
    if free {
        return CostRates {
            input_per_million: 0.0,
            cached_input_per_million: 0.0,
            output_per_million: 0.0,
        };
    }
    match id {
        m if m.starts_with("claude-haiku-5-5") => claude(0.10, 0.50),
        m if m.starts_with("claude-sonnet-5") => claude(2.00, 10.00),
        m if m.starts_with("claude-opus-5-5") => claude(4.00, 20.00),
        m if m.starts_with("claude-opus-5") || m.starts_with("claude-opus-4") => {
            claude(5.00, 25.00)
        }
        m if m.starts_with("claude-fable-5-2") || m.starts_with("claude-mythos-5-2") => {
            claude(8.00, 40.00)
        }
        m if m.starts_with("claude-fable-5") || m.starts_with("claude-mythos-5") => {
            claude(10.00, 50.00)
        }
        m if m.starts_with("claude-sonnet-4") => claude(3.00, 15.00),
        m if m.starts_with("claude-haiku-4") => claude(1.00, 5.00),
        _ => tier.default_rates(),
    }
}

/// An agent's own choice of backend, model and effort. Every `None` keeps the automatic
/// behaviour: the run's backend, the tier's model and the tier's effort.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelChoice {
    /// Backend to call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    /// Exact model id. A pinned model stays in place when the tier escalates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Fixed reasoning effort.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<ThinkingLevel>,
}

impl ModelChoice {
    /// Trims the model id (empty means not pinned) and rejects one that is unsafe as a process
    /// argument or a URL path segment. Call this wherever a choice enters from outside.
    pub fn validated(mut self) -> Result<Self, String> {
        self.model = match self.model.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(id) => {
                let safe = id.len() <= 128
                    && !id.starts_with(['-', '/', '.'])
                    && !id.contains("..")
                    && id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._:/@-[]".contains(c));
                if !safe {
                    return Err(format!(
                        "invalid model id `{id}`: use letters, digits and . _ : / @ - [ ], \
                         starting with a letter or digit"
                    ));
                }
                Some(id.to_owned())
            }
        };
        if let (Some(provider), Some(effort)) = (self.provider, self.effort) {
            let levels = provider.effort_levels(self.model.as_deref());
            if !levels.contains(&effort) {
                return Err(if levels.is_empty() {
                    format!(
                        "{} takes no effort setting for this model",
                        provider.label()
                    )
                } else {
                    let names: Vec<&str> = levels.iter().map(|l| l.as_str()).collect();
                    format!("{} takes the effort {}", provider.label(), names.join(", "))
                });
            }
        }
        Ok(self)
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

/// Unit of work submitted to the Saydo orchestrator.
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
    /// Backend, model and effort pinned for this task.
    #[serde(default)]
    pub choice: ModelChoice,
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
            choice: ModelChoice::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effort_the_model_cannot_take_is_refused() {
        let choice = |provider, model: Option<&str>, effort| ModelChoice {
            provider: Some(provider),
            model: model.map(str::to_owned),
            effort: Some(effort),
        };
        assert!(
            choice(Provider::Anthropic, None, ThinkingLevel::Extra)
                .validated()
                .is_ok()
        );
        assert!(
            choice(
                Provider::Anthropic,
                Some("claude-sonnet-4-6"),
                ThinkingLevel::Extra
            )
            .validated()
            .is_err()
        );
        assert!(
            choice(
                Provider::Anthropic,
                Some("claude-3-5-haiku"),
                ThinkingLevel::Low
            )
            .validated()
            .is_err()
        );
        assert!(
            choice(Provider::OpenAi, Some("gpt-4o"), ThinkingLevel::Low)
                .validated()
                .is_err()
        );
        assert!(openai_takes_effort("gpt-5.1") && openai_takes_effort("o3"));
        assert!(!openai_takes_effort("gpt-4.1") && !openai_takes_effort("omni-moderation"));
        assert!(
            choice(Provider::OpenAi, Some("o4-mini"), ThinkingLevel::High)
                .validated()
                .is_ok()
        );
        assert!(
            choice(Provider::Ollama, Some("qwen3"), ThinkingLevel::Low)
                .validated()
                .is_err()
        );
        // Without a provider the effort follows whatever answers.
        let auto = ModelChoice {
            effort: Some(ThinkingLevel::Extra),
            ..ModelChoice::default()
        };
        assert!(auto.validated().is_ok());
    }

    #[test]
    fn local_clis_and_ollama_are_free_and_claude_has_its_price() {
        let tier = ElementTier::Hydrogen;
        for free in [
            "claude-code:claude-haiku-5-5",
            "agy:gemini-4-hydrogen-low",
            "ollama:qwen3:30b",
        ] {
            assert_eq!(
                rates_for_model(free, tier).output_per_million,
                0.0,
                "{free}"
            );
        }
        assert_eq!(
            rates_for_model("claude-sonnet-5-5", tier).output_per_million,
            10.0
        );
        // An OpenRouter id with a colon is not a CLI.
        assert!(rates_for_model("vendor/model:free", tier).output_per_million > 0.0);
    }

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
    fn a_model_id_is_trimmed_and_unsafe_ones_are_refused() {
        let choice = |model: &str| ModelChoice {
            model: Some(model.to_owned()),
            ..ModelChoice::default()
        };
        assert_eq!(choice("  ").validated().unwrap().model, None);
        for ok in ["gemini-4-neon", "anthropic/claude-opus-5.5", "opus[1m]"] {
            assert_eq!(
                choice(&format!(" {ok} "))
                    .validated()
                    .unwrap()
                    .model
                    .as_deref(),
                Some(ok)
            );
        }
        for bad in [
            "--dangerously-skip-permissions",
            "../admin",
            "a b",
            "x;rm",
            "a/../b",
        ] {
            assert!(choice(bad).validated().is_err(), "{bad} must be refused");
        }
        // Stored as flat keys, and an old `agents.json` without them still loads.
        let parsed: ModelChoice =
            serde_json::from_str(r#"{"provider":"claude-code","effort":"xhigh"}"#).unwrap();
        assert_eq!(parsed.provider, Some(Provider::ClaudeCode));
        assert_eq!(parsed.effort, Some(ThinkingLevel::Extra));
        assert_eq!(
            serde_json::to_string(&ModelChoice::default()).unwrap(),
            "{}"
        );
    }

    #[test]
    fn element_tiers_order_and_escalate_cleanly() {
        assert_eq!(ElementTier::Hydrogen.escalate(), Some(ElementTier::Carbon));
        assert_eq!(ElementTier::Carbon.escalate(), Some(ElementTier::Neon));
        assert_eq!(ElementTier::Neon.escalate(), None);
        assert!(ElementTier::Hydrogen < ElementTier::Neon);
    }
}
