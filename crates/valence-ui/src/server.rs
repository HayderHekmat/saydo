use crate::error::UiError;
use crate::state::{
    AgentProfile, AppState, CellConfig, ChatMessage, RunHistoryEntry, SecretPublicInfo,
    append_chat_message, build_simulated_agent_adapter, build_simulated_fork_adapter,
    clean_display_path, compute_prefix_frame, load_agents, load_cell_config, load_chat_messages,
    sanitize_identifier, save_agents, save_cell_config,
};
use crate::viz::{VisualizationSnapshot, build_visualization_snapshot};
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{Html, IntoResponse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use uuid::Uuid;
use valence_core::{ElementTier, EventKind, EventLedger, LedgerEntry, TaskSpec};
use valence_gemini::GeminiApiMode;
use valence_orchestrator::{
    AntigravitySidecarBlueprint, CronExpr, ForkReport, HeartbeatReport, HeartbeatScheduler,
    HeartbeatTask, TaskOutcome, build_antigravity_sidecar,
};
use valence_tools::{
    DreamReport, EpisodeRecord, MemoryTool, SkillCapsule, SkillTool, ToolRegistry,
};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const APP_CSS: &str = include_str!("../assets/app.css");
const APP_JS: &str = include_str!("../assets/app.js");

/// Builds the full `axum::Router` for the Valence UI and JSON API.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/assets/app.css", get(serve_css))
        .route("/assets/app.js", get(serve_js))
        .route("/api/state", get(get_state))
        .route("/api/cell/select", post(post_select_cell))
        .route("/api/config", post(post_config))
        .route("/api/secrets", post(post_secret))
        .route("/api/secrets/{handle}", delete(delete_secret))
        .route("/api/agents", get(get_agents).post(post_agent))
        .route("/api/chats/{channel_id}", get(get_chat))
        .route("/api/chats/{channel_id}/send", post(post_chat_send))
        .route("/api/viz", get(get_viz))
        .route("/api/run", post(post_run))
        .route("/api/fork", post(post_fork))
        .route("/api/memory", get(get_memory).post(post_memory))
        .route("/api/dream", post(post_dream))
        .route("/api/skills", get(get_skills))
        .route("/api/skills/draft", post(post_skill_draft))
        .route("/api/skills/promote", post(post_skill_promote))
        .route("/api/ledger", get(get_ledger))
        .route("/api/ledger/export-sharegpt", get(export_ledger_sharegpt))
        .route("/api/heartbeat/sidecar", post(post_sidecar))
        .route("/api/heartbeat/tick", post(post_heartbeat_tick))
        .with_state(state)
}

/// Starts the embedded Valence Web UI server on `host:port`.
pub async fn serve(host: &str, port: u16, initial_cell: PathBuf) -> Result<(), UiError> {
    let state = AppState::initialize(&initial_cell)?;
    let router = build_router(state);
    let addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&addr).await?;
    axum::serve(listener, router).await?;
    Ok(())
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_css() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/css; charset=utf-8"),
        )],
        APP_CSS,
    )
}

async fn serve_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/javascript; charset=utf-8"),
        )],
        APP_JS,
    )
}

#[derive(Debug, Serialize)]
struct StateResponse {
    active_cell: String,
    known_cells: Vec<String>,
    api_key_configured: bool,
    config: CellConfig,
    secrets: Vec<SecretPublicInfo>,
    agents: Vec<AgentProfile>,
    active_skills: usize,
    draft_skills: usize,
    ledger_entries: usize,
    ledger_verified: bool,
    prefix_fingerprint: String,
    recent_runs: Vec<RunHistoryEntry>,
}

