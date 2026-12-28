use std::time::Instant;

use anyhow::Result;
use tiktoken_rs::CoreBPE;
use utp_core::{compute_sts360, parse_tablet, GENESIS_STS360};

use crate::modes::{
    build_b1_json_message, build_b2_json_min_message, build_utp_full_tablet,
    build_utp_no_proc_tablet, build_utp_no_ref_message, extract_targeted_slice,
    generate_synthetic_payload, turn_roles, BenchMode, BenchRow, BenchSummary, BreakEvenPoint,
    ModeSummary, ScalingPoint, JSON_SYSTEM_PROMPT, UTP_SYSTEM_PROMPT,
};

pub const OFFLINE_STEP_COUNTS: [usize; 4] = [5, 10, 20, 40];
pub const OFFLINE_PAYLOAD_SIZES: [usize; 3] = [500, 2000, 8000];

pub fn run_offline(bpe: &CoreBPE) -> Result<(Vec<BenchRow>, BenchSummary)> {
    let utp_sys_tokens = count_tokens(bpe, UTP_SYSTEM_PROMPT);
    let json_sys_tokens = count_tokens(bpe, JSON_SYSTEM_PROMPT);

    let mut rows = Vec::new();
    let mut scaling_verification = Vec::new();

    for &payload_bytes in &OFFLINE_PAYLOAD_SIZES {
        let base_payload = generate_synthetic_payload(payload_bytes, payload_bytes);

        for &n_steps in &OFFLINE_STEP_COUNTS {
            // Run B1 first so we have the baseline total_tokens for compression %
            let b1_row = simulate_run(
                bpe,
                BenchMode::B1JsonInline,
                n_steps,
                payload_bytes,
                &base_payload,
                json_sys_tokens,
                None,
            )?;
            let b1_total = b1_row.total_tokens;
            rows.push(b1_row);

            let mut utp_full_total = 0usize;

            for &mode in &BenchMode::ALL[1..] {
                let sys_tokens = match mode {
                    BenchMode::B1JsonInline | BenchMode::B2JsonMin => json_sys_tokens,
                    BenchMode::UtpFull | BenchMode::UtpNoRef | BenchMode::UtpNoProc => {
                        utp_sys_tokens
                    }
                };
                let row = simulate_run(
                    bpe,
                    mode,
                    n_steps,
                    payload_bytes,
                    &base_payload,
                    sys_tokens,
                    Some(b1_total),
                )?;
                if mode == BenchMode::UtpFull {
                    utp_full_total = row.total_tokens;
                }
                rows.push(row);
            }

            let ratio = if utp_full_total > 0 {
                b1_total as f64 / utp_full_total as f64
            } else {
                0.0
            };
            let compression_pct = if b1_total > 0 {
                (1.0 - (utp_full_total as f64 / b1_total as f64)) * 100.0
            } else {
                0.0
            };
            scaling_verification.push(ScalingPoint {
                payload_bytes,
                n_steps,
                b1_total_tokens: b1_total,
                utp_full_total_tokens: utp_full_total,
                ratio_b1_to_utp: round2(ratio),
                compression_pct: round2(compression_pct),
            });
        }
    }

    let break_even_turns = compute_break_even_turns(bpe, utp_sys_tokens, json_sys_tokens);
    let mode_summaries = aggregate_mode_summaries(&rows);

    let summary = BenchSummary {
        execution_mode: "offline".to_owned(),
        tokenizer: "o200k_base".to_owned(),
        utp_system_prompt_tokens: utp_sys_tokens,
        json_system_prompt_tokens: json_sys_tokens,
        modes: mode_summaries,
        break_even_turns,
        scaling_verification,
    };

    Ok((rows, summary))
}

