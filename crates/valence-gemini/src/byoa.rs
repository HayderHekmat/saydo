use crate::adapter::{ModelAdapter, ModelAdapterFuture};
use crate::error::ProviderError;
use crate::types::{ModelRequest, ModelResponse, Role, ThinkingLevel, ToolCall};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;
use valence_core::{ElementTier, Provider, TokenUsage};

const MAX_CLI_PROMPT_CHARS: usize = 28_000;

/// Supported Bring-Your-Own-Agent (BYOA) local CLI providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ByoaPreset {
    /// Antigravity CLI (`agy`) using the user's Google AI Pro / Ultra / Workspace subscription.
    #[default]
    Agy,
    /// Google Gemini CLI (`gemini`).
    GeminiCli,
    /// Anthropic Claude Code CLI (`claude`).
    ClaudeCode,
    /// OpenAI Codex CLI (`codex`).
    CodexCli,
    /// Custom user-supplied CLI binary.
    Custom,
}

impl ByoaPreset {
    /// Default executable name for this preset.
    #[must_use]
    pub const fn default_binary(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::GeminiCli => "gemini",
            Self::ClaudeCode => "claude",
            Self::CodexCli => "codex",
            Self::Custom => "",
        }
    }

    /// Human-readable label for UI & CLI display.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Agy => "Antigravity CLI (agy)",
            Self::GeminiCli => "Gemini CLI (gemini)",
            Self::ClaudeCode => "Claude Code (claude)",
            Self::CodexCli => "Codex CLI (codex)",
            Self::Custom => "Custom CLI",
        }
    }

    /// The CLI preset behind `provider` (`None` for the Gemini HTTP API).
    #[must_use]
    pub const fn from_provider(provider: Provider) -> Option<Self> {
        match provider {
            Provider::GeminiApi => None,
            Provider::Agy => Some(Self::Agy),
            Provider::GeminiCli => Some(Self::GeminiCli),
            Provider::ClaudeCode => Some(Self::ClaudeCode),
            Provider::CodexCli => Some(Self::CodexCli),
            Provider::Custom => Some(Self::Custom),
        }
    }

    /// This preset as a `Provider` an agent can pin.
    #[must_use]
    pub const fn provider(self) -> Provider {
        match self {
            Self::Agy => Provider::Agy,
            Self::GeminiCli => Provider::GeminiCli,
            Self::ClaudeCode => Provider::ClaudeCode,
            Self::CodexCli => Provider::CodexCli,
            Self::Custom => Provider::Custom,
        }
    }
}

/// Configuration for `ByoaCliAdapter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByoaConfig {
    /// Which local CLI preset to invoke.
    pub preset: ByoaPreset,
    /// Optional explicit binary path or executable override.
    pub binary_override: Option<String>,
    /// Extra arguments (for `ByoaPreset::Custom`, the `{prompt}`, `{model}` and `{effort}`
    /// placeholders are replaced).
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Optional working directory for the CLI subprocess.
    pub working_dir: Option<PathBuf>,
    /// Hard per-invocation timeout in seconds.
    pub timeout_secs: u64,
}

impl Default for ByoaConfig {
    fn default() -> Self {
        Self {
            preset: ByoaPreset::Agy,
            binary_override: None,
            extra_args: Vec::new(),
            working_dir: None,
            timeout_secs: 120,
        }
    }
}

impl ByoaConfig {
    /// Creates a `ByoaConfig` using `preset` and sensible defaults.
    #[must_use]
    pub fn new(preset: ByoaPreset) -> Self {
        Self {
            preset,
            ..Self::default()
        }
    }
}

/// Availability probe result for a local BYOA CLI binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedCli {
    /// CLI preset identifier.
    pub preset: ByoaPreset,
    /// Human-readable CLI label.
    pub name: String,
    /// Binary name searched.
    pub binary: String,
    /// Whether an executable was found on the host.
    pub available: bool,
    /// Resolved executable path when available.
    pub resolved_path: Option<String>,
}