async fn build_state_response(state: &AppState) -> Result<StateResponse, UiError> {
    let (active_cell, known_cells, api_key_configured, secrets, recent_runs) =
        state.snapshot_runtime().await;
    let config = load_cell_config(&active_cell)?;
    let agents = load_agents(&active_cell)?;
    let skills = SkillTool::new(&active_cell).discover()?;
    let active_skills = skills.iter().filter(|s| !s.quarantined).count();
    let draft_skills = skills.iter().filter(|s| s.quarantined).count();

    let tools = ToolRegistry::with_standard_tools(&active_cell);
    let frame = compute_prefix_frame(&active_cell, &tools)?;

    let (ledger_entries, ledger_verified) =
        match EventLedger::open(active_cell.join(".valence").join("ledger.jsonl")) {
            Ok(ledger) => {
                let len = ledger.entries().len();
                let ok = ledger.verify_chain().is_ok();
                (len, ok)
            }
            Err(_) => (0, false),
        };

    Ok(StateResponse {
        active_cell: clean_display_path(&active_cell),
        known_cells: known_cells
            .into_iter()
            .map(|p| clean_display_path(&p))
            .collect(),
        api_key_configured,
        config,
        secrets,
        agents,
        active_skills,
        draft_skills,
        ledger_entries,
        ledger_verified,
        prefix_fingerprint: frame.fingerprint,
        recent_runs,
    })
}

async fn get_state(State(state): State<AppState>) -> Result<Json<StateResponse>, UiError> {
    Ok(Json(build_state_response(&state).await?))
}

#[derive(Debug, Deserialize)]
struct SelectCellReq {
    path: String,
}

async fn post_select_cell(
    State(state): State<AppState>,
    Json(req): Json<SelectCellReq>,
) -> Result<Json<StateResponse>, UiError> {
    let trimmed = req.path.trim();
    if trimmed.is_empty() {
        return Err(UiError::BadRequest("cell path cannot be empty".to_owned()));
    }
    state.select_cell(PathBuf::from(trimmed).as_path()).await?;
    Ok(Json(build_state_response(&state).await?))
}

#[derive(Debug, Deserialize)]
struct UpdateConfigReq {
    default_budget_usd: f64,
    exec_allowlist: Vec<String>,
    api_key: Option<String>,
}

async fn post_config(
    State(state): State<AppState>,
    Json(req): Json<UpdateConfigReq>,
) -> Result<Json<StateResponse>, UiError> {
    if !req.default_budget_usd.is_finite() || req.default_budget_usd <= 0.0 {
        return Err(UiError::BadRequest(
            "default_budget_usd must be positive".to_owned(),
        ));
    }
    let clean_allowlist: Vec<String> = req
        .exec_allowlist
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    let cell = state.active_cell().await;
    save_cell_config(
        &cell,
        &CellConfig {
            exec_allowlist: clean_allowlist,
            default_budget_usd: req.default_budget_usd,
        },
    )?;
    state.set_api_key(req.api_key).await;
    Ok(Json(build_state_response(&state).await?))
}

#[derive(Debug, Deserialize)]
struct UpsertSecretReq {
    handle: String,
    value: String,
    allowed_tools: Vec<String>,
    allowed_targets: Vec<String>,
}

async fn post_secret(
    State(state): State<AppState>,
    Json(req): Json<UpsertSecretReq>,
) -> Result<Json<StateResponse>, UiError> {
    state
        .upsert_secret(
            req.handle,
            req.value,
            req.allowed_tools,
            req.allowed_targets,
        )
        .await?;
    Ok(Json(build_state_response(&state).await?))
}

async fn delete_secret(
    State(state): State<AppState>,
    AxumPath(handle): AxumPath<String>,
) -> Result<Json<StateResponse>, UiError> {
    let removed = state.delete_secret(&handle).await;
    if !removed {
        return Err(UiError::NotFound(format!("secret `{handle}` not found")));
    }
    Ok(Json(build_state_response(&state).await?))
}

async fn get_agents(State(state): State<AppState>) -> Result<Json<Vec<AgentProfile>>, UiError> {
    let cell = state.active_cell().await;
    Ok(Json(load_agents(&cell)?))
}

#[derive(Debug, Deserialize)]
struct CreateAgentReq {
    name: String,
    role: String,
    default_tier: Option<ElementTier>,
    system_focus: String,
    budget_usd: Option<f64>,
}

