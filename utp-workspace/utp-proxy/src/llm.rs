use std::env;
use std::time::Instant;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use utp_core::{parse_tablet, Tablet, UtpError};

pub const DEFAULT_UTP_SYSTEM_PROMPT: &str = "\
You are a UTP v0.2 protocol agent. Reply ONLY with a single valid UTP v0.2 5-field tablet frame and no surrounding prose or markdown fences:
T#<id>
H: <FROM>-><TO> OP:<00..59>
B: Q:<01..60>/60 PRI:<01..60>/60
R: <#ref1 #ref2[start..end] | NONE>
P:
  1. <@ | ~#<ref> | ?> <UPPER_VERB> [args]
S: <check_1> + <check_2>
Rules: Roles are P, C, R, T, V, X. OP is 00..59. Q and PRI are 01..60 over /60. Every P: step MUST start with epistemic stance '@' (assert), '~#<ref>' (attribute to peer/source), or '?' (open). Verbs are ASCII UPPERCASE and '_' only, >=1 step. S: requires >=1 check.";

#[derive(Debug, Clone)]
pub struct LlmConfig {
    pub api_url: String,
    pub api_key: String,
    pub model: String,
}

impl LlmConfig {
    pub fn from_env() -> Result<Self, String> {
        let api_url = env::var("LLM_API_URL")
            .map_err(|_| "LLM_API_URL environment variable is not set".to_owned())?;
        let api_key = env::var("LLM_API_KEY")
            .map_err(|_| "LLM_API_KEY environment variable is not set".to_owned())?;
        let model = env::var("LLM_MODEL")
            .map_err(|_| "LLM_MODEL environment variable is not set".to_owned())?;
        Ok(Self {
            api_url,
            api_key,
            model,
        })
    }

    fn completions_endpoint(&self) -> String {
        let trimmed = self.api_url.trim_end_matches('/');
        if trimmed.ends_with("/chat/completions") {
            trimmed.to_owned()
        } else {
            format!("{trimmed}/chat/completions")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<LlmUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmUsage {
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
    #[serde(default)]
    pub total_tokens: u32,
}

#[derive(Debug, Clone)]
pub struct DispatchOutcome {
    pub tablet: Tablet,
    pub attempts: u32,
    pub retries: u32,
    pub first_pass_valid: bool,
    pub usage: LlmUsage,
    pub wall_clock_ms: u64,
}

#[derive(Debug, Clone)]
pub struct DispatchFailure {
    pub error: String,
    pub attempts: u32,
    pub retries: u32,
    pub last_raw_output: String,
    pub wall_clock_ms: u64,
}

/// Dispatches a validated tablet + minimally resolved reference slices to an OpenAI-compatible
/// LLM endpoint, enforcing `max_tokens` and retrying up to 2 times on `OP:51` parse errors.
pub async fn dispatch_with_retry(
    client: &Client,
    config: &LlmConfig,
    system_prompt: &str,
    user_payload: &str,
    max_tokens: u32,
) -> Result<DispatchOutcome, DispatchFailure> {
    const MAX_RETRIES: u32 = 2;
    let started = Instant::now();
    let endpoint = config.completions_endpoint();

    let mut messages = vec![
        ChatMessage {
            role: "system".to_owned(),
            content: system_prompt.to_owned(),
        },
        ChatMessage {
            role: "user".to_owned(),
            content: user_payload.to_owned(),
        },
    ];

    let mut total_usage = LlmUsage::default();
    let mut last_raw = String::new();
    let mut last_err = String::new();

    for attempt in 1..=(MAX_RETRIES + 1) {
        let req_body = ChatCompletionRequest {
            model: config.model.clone(),
            messages: messages.clone(),
            max_tokens: max_tokens.max(64),
            temperature: 0.0,
        };

        let resp = match client
            .post(&endpoint)
            .bearer_auth(&config.api_key)
            .json(&req_body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return Err(DispatchFailure {
                    error: format!("upstream HTTP error: {e}"),
                    attempts: attempt,
                    retries: attempt.saturating_sub(1),
                    last_raw_output: last_raw,
                    wall_clock_ms: started.elapsed().as_millis() as u64,
                });
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(DispatchFailure {
                error: format!("upstream LLM returned HTTP {status}: {body}"),
                attempts: attempt,
                retries: attempt.saturating_sub(1),
                last_raw_output: body,
                wall_clock_ms: started.elapsed().as_millis() as u64,
            });
        }

        let parsed_resp: ChatCompletionResponse = match resp.json().await {
            Ok(r) => r,
            Err(e) => {
                return Err(DispatchFailure {
                    error: format!("invalid JSON from upstream LLM: {e}"),
                    attempts: attempt,
                    retries: attempt.saturating_sub(1),
                    last_raw_output: last_raw,
                    wall_clock_ms: started.elapsed().as_millis() as u64,
                });
            }
        };

        if let Some(u) = parsed_resp.usage {
            total_usage.prompt_tokens += u.prompt_tokens;
            total_usage.completion_tokens += u.completion_tokens;
            total_usage.total_tokens += u.total_tokens;
        }

        let raw_content = parsed_resp
            .choices
            .first()
            .map(|c| c.message.content.clone())
            .unwrap_or_default();
        let cleaned = strip_code_fences(&raw_content);
        last_raw = cleaned.clone();

        match parse_tablet(&cleaned) {
            Ok(tablet) => {
                return Ok(DispatchOutcome {
                    tablet,
                    attempts: attempt,
                    retries: attempt.saturating_sub(1),
                    first_pass_valid: attempt == 1,
                    usage: total_usage,
                    wall_clock_ms: started.elapsed().as_millis() as u64,
                });
            }
            Err(err) => {
                last_err = format_op51_feedback(&err);
                if attempt <= MAX_RETRIES {
                    messages.push(ChatMessage {
                        role: "assistant".to_owned(),
                        content: raw_content,
                    });
                    messages.push(ChatMessage {
                        role: "user".to_owned(),
                        content: format!(
                            "REJECTED (OP:51): {err}\nReturn ONLY a corrected valid UTP v0.1 tablet frame."
                        ),
                    });
                }
            }
        }
    }

    Err(DispatchFailure {
        error: last_err,
        attempts: MAX_RETRIES + 1,
        retries: MAX_RETRIES,
        last_raw_output: last_raw,
        wall_clock_ms: started.elapsed().as_millis() as u64,
    })
}

fn format_op51_feedback(err: &UtpError) -> String {
    format!("OP:51 validation failed: {err}")
}

/// Removes optional markdown ``` fences around an LLM tablet response.
pub fn strip_code_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map_or(rest, |idx| &rest[idx + 1..]);
        let stripped = after_lang.trim_end();
        let without_end = stripped.strip_suffix("```").unwrap_or(stripped);
        return without_end.trim().to_owned();
    }
    trimmed.to_owned()
}
