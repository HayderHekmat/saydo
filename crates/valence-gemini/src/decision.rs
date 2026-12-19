//! Zero-output-token Gemini Decision 2 (`gemini-decision-2`) classifier client
//! targeting `POST /v1beta/decisions`.

use crate::error::ProviderError;
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com";
const DECISION_MODEL_ID: &str = "gemini-decision-2";
const DECISION_INPUT_USD_PER_M: f64 = 0.10;
const DEFAULT_TIMEOUT_MS: u64 = 2_500;

/// Structured classification returned by `gemini-decision-2`.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopRouteDecision {
    /// Selected intent option key (e.g. `fullscreen_toggle`, `play_pause_media`, `complex_agent_task`).
    pub intent: String,
    /// Classifier confidence score in `[0.0, 1.0]`.
    pub confidence: f64,
    /// Calibrated probability from `noul` question on whether a fresh screenshot is required.
    pub needs_screenshot_prob: f64,
    /// Input token count reported by upstream metadata.
    pub input_tokens: u64,
    /// Estimated input-only cost at `$0.10 / 1M` tokens (`0` output tokens).
    pub estimated_cost_usd: f64,
}

/// Asynchronous client for the Gemini Decisions API (`POST /v1beta/decisions`).
#[derive(Debug, Clone)]
pub struct GeminiDecisionClient {
    http: Client,
    api_key: String,
    base_url: String,
}

impl GeminiDecisionClient {
    /// Creates a new `GeminiDecisionClient` with a tight 2.5s timeout so routing never stalls UX.
    pub fn new(api_key: impl Into<String>) -> Result<Self, ProviderError> {
        let key = api_key.into().trim().to_owned();
        if key.is_empty() {
            return Err(ProviderError::MissingApiKey);
        }
        let http = Client::builder()
            .timeout(Duration::from_millis(DEFAULT_TIMEOUT_MS))
            .build()?;
        Ok(Self {
            http,
            api_key: key,
            base_url: DEFAULT_BASE_URL.to_owned(),
        })
    }

    /// Overrides the API base URL (used by unit tests with local mock servers).
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// Builds the `POST /v1beta/decisions` request body for single-pass intent + vision classification.
    #[must_use]
    pub fn build_request_body(text: &str, focused_window: Option<&str>) -> Value {
        let context = focused_window
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");
        let input = format!(
            "Focused desktop window: {context}\nUser voice/text request: {}",
            text.trim()
        );
        json!({
            "model": DECISION_MODEL_ID,
            "input": input,
            "questions": {
                "intent": {
                    "type": "choice",
                    "instructions": "Classify the user's immediate desktop request into the single best intent, or complex_agent_task / needs_screen_vision if unclear or multi-step.",
                    "criteria": {
                        "play_pause_media": "Pause, play, resume, stop, or toggle active video or audio playback",
                        "fullscreen_toggle": "Make active video or window fullscreen or maximize it",
                        "mute_toggle": "Mute or unmute active media or audio",
                        "minimize_window": "Minimize or hide the current active window",
                        "maximize_window": "Maximize the current desktop application window",
                        "new_tab": "Open a new browser tab",
                        "close_tab": "Close the current browser tab",
                        "new_window": "Open a new browser or application window",
                        "switch_window": "Switch to the previous or next desktop window",
                        "go_back": "Navigate backward in browser or explorer history",
                        "refresh_page": "Reload or refresh the current browser page or view",
                        "scroll_down": "Scroll downward on the active page or document",
                        "scroll_up": "Scroll upward on the active page or document",
                        "move_center": "Move the mouse cursor to the center of the screen",
                        "move_left": "Move the mouse cursor to the left",
                        "move_right": "Move the mouse cursor to the right",
                        "move_up": "Move the mouse cursor upward",
                        "move_down": "Move the mouse cursor downward",
                        "needs_screen_vision": "User asks what is on screen or to click a specific visible item on screen",
                        "complex_agent_task": "Any multi-step goal, conversation, coding question, or specific target app/URL"
                    }
                },
                "needs_screenshot": {
                    "type": "noul",
                    "instructions": "Does fulfilling this request require seeing a fresh screenshot of the screen?",
                    "criteria": {
                        "true_description": "Answering what is visible, reading on-screen content, or clicking a specific named UI target",
                        "false_description": "Simple shortcut, scroll, cursor direction, or direct question unrelated to screen pixels"
                    }
                }
            }
        })
    }