async fn post_agent(
    State(state): State<AppState>,
    Json(req): Json<CreateAgentReq>,
) -> Result<Json<Vec<AgentProfile>>, UiError> {
    let clean_name = req.name.trim();
    if clean_name.is_empty() {
        return Err(UiError::BadRequest("agent name cannot be empty".to_owned()));
    }
    let id = sanitize_identifier(&clean_name.replace(' ', "-"))?;
    if id == "crew" {
        return Err(UiError::BadRequest(
            "`crew` is reserved for the shared multi-agent room".to_owned(),
        ));
    }

    let cell = state.active_cell().await;
    let mut agents = load_agents(&cell)?;
    let profile = AgentProfile {
        id: id.clone(),
        name: clean_name.to_owned(),
        role: req.role.trim().to_owned(),
        default_tier: req.default_tier,
        system_focus: req.system_focus.trim().to_owned(),
        budget_usd: req.budget_usd.unwrap_or(0.75).max(0.05),
    };
    agents.retain(|a| a.id != id);
    agents.push(profile);
    save_agents(&cell, &agents)?;
    Ok(Json(agents))
}

async fn get_chat(
    State(state): State<AppState>,
    AxumPath(channel_id): AxumPath<String>,
) -> Result<Json<Vec<ChatMessage>>, UiError> {
    let cell = state.active_cell().await;
    Ok(Json(load_chat_messages(&cell, &channel_id)?))
}

