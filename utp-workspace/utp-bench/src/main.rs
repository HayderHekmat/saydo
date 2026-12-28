#![forbid(unsafe_code)]

mod live;
mod modes;
mod offline;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Parser, ValueEnum};
use tiktoken_rs::o200k_base;

use crate::modes::{BenchRow, BenchSummary};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExecutionMode {
    Offline,
    Live,
}

#[derive(Debug, Parser)]
#[command(
    name = "utp-bench",
    version,
    about = "Reproducible offline and live benchmark runner for UTP v0.1 baselines & ablations"
)]
struct Cli {
    /// Execution mode: deterministic offline simulator or live LLM benchmark via utp-proxy.
    #[arg(long, value_enum, default_value_t = ExecutionMode::Offline)]
    mode: ExecutionMode,

    /// Output directory for bench_results.csv and bench_summary.json.
    #[arg(long, default_value = ".")]
    output_dir: PathBuf,

    /// Base URL of running utp-proxy (used in --mode live).
    #[arg(long, default_value = "http://127.0.0.1:8060")]
    proxy_url: String,

    /// Session token pool for Base-60 quota enforcement (used in --mode live).
    #[arg(long, default_value_t = 12_000)]
    token_pool: u32,

    /// Number of multi-agent tasks to run (used in --mode live).
    #[arg(long, default_value_t = 3)]
    tasks: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let bpe = o200k_base()?;

    let (rows, summary) = match cli.mode {
        ExecutionMode::Offline => offline::run_offline(&bpe)?,
        ExecutionMode::Live => {
            live::run_live(&bpe, &cli.proxy_url, cli.token_pool, cli.tasks).await?
        }
    };

    fs::create_dir_all(&cli.output_dir)?;
    let csv_path = cli.output_dir.join("bench_results.csv");
    let json_path = cli.output_dir.join("bench_summary.json");

    write_csv(&csv_path, &rows)?;
    write_json(&json_path, &summary)?;

    print_report(&summary);
    println!("\nArtifacts written:");
    println!("  CSV : {}", csv_path.display());
    println!("  JSON: {}", json_path.display());

    Ok(())
}

fn write_csv(path: &Path, rows: &[BenchRow]) -> Result<()> {
    let mut wtr = csv::Writer::from_path(path)?;
    for row in rows {
        wtr.serialize(row)?;
    }
    wtr.flush()?;
    Ok(())
}

fn write_json(path: &Path, summary: &BenchSummary) -> Result<()> {
    let pretty = serde_json::to_string_pretty(summary)?;
    fs::write(path, pretty)?;
    Ok(())
}

fn print_report(summary: &BenchSummary) {
    println!(
        "\n=== UTP v0.1 Benchmark Report (mode: {}, tokenizer: {}) ===",
        summary.execution_mode, summary.tokenizer
    );
    println!(
        "System Prompt Tokens: UTP = {} tok | JSON = {} tok\n",
        summary.utp_system_prompt_tokens, summary.json_system_prompt_tokens
    );

    println!(
        "| {:<15} | {:>4} | {:>11} | {:>11} | {:>11} | {:>10} | {:>10} | {:>8} | {:>7} |",
        "Mode",
        "Runs",
        "Avg In Tok",
        "Avg Out Tok",
        "Avg Tot Tok",
        "vs B1 (%)",
        "Parse (us)",
        "FPV (%)",
        "Pass@1"
    );
    println!(
        "|{:-<17}|{:-<6}|{:-<13}|{:-<13}|{:-<13}|{:-<12}|{:-<12}|{:-<10}|{:-<9}|",
        "", "", "", "", "", "", "", "", ""
    );

    for m in &summary.modes {
        println!(
            "| {:<15} | {:>4} | {:>11.1} | {:>11.1} | {:>11.1} | {:>9.2}% | {:>10.2} | {:>7.1}% | {:>6.1}% |",
            m.mode,
            m.runs,
            m.avg_input_tokens,
            m.avg_output_tokens,
            m.avg_total_tokens,
            m.compression_vs_b1_pct,
            m.avg_parse_latency_us,
            m.first_pass_valid_rate,
            m.pass_at_1
        );
    }

    if !summary.break_even_turns.is_empty() {
        println!(
            "\n--- System Prompt Amortization Break-Even Turn (UTP_FULL vs B1_JSON_INLINE) ---"
        );
        println!(
            "| {:>13} | {:>18} | {:>16} |",
            "Payload (B)", "Sys Overhead (tok)", "Break-Even Turn"
        );
        println!("|{:-<15}|{:-<20}|{:-<18}|", "", "", "");
        for b in &summary.break_even_turns {
            let turn_str = b
                .break_even_turn
                .map_or_else(|| ">20".to_owned(), |t| format!("Turn {t}"));
            println!(
                "| {:>13} | {:>+18} | {:>16} |",
                b.payload_bytes, b.system_prompt_overhead_tokens, turn_str
            );
        }
    }

    if !summary.scaling_verification.is_empty() {
        println!("\n--- Theorem 1 Scaling Verification: O(N^2 P) vs O(N * alpha * P) ---");
        println!(
            "| {:>11} | {:>5} | {:>14} | {:>14} | {:>10} | {:>12} |",
            "Payload (B)", "Steps", "B1_JSON (tok)", "UTP_FULL (tok)", "B1/UTP x", "Saved (%)"
        );
        println!(
            "|{:-<13}|{:-<7}|{:-<16}|{:-<16}|{:-<12}|{:-<14}|",
            "", "", "", "", "", ""
        );
        for s in &summary.scaling_verification {
            println!(
                "| {:>11} | {:>5} | {:>14} | {:>14} | {:>9.2}x | {:>11.2}% |",
                s.payload_bytes,
                s.n_steps,
                s.b1_total_tokens,
                s.utp_full_total_tokens,
                s.ratio_b1_to_utp,
                s.compression_pct
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_simulator_verifies_compression_and_scaling() {
        let bpe = o200k_base().expect("o200k_base");
        let (rows, summary) = offline::run_offline(&bpe).expect("offline run");
        // 5 modes * 4 N values * 3 P values = 60 rows
        assert_eq!(rows.len(), 60);
        assert_eq!(summary.modes.len(), 5);

        let utp_full = summary
            .modes
            .iter()
            .find(|m| m.mode == "UTP_FULL")
            .expect("UTP_FULL summary");
        assert!(
            utp_full.compression_vs_b1_pct > 80.0,
            "expected >80% compression for UTP_FULL, got {}%",
            utp_full.compression_vs_b1_pct
        );
    }
}
