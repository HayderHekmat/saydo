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
    /// Nous Research Hermes Agent CLI (`hermes`).
    Hermes,
    /// OpenClaw CLI (`openclaw`).
    #[serde(rename = "openclaw")]
    OpenClaw,
    /// Pi Coding Agent via ACP (`pi-acp`).
    Pi,
    /// Claude Agent via ACP (`claude-agent-acp`).
    ClaudeAgent,
    /// Cline CLI via ACP (`cline --acp`).
    Cline,
    /// IBM Bob Shell via ACP (`bob acp`).
    Bob,
    /// Kilo Code CLI via ACP (`kilo acp`).
    KiloCli,
    /// Cursor Agent CLI via ACP (`cursor-agent acp`).
    Cursor,
    /// OpenCode CLI via ACP (`opencode acp`).
    #[serde(rename = "opencode-cli")]
    OpenCodeCli,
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
    /// OpenCode inference API (OpenAI-compatible) with the configured key.
    #[serde(rename = "opencode")]
    OpenCode,
    /// Kilo Code AI Gateway (OpenAI-compatible) with the configured key.
    #[serde(rename = "kilo-code")]
    KiloCode,
    /// DeepSeek API (OpenAI-compatible) with the configured key.
    #[serde(rename = "deepseek")]
    DeepSeek,
    /// Mistral API (OpenAI-compatible) with the configured key.
    #[serde(rename = "mistral")]
    Mistral,
    /// xAI API (OpenAI-compatible) with the configured key.
    #[serde(rename = "xai")]
    XAi,
    /// Vercel AI Gateway (OpenAI-compatible) with the configured key.
    #[serde(rename = "vercel-ai-gateway")]
    VercelAiGateway,
    /// NVIDIA NIM hosted API (OpenAI-compatible) with the configured key.
    #[serde(rename = "nvidia-nim")]
    NvidiaNim,
    /// A local Ollama server (OpenAI-compatible, no key).
    Ollama,
    /// A local LM Studio server (OpenAI-compatible, optional key).
    #[serde(rename = "lmstudio")]
    LmStudio,
    /// A local llama.cpp server (OpenAI-compatible, optional key).
    #[serde(rename = "llama-cpp")]
    LlamaCpp,
    /// Any other OpenAI-compatible endpoint (LM Studio, vLLM, a hosted gateway).
    Compatible,
}

/// High-level transport category of a [`Provider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Hosted HTTP API.
    Api,
    /// Local or user-configured OpenAI-compatible HTTP server.
    Local,
    /// Locally installed CLI binary.
    Cli,
}

/// How a [`Provider`] authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    /// Requires an API key before answering.
    Required,
    /// Accepts an optional API key (local or compatible servers).
    Optional,
    /// Uses a browser sign-in session rather than a pasted API key.
    Session,
    /// Takes no API key (Ollama or local CLIs).
    None,
}

/// Static metadata describing one [`Provider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderSpec {
    /// Wire and serde id (`gemini-api`, `kilo-code`, ...).
    pub id: &'static str,
    /// Display name shown in the UI.
    pub label: &'static str,
    /// Transport category.
    pub kind: ProviderKind,
    /// Authentication mode.
    pub key_mode: KeyMode,
    /// Environment variable read for the API key at start-up.
    pub key_env: Option<&'static str>,
    /// Fixed API root of a hosted provider, or default loopback address of a local server.
    pub default_base_url: Option<&'static str>,
}

impl Provider {
    /// Every provider, in the order the model menu lists them.
    pub const ALL: [Self; 30] = [
        Self::GeminiApi,
        Self::Anthropic,
        Self::OpenAi,
        Self::ChatGpt,
        Self::OpenRouter,
        Self::OpenCode,
        Self::KiloCode,
        Self::DeepSeek,
        Self::Mistral,
        Self::XAi,
        Self::VercelAiGateway,
        Self::NvidiaNim,
        Self::Ollama,
        Self::LmStudio,
        Self::LlamaCpp,
        Self::Compatible,
        Self::Agy,
        Self::GeminiCli,
        Self::ClaudeCode,
        Self::ClaudeAgent,
        Self::CodexCli,
        Self::Cursor,
        Self::OpenCodeCli,
        Self::KiloCli,
        Self::Cline,
        Self::Pi,
        Self::Bob,
        Self::Hermes,
        Self::OpenClaw,
        Self::Custom,
    ];