#[derive(Debug, Deserialize)]
struct ChatSendReq {
    message: String,
    #[serde(default)]
    simulate: bool,
    #[serde(default)]
    api_mode: GeminiApiMode,
    budget_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
struct ChatSendResp {
    messages: Vec<ChatMessage>,
    shared_prefix_verified: Option<bool>,
}

async fn post_chat_send(
    State(state): State<AppState>,
    AxumPath(channel_id): AxumPath<String>,
    Json(req): Json<ChatSendReq>,
) -> Result<Json<ChatSendResp>, UiError> {
    let clean_channel = sanitize_identifier(&channel_id)?;
    let prompt_text = req.message.trim();
    if prompt_text.is_empty() {
        return Err(UiError::BadRequest("message cannot be empty".to_owned()));
    }

    let cell = state.active_cell().await;
    let agents = load_agents(&cell)?;
    let user_msg = ChatMessage {
        id: Uuid::new_v4().to_string(),
        channel_id: clean_channel.clone(),
        sender_kind: "user".to_owned(),
        sender_name: "You".to_owned(),
        text: prompt_text.to_owned(),
        timestamp: Utc::now(),
        tier_trajectory: Vec::new(),
        prefix_fingerprint: None,
        cache_hit_ratio: None,
        cost_usd: None,
        tool_events: Vec::new(),
    };
    append_chat_message(&cell, &user_msg)?;

    if clean_channel == "crew" {
        let targets = resolve_crew_mentions(prompt_text, &agents);
        let subtasks: Vec<TaskSpec> = targets
            .iter()
            .map(|agent| {
                let mut spec = TaskSpec::new(
                    format!("crew-{}-{}", agent.id, Uuid::new_v4()),
                    format!(
                        "[Agent Role: {} ({})]\n{}\n\nShared room request: {}",
                        agent.name, agent.role, agent.system_focus, prompt_text
                    ),
                );
                spec.initial_tier = agent.default_tier;
                spec
            })
            .collect();

        let report = if req.simulate {
            let items: Vec<(String, ElementTier, String)> = targets
                .iter()
                .map(|a| {
                    (
                        a.name.clone(),
                        a.default_tier.unwrap_or(ElementTier::Hydrogen),
                        prompt_text.to_owned(),
                    )
                })
                .collect();
            let adapter = Arc::new(build_simulated_fork_adapter(&items));
            let (_, mut orch) = state
                .build_orchestrator("coordinator", adapter, req.budget_usd)
                .await?;
            orch.fork_workers("crew-dispatch", subtasks).await?
        } else {
            let adapter = state.live_adapter(req.api_mode).await?;
            let (_, mut orch) = state
                .build_orchestrator("coordinator", adapter, req.budget_usd)
                .await?;
            orch.fork_workers("crew-dispatch", subtasks).await?
        };

        for (idx, outcome) in report.worker_outcomes.iter().enumerate() {
            let agent = targets.get(idx).or_else(|| targets.first());
            let sender_name =
                agent.map_or_else(|| format!("worker-{}", idx + 1), |a| a.name.clone());
            let reply = ChatMessage {
                id: Uuid::new_v4().to_string(),
                channel_id: clean_channel.clone(),
                sender_kind: "agent".to_owned(),
                sender_name,
                text: outcome.answer.clone(),
                timestamp: Utc::now(),
                tier_trajectory: outcome.tier_trajectory.clone(),
                prefix_fingerprint: Some(outcome.prefix_fingerprint.clone()),
                cache_hit_ratio: Some(outcome.total_usage.cache_hit_ratio()),
                cost_usd: Some(outcome.total_cost_usd),
                tool_events: vec![format!(
                    "Shared KV verified: {}",
                    report.shared_prefix_verified
                )],
            };
            append_chat_message(&cell, &reply)?;
        }

        state
            .record_run(RunHistoryEntry {
                id: Uuid::new_v4().to_string(),
                kind: "chat".to_owned(),
                label: format!("#crew ({} agents)", report.worker_outcomes.len()),
                summary: prompt_text.to_owned(),
                tier_trajectory: report
                    .worker_outcomes
                    .iter()
                    .flat_map(|o| o.tier_trajectory.clone())
                    .collect(),
                prefix_fingerprint: report.parent_prefix_fingerprint.clone(),
                shared_prefix_verified: Some(report.shared_prefix_verified),
                cache_hit_ratio: report
                    .worker_outcomes
                    .first()
                    .map_or(0.0, |o| o.total_usage.cache_hit_ratio()),
                cost_usd: report.combined_cost_usd,
                timestamp: Utc::now(),
            })
            .await;

        let messages = load_chat_messages(&cell, &clean_channel)?;
        return Ok(Json(ChatSendResp {
            messages,
            shared_prefix_verified: Some(report.shared_prefix_verified),
        }));
    }

    let agent = agents
        .into_iter()
        .find(|a| a.id == clean_channel)
        .ok_or_else(|| UiError::NotFound(format!("agent `{clean_channel}` not found")))?;

    let mut task = TaskSpec::new(
        format!("chat-{}-{}", agent.id, Uuid::new_v4()),
        format!(
            "[Agent Persona: {} | {}]\n{}\n\nUser message: {}",
            agent.name, agent.role, agent.system_focus, prompt_text
        ),
    );
    task.initial_tier = agent.default_tier;
    let budget = req.budget_usd.or(Some(agent.budget_usd));

    let outcome = if req.simulate {
        let tier = agent.default_tier.unwrap_or(ElementTier::Hydrogen);
        let adapter = Arc::new(build_simulated_agent_adapter(
            &agent.name,
            tier,
            prompt_text,
        ));
        let (_, mut orch) = state
            .build_orchestrator(agent.id.clone(), adapter, budget)
            .await?;
        orch.run_task(&task).await?
    } else {
        let adapter = state.live_adapter(req.api_mode).await?;
        let (_, mut orch) = state
            .build_orchestrator(agent.id.clone(), adapter, budget)
            .await?;
        orch.run_task(&task).await?
    };

    let reply = ChatMessage {
        id: Uuid::new_v4().to_string(),
        channel_id: clean_channel.clone(),
        sender_kind: "agent".to_owned(),
        sender_name: agent.name.clone(),
        text: outcome.answer.clone(),
        timestamp: Utc::now(),
        tier_trajectory: outcome.tier_trajectory.clone(),
        prefix_fingerprint: Some(outcome.prefix_fingerprint.clone()),
        cache_hit_ratio: Some(outcome.total_usage.cache_hit_ratio()),
        cost_usd: Some(outcome.total_cost_usd),
        tool_events: vec![format!("{} model turn(s)", outcome.turns_executed)],
    };
    append_chat_message(&cell, &reply)?;

    state
        .record_run(RunHistoryEntry {
            id: outcome.task_id.clone(),
            kind: "chat".to_owned(),
            label: format!("@{}", agent.name),
            summary: outcome.answer.clone(),
            tier_trajectory: outcome.tier_trajectory.clone(),
            prefix_fingerprint: outcome.prefix_fingerprint.clone(),
            shared_prefix_verified: None,
            cache_hit_ratio: outcome.total_usage.cache_hit_ratio(),
            cost_usd: outcome.total_cost_usd,
            timestamp: Utc::now(),
        })
        .await;

    let messages = load_chat_messages(&cell, &clean_channel)?;
    Ok(Json(ChatSendResp {
        messages,
        shared_prefix_verified: None,
    }))
}

fn resolve_crew_mentions(prompt: &str, agents: &[AgentProfile]) -> Vec<AgentProfile> {
    let lower = prompt.to_ascii_lowercase();
    let mut matched: Vec<AgentProfile> = agents
        .iter()
        .filter(|a| {
            lower.contains(&format!("@{}", a.id))
                || lower.contains(&format!("@{}", a.name.to_ascii_lowercase()))
        })
        .cloned()
        .collect();

    if matched.is_empty() {
        for fallback_id in ["researcher", "verifier"] {
            if let Some(found) = agents.iter().find(|a| a.id == fallback_id) {
                matched.push(found.clone());
            }
        }
    }
    if matched.is_empty()
        && let Some(first) = agents.first()
    {
        matched.push(first.clone());
    }
    matched
}

async fn get_viz(State(state): State<AppState>) -> Result<Json<VisualizationSnapshot>, UiError> {
    let cell = state.active_cell().await;
    let agents = load_agents(&cell)?;
    let tools = ToolRegistry::with_standard_tools(&cell);
    let frame = compute_prefix_frame(&cell, &tools)?;
    Ok(Json(build_visualization_snapshot(
        &cell,
        &agents,
        frame.fingerprint,
    )?))
}

#[derive(Debug, Deserialize)]
struct RunReq {
    prompt: String,
    tier: Option<ElementTier>,
    budget_usd: Option<f64>,
    #[serde(default)]
    simulate: bool,
    #[serde(default)]
    api_mode: GeminiApiMode,
}

async fn post_run(
    State(state): State<AppState>,
    Json(req): Json<RunReq>,
) -> Result<Json<TaskOutcome>, UiError> {
    let prompt = req.prompt.trim();
    if prompt.is_empty() {
        return Err(UiError::BadRequest("prompt cannot be empty".to_owned()));
    }

    let mut task = TaskSpec::new(format!("run-{}", Uuid::new_v4()), prompt);
    task.initial_tier = req.tier;

    let outcome = if req.simulate {
        let tier = req.tier.unwrap_or(ElementTier::Hydrogen);
        let adapter = Arc::new(build_simulated_agent_adapter("Coordinator", tier, prompt));
        let (_, mut orch) = state
            .build_orchestrator("coordinator", adapter, req.budget_usd)
            .await?;
        orch.run_task(&task).await?
    } else {
        let adapter = state.live_adapter(req.api_mode).await?;
        let (_, mut orch) = state
            .build_orchestrator("coordinator", adapter, req.budget_usd)
            .await?;
        orch.run_task(&task).await?
    };

    state
        .record_run(RunHistoryEntry {
            id: outcome.task_id.clone(),
            kind: "run".to_owned(),
            label: "Single Run".to_owned(),
            summary: outcome.answer.clone(),
            tier_trajectory: outcome.tier_trajectory.clone(),
            prefix_fingerprint: outcome.prefix_fingerprint.clone(),
            shared_prefix_verified: None,
            cache_hit_ratio: outcome.total_usage.cache_hit_ratio(),
            cost_usd: outcome.total_cost_usd,
            timestamp: Utc::now(),
        })
        .await;

    Ok(Json(outcome))
}

#[derive(Debug, Deserialize)]
struct ForkReq {
    prompts: Vec<String>,
    budget_usd: Option<f64>,
    #[serde(default)]
    simulate: bool,
    #[serde(default)]
    api_mode: GeminiApiMode,
}

async fn post_fork(
    State(state): State<AppState>,
    Json(req): Json<ForkReq>,
) -> Result<Json<ForkReport>, UiError> {
    let clean_prompts: Vec<String> = req
        .prompts
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if clean_prompts.is_empty() {
        return Err(UiError::BadRequest(
            "at least one worker prompt is required".to_owned(),
        ));
    }

    let subtasks: Vec<TaskSpec> = clean_prompts
        .iter()
        .enumerate()
        .map(|(i, p)| TaskSpec::new(format!("sub-{}", i + 1), p.clone()))
        .collect();

    let report = if req.simulate {
        let items: Vec<(String, ElementTier, String)> = clean_prompts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    format!("worker-{}", i + 1),
                    ElementTier::Hydrogen,
                    p.clone(),
                )
            })
            .collect();
        let adapter = Arc::new(build_simulated_fork_adapter(&items));
        let (_, mut orch) = state
            .build_orchestrator("coordinator", adapter, req.budget_usd)
            .await?;
        orch.fork_workers("ui-fork", subtasks).await?
    } else {
        let adapter = state.live_adapter(req.api_mode).await?;
        let (_, mut orch) = state
            .build_orchestrator("coordinator", adapter, req.budget_usd)
            .await?;
        orch.fork_workers("ui-fork", subtasks).await?
    };

    state
        .record_run(RunHistoryEntry {
            id: report.parent_task_id.clone(),
            kind: "fork".to_owned(),
            label: format!("Parallel Fork ({} workers)", report.worker_outcomes.len()),
            summary: format!("Shared KV verified: {}", report.shared_prefix_verified),
            tier_trajectory: vec![ElementTier::Hydrogen],
            prefix_fingerprint: report.parent_prefix_fingerprint.clone(),
            shared_prefix_verified: Some(report.shared_prefix_verified),
            cache_hit_ratio: report
                .worker_outcomes
                .first()
                .map_or(0.0, |o| o.total_usage.cache_hit_ratio()),
            cost_usd: report.combined_cost_usd,
            timestamp: Utc::now(),
        })
        .await;

    Ok(Json(report))
}

