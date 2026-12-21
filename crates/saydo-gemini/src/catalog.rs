//! Which models each provider offers, how to reach it, and the checks run before a key or an
//! endpoint is accepted.

use crate::error::ProviderError;
use serde::Serialize;
use serde_json::Value;
use std::net::IpAddr;
use std::time::Duration;
use saydo_core::{ElementTier, Provider};

const LIST_TIMEOUT: Duration = Duration::from_secs(8);
const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

/// One model a provider offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedModel {
    /// Exact id sent to the provider.
    pub id: String,
    /// Name shown in the menu.
    pub label: String,
}

/// Fixed API root of a hosted provider, or the usual address of a local one.
#[must_use]
pub const fn default_base_url(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::GeminiApi => Some(GEMINI_BASE_URL),
        Provider::Anthropic => Some(crate::anthropic::DEFAULT_BASE_URL),
        Provider::OpenAi => Some("https://api.openai.com/v1"),
		Provider::ChatGpt => Some(crate::chatgpt::API_BASE),
        Provider::OpenRouter => Some("https://openrouter.ai/api/v1"),
        Provider::Ollama => Some("http://127.0.0.1:11434/v1"),
        _ => None,
    }
}

/// Environment variable read for the provider's key at start-up.
#[must_use]
pub const fn key_env(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::GeminiApi => Some("GEMINI_API_KEY"),
        Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
        Provider::OpenAi => Some("OPENAI_API_KEY"),
        Provider::OpenRouter => Some("OPENROUTER_API_KEY"),
        _ => None,
    }
}

/// The provider needs a key before it can answer (a compatible endpoint may or may not).
#[must_use]
pub const fn needs_key(provider: Provider) -> bool {
    matches!(
        provider,
        Provider::GeminiApi
			| Provider::Anthropic
			| Provider::OpenAi
			| Provider::ChatGpt
			| Provider::OpenRouter
    )
}

/// Cleans a pasted OpenAI-compatible address: drops a trailing slash and a pasted endpoint
/// (`/chat/completions`, `/models`, ...) and adds `/v1` when no version segment is present.
pub fn normalize_base_url(input: &str) -> Result<String, String> {
    let mut url = reqwest::Url::parse(input.trim())
        .map_err(|_| "Base URL must be an absolute HTTP(S) URL".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Base URL must use http or https".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Base URL must not contain credentials".to_owned());
    }
    url.set_query(None);
    url.set_fragment(None);
    let mut path = url.path().trim_end_matches('/').to_owned();
    for suffix in [
        "/chat/completions",
        "/completions",
        "/responses",
        "/models",
        "/embeddings",
    ] {
        if let Some(stripped) = path.strip_suffix(suffix) {
            path = stripped.trim_end_matches('/').to_owned();
            break;
        }
    }
    let versioned = path.split('/').any(|segment| {
        segment.len() > 1
            && segment.starts_with('v')
            && segment[1..].starts_with(|c: char| c.is_ascii_digit())
            && segment[1..]
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .chars()
                .all(|c| c.is_ascii_lowercase())
    });
    if !versioned {
        path.push_str("/v1");
    }
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Refuses cloud-metadata and link-local hosts, and a key sent over plain HTTP to a host that
/// is not on this machine or the private network.
pub fn check_endpoint(base_url: &str, sends_key: bool) -> Result<(), String> {
    let url = reqwest::Url::parse(base_url).map_err(|_| "Base URL is not valid".to_owned())?;
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let ip = host.parse::<IpAddr>().ok();
    let link_local = match ip {
        Some(IpAddr::V4(v4)) => v4.is_link_local(),
        Some(IpAddr::V6(v6)) => (v6.segments()[0] & 0xffc0) == 0xfe80,
        None => host.eq_ignore_ascii_case("metadata.google.internal"),
    };
    if link_local {
        return Err(format!("{host} is a link-local or cloud metadata address"));
    }
    let private = match ip {
        Some(IpAddr::V4(v4)) => v4.is_loopback() || v4.is_private(),
        Some(IpAddr::V6(v6)) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
        None => {
            host.eq_ignore_ascii_case("localhost")
                || host.eq_ignore_ascii_case("host.docker.internal")
                || host.to_ascii_lowercase().ends_with(".local")
        }
    };
    if sends_key && url.scheme() == "http" && !private {
        return Err(format!("Use https to send a key to {host}"));
    }
    Ok(())
}