/// Maps Valence `ElementTier` + `ThinkingLevel` to `agy --model <id>` identifiers.
#[must_use]
pub const fn agy_model_id(tier: ElementTier, thinking: ThinkingLevel) -> &'static str {
    match (tier, thinking) {
        (ElementTier::Hydrogen, ThinkingLevel::Low) => "gemini-4-hydrogen-low",
        (ElementTier::Hydrogen, ThinkingLevel::Medium) => "gemini-4-hydrogen-medium",
        (ElementTier::Hydrogen, ThinkingLevel::High) => "gemini-4-hydrogen-high",
        (ElementTier::Hydrogen, ThinkingLevel::Extra) => "gemini-4-hydrogen-xhigh",
        (ElementTier::Carbon, ThinkingLevel::Low) => "gemini-4-carbon-low",
        (ElementTier::Carbon, ThinkingLevel::Medium) => "gemini-4-carbon-medium",
        (ElementTier::Carbon, ThinkingLevel::High | ThinkingLevel::Extra) => "gemini-4-carbon-high",
        (ElementTier::Neon, ThinkingLevel::Low) => "gemini-4-neon-low",
        (ElementTier::Neon, ThinkingLevel::Medium) => "gemini-4-neon-medium",
        (ElementTier::Neon, ThinkingLevel::High) => "gemini-4-neon-high",
        (ElementTier::Neon, ThinkingLevel::Extra) => "gemini-4-neon-xhigh",
    }
}

/// Probes host `PATH` (and `%LOCALAPPDATA%\agy\bin\agy.exe` on Windows) for supported BYOA CLIs.
#[must_use]
pub fn detect_available_clis() -> Vec<DetectedCli> {
    let presets = [
        ByoaPreset::Agy,
        ByoaPreset::GeminiCli,
        ByoaPreset::ClaudeCode,
        ByoaPreset::CodexCli,
    ];
    presets
        .into_iter()
        .map(|preset| {
            let bin = preset.default_binary();
            let resolved = resolve_binary(preset, None);
            DetectedCli {
                preset,
                name: preset.display_name().to_owned(),
                binary: bin.to_owned(),
                available: resolved.is_some(),
                resolved_path: resolved.map(|p| p.display().to_string()),
            }
        })
        .collect()
}