#[derive(Debug, Serialize)]
struct MemoryResp {
    memory_md: String,
    user_md: String,
    episodes: Vec<EpisodeRecord>,
}

async fn get_memory(State(state): State<AppState>) -> Result<Json<MemoryResp>, UiError> {
    let cell = state.active_cell().await;
    let valence_dir = cell.join(".valence");
    let memory_md = fs::read_to_string(valence_dir.join("MEMORY.md")).unwrap_or_default();
    let user_md = fs::read_to_string(valence_dir.join("USER.md")).unwrap_or_default();
    let episodes_path = valence_dir.join("episodes.jsonl");
    let episodes = if episodes_path.exists() {
        fs::read_to_string(episodes_path)?
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<EpisodeRecord>(l).ok())
            .collect()
    } else {
        Vec::new()
    };
    Ok(Json(MemoryResp {
        memory_md,
        user_md,
        episodes,
    }))
}

#[derive(Debug, Deserialize)]
struct UpdateMemoryReq {
    memory_md: Option<String>,
    user_md: Option<String>,
    add_topic: Option<String>,
    add_fact: Option<String>,
}

async fn post_memory(
    State(state): State<AppState>,
    Json(req): Json<UpdateMemoryReq>,
) -> Result<Json<MemoryResp>, UiError> {
    let cell = state.active_cell().await;
    let valence_dir = cell.join(".valence");
    fs::create_dir_all(&valence_dir)?;
    if let Some(m) = req.memory_md {
        fs::write(valence_dir.join("MEMORY.md"), m)?;
    }
    if let Some(u) = req.user_md {
        fs::write(valence_dir.join("USER.md"), u)?;
    }
    if let Some(fact) = req.add_fact
        && !fact.trim().is_empty()
    {
        let topic = req.add_topic.as_deref().unwrap_or("general");
        MemoryTool::new(&cell).remember_fact(topic, &fact)?;
    }
    get_memory(State(state)).await
}

