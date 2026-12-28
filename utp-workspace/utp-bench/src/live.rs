use std::env;
use std::time::Instant;

use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tiktoken_rs::CoreBPE;
use utp_core::Role;

use crate::modes::{
    build_b1_json_message, build_b2_json_min_message, build_utp_full_tablet,
    build_utp_no_proc_tablet, build_utp_no_ref_message, extract_targeted_slice,
    generate_synthetic_payload, BenchMode, BenchRow, BenchSummary, JSON_SYSTEM_PROMPT,
    UTP_SYSTEM_PROMPT,
};
use crate::offline::{aggregate_mode_summaries, count_tokens};

#[derive(Debug, Deserialize)]
struct ProxyDispatchResp {
    attempts: u32,
    retries: u32,
    first_pass_valid: bool,
    wall_clock_ms: u64,
    usage: ProxyUsage,
    response_tablet: String,
}

#[derive(Debug, Deserialize, Default)]
struct ProxyUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

#[derive(Debug, Serialize)]
struct OpenAiReq {
    model: String,
    messages: Vec<OpenAiMsg>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct OpenAiMsg {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiResp {
    choices: Vec<OpenAiChoice>,
    #[serde(default)]
    usage: Option<ProxyUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiMsg,
}

pub async fn run_live(
    bpe: &CoreBPE,
    proxy_url: &str,
    token_pool: u32,
    num_tasks: usize,
) -> Result<(Vec<BenchRow>, BenchSummary)> {
    let api_url = env::var("LLM_API_URL").context("LLM_API_URL must be set for --mode live")?;
    let api_key = env::var("LLM_API_KEY").context("LLM_API_KEY must be set for --mode live")?;
    let model = env::var("LLM_MODEL").context("LLM_MODEL must be set for --mode live")?;

    let client = Client::builder().build()?;
    let proxy_base = proxy_url.trim_end_matches('/');

    let mut rows = Vec::new();

    for task_idx in 1..=num_tasks.max(1) {
        let payload_bytes = 2000;
        let payload = generate_synthetic_payload(payload_bytes, task_idx);
        let ref_id = format!("#live{task_idx}");

        // Register reference in utp-proxy
        let reg = client
            .post(format!("{proxy_base}/api/refs"))
            .json(&serde_json::json!({
                "id": ref_id,
                "content": payload,
            }))
            .send()
            .await
            .context("failed to reach utp-proxy /api/refs; is utp-proxy running?")?;
        if !reg.status().is_success() {
            anyhow::bail!("utp-proxy /api/refs failed with HTTP {}", reg.status());
        }

        let mut b1_total_tokens = 0usize;

        for mode in BenchMode::ALL {
            let row = match mode {
                BenchMode::B1JsonInline | BenchMode::B2JsonMin => {
                    let r = run_live_json_baseline(
                        &client,
                        bpe,
                        &api_url,
                        &api_key,
                        &model,
                        mode,
                        task_idx,
                        &payload,
                        token_pool / 4,
                        if mode == BenchMode::B2JsonMin {
                            Some(b1_total_tokens)
                        } else {
                            None
                        },
                    )
                    .await?;
                    if mode == BenchMode::B1JsonInline {
                        b1_total_tokens = r.total_tokens;
                    }
                    r
                }
                BenchMode::UtpFull | BenchMode::UtpNoRef | BenchMode::UtpNoProc => {
                    run_live_utp_via_proxy(
                        &client,
                        bpe,
                        proxy_base,
                        mode,
                        task_idx,
                        &ref_id,
                        &payload,
                        token_pool,
                        b1_total_tokens,
                    )
                    .await?
                }
            };
            rows.push(row);
        }
    }

    let utp_sys_tokens = count_tokens(bpe, UTP_SYSTEM_PROMPT);
    let json_sys_tokens = count_tokens(bpe, JSON_SYSTEM_PROMPT);
    let summary = BenchSummary {
        execution_mode: "live".to_owned(),
        tokenizer: "o200k_base".to_owned(),
        utp_system_prompt_tokens: utp_sys_tokens,
        json_system_prompt_tokens: json_sys_tokens,
        modes: aggregate_mode_summaries(&rows),
        break_even_turns: Vec::new(),
        scaling_verification: Vec::new(),
    };

    Ok((rows, summary))
}

#[allow(clippy::too_many_arguments)]
async fn run_live_json_baseline(
    client: &Client,
    bpe: &CoreBPE,
    api_url: &str,
    api_key: &str,
    model: &str,
    mode: BenchMode,
    task_idx: usize,
    payload: &str,
    max_tokens: u32,
    b1_baseline: Option<usize>,
) -> Result<BenchRow> {
    let started = Instant::now();
    let endpoint = {
        let t = api_url.trim_end_matches('/');
        if t.ends_with("/chat/completions") {
            t.to_owned()
        } else {
            format!("{t}/chat/completions")
        }
    };

    let user_msg = match mode {
        BenchMode::B1JsonInline => build_b1_json_message(task_idx, Role::P, Role::C, payload, &[]),
        _ => build_b2_json_min_message(task_idx, Role::P, Role::C, payload, &[]),
    };

    let req = OpenAiReq {
        model: model.to_owned(),
        messages: vec![
            OpenAiMsg {
                role: "system".to_owned(),
                content: JSON_SYSTEM_PROMPT.to_owned(),
            },
            OpenAiMsg {
                role: "user".to_owned(),
                content: user_msg.clone(),
            },
        ],
        max_tokens: max_tokens.max(256),
        temperature: 0.0,
    };

    let resp = client
        .post(&endpoint)
        .bearer_auth(api_key)
        .json(&req)
        .send()
        .await?;
    let wall_ms = started.elapsed().as_millis() as u64;

    let status_ok = resp.status().is_success();
    let parsed: Option<OpenAiResp> = if status_ok {
        resp.json().await.ok()
    } else {
        None
    };

    let (in_tok, out_tok, valid_json) = if let Some(p) = parsed {
        let content = p
            .choices
            .first()
            .map(|c| c.message.content.clone())
            .unwrap_or_default();
        let is_valid = serde_json::from_str::<serde_json::Value>(content.trim()).is_ok();
        let (it, ot) = match p.usage {
            Some(u) if u.prompt_tokens > 0 => {
                (u.prompt_tokens as usize, u.completion_tokens as usize)
            }
            _ => (
                count_tokens(bpe, JSON_SYSTEM_PROMPT) + count_tokens(bpe, &user_msg),
                count_tokens(bpe, &content),
            ),
        };
        (it, ot, is_valid)
    } else {
        (
            count_tokens(bpe, JSON_SYSTEM_PROMPT) + count_tokens(bpe, &user_msg),
            0,
            false,
        )
    };

    let total_tokens = in_tok + out_tok;
    let compression = match b1_baseline {
        Some(b1) if b1 > 0 => {
            ((1.0 - (total_tokens as f64 / b1 as f64)) * 100.0 * 100.0).round() / 100.0
        }
        _ => 0.0,
    };

    Ok(BenchRow {
        mode: mode.as_str().to_owned(),
        task_id: format!("live_task_{task_idx:02}"),
        n_steps: 1,
        payload_bytes: payload.len(),
        total_input_tokens: in_tok,
        total_output_tokens: out_tok,
        total_tokens,
        compression_vs_b1_pct: compression,
        parse_latency_us: 0.0,
        wall_clock_ms: wall_ms,
        first_pass_valid_rate: if valid_json { 1.0 } else { 0.0 },
        retry_count: 0,
        pass_at_1: if valid_json { 1.0 } else { 0.0 },
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_live_utp_via_proxy(
    client: &Client,
    bpe: &CoreBPE,
    proxy_base: &str,
    mode: BenchMode,
    task_idx: usize,
    ref_id: &str,
    payload: &str,
    token_pool: u32,
    b1_baseline: usize,
) -> Result<BenchRow> {
    let (start_line, end_line, _) = extract_targeted_slice(payload, task_idx);
    let tablet = match mode {
        BenchMode::UtpFull => build_utp_full_tablet(
            task_idx,
            Role::P,
            Role::C,
            ref_id,
            start_line,
            end_line,
            None,
        ),
        BenchMode::UtpNoProc => build_utp_no_proc_tablet(
            task_idx,
            Role::P,
            Role::C,
            ref_id,
            start_line,
            end_line,
            None,
        ),
        _ => {
            // For UTP_NO_REF in live mode, register full ref without line slice
            let msg = build_utp_no_ref_message(task_idx, Role::P, Role::C, payload, &[], None);
            msg.split("\n--- INLINE_PAYLOAD ---")
                .next()
                .unwrap_or(&msg)
                .replace("R: NONE", &format!("R: {ref_id}"))
        }
    };

    let started = Instant::now();
    let resp = client
        .post(format!("{proxy_base}/api/dispatch"))
        .json(&serde_json::json!({
            "tablet": tablet,
            "token_pool": token_pool,
        }))
        .send()
        .await
        .context("failed to reach utp-proxy /api/dispatch")?;

    let wall_ms = started.elapsed().as_millis() as u64;
    if resp.status().is_success() {
        let data: ProxyDispatchResp = resp.json().await?;
        let in_tok = if data.usage.prompt_tokens > 0 {
            data.usage.prompt_tokens as usize
        } else {
            count_tokens(bpe, UTP_SYSTEM_PROMPT) + count_tokens(bpe, &tablet)
        };
        let out_tok = if data.usage.completion_tokens > 0 {
            data.usage.completion_tokens as usize
        } else {
            count_tokens(bpe, &data.response_tablet)
        };
        let total_tokens = in_tok + out_tok;
        let compression = if b1_baseline > 0 {
            ((1.0 - (total_tokens as f64 / b1_baseline as f64)) * 100.0 * 100.0).round() / 100.0
        } else {
            0.0
        };
        Ok(BenchRow {
            mode: mode.as_str().to_owned(),
            task_id: format!("live_task_{task_idx:02}"),
            n_steps: 1,
            payload_bytes: payload.len(),
            total_input_tokens: in_tok,
            total_output_tokens: out_tok,
            total_tokens,
            compression_vs_b1_pct: compression,
            parse_latency_us: 0.0,
            wall_clock_ms: data.wall_clock_ms.max(wall_ms),
            first_pass_valid_rate: if data.first_pass_valid { 1.0 } else { 0.0 },
            retry_count: data.retries,
            pass_at_1: if data.attempts >= 1 { 1.0 } else { 0.0 },
        })
    } else {
        Ok(BenchRow {
            mode: mode.as_str().to_owned(),
            task_id: format!("live_task_{task_idx:02}"),
            n_steps: 1,
            payload_bytes: payload.len(),
            total_input_tokens: count_tokens(bpe, UTP_SYSTEM_PROMPT) + count_tokens(bpe, &tablet),
            total_output_tokens: 0,
            total_tokens: count_tokens(bpe, UTP_SYSTEM_PROMPT) + count_tokens(bpe, &tablet),
            compression_vs_b1_pct: 0.0,
            parse_latency_us: 0.0,
            wall_clock_ms: wall_ms,
            first_pass_valid_rate: 0.0,
            retry_count: 2,
            pass_at_1: 0.0,
        })
    }
}