/// Resolves a preset + optional override to an executable path when discoverable.
#[must_use]
pub fn resolve_binary(preset: ByoaPreset, override_bin: Option<&str>) -> Option<PathBuf> {
    if let Some(custom) = override_bin.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
        return find_in_path(custom);
    }

    let default_name = preset.default_binary();
    if default_name.is_empty() {
        return None;
    }

    if let Some(found) = find_in_path(default_name) {
        return Some(found);
    }

    if preset == ByoaPreset::Agy
        && let Ok(local_app_data) = std::env::var("LOCALAPPDATA")
    {
        let candidate = PathBuf::from(local_app_data)
            .join("agy")
            .join("bin")
            .join(if cfg!(windows) { "agy.exe" } else { "agy" });
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

fn find_in_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let candidates: Vec<String> = if cfg!(windows) {
        let has_ext = Path::new(bin_name).extension().is_some();
        if has_ext {
            vec![bin_name.to_owned()]
        } else {
            let pathext =
                std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned());
            let mut list = vec![bin_name.to_owned()];
            for ext in pathext.split(';').filter(|e| !e.trim().is_empty()) {
                list.push(format!("{bin_name}{}", ext.trim()));
            }
            list
        }
    } else {
        vec![bin_name.to_owned()]
    };

    for dir in std::env::split_paths(&path_var) {
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Bring-Your-Own-Agent (BYOA) adapter invoking local subscription CLIs (`agy`, `gemini`, `claude`, `codex`, `custom`)
/// behind Valence's `ModelAdapter` seam without spawning an intermediate shell.
#[derive(Debug, Clone)]
pub struct ByoaCliAdapter {
    config: ByoaConfig,
}

impl ByoaCliAdapter {
    /// Creates a new `ByoaCliAdapter` from configuration.
    #[must_use]
    pub const fn new(config: ByoaConfig) -> Self {
        Self { config }
    }

    /// Resolves the executable path or fails cleanly with an actionable error.
    pub fn resolve_executable(&self) -> Result<PathBuf, ProviderError> {
        let override_ref = self.config.binary_override.as_deref();
        resolve_binary(self.config.preset, override_ref).ok_or_else(|| {
            let binary = override_ref
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.config.preset.default_binary())
                .to_owned();
            ProviderError::CliFailed {
                binary: if binary.is_empty() {
                    "custom".to_owned()
                } else {
                    binary
                },
                reason: "CLI executable not found on PATH; install it or provide a binary path"
                    .to_owned(),
            }
        })
    }

    /// Model id passed to the CLI: the pinned one, else the `agy` id built from tier and effort
    /// for `agy` and custom CLIs. `None` leaves the other CLIs on their own default model.
    #[must_use]
    pub fn cli_model(&self, request: &ModelRequest) -> Option<String> {
        request
            .choice
            .model
            .clone()
            .or_else(|| match self.config.preset {
                ByoaPreset::Agy | ByoaPreset::Custom => {
                    Some(agy_model_id(request.tier, request.thinking_level).to_owned())
                }
                ByoaPreset::GeminiCli | ByoaPreset::ClaudeCode | ByoaPreset::CodexCli => None,
            })
    }

    /// Builds exact command arguments for the configured preset without shell wrappers.
    ///
    /// `claude` and `codex` get a model or effort flag only when the agent pinned one; `gemini`
    /// gets the model only (it has no effort flag). An unpinned `agy` model id carries the
    /// effort in its suffix.
    #[must_use]
    pub fn build_args(&self, request: &ModelRequest, prompt: &str) -> Vec<String> {
        let model = self.cli_model(request);
        let model_flag = || {
            model
                .iter()
                .flat_map(|id| ["--model".to_owned(), id.clone()])
        };
        let effort = request.choice.effort.map(ThinkingLevel::as_str);
        match self.config.preset {
            ByoaPreset::Agy => {
                // Critical flag order for agy.exe: `-p` must appear after `--output-format json`
                // and take the prompt directly as its argument.
                let mut args = vec!["--output-format".to_owned(), "json".to_owned()];
                args.extend(model_flag());
                args.extend([
                    "--disable-slash-commands".to_owned(),
                    "--print-timeout".to_owned(),
                    format!("{}s", self.config.timeout_secs),
                ]);
                args.extend(self.config.extra_args.iter().cloned());
                args.push("-p".to_owned());
                args.push(prompt.to_owned());
                args
            }
            ByoaPreset::GeminiCli => {
                let mut args = vec!["--output-format".to_owned(), "json".to_owned()];
                args.extend(model_flag());
                args.extend(self.config.extra_args.iter().cloned());
                args.push("-p".to_owned());
                args.push(prompt.to_owned());
                args
            }
            ByoaPreset::ClaudeCode => {
                let mut args = vec![
                    "-p".to_owned(),
                    prompt.to_owned(),
                    "--output-format".to_owned(),
                    "json".to_owned(),
                ];
                args.extend(model_flag());
                if let Some(level) = effort {
                    args.extend(["--effort".to_owned(), level.to_owned()]);
                }
                args.extend(self.config.extra_args.iter().cloned());
                args
            }
            ByoaPreset::CodexCli => {
                let mut args = vec!["exec".to_owned(), prompt.to_owned()];
                args.extend(model_flag());
                if let Some(level) = effort {
                    args.extend(["-c".to_owned(), format!("model_reasoning_effort={level}")]);
                }
                args.extend(self.config.extra_args.iter().cloned());
                args
            }
            ByoaPreset::Custom => {
                if self.config.extra_args.is_empty() {
                    return vec![prompt.to_owned()];
                }
                let mut saw_prompt = false;
                let mut out: Vec<String> = self
                    .config
                    .extra_args
                    .iter()
                    .map(|arg| {
                        if arg.contains("{prompt}") {
                            saw_prompt = true;
                        }
                        arg.replace("{prompt}", prompt)
                            .replace("{model}", model.as_deref().unwrap_or_default())
                            .replace("{effort}", request.thinking_level.as_str())
                    })
                    .collect();
                if !saw_prompt && !self.config.extra_args.iter().any(|a| a == "--version") {
                    out.push(prompt.to_owned());
                }
                out
            }
        }
    }
}