async fn post_dream(State(state): State<AppState>) -> Result<Json<DreamReport>, UiError> {
    let cell = state.active_cell().await;
    let report = MemoryTool::new(&cell).dream()?;
    let mut ledger = EventLedger::open(cell.join(".valence").join("ledger.jsonl"))?;
    ledger.append(
        "dream-cycle",
        ledger.last_seq(),
        EventKind::MemoryConsolidated,
        serde_json::to_value(&report)?,
    )?;
    Ok(Json(report))
}

async fn get_skills(State(state): State<AppState>) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let cell = state.active_cell().await;
    Ok(Json(SkillTool::new(&cell).discover()?))
}

#[derive(Debug, Deserialize)]
struct DraftSkillReq {
    name: String,
    description: String,
    instructions: String,
}

async fn post_skill_draft(
    State(state): State<AppState>,
    Json(req): Json<DraftSkillReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let cell = state.active_cell().await;
    SkillTool::new(&cell).propose_draft(
        req.name.trim(),
        req.description.trim(),
        req.instructions.trim(),
    )?;
    Ok(Json(SkillTool::new(&cell).discover()?))
}

#[derive(Debug, Deserialize)]
struct PromoteSkillReq {
    name: String,
}

async fn post_skill_promote(
    State(state): State<AppState>,
    Json(req): Json<PromoteSkillReq>,
) -> Result<Json<Vec<SkillCapsule>>, UiError> {
    let slug = sanitize_identifier(&req.name)?;
    let cell = state.active_cell().await;
    let draft_path = cell
        .join("skills")
        .join("drafts")
        .join(&slug)
        .join("SKILL.md");
    if !draft_path.exists() {
        return Err(UiError::NotFound(format!(
            "quarantined draft skill `{slug}` not found"
        )));
    }
    let active_dir = cell.join("skills").join(&slug);
    fs::create_dir_all(&active_dir)?;
    let raw = fs::read_to_string(&draft_path)?;
    let cleaned = raw.replace("status: quarantined\n", "");
    fs::write(active_dir.join("SKILL.md"), cleaned)?;
    fs::remove_file(&draft_path)?;
    if let Some(parent) = draft_path.parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(Json(SkillTool::new(&cell).discover()?))
}