/// Models `provider` offers right now. A rejected key comes back as `ApiStatus` 401 or 403.
/// Gemini lists the three tiers after the key is checked; the CLIs are not listed here.
pub async fn list_models(
    provider: Provider,
    api_key: Option<&str>,
    base_url: Option<&str>,
) -> Result<Vec<ListedModel>, ProviderError> {
    let base = base_url
        .or(default_base_url(provider))
        .ok_or_else(|| ProviderError::Decode("no address set for this provider".to_owned()))?
        .trim_end_matches('/');
    let key = api_key.filter(|k| !k.trim().is_empty());
    if needs_key(provider) && key.is_none() {
        return Err(ProviderError::MissingApiKey);
    }
    // Windows retries a refused connection for about 2 s; a server on this machine accepts at
    // once, so a short connect timeout keeps the menu quick when Ollama is not running.
    let loopback = reqwest::Url::parse(base).ok().is_some_and(|url| {
        url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
    });
    let mut builder = reqwest::Client::builder().timeout(LIST_TIMEOUT);
    if loopback {
        builder = builder.connect_timeout(Duration::from_millis(400));
    }
    let client = builder.build()?;
    let mut call = match provider {
        Provider::GeminiApi => client.get(format!("{base}/models?pageSize=1")),
        Provider::Anthropic => client
            .get(format!("{base}/models?limit=100"))
            .header("anthropic-version", crate::anthropic::API_VERSION),
        _ => client.get(format!("{base}/models")),
    };
    call = match (provider, key) {
        (Provider::GeminiApi, Some(key)) => call.header("x-goog-api-key", key),
        (Provider::Anthropic, Some(key)) => call.header("x-api-key", key),
        (_, Some(key)) => call.bearer_auth(key),
        (_, None) => call,
    };
    let resp = call.send().await?;
    let status = resp.status().as_u16();
    let raw = resp.text().await?;
    // Google answers a bad key with 400 `API_KEY_INVALID`.
    let rejected = matches!(status, 401 | 403)
        || (provider == Provider::GeminiApi && status == 400 && raw.contains("API_KEY_INVALID"));
    if rejected {
        return Err(ProviderError::ApiStatus {
            status: 401,
            body: raw,
        });
    }
    if !(200..300).contains(&status) {
        return Err(ProviderError::ApiStatus { status, body: raw });
    }
    if provider == Provider::GeminiApi {
        return Ok([
            ElementTier::Hydrogen,
            ElementTier::Carbon,
            ElementTier::Neon,
        ]
        .into_iter()
        .map(|tier| ListedModel {
            id: tier.model_id().to_owned(),
            label: tier.model_id().to_owned(),
        })
        .collect());
    }
    Ok(parse_model_list(provider, &serde_json::from_str(&raw)?))
}

/// PKCE `S256` challenge of `verifier`: its SHA-256 in base64url without padding (RFC 7636).
#[must_use]
pub fn pkce_challenge(verifier: &str) -> String {
	use sha2::{Digest, Sha256};
	const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
	let bits: Vec<u8> = Sha256::digest(verifier.as_bytes())
		.iter()
		.flat_map(|byte| (0..8).rev().map(move |i| (byte >> i) & 1))
		.collect();
	bits.chunks(6)
		.map(|six| {
			let index = six.iter().fold(0, |acc, bit| (acc << 1) | bit) << (6 - six.len());
			char::from(ABC[usize::from(index)])
		})
		.collect()
}

/// OpenRouter's sign-in page. After the user agrees it sends the browser to `callback` with
/// `code` and `state`; `openrouter_key_from_code` turns the code into a key.
#[must_use]
pub fn openrouter_sign_in_url(callback: &str, challenge: &str, state: &str) -> String {
	reqwest::Url::parse_with_params(
		"https://openrouter.ai/auth",
		[
			("callback_url", callback),
			("code_challenge", challenge),
			("code_challenge_method", "S256"),
			("key_label", "Saydo"),
			// Saydo keeps the key in memory only, so each restart signs in again and makes a new
			// key: let old ones lapse. The user can change this on the consent page.
			("expiration", "30-days"),
			("state", state),
		],
	)
	.map(String::from)
	.unwrap_or_default()
}

/// Exchanges an OpenRouter sign-in code for the user's API key.
pub async fn openrouter_key_from_code(code: &str, verifier: &str) -> Result<String, ProviderError> {
	let resp = reqwest::Client::builder()
		.timeout(LIST_TIMEOUT)
		.build()?
		.post("https://openrouter.ai/api/v1/auth/keys")
		.json(&serde_json::json!({
			"code": code,
			"code_verifier": verifier,
			"code_challenge_method": "S256",
		}))
		.send()
		.await?;
	let status = resp.status().as_u16();
	let raw = resp.text().await?;
	if !(200..300).contains(&status) {
		return Err(ProviderError::ApiStatus { status, body: raw });
	}
	serde_json::from_str::<Value>(&raw)?["key"]
		.as_str()
		.filter(|key| !key.is_empty())
		.map(str::to_owned)
		.ok_or_else(|| ProviderError::Decode("OpenRouter sent no key".to_owned()))
}