impl ModelAdapter for ByoaCliAdapter {
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelAdapterFuture<'a> {
        Box::pin(async move {
            let exe = self.resolve_executable()?;
            let exe_label = exe.display().to_string();
            let prompt = format_cli_prompt(request);
            let args = self.build_args(request, &prompt);
            // Reported to the ledger: what was passed, or that the CLI chose for itself.
            let model_id = self
                .cli_model(request)
                .unwrap_or_else(|| format!("{}-default", self.config.preset.default_binary()));
            if model_id.starts_with('-') {
                return Err(ProviderError::CliFailed {
                    binary: exe_label,
                    reason: format!("model id `{model_id}` would be read as a flag"),
                });
            }

            let mut cmd = Command::new(&exe);
            cmd.args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(dir) = &self.config.working_dir {
                cmd.current_dir(dir);
            }

            let output = timeout(Duration::from_secs(self.config.timeout_secs), cmd.output())
                .await
                .map_err(|_| ProviderError::CliTimeout {
                    binary: exe_label.clone(),
                    timeout_secs: self.config.timeout_secs,
                })?
                .map_err(|e| ProviderError::CliFailed {
                    binary: exe_label.clone(),
                    reason: e.to_string(),
                })?;

            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

            if !output.status.success() {
                let code = output.status.code().unwrap_or(-1);
                let detail = if stderr.trim().is_empty() {
                    stdout.trim().to_owned()
                } else {
                    stderr.trim().to_owned()
                };
                return Err(ProviderError::CliFailed {
                    binary: exe_label,
                    reason: format!("exit code {code}: {detail}"),
                });
            }

            parse_byoa_output(self.config.preset, &model_id, &stdout)
        })
    }
}

/// Formats `ModelRequest` into a single prompt bounded safely under Windows `CreateProcess` limits.
#[must_use]
pub fn format_cli_prompt(request: &ModelRequest) -> String {
    let mut history_sections = Vec::new();
    if !request.system_prefix.trim().is_empty() {
        history_sections.push(format!("[SYSTEM]\n{}", request.system_prefix.trim()));
    }
    for msg in &request.messages {
        let role_tag = match msg.role {
            Role::System => "SYSTEM",
            Role::User => "USER",
            Role::Model => "ASSISTANT",
            Role::Tool => "TOOL",
        };
        if !msg.text.trim().is_empty() {
            history_sections.push(format!("[{role_tag}]\n{}", msg.text.trim()));
        }
        for call in &msg.tool_calls {
            history_sections.push(format!(
                "[ASSISTANT_TOOL_CALL name={}]\n{}",
                call.name, call.arguments
            ));
        }
        for res in &msg.tool_results {
            history_sections.push(format!(
                "[TOOL_RESULT name={} ok={}]\n{}",
                res.name, res.ok, res.output
            ));
        }
    }

    let mut tail_sections = Vec::new();
    if !request.tools_disabled && !request.hydrated_tools.is_empty() {
        let mut tool_lines = Vec::with_capacity(request.hydrated_tools.len());
        for tool in &request.hydrated_tools {
            tool_lines.push(format!(
                "- {}: {}\n  parameters: {}",
                tool.name, tool.description, tool.parameters
            ));
        }
        tail_sections.push(format!(
            "[VALENCE_TOOLS]\n{}\n\n[VALENCE_TOOL_PROTOCOL]\nYou are executing a turn inside the Valence Orchestrator.\nDo NOT use your host CLI's built-in tools (such as define_subagent, invoke_subagent, shell, or file editors). Only the Valence tools in [VALENCE_TOOLS] mutate the active Cell and Team sidebar.\nTo invoke one or more Valence tools on this turn, output fenced blocks tagged `valence_tool` containing valid JSON:\n```valence_tool\n{{\"name\": \"<tool_name>\", \"arguments\": {{...}}}}\n```\nWait after emitting `valence_tool` blocks without claiming they already ran; Valence will execute them and return `[TOOL_RESULT ...]` on the next turn.\nIf no tool call is needed, reply normally in Markdown with no `valence_tool` block.",
            tool_lines.join("\n")
        ));
    }

    if request.tools_disabled {
        tail_sections.push(
            "[CONSTRAINTS]\nRespond directly with your final answer in text; do not invoke external tools."
                .to_owned(),
        );
    }

    let history = history_sections.join("\n\n");
    let tail = tail_sections.join("\n\n");
    if tail.is_empty() {
        if history.chars().count() <= MAX_CLI_PROMPT_CHARS {
            return history;
        }
        let keep = MAX_CLI_PROMPT_CHARS.saturating_sub(32);
        let truncated: String = history
            .chars()
            .rev()
            .take(keep)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return format!("[TRUNCATED_PREFIX]\n{truncated}");
    }

    let combined = if history.is_empty() {
        tail.clone()
    } else {
        format!("{history}\n\n{tail}")
    };
    if combined.chars().count() <= MAX_CLI_PROMPT_CHARS {
        return combined;
    }

    let tail_chars = tail.chars().count();
    let history_budget = MAX_CLI_PROMPT_CHARS
        .saturating_sub(tail_chars)
        .saturating_sub(48);
    if history_budget == 0 {
        return tail.chars().take(MAX_CLI_PROMPT_CHARS).collect();
    }
    let truncated_history: String = history
        .chars()
        .rev()
        .take(history_budget)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("[TRUNCATED_PREFIX]\n{truncated_history}\n\n{tail}")
}

