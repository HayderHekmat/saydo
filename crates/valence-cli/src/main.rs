#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;
use valence_core::{BudgetLimit, ElementTier, EventKind, EventLedger, TaskSpec, TokenUsage};
use valence_gemini::{
    Gemini4Adapter, GeminiApiMode, MockScriptedAdapter, ModelAdapter, ModelResponse, PrefixFrame,
    ToolCall,
};
use valence_orchestrator::{
    CronExpr, HeartbeatScheduler, HeartbeatTask, Orchestrator, OrchestratorConfig,
    build_antigravity_sidecar,
};
use valence_sentinel::{CapabilityGrant, Sentinel};
use valence_tools::{MemoryTool, SkillTool, ToolRegistry};

const DEFAULT_CONSTITUTION: &str = "\
You are Valence, a capability-jailed Gemini 4 agent operating inside an isolated Cell.
Never attempt to read or exfiltrate secrets; reference {{SECRET:<handle>}} surrogates strictly at authorized tool boundaries.
Prefer unified action-dispatch tools (`fs`, `shell`, `memory`, `skill`) and concise verified results.";

#[derive(Debug, Parser)]
#[command(
    name = "valence",
    version,
    about = "Native Rust Gemini 4 agent harness, UI control plane, and Tri-Element Orchestrator"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Launch the interactive Valence Web UI (default when no subcommand is passed).
    Ui {
        /// Host interface to bind.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// TCP port to listen on.
        #[arg(long, default_value_t = 8787)]
        port: u16,
        /// Initial Cell directory (created automatically if missing).
        #[arg(long, default_value = "./valence-cell")]
        dir: PathBuf,
        /// Do not automatically open the system browser on startup.
        #[arg(long)]
        no_open: bool,
    },
    /// Initialize a Valence Cell (.valence/, MEMORY.md, USER.md, starter SKILL.md, valence.json).
    Init {
        /// Target directory for the Cell (defaults to current directory).
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Execute a task through the Tri-Element Orchestrator.
    Run {
        /// Task prompt to execute.
        prompt: String,
        /// Cell directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// Starting Element Tier override.
        #[arg(long, value_enum, default_value_t = TierArg::Auto)]
        tier: TierArg,
        /// Hard USD budget limit.
        #[arg(long, default_value_t = 1.0)]
        budget_usd: f64,
        /// Use deterministic offline simulation instead of live Gemini 4 API calls.
        #[arg(long)]
        simulate: bool,
        /// Gemini 4 API endpoint mode.
        #[arg(long, value_enum, default_value_t = ApiArg::Interactions)]
        api: ApiArg,
    },
    /// Fork parallel Hydrogen workers sharing an identical pinned prefix fingerprint.
    Fork {
        /// Prompts for each concurrent worker.
        #[arg(required = true)]
        prompts: Vec<String>,
        /// Cell directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// Hard USD budget limit.
        #[arg(long, default_value_t = 1.0)]
        budget_usd: f64,
        /// Use deterministic offline simulation instead of live Gemini 4 API calls.
        #[arg(long)]
        simulate: bool,
        /// Gemini 4 API endpoint mode.
        #[arg(long, value_enum, default_value_t = ApiArg::Interactions)]
        api: ApiArg,
    },
    /// Inspect, verify, or export the SHA-256 hash-chained EventLedger.
    Ledger {
        #[command(subcommand)]
        action: LedgerAction,
    },
    /// Run offline episodic Dreaming consolidation (promotes facts, drafts quarantined skills).
    Dream {
        /// Cell directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Run a zero-idle Heartbeat tick or export a least-privilege Antigravity sidecar blueprint.
    Heartbeat {
        /// Cell directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// Run one schedule evaluation tick right now (simulated offline if --simulate).
        #[arg(long)]
        once: bool,
        /// Use simulated adapter when executing due heartbeat tasks.
        #[arg(long)]
        simulate: bool,
        /// Export an Antigravity /automation sidecar JSON blueprint to stdout (never auto-enabled).
        #[arg(long)]
        export_sidecar: Option<String>,
        /// IANA timezone for exported sidecar (e.g., Europe/Berlin).
        #[arg(long, default_value = "UTC")]
        tz: String,
        /// 5-field cron expression for heartbeat/sidecar export.
        #[arg(long, default_value = "0 9 * * *")]
        cron: String,
        /// Prompt for heartbeat/sidecar export.
        #[arg(
            long,
            default_value = "Verify Valence ledger integrity and consolidate episodic memory."
        )]
        prompt: String,
    },
    /// Show Cell health, ledger status, skills count, and memory summary.
    Status {
        /// Cell directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum LedgerAction {
    /// Verify SHA-256 hash-chain integrity across all recorded ledger entries.
    Verify {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Print recorded ledger entries.
    Show {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Export verified task trajectories to ShareGPT JSONL format.
    ExportSharegpt {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "trajectory.jsonl")]
        out: PathBuf,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TierArg {
    Auto,
    Hydrogen,
    Carbon,
    Neon,
}

impl TierArg {
    const fn to_option(self) -> Option<ElementTier> {
        match self {
            Self::Auto => None,
            Self::Hydrogen => Some(ElementTier::Hydrogen),
            Self::Carbon => Some(ElementTier::Carbon),
            Self::Neon => Some(ElementTier::Neon),
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ApiArg {
    Interactions,
    GenerateContent,
}

impl From<ApiArg> for GeminiApiMode {
    fn from(value: ApiArg) -> Self {
        match value {
            ApiArg::Interactions => Self::Interactions,
            ApiArg::GenerateContent => Self::GenerateContent,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CellConfig {
    exec_allowlist: Vec<String>,
    default_budget_usd: f64,
}

impl Default for CellConfig {
    fn default() -> Self {
        Self {
            exec_allowlist: vec!["cargo --version".to_owned(), "git status".to_owned()],
            default_budget_usd: 1.0,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        None => cmd_ui("127.0.0.1", 8787, PathBuf::from("./valence-cell"), false).await,
        Some(Commands::Ui {
            host,
            port,
            dir,
            no_open,
        }) => cmd_ui(&host, port, dir, no_open).await,
        Some(Commands::Init { dir }) => cmd_init(&dir),
        Some(Commands::Run {
            prompt,
            dir,
            tier,
            budget_usd,
            simulate,
            api,
        }) => cmd_run(&dir, &prompt, tier, budget_usd, simulate, api.into()).await,
        Some(Commands::Fork {
            prompts,
            dir,
            budget_usd,
            simulate,
            api,
        }) => cmd_fork(&dir, prompts, budget_usd, simulate, api.into()).await,
        Some(Commands::Ledger { action }) => cmd_ledger(action),
        Some(Commands::Dream { dir }) => cmd_dream(&dir),
        Some(Commands::Heartbeat {
            dir,
            once,
            simulate,
            export_sidecar,
            tz,
            cron,
            prompt,
        }) => cmd_heartbeat(&dir, once, simulate, export_sidecar, &tz, &cron, &prompt).await,
        Some(Commands::Status { dir }) => cmd_status(&dir),
    }
}

async fn cmd_ui(host: &str, port: u16, dir: PathBuf, no_open: bool) -> Result<()> {
    valence_ui::ensure_cell_initialized(&dir)?;
    let url = format!("http://{host}:{port}");
    println!("Valence UI running at {url}");
    println!("Active Cell          : {}", dir.display());
    println!("Press Ctrl+C to stop.");

    if !no_open {
        open_browser(&url);
    }

    valence_ui::serve(host, port, dir).await?;
    Ok(())
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn cmd_init(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let valence_dir = dir.join(".valence");
    let skills_dir = dir.join("skills").join("gemini-4-cache");
    fs::create_dir_all(&valence_dir)?;
    fs::create_dir_all(&skills_dir)?;

    let memory_path = valence_dir.join("MEMORY.md");
    if !memory_path.exists() {
        fs::write(
            &memory_path,
            "# Valence Cell Memory\n- Pin PrefixFrame deterministically before spawning workers.\n",
        )?;
    }

    let user_path = valence_dir.join("USER.md");
    if !user_path.exists() {
        fs::write(
            &user_path,
            "# User Preferences\n- Language: Rust 2024 (#![forbid(unsafe_code)])\n- Prefer concise verified summaries.\n",
        )?;
    }

    let starter_skill = skills_dir.join("SKILL.md");
    if !starter_skill.exists() {
        fs::write(
            &starter_skill,
            "---\nname: gemini-4-cache\ndescription: Keep PrefixFrame sorted and append SystemSteering in the tail to retain Gemini 4 95% prefix caching.\n---\n\n# Gemini 4 Cache Hygiene\n\n1. Never inject timestamps into PrefixFrame.\n2. Place volatile telemetry in VolatileSuffix.\n",
        )?;
    }

    let cfg_path = dir.join("valence.json");
    if !cfg_path.exists() {
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&CellConfig::default())?,
        )?;
    }

    let _ledger = EventLedger::open(valence_dir.join("ledger.jsonl"))?;
    println!("Initialized Valence Cell at {}", dir.display());
    Ok(())
}

async fn cmd_run(
    dir: &Path,
    prompt: &str,
    tier: TierArg,
    budget_usd: f64,
    simulate: bool,
    api_mode: GeminiApiMode,
) -> Result<()> {
    let mut task = TaskSpec::new(format!("task-{}", Uuid::new_v4()), prompt);
    task.initial_tier = tier.to_option();

    if simulate {
        let adapter = Arc::new(build_simulated_run_adapter(prompt));
        let mut orch = build_orchestrator(dir, adapter, budget_usd)?;
        let outcome = orch.run_task(&task).await?;
        print_outcome(&outcome, true);
        return Ok(());
    }

    let adapter = Arc::new(Gemini4Adapter::from_env(api_mode)?);
    let mut orch = build_orchestrator(dir, adapter, budget_usd)?;
    let outcome = orch.run_task(&task).await?;
    print_outcome(&outcome, false);
    Ok(())
}

async fn cmd_fork(
    dir: &Path,
    prompts: Vec<String>,
    budget_usd: f64,
    simulate: bool,
    api_mode: GeminiApiMode,
) -> Result<()> {
    let subtasks: Vec<TaskSpec> = prompts
        .iter()
        .enumerate()
        .map(|(i, p)| TaskSpec::new(format!("sub-{}", i + 1), p.clone()))
        .collect();

    if simulate {
        let responses: Vec<ModelResponse> = prompts
            .iter()
            .enumerate()
            .map(|(i, p)| ModelResponse {
                text: format!("[simulated worker-{}] Completed slice: {p}", i + 1),
                tool_calls: Vec::new(),
                usage: TokenUsage {
                    input_tokens: 4_500,
                    cached_input_tokens: 4_250,
                    output_tokens: 90,
                    thinking_tokens: 0,
                },
                model_id: ElementTier::Hydrogen.model_id().to_owned(),
            })
            .collect();
        let adapter = Arc::new(MockScriptedAdapter::new(responses));
        let mut orch = build_orchestrator(dir, adapter, budget_usd)?;
        let report = orch.fork_workers("fork-root", subtasks).await?;
        print_fork_report(&report, true);
        return Ok(());
    }

    let adapter = Arc::new(Gemini4Adapter::from_env(api_mode)?);
    let mut orch = build_orchestrator(dir, adapter, budget_usd)?;
    let report = orch.fork_workers("fork-root", subtasks).await?;
    print_fork_report(&report, false);
    Ok(())
}

fn cmd_ledger(action: LedgerAction) -> Result<()> {
    match action {
        LedgerAction::Verify { dir } => {
            let ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
            let count = ledger.verify_chain()?;
            println!("Ledger OK: {count} hash-chained entries verified.");
        }
        LedgerAction::Show { dir } => {
            let ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
            for entry in ledger.entries() {
                println!(
                    "#{:<3} {} [{:?}] actor={} hash={}..",
                    entry.seq,
                    entry.timestamp.to_rfc3339(),
                    entry.kind,
                    entry.actor,
                    &entry.hash[..12.min(entry.hash.len())]
                );
            }
        }
        LedgerAction::ExportSharegpt { dir, out } => {
            let ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
            let count = ledger.export_sharegpt(&out)?;
            println!(
                "Exported {count} ShareGPT trajectories to {}",
                out.display()
            );
        }
    }
    Ok(())
}

fn cmd_dream(dir: &Path) -> Result<()> {
    let mem = MemoryTool::new(dir);
    let report = mem.dream()?;
    let mut ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
    ledger.append(
        "dream-cycle",
        ledger.last_seq(),
        EventKind::MemoryConsolidated,
        serde_json::to_value(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn cmd_heartbeat(
    dir: &Path,
    once: bool,
    simulate: bool,
    export_sidecar: Option<String>,
    tz: &str,
    cron: &str,
    prompt: &str,
) -> Result<()> {
    // Validate cron syntax eagerly in all modes.
    let parsed_cron = CronExpr::parse(cron)?;

    if let Some(display_name) = export_sidecar {
        let bp = build_antigravity_sidecar(
            display_name,
            tz,
            parsed_cron.as_str(),
            prompt,
            vec![
                "command(valence ledger verify)".to_owned(),
                "command(valence dream)".to_owned(),
            ],
        );
        println!("{}", serde_json::to_string_pretty(&bp)?);
        return Ok(());
    }

    if !once {
        bail!("pass --once to evaluate a heartbeat tick or --export-sidecar <name> to export JSON");
    }

    let mut scheduler = HeartbeatScheduler::new();
    scheduler.add_task(HeartbeatTask {
        id: "cell-check".to_owned(),
        name: "Cell Check".to_owned(),
        cron: parsed_cron,
        prompt: prompt.to_owned(),
        last_run_minute: None,
    });

    let now = Utc::now();
    if simulate {
        let adapter = Arc::new(MockScriptedAdapter::new(vec![ModelResponse {
            text: "Heartbeat check complete.".to_owned(),
            tool_calls: Vec::new(),
            usage: TokenUsage {
                input_tokens: 4_300,
                cached_input_tokens: 4_100,
                output_tokens: 30,
                thinking_tokens: 0,
            },
            model_id: ElementTier::Hydrogen.model_id().to_owned(),
        }]));
        let mut orch = build_orchestrator(dir, adapter, 0.25)?;
        let report = scheduler.tick(now, &mut orch).await?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    let adapter = Arc::new(Gemini4Adapter::from_env(GeminiApiMode::Interactions)?);
    let mut orch = build_orchestrator(dir, adapter, 0.25)?;
    let report = scheduler.tick(now, &mut orch).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn cmd_status(dir: &Path) -> Result<()> {
    let ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
    let verified_count = ledger.verify_chain()?;
    let skills = SkillTool::new(dir).discover()?;
    let active_skills = skills.iter().filter(|s| !s.quarantined).count();
    let draft_skills = skills.iter().filter(|s| s.quarantined).count();
    let memory_hits = MemoryTool::new(dir).recall("")?;

    println!("Valence Cell Status ({})", dir.display());
    println!("  Ledger entries : {verified_count} (SHA-256 chain verified)");
    println!("  Skills         : {active_skills} active, {draft_skills} quarantined drafts");
    println!("  Memory items   : {}", memory_hits.len());
    Ok(())
}

fn build_orchestrator<A: ModelAdapter + 'static>(
    dir: &Path,
    adapter: Arc<A>,
    budget_usd: f64,
) -> Result<Orchestrator<A>> {
    if !dir.join(".valence").exists() {
        cmd_init(dir)?;
    }

    let cfg_path = dir.join("valence.json");
    let cell_cfg: CellConfig = if cfg_path.exists() {
        let raw = fs::read_to_string(&cfg_path)?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        CellConfig::default()
    };

    let mut sentinel = Sentinel::for_workspace(dir)?;
    for prefix in cell_cfg.exec_allowlist {
        sentinel.grant(CapabilityGrant::ExecPrefix { prefix });
    }

    let tools = ToolRegistry::with_standard_tools(dir);
    let skills = SkillTool::new(dir).discover()?;
    let skills_digest: Vec<(String, String)> = skills
        .into_iter()
        .filter(|s| !s.quarantined)
        .map(|s| (s.name, s.description))
        .collect();

    let frame = PrefixFrame::new(DEFAULT_CONSTITUTION, skills_digest, tools.compact_catalog());
    let ledger = EventLedger::open(dir.join(".valence").join("ledger.jsonl"))?;
    let config = OrchestratorConfig {
        budget_limit: BudgetLimit {
            max_usd: budget_usd,
            max_total_tokens: 2_000_000,
        },
        ..Default::default()
    };

    Ok(Orchestrator::new(
        adapter, sentinel, tools, frame, ledger, config,
    ))
}

fn build_simulated_run_adapter(prompt: &str) -> MockScriptedAdapter {
    MockScriptedAdapter::new(vec![
        ModelResponse {
            text: "Listing workspace files via jailed `fs` tool.".to_owned(),
            tool_calls: vec![ToolCall {
                id: "sim_1".to_owned(),
                name: "fs".to_owned(),
                arguments: json!({"action": "list", "path": "."}),
            }],
            usage: TokenUsage {
                input_tokens: 4_400,
                cached_input_tokens: 0,
                output_tokens: 45,
                thinking_tokens: 0,
            },
            model_id: ElementTier::Hydrogen.model_id().to_owned(),
        },
        ModelResponse {
            text: "Recording concise episodic note via `memory` tool.".to_owned(),
            tool_calls: vec![ToolCall {
                id: "sim_2".to_owned(),
                name: "memory".to_owned(),
                arguments: json!({
                    "action": "remember",
                    "topic": "workspace",
                    "fact": format!("Executed Valence run for: {prompt}")
                }),
            }],
            usage: TokenUsage {
                input_tokens: 4_900,
                cached_input_tokens: 4_300,
                output_tokens: 55,
                thinking_tokens: 0,
            },
            model_id: ElementTier::Hydrogen.model_id().to_owned(),
        },
        ModelResponse {
            text: format!(
                "Simulated Valence run complete for `{prompt}`. Workspace inspected and episodic memory updated with pinned prefix cache."
            ),
            tool_calls: Vec::new(),
            usage: TokenUsage {
                input_tokens: 5_200,
                cached_input_tokens: 4_800,
                output_tokens: 80,
                thinking_tokens: 0,
            },
            model_id: ElementTier::Hydrogen.model_id().to_owned(),
        },
    ])
}

fn print_outcome(outcome: &valence_orchestrator::TaskOutcome, simulated: bool) {
    let mode = if simulated { "SIMULATED" } else { "LIVE" };
    let tiers: Vec<&str> = outcome
        .tier_trajectory
        .iter()
        .map(|t| t.model_id())
        .collect();
    println!("=== Valence Run ({mode}) ===");
    println!("Task ID           : {}", outcome.task_id);
    println!("Prefix Fingerprint: {}", &outcome.prefix_fingerprint[..16]);
    println!("Tier Trajectory   : {}", tiers.join(" -> "));
    println!(
        "Cache Hit Ratio   : {:.1}% ({}/{})",
        outcome.total_usage.cache_hit_ratio() * 100.0,
        outcome.total_usage.cached_input_tokens,
        outcome.total_usage.input_tokens
    );
    println!("Estimated Cost    : ${:.6}", outcome.total_cost_usd);
    if let Some(seq) = outcome.last_ledger_seq {
        println!("Ledger Seq        : #{seq}");
    }
    println!("\n{}", outcome.answer);
}

fn print_fork_report(report: &valence_orchestrator::ForkReport, simulated: bool) {
    let mode = if simulated { "SIMULATED" } else { "LIVE" };
    println!("=== Valence Parallel Fork ({mode}) ===");
    println!("Parent Task       : {}", report.parent_task_id);
    println!(
        "Parent Fingerprint: {}",
        &report.parent_prefix_fingerprint[..16]
    );
    println!("Shared KV Verified: {}", report.shared_prefix_verified);
    println!("Workers           : {}", report.worker_outcomes.len());
    println!("Combined Cost     : ${:.6}", report.combined_cost_usd);
    for w in &report.worker_outcomes {
        println!(
            "  - [{}] fp={}.. | {}",
            w.task_id,
            &w.prefix_fingerprint[..12],
            w.answer
        );
    }
}