fn simulate_run(
    bpe: &CoreBPE,
    mode: BenchMode,
    n_steps: usize,
    payload_bytes: usize,
    base_payload: &str,
    system_prompt_tokens: usize,
    b1_baseline_total: Option<usize>,
) -> Result<BenchRow> {
    let wall_start = Instant::now();
    let mut total_input_tokens = 0usize;
    let mut total_output_tokens = 0usize;
    let mut parse_ns_total = 0u128;
    let mut parse_count = 0usize;

    let mut history_payloads: Vec<String> = Vec::with_capacity(n_steps);
    let mut prev_seal = GENESIS_STS360.to_owned();
    let mut prev_handle: Option<String> = None;

    for turn in 1..=n_steps {
        let (from, to) = turn_roles(turn - 1);
        let (start_line, end_line, slice_text) = extract_targeted_slice(base_payload, turn);

        match mode {
            BenchMode::B1JsonInline => {
                let msg = build_b1_json_message(turn, from, to, base_payload, &history_payloads);
                let out_msg = build_b1_json_message(turn, to, from, "", &[]);
                total_input_tokens += system_prompt_tokens + count_tokens(bpe, &msg);
                total_output_tokens += count_tokens(bpe, &out_msg);
                history_payloads.push(base_payload.to_owned());
            }
            BenchMode::B2JsonMin => {
                let msg =
                    build_b2_json_min_message(turn, from, to, base_payload, &history_payloads);
                let out_msg = build_b2_json_min_message(turn, to, from, "", &[]);
                total_input_tokens += system_prompt_tokens + count_tokens(bpe, &msg);
                total_output_tokens += count_tokens(bpe, &out_msg);
                history_payloads.push(base_payload.to_owned());
            }
            BenchMode::UtpFull => {
                let tablet_str = build_utp_full_tablet(
                    turn,
                    from,
                    to,
                    "#f1",
                    start_line,
                    end_line,
                    prev_handle.as_deref(),
                );
                let t0 = Instant::now();
                let parsed = parse_tablet(&tablet_str)?;
                let seal = compute_sts360(&parsed.canonical_unsigned(), &prev_seal);
                parse_ns_total += t0.elapsed().as_nanos();
                parse_count += 1;

                let signed = parsed.with_signature(seal.handle_60.clone()).canonical();
                // Input = system prompt + tablet + minimally resolved line slice (O(alpha * P))
                let dispatched_input = format!("{signed}\n--- SLICE ---\n{slice_text}");
                total_input_tokens += system_prompt_tokens + count_tokens(bpe, &dispatched_input);
                // Output = compact response tablet
                total_output_tokens += count_tokens(bpe, &signed);

                prev_seal = seal.seal_360;
                prev_handle = Some(seal.handle_60);
            }
            BenchMode::UtpNoRef => {
                let msg = build_utp_no_ref_message(
                    turn,
                    from,
                    to,
                    base_payload,
                    &history_payloads,
                    prev_handle.as_deref(),
                );
                // Parse the UTP header frame portion
                let frame_only = msg.split("\n--- INLINE_PAYLOAD ---").next().unwrap_or(&msg);
                let t0 = Instant::now();
                let parsed = parse_tablet(frame_only)?;
                let seal = compute_sts360(&parsed.canonical_unsigned(), &prev_seal);
                parse_ns_total += t0.elapsed().as_nanos();
                parse_count += 1;

                let out_tablet = parsed.with_signature(seal.handle_60.clone()).canonical();
                total_input_tokens += system_prompt_tokens + count_tokens(bpe, &msg);
                total_output_tokens += count_tokens(bpe, &out_tablet);

                history_payloads.push(base_payload.to_owned());
                prev_seal = seal.seal_360;
                prev_handle = Some(seal.handle_60);
            }
            BenchMode::UtpNoProc => {
                let tablet_str = build_utp_no_proc_tablet(
                    turn,
                    from,
                    to,
                    "#f1",
                    start_line,
                    end_line,
                    prev_handle.as_deref(),
                );
                let t0 = Instant::now();
                let parsed = parse_tablet(&tablet_str)?;
                let seal = compute_sts360(&parsed.canonical_unsigned(), &prev_seal);
                parse_ns_total += t0.elapsed().as_nanos();
                parse_count += 1;

                let signed = parsed.with_signature(seal.handle_60.clone()).canonical();
                let dispatched_input = format!("{signed}\n--- SLICE ---\n{slice_text}");
                total_input_tokens += system_prompt_tokens + count_tokens(bpe, &dispatched_input);
                total_output_tokens += count_tokens(bpe, &signed);

                prev_seal = seal.seal_360;
                prev_handle = Some(seal.handle_60);
            }
        }
    }

    let total_tokens = total_input_tokens + total_output_tokens;
    let compression_vs_b1_pct = match b1_baseline_total {
        Some(b1) if b1 > 0 => round2((1.0 - (total_tokens as f64 / b1 as f64)) * 100.0),
        _ => 0.0,
    };
    let avg_parse_latency_us = if parse_count > 0 {
        round2((parse_ns_total as f64 / parse_count as f64) / 1_000.0)
    } else {
        0.0
    };

    Ok(BenchRow {
        mode: mode.as_str().to_owned(),
        task_id: format!("offline_N{n_steps}_P{payload_bytes}"),
        n_steps,
        payload_bytes,
        total_input_tokens,
        total_output_tokens,
        total_tokens,
        compression_vs_b1_pct,
        parse_latency_us: avg_parse_latency_us,
        wall_clock_ms: wall_start.elapsed().as_millis() as u64,
        first_pass_valid_rate: 1.0,
        retry_count: 0,
        pass_at_1: 1.0,
    })
}