#[derive(Debug, Serialize)]
struct LedgerResp {
    verified: bool,
    message: String,
    entries: Vec<LedgerEntry>,
}

async fn get_ledger(State(state): State<AppState>) -> Result<Json<LedgerResp>, UiError> {
    let cell = state.active_cell().await;
    let ledger = EventLedger::open(cell.join(".valence").join("ledger.jsonl"))?;
    let count = ledger.verify_chain()?;
    Ok(Json(LedgerResp {
        verified: true,
        message: format!("SHA-256 chain verified across {count} entries"),
        entries: ledger.entries().to_vec(),
    }))
}

async fn export_ledger_sharegpt(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, UiError> {
    let cell = state.active_cell().await;
    let ledger = EventLedger::open(cell.join(".valence").join("ledger.jsonl"))?;
    let export_path = cell.join(".valence").join("sharegpt-export.jsonl");
    ledger.export_sharegpt(&export_path)?;
    let body = fs::read_to_string(&export_path)?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"valence-sharegpt.jsonl\""),
    );
    Ok((headers, body))
}

#[derive(Debug, Deserialize)]
struct SidecarReq {
    display_name: String,
    timezone: String,
    cron: String,
    prompt: String,
}

async fn post_sidecar(
    Json(req): Json<SidecarReq>,
) -> Result<Json<AntigravitySidecarBlueprint>, UiError> {
    let parsed = CronExpr::parse(req.cron.trim())?;
    let bp = build_antigravity_sidecar(
        req.display_name.trim(),
        req.timezone.trim(),
        parsed.as_str(),
        req.prompt.trim(),
        vec![
            "command(valence ledger verify)".to_owned(),
            "command(valence dream)".to_owned(),
        ],
    );
    Ok(Json(bp))
}

#[derive(Debug, Deserialize)]
struct HeartbeatTickReq {
    cron: String,
    prompt: String,
    #[serde(default)]
    simulate: bool,
}