/// Parses stdout from a BYOA CLI invocation into a normalized `ModelResponse`.
pub fn parse_byoa_output(
    preset: ByoaPreset,
    model_id: &str,
    stdout: &str,
) -> Result<ModelResponse, ProviderError> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::Decode(
            "BYOA CLI produced empty stdout".to_owned(),
        ));
    }

    // Try direct JSON or last JSON line (CLIs sometimes print status notices before JSON).
    if let Some(json_val) = extract_json_payload(trimmed) {
        if let Some(status) = json_val.get("status").and_then(Value::as_str)
            && !status.eq_ignore_ascii_case("SUCCESS")
            && json_val.get("response").and_then(Value::as_str).is_none()
        {
            return Err(ProviderError::CliFailed {
                binary: preset.display_name().to_owned(),
                reason: format!("CLI returned status `{status}`: {json_val}"),
            });
        }

        let text = json_val
            .get("response")
            .or_else(|| json_val.get("result"))
            .or_else(|| json_val.get("text"))
            .or_else(|| json_val.get("content"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned());

        if let Some(body) = text {
            let usage = parse_cli_usage(json_val.get("usage"));
            let (clean_text, tool_calls) = extract_valence_tool_calls(&body);
            return Ok(ModelResponse {
                text: clean_text,
                tool_calls,
                usage,
                model_id: model_id.to_owned(),
            });
        }
    }

    let (clean_text, tool_calls) = extract_valence_tool_calls(trimmed);
    Ok(ModelResponse {
        text: clean_text,
        tool_calls,
        usage: TokenUsage::default(),
        model_id: model_id.to_owned(),
    })
}

fn is_tool_fence_open(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed == "```valence_tool" || trimmed == "```valence-tool"
}

fn push_parsed_tool_value(val: Value, out: &mut Vec<ToolCall>) -> bool {
    match val {
        Value::Array(items) => {
            let before = out.len();
            for item in items {
                if !push_parsed_tool_value(item, out) {
                    out.truncate(before);
                    return false;
                }
            }
            !out.is_empty() && out.len() > before
        }
        Value::Object(mut map) => {
            let Some(name) = map
                .remove("name")
                .and_then(|v| v.as_str().map(str::trim).map(str::to_owned))
                .filter(|s| !s.is_empty())
            else {
                return false;
            };
            let arguments = map
                .remove("arguments")
                .or_else(|| map.remove("args"))
                .unwrap_or_else(|| serde_json::json!({}));
            out.push(ToolCall {
                id: format!("byoa_call_{}", out.len() + 1),
                name,
                arguments,
            });
            true
        }
        _ => false,
    }
}

/// Extracts ```` ```valence_tool ```` fenced JSON calls from model text and returns `(remaining_text, tool_calls)`.
#[must_use]
pub fn extract_valence_tool_calls(text: &str) -> (String, Vec<ToolCall>) {
    let mut kept_lines = Vec::new();
    let mut calls = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        if is_tool_fence_open(lines[i]) {
            let start = i;
            i += 1;
            let mut body_lines = Vec::new();
            let mut closed = false;
            while i < lines.len() {
                if lines[i].trim() == "```" {
                    closed = true;
                    i += 1;
                    break;
                }
                body_lines.push(lines[i]);
                i += 1;
            }
            let block_body = body_lines.join("\n");
            if closed
                && let Ok(parsed) = serde_json::from_str::<Value>(block_body.trim())
                && push_parsed_tool_value(parsed, &mut calls)
            {
                continue;
            }
            for &raw_line in &lines[start..i] {
                kept_lines.push(raw_line);
            }
        } else {
            kept_lines.push(lines[i]);
            i += 1;
        }
    }

    let cleaned = kept_lines.join("\n").trim().to_owned();
    (cleaned, calls)
}

