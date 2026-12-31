use crate::error::UiError;
use crate::state::AgentProfile;
use saydo_core::{ElementTier, EventKind, EventLedger, TokenUsage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Node inside the live Orchestration Topology SVG graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    /// Stable node identifier (`actor:coordinator`, `model:claude-haiku-5-5`, `sentinel`, `tool:fs`, etc.).
    pub id: String,
    /// Short display label.
    pub label: String,
    /// Category (`"orchestrator"`, `"tier"` (a model), `"actor"`, `"sentinel"`, `"tool"`).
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

/// Aggregated metrics per model that answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierMetrics {
    /// Model id as the provider reported it (`claude-haiku-5-5`, `gemini-4-carbon`, ...).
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
    /// Per-model breakdown, only models that were called.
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
    let ledger = EventLedger::open(cell_dir.join(".saydo").join("ledger.jsonl"))?;
    let entries = ledger.entries();

    // Keyed by the model that answered, not the tier: a tier maps to a different model on
    // every provider (Claude Code runs Haiku where the Gemini API runs gemini-4-hydrogen).
    let mut model_calls: BTreeMap<String, ModelStats> = BTreeMap::new();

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

                let model_id = model_of(&entry.payload, tier);
                let rates = saydo_core::api_equivalent_rates(&model_id, tier);
                // Some CLIs (`agy`) logged uncached input separately from `cached_input_tokens`.
                let normalized = if usage.cached_input_tokens > usage.input_tokens {
                    TokenUsage {
                        input_tokens: usage.input_tokens.saturating_add(usage.cached_input_tokens),
                        ..usage
                    }
                } else {
                    usage
                };
                let cost = normalized.cost_usd(rates);
                let cached = normalized.cached_input_tokens.min(normalized.input_tokens);
                let saved = (cached as f64 / 1_000_000.0)
                    * (rates.input_per_million - rates.cached_input_per_million);

                total_input = total_input.saturating_add(normalized.input_tokens);
                total_cached = total_cached.saturating_add(cached);
                total_cost_usd += cost;
                total_saved_usd += saved;
                actor_entry.2 += cost;

                model_calls
                    .entry(model_id.clone())
                    .or_default()
                    .add(&normalized, cost, saved);

                *edge_counts
                    .entry((
                        format!("actor:{}", entry.actor),
                        model_node_id(&model_id),
                        "route".to_owned(),
                    ))
                    .or_insert(0) += 1;

                cache_series.push(CachePoint {
                    seq: entry.seq,
                    actor: entry.actor.clone(),
                    tier,
                    input_tokens: normalized.input_tokens,
                    cached_tokens: cached,
                    output_tokens: normalized
                        .output_tokens
                        .saturating_add(normalized.thinking_tokens),
                    cache_hit_ratio: normalized.cache_hit_ratio(),
                    cost_usd: cost,
                    estimated_saved_usd: saved,
                });
                summary = format!(
                    "{model_id} ({:.0}% cached)",
                    normalized.cache_hit_ratio() * 100.0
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
                // Entries written before the model was recorded have no `model_id`; they keep
                // counting toward the total but cannot be placed on a model.
                if let Some(model_id) = entry.payload["model_id"].as_str().filter(|m| !m.is_empty())
                {
                    let usage = entry
                        .payload
                        .get("usage")
                        .and_then(|v| serde_json::from_value::<TokenUsage>(v.clone()).ok())
                        .unwrap_or_default();
                    model_calls
                        .entry(model_id.to_owned())
                        .or_default()
                        .add(&usage, cost, 0.0);
                    *edge_counts
                        .entry((
                            format!("actor:{}", entry.actor),
                            model_node_id(model_id),
                            "route".to_owned(),
                        ))
                        .or_insert(0) += 1;
                }
                summary = if matches!(entry.kind, EventKind::AdvisorConsulted) {
                    let trigger = entry.payload["trigger"].as_str().unwrap_or("requested");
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
            EventKind::TaintInitialized => {
                summary = "Taint state initialized (clean)".to_owned();
            }
            EventKind::TaintSet => {
                let label = entry.payload["label"].as_str().unwrap_or("untrusted");
                let src = entry.payload["source_tool"].as_str().unwrap_or("source");
                status = "warn".to_owned();
                summary = format!("Cell tainted ({label}) from {src}");
            }
            EventKind::TaintBlocked => {
                let label = entry.payload["label"].as_str().unwrap_or("untrusted");
                let sink = entry.payload["sink"].as_str().unwrap_or("sink");
                status = "denied".to_owned();
                summary = format!("Blocked {sink} due to {label} taint");
            }
            EventKind::TaintAllowed => {
                let decision = entry.payload["decision"].as_str().unwrap_or("allowed");
                let sink = entry.payload["sink"].as_str().unwrap_or("sink");
                summary = format!("Allowed {sink} ({decision})");
            }
            EventKind::TaintCleared => {
                let by = entry.payload["cleared_by"].as_str().unwrap_or("user");
                summary = format!("Taint cleared by {by}");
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
    for (model_id, s) in model_calls {
        nodes.push(GraphNode {
            id: model_node_id(&model_id),
            label: model_id.clone(),
            category: "tier".to_owned(),
            hits: s.calls,
            errors: 0,
            cost_usd: s.cost_usd,
            detail: format!(
                "{} calls, {}/{} cached input tokens",
                s.calls, s.cached_tokens, s.input_tokens
            ),
        });
        tier_summary.push(TierMetrics {
            model_id,
            calls: s.calls,
            input_tokens: s.input_tokens,
            cached_tokens: s.cached_tokens,
            output_tokens: s.output_tokens,
            cost_usd: s.cost_usd,
            saved_usd: s.saved_usd,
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

/// Running totals for one model.
#[derive(Default)]
struct ModelStats {
    calls: u64,
    input_tokens: u64,
    cached_tokens: u64,
    output_tokens: u64,
    cost_usd: f64,
    saved_usd: f64,
}

impl ModelStats {
    fn add(&mut self, usage: &TokenUsage, cost: f64, saved: f64) {
        self.calls = self.calls.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(usage.input_tokens);
        self.cached_tokens = self
            .cached_tokens
            .saturating_add(usage.cached_input_tokens.min(usage.input_tokens));
        self.output_tokens = self
            .output_tokens
            .saturating_add(usage.output_tokens.saturating_add(usage.thinking_tokens));
        self.cost_usd += cost;
        self.saved_usd += saved;
    }
}

/// The model a `ModelCalled` entry names; entries without one fall back to the tier's
/// Gemini model, which is what answered before other providers existed.
fn model_of(payload: &serde_json::Value, tier: ElementTier) -> String {
    payload["model_id"]
        .as_str()
        .filter(|m| !m.is_empty())
        .unwrap_or(tier.model_id())
        .to_owned()
}

fn model_node_id(model_id: &str) -> String {
    format!("model:{model_id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_map_names_the_model_that_answered_not_the_tier() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join(".saydo").join("ledger.jsonl");
        std::fs::create_dir_all(ledger_path.parent().unwrap()).unwrap();
        let mut ledger = EventLedger::open(&ledger_path).unwrap();
        let usage = TokenUsage {
            input_tokens: 1_000,
            cached_input_tokens: 400,
            output_tokens: 50,
            ..TokenUsage::default()
        };
        for model in ["claude-haiku-5-5", "claude-haiku-5-5", "claude-sonnet-5-5"] {
            ledger
                .append(
                    "coordinator",
                    None,
                    EventKind::ModelCalled,
                    json!({ "tier": "hydrogen", "model_id": model, "provider": "claude-code", "usage": usage }),
                )
                .unwrap();
        }
        // An entry from before `model_id` was recorded keeps the tier's Gemini name.
        ledger
            .append(
                "coordinator",
                None,
                EventKind::ModelCalled,
                json!({ "tier": "carbon", "usage": usage }),
            )
            .unwrap();
        ledger
            .append(
                "advisor",
                None,
                EventKind::AdvisorConsulted,
                json!({ "tier": "neon", "model_id": "claude-opus-5-5", "usage": usage, "cost_usd": 0.01 }),
            )
            .unwrap();

        let viz = build_visualization_snapshot(dir.path(), &[], String::new()).unwrap();
        let rows: Vec<(&str, u64)> = viz
            .tier_summary
            .iter()
            .map(|r| (r.model_id.as_str(), r.calls))
            .collect();
        assert_eq!(
            rows,
            [
                ("claude-haiku-5-5", 2),
                ("claude-opus-5-5", 1),
                ("claude-sonnet-5-5", 1),
                ("gemini-4-carbon", 1),
            ]
        );
        assert!(!rows.iter().any(|(m, _)| *m == "gemini-4-hydrogen"));
        assert!(viz.edges.iter().any(|e| e.from == "actor:coordinator"
            && e.to == "model:claude-haiku-5-5"
            && e.count == 2));
        assert!(
            viz.edges
                .iter()
                .any(|e| e.from == "actor:advisor" && e.to == "model:claude-opus-5-5")
        );
        assert!(
            viz.nodes
                .iter()
                .any(|n| n.id == "model:claude-sonnet-5-5" && n.label == "claude-sonnet-5-5")
        );
    }
}
