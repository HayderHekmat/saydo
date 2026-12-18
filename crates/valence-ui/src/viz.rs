use crate::error::UiError;
use crate::state::AgentProfile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use valence_core::{ElementTier, EventKind, EventLedger, TokenUsage};

/// Node inside the live Orchestration Topology SVG graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    /// Stable node identifier (`coordinator`, `tier:hydrogen`, `agent:researcher`, `sentinel`, `tool:fs`, etc.).
    pub id: String,
    /// Short display label.
    pub label: String,
    /// Category (`"orchestrator"`, `"tier"`, `"actor"`, `"sentinel"`, `"tool"`).
    pub category: String,
    /// Total observed invocations or events.
    pub hits: u64,
    /// Denied or error events recorded for this node.
    pub errors: u64,
    /// Cumulative USD attributed to this node.
    pub cost_usd: f64,
    /// Secondary subtitle shown in inspector panel.
    pub detail: String,
}

/// Directed causal or execution edge inside the Topology graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdge {
    /// Source `GraphNode::id`.
    pub from: String,
    /// Target `GraphNode::id`.
    pub to: String,
    /// Interaction count along this edge.
    pub count: u64,
    /// Edge kind (`"route"`, `"delegate"`, `"guard"`, `"tool"`).
    pub kind: String,
}

/// Per-turn token & cache-savings telemetry point for the Cache-Physics SVG chart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachePoint {
    /// Ledger sequence number.
    pub seq: u64,
    /// Actor that made the call.
    pub actor: String,
    /// Gemini 4 Element Tier used.
    pub tier: ElementTier,
    /// Total prompt tokens evaluated.
    pub input_tokens: u64,
    /// Prompt tokens served at Gemini 4's 95% discount.
    pub cached_tokens: u64,
    /// Generated output + thinking tokens.
    pub output_tokens: u64,
    /// Cache hit ratio (`0.0..=1.0`).
    pub cache_hit_ratio: f64,
    /// Actual USD spent on this turn.
    pub cost_usd: f64,
    /// USD saved thanks to 95% implicit prefix caching.
    pub estimated_saved_usd: f64,
}

/// Aggregated metrics per Gemini 4 Element Tier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierMetrics {
    /// Tier name (`gemini-4-hydrogen`, etc.).
    pub model_id: String,
    /// Number of model calls.
    pub calls: u64,
    /// Total input tokens.
    pub input_tokens: u64,
    /// Total cached input tokens.
    pub cached_tokens: u64,
    /// Total output + thinking tokens.
    pub output_tokens: u64,
    /// Total USD billed.
    pub cost_usd: f64,
    /// Total USD saved by prefix caching.
    pub saved_usd: f64,
}

/// Single event block inside an actor swimlane timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwimlaneEvent {
    /// Ledger sequence number.
    pub seq: u64,
    /// Event kind label.
    pub kind: String,
    /// Short summary text.
    pub summary: String,
    /// Status hint (`"ok"`, `"warn"`, `"denied"`).
    pub status: String,
}

/// Chronological events grouped by actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorLane {
    /// Actor name.
    pub actor: String,
    /// Ordered events for this actor.
    pub events: Vec<SwimlaneEvent>,
}

/// Complete visualization payload returned by `GET /api/viz`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualizationSnapshot {
    /// Active pinned `PrefixFrame` SHA-256 fingerprint.
    pub prefix_fingerprint: String,
    /// Total verified ledger entries.
    pub ledger_entries: usize,
    /// Total USD spent across recorded model turns.
    pub total_cost_usd: f64,
    /// Total USD saved by Gemini 4 95% prefix caching.
    pub total_saved_usd: f64,
    /// Weighted average cache hit ratio (`0.0..=1.0`).
    pub avg_cache_hit_ratio: f64,
    /// Nodes for the interactive SVG orchestration graph.
    pub nodes: Vec<GraphNode>,
    /// Directed edges for the interactive SVG orchestration graph.
    pub edges: Vec<GraphEdge>,
    /// Per-turn cache-physics points.
    pub cache_series: Vec<CachePoint>,
    /// Aggregated tier breakdown.
    pub tier_summary: Vec<TierMetrics>,
    /// Causal actor swimlanes.
    pub swimlanes: Vec<ActorLane>,
}