fn extract_json_payload(raw: &str) -> Option<Value> {
    if let Ok(val) = serde_json::from_str::<Value>(raw)
        && val.is_object()
    {
        return Some(val);
    }
    for line in raw.lines().rev() {
        let candidate = line.trim();
        if candidate.starts_with('{')
            && let Ok(val) = serde_json::from_str::<Value>(candidate)
            && val.is_object()
        {
            return Some(val);
        }
    }
    None
}

fn parse_cli_usage(meta: Option<&Value>) -> TokenUsage {
    let Some(m) = meta else {
        return TokenUsage::default();
    };
    TokenUsage {
        input_tokens: m
            .get("input_tokens")
            .or_else(|| m.get("promptTokenCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cached_input_tokens: m
            .get("cache_read_tokens")
            .or_else(|| m.get("cached_input_tokens"))
            .or_else(|| m.get("cachedContentTokenCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: m
            .get("output_tokens")
            .or_else(|| m.get("candidatesTokenCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        thinking_tokens: m
            .get("thinking_tokens")
            .or_else(|| m.get("thoughtsTokenCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;
    use valence_core::ModelChoice;

    #[test]
    fn maps_element_tiers_to_agy_models() {
        assert_eq!(
            agy_model_id(ElementTier::Hydrogen, ThinkingLevel::Low),
            "gemini-4-hydrogen-low"
        );
        assert_eq!(
            agy_model_id(ElementTier::Carbon, ThinkingLevel::Medium),
            "gemini-4-carbon-medium"
        );
        assert_eq!(
            agy_model_id(ElementTier::Neon, ThinkingLevel::Extra),
            "gemini-4-neon-xhigh"
        );
    }

    #[test]
    fn each_cli_gets_the_pinned_model_and_effort_and_nothing_when_unpinned() {
        let request = |choice: ModelChoice| ModelRequest {
            tier: ElementTier::Carbon,
            thinking_level: choice.effort.unwrap_or(ThinkingLevel::Medium),
            system_prefix: String::new(),
            prefix_fingerprint: "fp".to_owned(),
            messages: Vec::new(),
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice,
        };
        let args = |preset, choice: ModelChoice| {
            ByoaCliAdapter::new(ByoaConfig::new(preset))
                .build_args(&request(choice), "hi")
                .join(" ")
        };
        let pinned = || ModelChoice {
            model: Some("opus".to_owned()),
            effort: Some(ThinkingLevel::Extra),
            ..ModelChoice::default()
        };
        let auto = ModelChoice::default;

        assert_eq!(
            args(ByoaPreset::ClaudeCode, auto()),
            "-p hi --output-format json"
        );
        assert_eq!(
            args(ByoaPreset::ClaudeCode, pinned()),
            "-p hi --output-format json --model opus --effort xhigh"
        );
        assert_eq!(args(ByoaPreset::CodexCli, auto()), "exec hi");
        assert_eq!(
            args(ByoaPreset::CodexCli, pinned()),
            "exec hi --model opus -c model_reasoning_effort=xhigh"
        );
        assert_eq!(
            args(ByoaPreset::GeminiCli, auto()),
            "--output-format json -p hi"
        );
        assert_eq!(
            args(ByoaPreset::GeminiCli, pinned()),
            "--output-format json --model opus -p hi"
        );
        // agy always names a model: the tier id with the effort suffix, or the pin as given.
        assert!(args(ByoaPreset::Agy, auto()).contains("--model gemini-4-carbon-medium "));
        assert!(args(ByoaPreset::Agy, pinned()).contains("--model opus "));

        let mut custom = ByoaConfig::new(ByoaPreset::Custom);
        custom.extra_args = vec!["-m={model}".to_owned(), "-e={effort}".to_owned()];
        let custom = ByoaCliAdapter::new(custom);
        assert_eq!(
            custom.build_args(&request(pinned()), "hi"),
            ["-m=opus", "-e=xhigh", "hi"]
        );
        assert_eq!(
            custom.build_args(&request(auto()), "hi"),
            ["-m=gemini-4-carbon-medium", "-e=medium", "hi"]
        );
        // Only agy's own model id is reported when nothing was pinned for another CLI.
        let claude = ByoaCliAdapter::new(ByoaConfig::new(ByoaPreset::ClaudeCode));
        assert_eq!(claude.cli_model(&request(auto())), None);
    }

    #[test]
    fn parses_real_agy_json_and_falls_back_to_plain_text() {
        let agy_json = r#"{"conversation_id":"ba9ed556","status":"SUCCESS","response":"OK\n","duration_seconds":1.78,"num_turns":1,"usage":{"input_tokens":15937,"output_tokens":15,"thinking_tokens":13,"cache_read_tokens":4200,"total_tokens":15952}}"#;
        let parsed = parse_byoa_output(ByoaPreset::Agy, "gemini-4-hydrogen-low", agy_json).unwrap();
        assert_eq!(parsed.text, "OK");
        assert_eq!(parsed.usage.input_tokens, 15937);
        assert_eq!(parsed.usage.cached_input_tokens, 4200);
        assert_eq!(parsed.usage.output_tokens, 15);
        assert_eq!(parsed.usage.thinking_tokens, 13);

        let claude_json =
            r#"{"result":"Reviewed","usage":{"input_tokens":100,"output_tokens":20}}"#;
        let parsed_claude =
            parse_byoa_output(ByoaPreset::ClaudeCode, "claude", claude_json).unwrap();
        assert_eq!(parsed_claude.text, "Reviewed");

        let plain = parse_byoa_output(ByoaPreset::CodexCli, "codex", "All tests pass").unwrap();
        assert_eq!(plain.text, "All tests pass");
    }

    #[test]
    fn formats_hydrated_tools_and_parses_valence_tool_blocks() {
        use crate::types::ToolSchema;
        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: "System rules".to_owned(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![Message::text(Role::User, "Add an advisor")],
            hydrated_tools: vec![ToolSchema {
                name: "agents".to_owned(),
                description: "Create agents".to_owned(),
                parameters: serde_json::json!({"type": "object"}),
            }],
            tools_disabled: false,
            choice: ModelChoice::default(),
        };
        let formatted = format_cli_prompt(&req);
        assert!(formatted.contains("[VALENCE_TOOLS]"));
        assert!(formatted.contains("- agents: Create agents"));
        assert!(formatted.contains("[VALENCE_TOOL_PROTOCOL]"));

        let stdout = serde_json::json!({
            "status": "SUCCESS",
            "response": "Creating advisor.\n```valence_tool\n{\"name\":\"agents\",\"arguments\":{\"action\":\"create\",\"name\":\"Security Reviewer\",\"kind\":\"advisor\"}}\n```",
            "usage": {"input_tokens": 100, "output_tokens": 25}
        })
        .to_string();
        let parsed = parse_byoa_output(ByoaPreset::Agy, "gemini-4-hydrogen-low", &stdout).unwrap();
        assert_eq!(parsed.text, "Creating advisor.");
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.tool_calls[0].name, "agents");
        assert_eq!(parsed.tool_calls[0].arguments["name"], "Security Reviewer");
        assert_eq!(parsed.tool_calls[0].arguments["kind"], "advisor");
    }

    #[tokio::test]
    async fn custom_byoa_adapter_executes_local_binary() {
        let adapter = ByoaCliAdapter::new(ByoaConfig {
            preset: ByoaPreset::Custom,
            binary_override: Some("cargo".to_owned()),
            extra_args: vec!["--version".to_owned()],
            working_dir: None,
            timeout_secs: 15,
        });
        let req = ModelRequest {
            tier: ElementTier::Hydrogen,
            thinking_level: ThinkingLevel::Low,
            system_prefix: String::new(),
            prefix_fingerprint: "fp".to_owned(),
            messages: vec![Message::text(Role::User, "ignored")],
            hydrated_tools: Vec::new(),
            tools_disabled: false,
            choice: ModelChoice::default(),
        };
        let resp = adapter.generate(&req).await.unwrap();
        assert!(resp.text.contains("cargo"));
    }
}