async fn post_heartbeat_tick(
    State(state): State<AppState>,
    Json(req): Json<HeartbeatTickReq>,
) -> Result<Json<HeartbeatReport>, UiError> {
    let parsed = CronExpr::parse(req.cron.trim())?;
    let mut scheduler = HeartbeatScheduler::new();
    scheduler.add_task(HeartbeatTask {
        id: "ui-check".to_owned(),
        name: "UI Check".to_owned(),
        cron: parsed,
        prompt: req.prompt.trim().to_owned(),
        last_run_minute: None,
    });

    let now = Utc::now();
    let report = if req.simulate {
        let adapter = Arc::new(build_simulated_agent_adapter(
            "Heartbeat",
            ElementTier::Hydrogen,
            req.prompt.trim(),
        ));
        let (_, mut orch) = state
            .build_orchestrator("heartbeat", adapter, Some(0.25))
            .await?;
        scheduler.tick(now, &mut orch).await?
    } else {
        let adapter = state.live_adapter(GeminiApiMode::Interactions).await?;
        let (_, mut orch) = state
            .build_orchestrator("heartbeat", adapter, Some(0.25))
            .await?;
        scheduler.tick(now, &mut orch).await?
    };

    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    async fn spawn_test_server() -> (String, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let state = AppState::initialize(dir.path()).unwrap();
        let router = build_router(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{addr}"), dir)
    }

    #[tokio::test]
    async fn ui_api_supports_cell_config_chats_viz_skills_and_ledger() {
        let (base, dir) = spawn_test_server().await;
        let client = reqwest::Client::new();

        // 1. Serves HTML page
        let html = client
            .get(&base)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains("Valence"));

        // 2. Cell switch auto-initializes without CLI `init`
        let cell2 = dir.path().join("cell-two");
        let sel: serde_json::Value = client
            .post(format!("{base}/api/cell/select"))
            .json(&json!({ "path": cell2.display().to_string() }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(cell2.join(".valence").join("ledger.jsonl").exists());
        assert_eq!(sel["ledger_verified"], true);

        // 3. Config & write-only secret never leak raw values in GET /api/state
        client
            .post(format!("{base}/api/config"))
            .json(&json!({
                "default_budget_usd": 1.5,
                "exec_allowlist": ["cargo test"],
                "api_key": "secret-gemini-key-123"
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();

        client
            .post(format!("{base}/api/secrets"))
            .json(&json!({
                "handle": "gh_pat",
                "value": "ghp_super_secret_token",
                "allowed_tools": ["shell"],
                "allowed_targets": ["gh"]
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();

        let state_text = client
            .get(format!("{base}/api/state"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!state_text.contains("secret-gemini-key-123"));
        assert!(!state_text.contains("ghp_super_secret_token"));
        assert!(state_text.contains("gh_pat"));

        // 4. Create custom agent + 1-on-1 chat + #crew parallel @mention chat
        let agents: serde_json::Value = client
            .post(format!("{base}/api/agents"))
            .json(&json!({
                "name": "Reviewer",
                "role": "Diff checks",
                "default_tier": "carbon",
                "system_focus": "Inspect diff safety",
                "budget_usd": 0.4
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            agents
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["id"] == "reviewer")
        );

        let chat_res: serde_json::Value = client
            .post(format!("{base}/api/chats/reviewer/send"))
            .json(&json!({ "message": "Check module safety", "simulate": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(chat_res["messages"].as_array().unwrap().len(), 2);

        let crew_res: serde_json::Value = client
            .post(format!("{base}/api/chats/crew/send"))
            .json(&json!({
                "message": "@Researcher @Verifier inspect workspace together",
                "simulate": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(crew_res["shared_prefix_verified"], true);
        assert_eq!(crew_res["messages"].as_array().unwrap().len(), 3);

        // 5. Visualization reflects ledger topology, cache series, and swimlanes
        let viz: serde_json::Value = client
            .get(format!("{base}/api/viz"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!viz["nodes"].as_array().unwrap().is_empty());
        assert!(!viz["cache_series"].as_array().unwrap().is_empty());
        assert!(!viz["swimlanes"].as_array().unwrap().is_empty());

        // 6. Draft + promote skill works and blocks traversal
        client
            .post(format!("{base}/api/skills/draft"))
            .json(&json!({
                "name": "safe-check",
                "description": "Verify safely",
                "instructions": "Run tests."
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();

        let promoted: serde_json::Value = client
            .post(format!("{base}/api/skills/promote"))
            .json(&json!({ "name": "safe-check" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            promoted
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "safe-check" && s["quarantined"] == false)
        );

        let bad_promote = client
            .post(format!("{base}/api/skills/promote"))
            .json(&json!({ "name": "../evil" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_promote.status(), reqwest::StatusCode::BAD_REQUEST);

        // 7. Ledger verify + ShareGPT export + Sidecar blueprint
        let ledger: serde_json::Value = client
            .get(format!("{base}/api/ledger"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ledger["verified"], true);

        let sharegpt = client
            .get(format!("{base}/api/ledger/export-sharegpt"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(sharegpt.contains("conversations"));

        let sidecar: serde_json::Value = client
            .post(format!("{base}/api/heartbeat/sidecar"))
            .json(&json!({
                "display_name": "Valence Audit",
                "timezone": "Europe/Berlin",
                "cron": "0 9 * * *",
                "prompt": "Audit ledger"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sidecar["builtin"], "schedule");
    }
}