/// Derives a live `VisualizationSnapshot` from the Cell's verified `EventLedger` and `AgentProfile`s.
pub fn build_visualization_snapshot(
    cell_dir: &Path,
    agents: &[AgentProfile],
    prefix_fingerprint: String,
) -> Result<VisualizationSnapshot, UiError> {
    let ledger = EventLedger::open(cell_dir.join(".valence").join("ledger.jsonl"))?;
    let entries = ledger.entries();

    let mut tier_calls: BTreeMap<ElementTier, (u64, u64, u64, u64, f64, f64)> = BTreeMap::new();
    for t in [
        ElementTier::Hydrogen,
        ElementTier::Carbon,
        ElementTier::Neon,
    ] {
        tier_calls.insert(t, (0, 0, 0, 0, 0.0, 0.0));
    }

    let mut actor_stats: BTreeMap<String, (u64, u64, f64)> = BTreeMap::new();
    for agent in agents {
        actor_stats.insert(agent.id.clone(), (0, 0, 0.0));
    }

    let mut tool_stats: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for tool_name in ["fs", "shell", "memory", "skill"] {
        tool_stats.insert(tool_name.to_owned(), (0, 0));
    }

    let mut sentinel_hits = 0_u64;
    let mut sentinel_denials = 0_u64;
    let mut edge_counts: BTreeMap<(String, String, String), u64> = BTreeMap::new();
    let mut cache_series = Vec::new();
    let mut swimlane_map: BTreeMap<String, Vec<SwimlaneEvent>> = BTreeMap::new();

    let mut total_input = 0_u64;
    let mut total_cached = 0_u64;
    let mut total_cost_usd = 0.0_f64;
    let mut total_saved_usd = 0.0_f64;

    for entry in entries {
        let actor_entry = actor_stats
            .entry(entry.actor.clone())
            .or_insert((0, 0, 0.0));
        actor_entry.0 = actor_entry.0.saturating_add(1);

        let lane = swimlane_map.entry(entry.actor.clone()).or_default();
        let mut status = "ok".to_owned();
        let mut summary = format!("{:?}", entry.kind);

        match entry.kind {
            EventKind::ModelCalled => {
                let tier = entry
                    .payload
                    .get("tier")
                    .and_then(|v| serde_json::from_value::<ElementTier>(v.clone()).ok())
                    .unwrap_or(ElementTier::Hydrogen);
                let usage = entry
                    .payload
                    .get("usage")
                    .and_then(|v| serde_json::from_value::<TokenUsage>(v.clone()).ok())
                    .unwrap_or_default();

                let model_id = entry.payload["model_id"].as_str().unwrap_or_default();
                let rates = valence_core::rates_for_model(model_id, tier);
                let cost = usage.cost_usd(rates);
                let cached = usage.cached_input_tokens.min(usage.input_tokens);
                let saved = (cached as f64 / 1_000_000.0)
                    * (rates.input_per_million - rates.cached_input_per_million);

                total_input = total_input.saturating_add(usage.input_tokens);
                total_cached = total_cached.saturating_add(cached);
                total_cost_usd += cost;
                total_saved_usd += saved;
                actor_entry.2 += cost;

                if let Some(stats) = tier_calls.get_mut(&tier) {
                    stats.0 = stats.0.saturating_add(1);
                    stats.1 = stats.1.saturating_add(usage.input_tokens);
                    stats.2 = stats.2.saturating_add(cached);
                    stats.3 = stats
                        .3
                        .saturating_add(usage.output_tokens.saturating_add(usage.thinking_tokens));
                    stats.4 += cost;
                    stats.5 += saved;
                }

                let actor_node = format!("actor:{}", entry.actor);
                let tier_node = tier_node_id(tier);
                *edge_counts
                    .entry((actor_node, tier_node, "route".to_owned()))
                    .or_insert(0) += 1;

                cache_series.push(CachePoint {
                    seq: entry.seq,
                    actor: entry.actor.clone(),
                    tier,
                    input_tokens: usage.input_tokens,
                    cached_tokens: cached,
                    output_tokens: usage.output_tokens.saturating_add(usage.thinking_tokens),
                    cache_hit_ratio: usage.cache_hit_ratio(),
                    cost_usd: cost,
                    estimated_saved_usd: saved,
                });
                summary = format!(
                    "{} ({:.0}% cached)",
                    tier.model_id(),
                    usage.cache_hit_ratio() * 100.0
                );
            }
            EventKind::TierEscalated => {
                status = "warn".to_owned();
                let from = entry
                    .payload
                    .get("from")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?");
                let to = entry
                    .payload
                    .get("to")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?");
                summary = format!("Escalated {from} -> {to}");
            }
            EventKind::ToolAuthorized => {
                sentinel_hits = sentinel_hits.saturating_add(1);
                let tool = entry
                    .payload
                    .get("tool")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool");
                *edge_counts
                    .entry((
                        format!("actor:{}", entry.actor),
                        "sentinel".to_owned(),
                        "guard".to_owned(),
                    ))
                    .or_insert(0) += 1;
                *edge_counts
                    .entry((
                        "sentinel".to_owned(),
                        format!("tool:{tool}"),
                        "tool".to_owned(),
                    ))
                    .or_insert(0) += 1;
                summary = format!("Authorized {tool}");
            }
            EventKind::ToolDenied => {
                sentinel_hits = sentinel_hits.saturating_add(1);
                sentinel_denials = sentinel_denials.saturating_add(1);
                actor_entry.1 = actor_entry.1.saturating_add(1);
                status = "denied".to_owned();
                let tool = entry
                    .payload
                    .get("tool")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool");
                let stats = tool_stats.entry(tool.to_owned()).or_insert((0, 0));
                stats.1 = stats.1.saturating_add(1);
                *edge_counts
                    .entry((
                        format!("actor:{}", entry.actor),
                        "sentinel".to_owned(),
                        "guard".to_owned(),
                    ))
                    .or_insert(0) += 1;
                summary = format!("Sentinel denied {tool}");
            }
            EventKind::ToolExecuted => {
                let tool = entry
                    .payload
                    .get("tool")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool");
                let ok = entry
                    .payload
                    .get("ok")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let stats = tool_stats.entry(tool.to_owned()).or_insert((0, 0));
                stats.0 = stats.0.saturating_add(1);
                if !ok {
                    stats.1 = stats.1.saturating_add(1);
                    status = "warn".to_owned();
                }
                summary = format!("Executed {tool} (ok={ok})");
            }
            EventKind::SubagentForked => {
                let count = entry
                    .payload
                    .get("worker_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                summary = format!("Forked {count} shared-prefix workers");
            }
            EventKind::TaskCompleted => {
                if entry.actor != "coordinator" && entry.parent_seq.is_some() {
                    *edge_counts
                        .entry((
                            "actor:coordinator".to_owned(),
                            format!("actor:{}", entry.actor),
                            "delegate".to_owned(),
                        ))
                        .or_insert(0) += 1;
                }
                summary = "Task completed".to_owned();
            }
            EventKind::BudgetHalted => {
                status = "denied".to_owned();
                actor_entry.1 = actor_entry.1.saturating_add(1);
                summary = "Budget breaker halted run".to_owned();
            }
            EventKind::MemoryConsolidated => {
                summary = "Dream cycle consolidated memory".to_owned();
            }
            EventKind::TaskStarted => {
                summary = "Task started".to_owned();
            }
            EventKind::SteeringInjected => {
                summary = "Append-only SystemSteering injected".to_owned();
            }
            EventKind::AdvisorConsulted | EventKind::PeerReviewed => {
                // One-call consults are not `ModelCalled` events; count their cost here.
                let cost = entry.payload["cost_usd"].as_f64().unwrap_or(0.0);
                total_cost_usd += cost;
                actor_entry.2 += cost;
                summary = if matches!(entry.kind, EventKind::AdvisorConsulted) {
                    let trigger = entry.payload["trigger"].as_str().unwrap_or("requested");
                    *edge_counts
                        .entry((
                            format!("actor:{}", entry.actor),
                            tier_node_id(ElementTier::Neon),
                            "route".to_owned(),
                        ))
                        .or_insert(0) += 1;
                    format!("Advisor consulted ({trigger})")
                } else if entry.payload["approved"].as_bool().unwrap_or(false) {
                    "Peer review: approved".to_owned()
                } else {
                    status = "warn".to_owned();
                    "Peer review: revision requested".to_owned()
                };
            }
            EventKind::ContextCompacted => {
                let saved = entry.payload["saved_chars"].as_u64().unwrap_or(0);
                summary = format!("Dropped {saved} chars of old tool output from the prompt");
            }
        }

        lane.push(SwimlaneEvent {
            seq: entry.seq,
            kind: format!("{:?}", entry.kind),
            summary,
            status,
        });
    }

    let mut nodes = Vec::new();
    for (actor_id, (hits, errors, cost)) in &actor_stats {
        let label = agents
            .iter()
            .find(|a| a.id == *actor_id)
            .map_or_else(|| actor_id.clone(), |a| a.name.clone());
        let category = if actor_id == "coordinator" {
            "orchestrator"
        } else {
            "actor"
        };
        nodes.push(GraphNode {
            id: format!("actor:{actor_id}"),
            label,
            category: category.to_owned(),
            hits: *hits,
            errors: *errors,
            cost_usd: *cost,
            detail: format!("Actor `{actor_id}` ({hits} events, {errors} errors)"),
        });
    }

    let mut tier_summary = Vec::new();
    for (tier, (calls, input, cached, output, cost, saved)) in tier_calls {
        nodes.push(GraphNode {
            id: tier_node_id(tier),
            label: tier.model_id().to_owned(),
            category: "tier".to_owned(),
            hits: calls,
            errors: 0,
            cost_usd: cost,
            detail: format!("{calls} turns, {cached}/{input} cached input tokens"),
        });
        tier_summary.push(TierMetrics {
            model_id: tier.model_id().to_owned(),
            calls,
            input_tokens: input,
            cached_tokens: cached,
            output_tokens: output,
            cost_usd: cost,
            saved_usd: saved,
        });
    }

    nodes.push(GraphNode {
        id: "sentinel".to_owned(),
        label: "Sentinel Firewall".to_owned(),
        category: "sentinel".to_owned(),
        hits: sentinel_hits,
        errors: sentinel_denials,
        cost_usd: 0.0,
        detail: format!("{sentinel_hits} checks, {sentinel_denials} blocked"),
    });

    for (tool_name, (hits, errors)) in tool_stats {
        nodes.push(GraphNode {
            id: format!("tool:{tool_name}"),
            label: format!("tool:{tool_name}"),
            category: "tool".to_owned(),
            hits,
            errors,
            cost_usd: 0.0,
            detail: format!("{hits} executions, {errors} failures"),
        });
    }

    let edges: Vec<GraphEdge> = edge_counts
        .into_iter()
        .map(|((from, to, kind), count)| GraphEdge {
            from,
            to,
            count,
            kind,
        })
        .collect();

    let swimlanes: Vec<ActorLane> = swimlane_map
        .into_iter()
        .map(|(actor, events)| ActorLane { actor, events })
        .collect();

    let avg_cache_hit_ratio = if total_input == 0 {
        0.0
    } else {
        (total_cached as f64) / (total_input as f64)
    };

    Ok(VisualizationSnapshot {
        prefix_fingerprint,
        ledger_entries: entries.len(),
        total_cost_usd,
        total_saved_usd,
        avg_cache_hit_ratio,
        nodes,
        edges,
        cache_series,
        tier_summary,
        swimlanes,
    })
}

fn tier_node_id(tier: ElementTier) -> String {
    match tier {
        ElementTier::Hydrogen => "tier:hydrogen".to_owned(),
        ElementTier::Carbon => "tier:carbon".to_owned(),
        ElementTier::Neon => "tier:neon".to_owned(),
    }
}