fn compute_break_even_turns(
    bpe: &CoreBPE,
    utp_sys_tokens: usize,
    json_sys_tokens: usize,
) -> Vec<BreakEvenPoint> {
    let overhead = utp_sys_tokens as isize - json_sys_tokens as isize;
    let mut results = Vec::new();

    for &payload_bytes in &OFFLINE_PAYLOAD_SIZES {
        let base_payload = generate_synthetic_payload(payload_bytes, payload_bytes);
        let mut cum_b1 = 0usize;
        let mut cum_utp = 0usize;
        let mut history = Vec::new();
        let mut prev_seal = GENESIS_STS360.to_owned();
        let mut prev_handle: Option<String> = None;
        let mut break_even = None;

        for turn in 1..=20 {
            let (from, to) = turn_roles(turn - 1);
            let (start_line, end_line, slice_text) = extract_targeted_slice(&base_payload, turn);

            let b1_msg = build_b1_json_message(turn, from, to, &base_payload, &history);
            let b1_out = build_b1_json_message(turn, to, from, "", &[]);
            cum_b1 += json_sys_tokens + count_tokens(bpe, &b1_msg) + count_tokens(bpe, &b1_out);
            history.push(base_payload.clone());

            let utp_raw = build_utp_full_tablet(
                turn,
                from,
                to,
                "#f1",
                start_line,
                end_line,
                prev_handle.as_deref(),
            );
            if let Ok(parsed) = parse_tablet(&utp_raw) {
                let seal = compute_sts360(&parsed.canonical_unsigned(), &prev_seal);
                let signed = parsed.with_signature(seal.handle_60.clone()).canonical();
                let dispatched = format!("{signed}\n--- SLICE ---\n{slice_text}");
                cum_utp +=
                    utp_sys_tokens + count_tokens(bpe, &dispatched) + count_tokens(bpe, &signed);
                prev_seal = seal.seal_360;
                prev_handle = Some(seal.handle_60);
            }

            if cum_utp <= cum_b1 {
                break_even = Some(turn);
                break;
            }
        }

        results.push(BreakEvenPoint {
            payload_bytes,
            system_prompt_overhead_tokens: overhead,
            break_even_turn: break_even,
        });
    }

    results
}

pub fn aggregate_mode_summaries(rows: &[BenchRow]) -> Vec<ModeSummary> {
    let b1_avg_total: f64 = {
        let b1_rows: Vec<&BenchRow> = rows
            .iter()
            .filter(|r| r.mode == BenchMode::B1JsonInline.as_str())
            .collect();
        if b1_rows.is_empty() {
            0.0
        } else {
            b1_rows.iter().map(|r| r.total_tokens as f64).sum::<f64>() / b1_rows.len() as f64
        }
    };

    let mut summaries = Vec::new();
    for mode in BenchMode::ALL {
        let mode_rows: Vec<&BenchRow> = rows.iter().filter(|r| r.mode == mode.as_str()).collect();
        if mode_rows.is_empty() {
            continue;
        }
        let n = mode_rows.len() as f64;
        let avg_in = mode_rows
            .iter()
            .map(|r| r.total_input_tokens as f64)
            .sum::<f64>()
            / n;
        let avg_out = mode_rows
            .iter()
            .map(|r| r.total_output_tokens as f64)
            .sum::<f64>()
            / n;
        let avg_tot = mode_rows.iter().map(|r| r.total_tokens as f64).sum::<f64>() / n;
        let comp = if b1_avg_total > 0.0 {
            round2((1.0 - (avg_tot / b1_avg_total)) * 100.0)
        } else {
            0.0
        };
        let avg_parse = mode_rows.iter().map(|r| r.parse_latency_us).sum::<f64>() / n;
        let avg_wall = mode_rows
            .iter()
            .map(|r| r.wall_clock_ms as f64)
            .sum::<f64>()
            / n;
        let avg_fpv = mode_rows
            .iter()
            .map(|r| r.first_pass_valid_rate)
            .sum::<f64>()
            / n;
        let retries: u32 = mode_rows.iter().map(|r| r.retry_count).sum();
        let avg_pass = mode_rows.iter().map(|r| r.pass_at_1).sum::<f64>() / n;

        summaries.push(ModeSummary {
            mode: mode.as_str().to_owned(),
            runs: mode_rows.len(),
            avg_input_tokens: round2(avg_in),
            avg_output_tokens: round2(avg_out),
            avg_total_tokens: round2(avg_tot),
            compression_vs_b1_pct: comp,
            avg_parse_latency_us: round2(avg_parse),
            avg_wall_clock_ms: round2(avg_wall),
            first_pass_valid_rate: round2(avg_fpv * 100.0),
            total_retries: retries,
            pass_at_1: round2(avg_pass * 100.0),
        });
    }
    summaries
}

pub fn count_tokens(bpe: &CoreBPE, text: &str) -> usize {
    bpe.encode_with_special_tokens(text).len()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