    /// Single static descriptor for this provider.
    #[must_use]
    pub const fn spec(self) -> &'static ProviderSpec {
        match self {
            Self::GeminiApi => &ProviderSpec {
                id: "gemini-api",
                label: "Google Gemini",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("GEMINI_API_KEY"),
                default_base_url: Some("https://generativelanguage.googleapis.com/v1beta"),
            },
            Self::Anthropic => &ProviderSpec {
                id: "anthropic",
                label: "Anthropic",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("ANTHROPIC_API_KEY"),
                default_base_url: Some("https://api.anthropic.com/v1"),
            },
            Self::OpenAi => &ProviderSpec {
                id: "openai",
                label: "OpenAI",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("OPENAI_API_KEY"),
                default_base_url: Some("https://api.openai.com/v1"),
            },
            Self::ChatGpt => &ProviderSpec {
                id: "chatgpt",
                label: "ChatGPT",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Session,
                key_env: None,
                default_base_url: Some("https://api.openai.com/v1"),
            },
            Self::OpenRouter => &ProviderSpec {
                id: "openrouter",
                label: "OpenRouter",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("OPENROUTER_API_KEY"),
                default_base_url: Some("https://openrouter.ai/api/v1"),
            },
            Self::OpenCode => &ProviderSpec {
                id: "opencode",
                label: "OpenCode",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("OPENCODE_API_KEY"),
                default_base_url: Some("https://opencode.ai/inference/openai/v1"),
            },
            Self::KiloCode => &ProviderSpec {
                id: "kilo-code",
                label: "Kilo Code",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("KILO_API_KEY"),
                default_base_url: Some("https://ai-gateway.kilo.ai/api/v1"),
            },
            Self::DeepSeek => &ProviderSpec {
                id: "deepseek",
                label: "DeepSeek",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("DEEPSEEK_API_KEY"),
                default_base_url: Some("https://api.deepseek.com/v1"),
            },
            Self::Mistral => &ProviderSpec {
                id: "mistral",
                label: "Mistral",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("MISTRAL_API_KEY"),
                default_base_url: Some("https://api.mistral.ai/v1"),
            },
            Self::XAi => &ProviderSpec {
                id: "xai",
                label: "xAI",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("XAI_API_KEY"),
                default_base_url: Some("https://api.x.ai/v1"),
            },
            Self::VercelAiGateway => &ProviderSpec {
                id: "vercel-ai-gateway",
                label: "Vercel AI Gateway",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("VERCEL_AI_GATEWAY_API_KEY"),
                default_base_url: Some("https://ai-gateway.vercel.sh/v1"),
            },
            Self::NvidiaNim => &ProviderSpec {
                id: "nvidia-nim",
                label: "NVIDIA NIM",
                kind: ProviderKind::Api,
                key_mode: KeyMode::Required,
                key_env: Some("NVIDIA_API_KEY"),
                default_base_url: Some("https://integrate.api.nvidia.com/v1"),
            },
            Self::Ollama => &ProviderSpec {
                id: "ollama",
                label: "Ollama",
                kind: ProviderKind::Local,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: Some("http://127.0.0.1:11434/v1"),
            },
            Self::LmStudio => &ProviderSpec {
                id: "lmstudio",
                label: "LM Studio",
                kind: ProviderKind::Local,
                key_mode: KeyMode::Optional,
                key_env: Some("LMSTUDIO_API_KEY"),
                default_base_url: Some("http://127.0.0.1:1234/v1"),
            },
            Self::LlamaCpp => &ProviderSpec {
                id: "llama-cpp",
                label: "llama.cpp",
                kind: ProviderKind::Local,
                key_mode: KeyMode::Optional,
                key_env: Some("LLAMACPP_API_KEY"),
                default_base_url: Some("http://127.0.0.1:8080/v1"),
            },
            Self::Compatible => &ProviderSpec {
                id: "compatible",
                label: "OpenAI-compatible",
                kind: ProviderKind::Local,
                key_mode: KeyMode::Optional,
                key_env: None,
                default_base_url: None,
            },
            Self::Agy => &ProviderSpec {
                id: "agy",
                label: "Antigravity CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::GeminiCli => &ProviderSpec {
                id: "gemini-cli",
                label: "Gemini CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::ClaudeCode => &ProviderSpec {
                id: "claude-code",
                label: "Claude Code",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::CodexCli => &ProviderSpec {
                id: "codex-cli",
                label: "Codex CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Hermes => &ProviderSpec {
                id: "hermes",
                label: "Hermes Agent",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::OpenClaw => &ProviderSpec {
                id: "openclaw",
                label: "OpenClaw",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Pi => &ProviderSpec {
                id: "pi",
                label: "Pi Coding Agent",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::ClaudeAgent => &ProviderSpec {
                id: "claude-agent",
                label: "Claude Agent",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Cline => &ProviderSpec {
                id: "cline",
                label: "Cline",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Bob => &ProviderSpec {
                id: "bob",
                label: "Bob",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::KiloCli => &ProviderSpec {
                id: "kilo-cli",
                label: "Kilo CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Cursor => &ProviderSpec {
                id: "cursor",
                label: "Cursor",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::OpenCodeCli => &ProviderSpec {
                id: "opencode-cli",
                label: "OpenCode CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
            Self::Custom => &ProviderSpec {
                id: "custom",
                label: "Custom CLI",
                kind: ProviderKind::Cli,
                key_mode: KeyMode::None,
                key_env: None,
                default_base_url: None,
            },
        }
    }

    /// Name shown in the UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.spec().label
    }

    /// Id used on the wire (`gemini-api`, `claude-code`, ...), same as serde.
    #[must_use]
    pub const fn id(self) -> &'static str {
        self.spec().id
    }

    /// High-level transport category (`api`, `local`, or `cli`).
    #[must_use]
    pub const fn kind(self) -> ProviderKind {
        self.spec().kind
    }

    /// Environment variable read for this provider's API key at start-up.
    #[must_use]
    pub const fn key_env(self) -> Option<&'static str> {
        self.spec().key_env
    }

    /// Fixed API root of a hosted provider, or default loopback address of a local server.
    #[must_use]
    pub const fn default_base_url(self) -> Option<&'static str> {
        self.spec().default_base_url
    }

    /// Whether the provider requires a key or active session before answering.
    #[must_use]
    pub const fn needs_key(self) -> bool {
        matches!(self.spec().key_mode, KeyMode::Required | KeyMode::Session)
    }

    /// Whether a pasted API key is accepted by this provider.
    #[must_use]
    pub const fn accepts_key(self) -> bool {
        matches!(self.spec().key_mode, KeyMode::Required | KeyMode::Optional)
    }

    /// Whether a user-supplied base URL is accepted by this provider.
    #[must_use]
    pub const fn accepts_base_url(self) -> bool {
        matches!(self.spec().kind, ProviderKind::Local)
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
            // `agy` effort support by family (`carbon` and `claude-*` stop at `high`; orchestrators take none).
            Self::Agy => match model {
                Some(m) if m.contains("orchestrator") => &[],
                Some(m) if m.contains("carbon") || m.starts_with("claude-") => UP_TO_HIGH,
                _ => ALL,
            },
            Self::GeminiApi
            | Self::ClaudeCode
            | Self::CodexCli
            | Self::Hermes
            | Self::OpenClaw
            | Self::Custom => ALL,
            Self::OpenRouter | Self::ChatGpt => UP_TO_HIGH,
            Self::OpenAi => match model {
                Some(m) if !openai_takes_effort(m) => &[],
                _ => UP_TO_HIGH,
            },
            Self::GeminiCli
            | Self::Pi
            | Self::ClaudeAgent
            | Self::Cline
            | Self::Bob
            | Self::KiloCli
            | Self::Cursor
            | Self::OpenCodeCli
            | Self::OpenCode
            | Self::KiloCode
            | Self::DeepSeek
            | Self::Mistral
            | Self::XAi
            | Self::VercelAiGateway
            | Self::NvidiaNim
            | Self::Ollama
            | Self::LmStudio
            | Self::LlamaCpp
            | Self::Compatible => &[],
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
            // `agy` model families (fallback when `agy models` cannot be queried live).
            Self::Agy => &[
                ("gemini-4-neon", "Gemini Neon"),
                ("gemini-4-carbon", "Gemini Carbon"),
                ("gemini-helium", "Gemini Helium"),
                ("gemini-4-hydrogen", "Gemini Hydrogen"),
                ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
                ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
                ("claude-opus-5-5", "Claude Opus 5.5"),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
            ],
            _ => &[],
        }
    }

    /// A local CLI that signs in on its own; Saydo holds no key for it.
    #[must_use]
    pub const fn is_cli(self) -> bool {
        matches!(self.spec().kind, ProviderKind::Cli)
    }

    /// A local HTTP server with a default loopback address (no API key required).
    #[must_use]
    pub const fn is_local(self) -> bool {
        matches!(self.spec().kind, ProviderKind::Local) && self.spec().default_base_url.is_some()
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

/// Strips a leading UTF-8 Byte Order Mark (`\u{feff}`) if present.
/// Windows editors (Notepad, PowerShell `Out-File -Encoding utf8`) frequently emit a BOM on
/// JSON and Markdown files, which otherwise breaks `serde_json::from_str` and YAML frontmatter.
#[must_use]
pub fn strip_utf8_bom(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

/// Returns `true` when environment variable `name` is set to `"1"`, `"true"`, or `"yes"`
/// (ASCII case-insensitive, trimmed).
#[must_use]
pub fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Per-million-token USD rates for billing / budget enforcement. Local hardware servers and
/// flat-rate CLIs other than `claude-code:` return `$0.00`. `claude-code:` is priced from token
/// counts via [`api_equivalent_rates`] (never the CLI's cumulative `total_cost_usd`) so dollar
/// budgets enforce limits and ledger totals reflect real spend per call.
#[must_use]
pub fn rates_for_model(model_id: &str, tier: ElementTier) -> CostRates {
    let free = model_id.split_once(':').is_some_and(|(owner, _)| {
        owner == "chatgpt"
            || (owner != "claude-code"
                && Provider::ALL.iter().any(|p| {
                    matches!(p.kind(), ProviderKind::Cli | ProviderKind::Local) && p.id() == owner
                }))
    });
    if free {
        return CostRates::free();
    }
    api_equivalent_rates(model_id, tier)
}

/// API-equivalent per-million-token USD rates for cost/savings reporting (CodeBurn-style).
/// Local hardware servers (`ollama:`, `lmstudio:`, `llama-cpp:`, `compatible:`) stay `$0.00`,
/// while subscription CLIs (`agy:`, `claude-code:`, `codex-cli:`, `chatgpt:`, etc.) are priced
/// at their underlying model's API rates so dashboards show real API-equivalent value and cache
/// savings.
// ponytail: fixed table of current Claude/Gemini/OpenAI models; unknown models fall back to tier rates.
#[must_use]
pub fn api_equivalent_rates(model_id: &str, tier: ElementTier) -> CostRates {
    let claude = |input: f64, output: f64| CostRates {
        input_per_million: input,
        cached_input_per_million: input * 0.1,
        cache_write_5m_per_million: input * 1.25,
        cache_write_1h_per_million: input * 2.0,
        output_per_million: output,
    };
    let is_local = model_id.split_once(':').is_some_and(|(owner, _)| {
        Provider::ALL
            .iter()
            .any(|p| p.kind() == ProviderKind::Local && p.id() == owner)
    });
    if is_local {
        return CostRates::free();
    }
    let unprefixed = model_id.split_once(':').map_or(model_id, |(_, rest)| rest);
    let id = unprefixed
        .rsplit('/')
        .next()
        .unwrap_or(unprefixed)
        .to_ascii_lowercase();
    match id.as_str() {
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
        m if m.contains("neon") || m.contains("orchestrator") => ElementTier::Neon.default_rates(),
        m if m.contains("carbon") || m.contains("helium") => ElementTier::Carbon.default_rates(),
        m if m.contains("hydrogen") => ElementTier::Hydrogen.default_rates(),
        m if m.starts_with("gpt-5") || m.starts_with("o3") || m.starts_with("o4") => CostRates {
            input_per_million: 1.25,
            cached_input_per_million: 0.125,
            cache_write_5m_per_million: 1.25,
            cache_write_1h_per_million: 1.25,
            output_per_million: 10.00,
        },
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
    /// Cost per 1M cached input tokens (5% of uncached rate under 95% Gemini 4 implicit caching,
    /// or 10% for Anthropic prompt-cache reads).
    pub cached_input_per_million: f64,
    /// Cost per 1M 5-minute ephemeral prompt-cache write tokens (Anthropic: 1.25x input).
    #[serde(default)]
    pub cache_write_5m_per_million: f64,
    /// Cost per 1M 1-hour extended prompt-cache write tokens (Anthropic: 2.0x input).
    #[serde(default)]
    pub cache_write_1h_per_million: f64,
    /// Cost per 1M output (and thinking) tokens.
    pub output_per_million: f64,
}

impl CostRates {
    /// Zero-cost rates for local servers or flat-rate CLI subscriptions.
    #[must_use]
    pub const fn free() -> Self {
        Self {
            input_per_million: 0.0,
            cached_input_per_million: 0.0,
            cache_write_5m_per_million: 0.0,
            cache_write_1h_per_million: 0.0,
            output_per_million: 0.0,
        }
    }

    /// Constructs rates applying Gemini 4's 95% implicit prefix cache discount (`0.05 * input`).
    #[must_use]
    pub const fn with_cache_discount(input_per_million: f64, output_per_million: f64) -> Self {
        Self {
            input_per_million,
            cached_input_per_million: input_per_million * 0.05,
            cache_write_5m_per_million: input_per_million,
            cache_write_1h_per_million: input_per_million,
            output_per_million,
        }
    }
}

/// Token accounting metrics reported by a model turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Total prompt tokens evaluated (includes cached prefix tokens when provider reports total).
    pub input_tokens: u64,
    /// Subset of `input_tokens` served from Gemini 4 implicit/explicit KV cache or Anthropic cache reads.
    pub cached_input_tokens: u64,
    /// Subset of `input_tokens` written to a 5-minute ephemeral prompt cache (Anthropic 1.25x).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub cache_write_5m_tokens: u64,
    /// Subset of `input_tokens` written to a 1-hour extended prompt cache (Anthropic 2.0x).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub cache_write_1h_tokens: u64,
    /// Generated candidate output tokens.
    pub output_tokens: u64,
    /// Internal reasoning tokens emitted by the tier.
    pub thinking_tokens: u64,
}

const fn is_zero_u64(v: &u64) -> bool {
    *v == 0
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

    /// Total tokens billed across prompt and output (`thinking_tokens` is an informational
    /// breakdown already included in `output_tokens`).
    #[must_use]
    pub const fn total_tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    /// Computes USD cost given tier/model rates, billing cache reads and 5m/1h cache writes
    /// separately and billing `output_tokens` once (`thinking_tokens` is informational only).
    #[must_use]
    pub fn cost_usd(&self, rates: CostRates) -> f64 {
        let cached = self.cached_input_tokens.min(self.input_tokens);
        let after_read = self.input_tokens.saturating_sub(cached);
        let write_1h = self.cache_write_1h_tokens.min(after_read);
        let after_1h = after_read.saturating_sub(write_1h);
        let write_5m = self.cache_write_5m_tokens.min(after_1h);
        let uncached = after_1h.saturating_sub(write_5m);
        let output_total = self.output_tokens;

        let write_5m_rate =
            if rates.cache_write_5m_per_million > 0.0 || rates.input_per_million == 0.0 {
                rates.cache_write_5m_per_million
            } else {
                rates.input_per_million
            };
        let write_1h_rate =
            if rates.cache_write_1h_per_million > 0.0 || rates.input_per_million == 0.0 {
                rates.cache_write_1h_per_million
            } else {
                rates.input_per_million
            };

        let uncached_cost = (uncached as f64 / 1_000_000.0) * rates.input_per_million;
        let cached_cost = (cached as f64 / 1_000_000.0) * rates.cached_input_per_million;
        let write_5m_cost = (write_5m as f64 / 1_000_000.0) * write_5m_rate;
        let write_1h_cost = (write_1h as f64 / 1_000_000.0) * write_1h_rate;
        let output_cost = (output_total as f64 / 1_000_000.0) * rates.output_per_million;
        uncached_cost + cached_cost + write_5m_cost + write_1h_cost + output_cost
    }

    /// Accumulates another turn's usage into `self`.
    pub fn add_assign(&mut self, other: &Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.cache_write_5m_tokens = self
            .cache_write_5m_tokens
            .saturating_add(other.cache_write_5m_tokens);
        self.cache_write_1h_tokens = self
            .cache_write_1h_tokens
            .saturating_add(other.cache_write_1h_tokens);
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
    /// When `true`, nudges the agent once if it tries to finish right after editing files
    /// without running a verification command afterward.
    #[serde(default)]
    pub verify_after_edit: bool,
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
            verify_after_edit: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_equivalent_rates_prices_subscription_clis_but_keeps_local_free() {
        // Subscription CLIs stay $0 for budget enforcement...
        assert_eq!(
            rates_for_model("agy:gemini-helium-medium", ElementTier::Hydrogen).input_per_million,
            0.0
        );
        // ...but report real API-equivalent rates for cost/savings visibility.
        let helium = api_equivalent_rates("agy:gemini-helium-medium", ElementTier::Hydrogen);
        assert!(helium.input_per_million > 0.0);
        assert!(helium.cached_input_per_million < helium.input_per_million);
        let sonnet = api_equivalent_rates("claude-code:claude-sonnet-4-5", ElementTier::Carbon);
        assert_eq!(sonnet.input_per_million, 3.00);
        // Local hardware servers remain $0.
        assert_eq!(
            api_equivalent_rates("ollama:qwen3:32b", ElementTier::Hydrogen).input_per_million,
            0.0
        );
    }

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
        // Claude Code is priced from token counts so dollar budgets enforce limits.
        assert_eq!(
            rates_for_model("claude-code:claude-haiku-5-5", tier).output_per_million,
            0.50
        );
        for free in [
            "agy:gemini-4-hydrogen-low",
            "ollama:qwen3:30b",
            "lmstudio:qwen3-coder",
            "llama-cpp:llama-3.3",
            "compatible:local-model",
            "chatgpt:gpt-5",
        ] {
            assert_eq!(
                rates_for_model(free, tier).output_per_million,
                0.0,
                "{free}"
            );
        }
        // Every provider spec is self-consistent, matches serde, and has a unique id.
        let mut ids = std::collections::HashSet::new();
        for provider in Provider::ALL {
            let spec = provider.spec();
            let quoted = serde_json::to_string(&provider).unwrap();
            assert_eq!(quoted, format!("\"{}\"", spec.id));
            assert!(ids.insert(spec.id), "duplicate id {}", spec.id);
            assert!(!spec.label.is_empty(), "empty label for {}", spec.id);
            match spec.kind {
                ProviderKind::Api => {
                    assert!(
                        spec.default_base_url.is_some(),
                        "{} missing base URL",
                        spec.id
                    );
                    if spec.key_mode == KeyMode::Required {
                        assert!(spec.key_env.is_some(), "{} missing key_env", spec.id);
                    }
                }
                ProviderKind::Local => {
                    assert_ne!(
                        spec.key_mode,
                        KeyMode::Required,
                        "{} should not require key",
                        spec.id
                    );
                }
                ProviderKind::Cli => {
                    assert_eq!(spec.key_mode, KeyMode::None);
                    assert!(spec.key_env.is_none());
                    assert!(spec.default_base_url.is_none());
                }
            }
        }
        assert_eq!(
            rates_for_model("claude-sonnet-5-5", tier).output_per_million,
            10.0
        );
        // An OpenRouter id with a colon is not a CLI; an unprefixed remote local-family model is billed.
        assert!(rates_for_model("vendor/model:free", tier).output_per_million > 0.0);
        assert!(rates_for_model("qwen3", tier).output_per_million > 0.0);
    }

    #[test]
    fn cached_tokens_receive_95_percent_discount() {
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            cached_input_tokens: 900_000,
            output_tokens: 0,
            thinking_tokens: 0,
            ..TokenUsage::default()
        };
        let rates = ElementTier::Hydrogen.default_rates();
        // 100k uncached * $0.25/M = $0.025
        // 900k cached * ($0.25 * 0.05)/M = 0.9 * 0.0125 = $0.01125
        let cost = usage.cost_usd(rates);
        assert!((cost - 0.03625).abs() < 1e-9);
        assert!((usage.cache_hit_ratio() - 0.9).abs() < 1e-9);
    }

    #[test]
    fn reasoning_tokens_are_informational_and_not_double_billed() {
        let usage = TokenUsage {
            input_tokens: 0,
            output_tokens: 100,
            thinking_tokens: 60,
            ..TokenUsage::default()
        };
        let rates = CostRates {
            input_per_million: 1.0,
            cached_input_per_million: 0.1,
            cache_write_5m_per_million: 1.0,
            cache_write_1h_per_million: 1.0,
            output_per_million: 10.0,
        };
        assert_eq!(usage.total_tokens(), 100);
        // 100 output tokens at $10/M = $0.001 (NOT 160 -> $0.0016).
        let expected = 100.0 / 1_000_000.0 * 10.0;
        assert!((usage.cost_usd(rates) - expected).abs() < 1e-12);
    }

    #[test]
    fn anthropic_1h_and_5m_cache_writes_are_priced_accurately() {
        let rates = rates_for_model("claude-sonnet-4-6", ElementTier::Carbon);
        assert!((rates.input_per_million - 3.0).abs() < 1e-9);
        assert!((rates.cached_input_per_million - 0.30).abs() < 1e-9);
        assert!((rates.cache_write_5m_per_million - 3.75).abs() < 1e-9);
        assert!((rates.cache_write_1h_per_million - 6.0).abs() < 1e-9);
        assert!((rates.output_per_million - 15.0).abs() < 1e-9);

        let usage = TokenUsage {
            input_tokens: 2_000_000,
            cached_input_tokens: 500_000,
            cache_write_5m_tokens: 400_000,
            cache_write_1h_tokens: 1_000_000,
            output_tokens: 100_000,
            thinking_tokens: 0,
        };
        // 100k uncached ($0.30) + 500k read ($0.15) + 400k 5m write ($1.50)
        // + 1M 1h write ($6.00) + 100k output ($1.50) = $9.45
        let cost = usage.cost_usd(rates);
        assert!((cost - 9.45).abs() < 1e-9, "got {cost}");

        // `claude-code:` is priced from token counts so dollar budgets enforce limits.
        let cli_rates = rates_for_model("claude-code:claude-opus-4-6", ElementTier::Neon);
        let api_eq = api_equivalent_rates("claude-code:claude-opus-4-6", ElementTier::Neon);
        assert!((cli_rates.cache_write_1h_per_million - 10.0).abs() < 1e-9);
        assert_eq!(cli_rates, api_eq);
    }

    #[test]
    fn strip_utf8_bom_removes_single_leading_bom_only() {
        assert_eq!(strip_utf8_bom("\u{feff}{\"ok\":true}"), "{\"ok\":true}");
        assert_eq!(strip_utf8_bom("{\"ok\":true}"), "{\"ok\":true}");
        assert_eq!(
            strip_utf8_bom("\u{feff}---\nname: x\n---"),
            "---\nname: x\n---"
        );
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