/// Reads `{ data: [{ id, display_name | name }] }`, dropping OpenAI's non-chat models.
fn parse_model_list(provider: Provider, body: &Value) -> Vec<ListedModel> {
    const NOT_CHAT: [&str; 10] = [
        "embedding",
        "tts",
        "whisper",
        "dall-e",
        "moderation",
        "image",
        "audio",
        "realtime",
        "transcribe",
        "search",
    ];
    // ChatGPT plan models come as `{ models: [{ slug, display_name, visibility }] }`.
    body["data"]
        .as_array()
		.or_else(|| body["models"].as_array())
        .into_iter()
        .flatten()
		.filter(|m| m["visibility"].as_str().is_none_or(|v| v == "list"))
        .filter_map(|m| {
			let id = m["id"].as_str().or_else(|| m["slug"].as_str())?.to_owned();
            if provider == Provider::OpenAi && NOT_CHAT.iter().any(|word| id.contains(word)) {
                return None;
            }
            let label = m["display_name"]
                .as_str()
                .or_else(|| m["name"].as_str())
                .unwrap_or(&id)
                .to_owned();
            Some(ListedModel { id, label })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

	#[test]
	fn pkce_challenge_and_sign_in_url() {
		// RFC 7636 appendix B.
		assert_eq!(
			pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
			"E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
		);
		let url = openrouter_sign_in_url("http://localhost:5123/callback", "abc", "s&1");
		assert!(url.starts_with("https://openrouter.ai/auth?callback_url=http%3A%2F%2Flocalhost%3A5123%2Fcallback&"));
		assert!(url.contains("code_challenge=abc&code_challenge_method=S256&"));
		assert!(url.ends_with("&expiration=30-days&state=s%261"));
	}

	#[test]
	fn chatgpt_plan_models_are_listed_by_slug() {
		let body = json!({"models": [
			{"slug": "gpt-6.1-sol", "display_name": "GPT-6.1 Sol", "visibility": "list"},
			{"slug": "internal", "display_name": "Hidden", "visibility": "hide"},
		]});
		let listed = parse_model_list(Provider::ChatGpt, &body);
		assert_eq!(listed.len(), 1);
		assert_eq!((listed[0].id.as_str(), listed[0].label.as_str()), ("gpt-6.1-sol", "GPT-6.1 Sol"));
	}

    #[test]
    fn pasted_addresses_are_normalised() {
        let n = |s: &str| normalize_base_url(s).unwrap();
        assert_eq!(n("http://127.0.0.1:1234/"), "http://127.0.0.1:1234/v1");
        assert_eq!(n("https://x.ai/v1/chat/completions"), "https://x.ai/v1");
        assert_eq!(
            n("https://api.deepinfra.com/v1/openai/models"),
            "https://api.deepinfra.com/v1/openai"
        );
        assert_eq!(
            n("https://g.example/api/v2beta?x=1"),
            "https://g.example/api/v2beta"
        );
        assert!(normalize_base_url("ftp://x").is_err());
        assert!(normalize_base_url("https://u:p@x.example").is_err());
        assert!(normalize_base_url("localhost:11434").is_err());
    }

    #[test]
    fn keys_stay_off_plain_http_to_public_hosts_and_metadata_is_blocked() {
        assert!(check_endpoint("http://127.0.0.1:11434/v1", true).is_ok());
        assert!(check_endpoint("http://192.168.1.9:8000/v1", true).is_ok());
        assert!(check_endpoint("http://studio.local/v1", true).is_ok());
        assert!(check_endpoint("http://gateway.example/v1", true).is_err());
        assert!(check_endpoint("http://gateway.example/v1", false).is_ok());
        assert!(check_endpoint("http://169.254.169.254/v1", false).is_err());
        assert!(check_endpoint("http://[fe80::1]/v1", false).is_err());
    }

    #[test]
    fn openai_lists_only_chat_models_with_their_names() {
        let body = json!({"data": [
            {"id": "gpt-x"}, {"id": "text-embedding-3"}, {"id": "whisper-1"}
        ]});
        let ids: Vec<String> = parse_model_list(Provider::OpenAi, &body)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["gpt-x"]);
        let named = parse_model_list(
            Provider::Anthropic,
            &json!({"data": [{"id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5"}]}),
        );
        assert_eq!(named[0].label, "Claude Haiku 5.5");
    }
}