    /// Parses a `/v1beta/decisions` JSON response into a `DesktopRouteDecision`.
    pub fn parse_response(payload: &Value) -> Result<DesktopRouteDecision, ProviderError> {
        let answers = payload
            .get("answers")
            .or_else(|| payload.get("results"))
            .ok_or_else(|| {
                ProviderError::Decode("Decision 2 response missing `answers`/`results`".to_owned())
            })?;

        let intent_obj = answers.get("intent").ok_or_else(|| {
            ProviderError::Decode("Decision 2 missing `intent` answer".to_owned())
        })?;

        let intent = intent_obj
            .get("choice")
            .or_else(|| intent_obj.get("selected"))
            .or_else(|| intent_obj.get("topChoice"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                intent_obj
                    .get("probabilities")
                    .and_then(Value::as_object)
                    .and_then(|probs| {
                        probs
                            .iter()
                            .filter_map(|(k, v)| v.as_f64().map(|p| (k, p)))
                            .max_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(k, _)| k.clone())
                    })
            })
            .ok_or_else(|| {
                ProviderError::Decode("Decision 2 `intent` missing `choice`".to_owned())
            })?;

        let confidence = intent_obj
            .get("confidence")
            .and_then(Value::as_f64)
            .or_else(|| {
                intent_obj
                    .get("probabilities")
                    .and_then(|p| p.get(&intent))
                    .and_then(Value::as_f64)
            })
            .unwrap_or(0.0);

        let needs_screenshot_prob = answers
            .get("needs_screenshot")
            .map(|n| {
                n.get("probability")
                    .or_else(|| n.get("score"))
                    .and_then(Value::as_f64)
                    .or_else(|| {
                        n.get("value")
                            .and_then(Value::as_bool)
                            .map(|b| if b { 1.0 } else { 0.0 })
                    })
                    .unwrap_or(0.0)
            })
            .unwrap_or(0.0);

        let input_tokens = payload
            .get("usageMetadata")
            .and_then(|u| u.get("promptTokenCount"))
            .or_else(|| payload.get("usage").and_then(|u| u.get("input_tokens")))
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let estimated_cost_usd = (input_tokens as f64) * DECISION_INPUT_USD_PER_M / 1_000_000.0;

        Ok(DesktopRouteDecision {
            intent,
            confidence,
            needs_screenshot_prob,
            input_tokens,
            estimated_cost_usd,
        })
    }

    /// Evaluates a user desktop command against `gemini-decision-2` in a single prefill pass.
    pub async fn classify_desktop_command(
        &self,
        text: &str,
        focused_window: Option<&str>,
    ) -> Result<DesktopRouteDecision, ProviderError> {
        let url = format!("{}/v1beta/decisions", self.base_url);
        let body = Self::build_request_body(text, focused_window);
        let resp = self
            .http
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let text_body = resp.text().await?;
        if !status.is_success() {
            return Err(ProviderError::ApiStatus {
                status: status.as_u16(),
                body: text_body,
            });
        }
        let val: Value = serde_json::from_str(&text_body)?;
        Self::parse_response(&val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_gemini_decision_2_payloads() {
        let req = GeminiDecisionClient::build_request_body(
            "the video please",
            Some("YouTube - Microsoft Edge"),
        );
        assert_eq!(req["model"], "gemini-decision-2");
        assert!(
            req["input"]
                .as_str()
                .unwrap()
                .contains("YouTube - Microsoft Edge")
        );
        assert_eq!(req["questions"]["intent"]["type"], "choice");
        assert_eq!(req["questions"]["needs_screenshot"]["type"], "noul");

        let parsed = GeminiDecisionClient::parse_response(&json!({
            "answers": {
                "intent": {
                    "type": "choice",
                    "choice": "play_pause_media",
                    "confidence": 0.94,
                    "probabilities": { "play_pause_media": 0.94, "complex_agent_task": 0.06 }
                },
                "needs_screenshot": {
                    "type": "noul",
                    "probability": 0.08,
                    "confidence": 0.92
                }
            },
            "usageMetadata": { "promptTokenCount": 320 }
        }))
        .unwrap();

        assert_eq!(parsed.intent, "play_pause_media");
        assert!((parsed.confidence - 0.94).abs() < 1e-6);
        assert!((parsed.needs_screenshot_prob - 0.08).abs() < 1e-6);
        assert_eq!(parsed.input_tokens, 320);
        assert!((parsed.estimated_cost_usd - 0.000_032).abs() < 1e-9);

        // Also accepts fallback `results` + probability map max when `choice` omitted
        let parsed_alt = GeminiDecisionClient::parse_response(&json!({
            "results": {
                "intent": {
                    "probabilities": {
                        "needs_screen_vision": 0.89,
                        "complex_agent_task": 0.11
                    }
                },
                "needs_screenshot": { "value": true }
            }
        }))
        .unwrap();
        assert_eq!(parsed_alt.intent, "needs_screen_vision");
        assert!((parsed_alt.confidence - 0.89).abs() < 1e-6);
        assert!((parsed_alt.needs_screenshot_prob - 1.0).abs() < 1e-6);
    }
}
