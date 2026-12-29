use crate::library::{
    SaveFromEntityReq, TemplatePayload, agent_profile_from_blueprint, default_library_path,
    install_template_skills, load_all_templates, sanitize_write_paths, slugify_template_id,
    template_from_agent, template_from_team, upsert_custom_template,
};
use crate::state::{
    AgentKind, AgentProfile, TeamProfile, clear_chat, load_agents, load_teams, roster_writes,
    sanitize_identifier, save_agents, save_teams,
};
use saydo_core::{ElementTier, ModelChoice};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use saydo_tools::{Tool, ToolError, ToolFuture, ToolOutput};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn notify_state_updated(live: Option<&crate::live::LiveTurns>, cell_dir: &Path) {
    if let Some(live) = live {
        live.state_updated(cell_dir);
    }
}

/// Unified action-dispatch tool allowing agents (when not read-only) to inspect, create,
/// update, and remove persistent Team agents and nested sub-agents inside `.saydo/agents.json`.
#[derive(Debug, Clone)]
pub struct AgentsTool {
    cell_dir: PathBuf,
    actor: Option<String>,
    library_path: PathBuf,
    live: Option<crate::live::LiveTurns>,
}

impl AgentsTool {
    /// Creates an `AgentsTool` bound to `cell_dir` and optional calling actor id.
    #[must_use]
    pub fn new(cell_dir: impl Into<PathBuf>, actor: Option<String>) -> Self {
        let cell_dir = cell_dir.into();
        let library_path = default_library_path(&cell_dir);
        Self {
            cell_dir,
            actor,
            library_path,
            live: None,
        }
    }

    /// Attaches the live event feed so roster changes refresh open UI tabs immediately.
    #[must_use]
    pub fn with_live(mut self, live: crate::live::LiveTurns) -> Self {
        self.live = Some(live);
        self
    }

    /// Overrides the library JSON path used for `templates`, `create` from template, and `save_template`.
    #[must_use]
    pub fn with_library_path(mut self, library_path: impl AsRef<Path>) -> Self {
        self.library_path = library_path.as_ref().to_path_buf();
        self
    }

    fn tool_err(reason: impl Into<String>) -> ToolError {
        ToolError::InvalidArgs {
            tool: "agents".to_owned(),
            reason: reason.into(),
        }
    }

    fn map_ui_err(err: crate::error::UiError) -> ToolError {
        match err {
            crate::error::UiError::BadRequest(msg) | crate::error::UiError::NotFound(msg) => {
                Self::tool_err(msg)
            }
            crate::error::UiError::Io(io_err) => ToolError::Io(io_err),
            crate::error::UiError::Json(json_err) => ToolError::Json(json_err),
            other => ToolError::Io(std::io::Error::other(other.to_string())),
        }
    }

    fn parse_tier(raw: &str) -> Result<ElementTier, ToolError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hydrogen" => Ok(ElementTier::Hydrogen),
            "carbon" => Ok(ElementTier::Carbon),
            "neon" => Ok(ElementTier::Neon),
            other => Err(Self::tool_err(format!(
                "invalid default_tier `{other}`; expected hydrogen, carbon, or neon"
            ))),
        }
    }

    /// Applies `model` and `effort` from tool arguments (`auto` or empty clears the pin).
    /// The provider is the operator's choice: it decides which local program runs, so an agent
    /// asking for one is refused instead of silently ignored.
    fn apply_choice(args: &Value, choice: &mut ModelChoice) -> Result<(), ToolError> {
        if args.get("provider").is_some_and(|p| !p.is_null()) {
            return Err(Self::tool_err(
                "`provider` can only be set by the operator in the Saydo UI",
            ));
        }
        // `auto` or an empty string clears a pin.
        let pin = |key: &str| {
            let raw = args.get(key).and_then(Value::as_str)?.trim();
            Some(if raw.eq_ignore_ascii_case("auto") {
                ""
            } else {
                raw
            })
        };
        if let Some(raw) = pin("model") {
            choice.model = ModelChoice {
                model: Some(raw.to_owned()),
                ..ModelChoice::default()
            }
            .validated()
            .map_err(Self::tool_err)?
            .model;
        }
        if let Some(raw) = pin("effort") {
            choice.effort = if raw.is_empty() {
                None
            } else {
                let level = serde_json::from_value(json!(raw.to_ascii_lowercase()));
                Some(level.map_err(|_| {
                    Self::tool_err(format!(
                        "invalid effort `{raw}`; expected auto, low, medium, high, or extra"
                    ))
                })?)
            };
        }
        Ok(())
    }

    fn parse_kind(raw: &str) -> Result<AgentKind, ToolError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "coworker" | "co-worker" | "worker" => Ok(AgentKind::Coworker),
            "advisor" | "read_only" | "read-only" => Ok(AgentKind::Advisor),
            "coder" | "embedded" | "coding" => Ok(AgentKind::Coder),
            "saydoclaw" | "saydo_claw" | "saydo-claw" | "claw" | "openclaw" => {
                Ok(AgentKind::SaydoClaw)
            }
            other => Err(Self::tool_err(format!(
                "invalid kind `{other}`; expected coworker, advisor, coder, or saydo_claw"
            ))),
        }
    }

    fn slugify_id(raw: &str) -> Result<String, ToolError> {
        let mut slug = String::new();
        let mut last_sep = false;
        for ch in raw.trim().chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
                last_sep = false;
            } else if matches!(ch, ' ' | '-' | '_') && !slug.is_empty() && !last_sep {
                slug.push('-');
                last_sep = true;
            }
        }
        while slug.ends_with('-') {
            slug.pop();
        }
        sanitize_identifier(&slug).map_err(Self::map_ui_err)
    }

    fn kind_str(kind: AgentKind) -> &'static str {
        match kind {
            AgentKind::Coworker => "coworker",
            AgentKind::Advisor => "advisor",
            AgentKind::Coder => "coder",
            AgentKind::SaydoClaw => "saydo_claw",
        }
    }

    fn tier_str(tier: Option<ElementTier>) -> &'static str {
        match tier {
            None => "auto",
            Some(ElementTier::Hydrogen) => "hydrogen",
            Some(ElementTier::Carbon) => "carbon",
            Some(ElementTier::Neon) => "neon",
        }
    }

    fn handle_list(&self) -> Result<ToolOutput, ToolError> {
        let agents = load_agents(&self.cell_dir).map_err(Self::map_ui_err)?;
        if agents.is_empty() {
            return Ok(ToolOutput::ok("No agents configured in this Cell."));
        }
        let mut lines = Vec::with_capacity(agents.len() + 1);
        lines.push(format!("{} agent(s) in Team:", agents.len()));
        for a in &agents {
            let scope = match &a.parent_id {
                Some(parent) => format!("sub-agent of `{parent}`"),
                None => "top-level".to_owned(),
            };
            // Only what is pinned is listed; an unpinned field follows the tier.
            let pins = serde_json::to_string(&a.choice).unwrap_or_default();
            let writes = if a.allowed_write_paths.is_empty() {
                "all".to_owned()
            } else {
                a.allowed_write_paths.join(", ")
            };
            lines.push(format!(
                "- {} (id={}, {}, {}, tier={}, budget=${:.2}, writes=[{}], pinned={}): {}",
                a.name,
                a.id,
                Self::kind_str(a.kind),
                scope,
                Self::tier_str(a.default_tier),
                a.budget_usd,
                writes,
                pins,
                a.role
            ));
        }
        Ok(ToolOutput::ok(lines.join("\n")))
    }

    fn handle_templates(&self) -> Result<ToolOutput, ToolError> {
        let all = load_all_templates(&self.library_path).map_err(Self::map_ui_err)?;
        let items: Vec<String> = all
            .into_iter()
            .filter_map(|tpl| match tpl.payload {
                TemplatePayload::Agent(bp) => Some(format!(
                    "- {} (id={}, {}, tier={}): {}",
                    tpl.title,
                    tpl.id,
                    Self::kind_str(bp.kind),
                    Self::tier_str(bp.default_tier),
                    tpl.summary
                )),
                _ => None,
            })
            .collect();
        if items.is_empty() {
            return Ok(ToolOutput::ok("No agent templates in library."));
        }
        Ok(ToolOutput::ok(format!(
            "{} agent template(s) in library:\n{}",
            items.len(),
            items.join("\n")
        )))
    }

    fn handle_save_template(
        &self,
        args: &Value,
        sentinel: &Sentinel,
    ) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot save templates",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .or(self.actor.as_deref())
            .ok_or_else(|| Self::tool_err("`save_template` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui_err)?;
        let agents = load_agents(&self.cell_dir).map_err(Self::map_ui_err)?;
        let agent = agents
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| Self::tool_err(format!("agent `{id}` not found")))?;
        let req = SaveFromEntityReq {
            id: None,
            title: args.get("title").and_then(Value::as_str).map(str::to_owned),
            summary: args
                .get("summary")
                .and_then(Value::as_str)
                .map(str::to_owned),
            category: args
                .get("category")
                .and_then(Value::as_str)
                .map(str::to_owned),
            skills: Vec::new(),
        };
        let saved = upsert_custom_template(
            &self.library_path,
            template_from_agent(agent, &req),
            None,
            &[],
        )
        .map_err(Self::map_ui_err)?;
        Ok(ToolOutput::ok(format!(
            "Saved agent `{}` to library as template `{}` (id={})",
            agent.name, saved.title, saved.id
        )))
    }

    fn handle_create(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot create agents",
            ));
        }
        let tpl = match args
            .get("template")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_tpl) => {
                let tpl_id = sanitize_identifier(raw_tpl).map_err(Self::map_ui_err)?;
                let found = load_all_templates(&self.library_path)
                    .map_err(Self::map_ui_err)?
                    .into_iter()
                    .find(|t| t.id == tpl_id)
                    .ok_or_else(|| {
                        Self::tool_err(format!("agent template `{tpl_id}` not found"))
                    })?;
                match found.payload {
                    TemplatePayload::Agent(bp) => Some((bp, found.skills, found.custom_skills)),
                    _ => {
                        return Err(Self::tool_err(format!(
                            "library template `{tpl_id}` is not an agent template"
                        )));
                    }
                }
            }
            None => None,
        };

        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.name.as_str()))
            .ok_or_else(|| Self::tool_err("`create` requires non-empty `name`"))?;
        let role = args
            .get("role")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.role.as_str()))
            .ok_or_else(|| Self::tool_err("`create` requires non-empty `role`"))?;
        let system_focus = args
            .get("system_focus")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.system_focus.as_str()))
            .unwrap_or(role)
            .to_owned();

        let id = match args.get("id").and_then(Value::as_str) {
            Some(explicit) => Self::slugify_id(explicit)?,
            None => match &tpl {
                Some((bp, _, _))
                    if args
                        .get("name")
                        .and_then(Value::as_str)
                        .is_none_or(|s| s.trim().is_empty())
                        && !bp.slug.is_empty() =>
                {
                    Self::slugify_id(&bp.slug)?
                }
                _ => Self::slugify_id(name)?,
            },
        };
        if id == "crew" {
            return Err(Self::tool_err(
                "`crew` is reserved for the shared multi-agent room",
            ));
        }

        let kind = match args.get("kind").and_then(Value::as_str) {
            Some(raw) => Self::parse_kind(raw)?,
            None => tpl
                .as_ref()
                .map_or(AgentKind::Coworker, |(bp, _, _)| bp.kind),
        };
        let default_tier = match args.get("default_tier").and_then(Value::as_str) {
            Some(raw) if !raw.trim().is_empty() && !raw.eq_ignore_ascii_case("auto") => {
                Some(Self::parse_tier(raw)?)
            }
            Some(_) => None,
            None => tpl.as_ref().and_then(|(bp, _, _)| bp.default_tier),
        };
        let budget_usd = args
            .get("budget_usd")
            .and_then(Value::as_f64)
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.budget_usd))
            .unwrap_or(0.75)
            .clamp(0.05, 5.0);
        let mut choice = ModelChoice {
            provider: None,
            model: tpl.as_ref().and_then(|(bp, _, _)| bp.model.clone()),
            effort: tpl.as_ref().and_then(|(bp, _, _)| bp.effort),
        };
        Self::apply_choice(args, &mut choice)?;
        let icon = match args.get("icon").and_then(Value::as_str) {
            Some(raw) if !raw.trim().is_empty() => {
                sanitize_identifier(raw).map_err(Self::map_ui_err)?
            }
            _ => match tpl.as_ref().filter(|(bp, _, _)| !bp.icon.is_empty()) {
                Some((bp, _, _)) => bp.icon.clone(),
                None => match kind {
                    AgentKind::Advisor => "lightbulb".to_owned(),
                    AgentKind::Coder => "s-coder".to_owned(),
                    AgentKind::SaydoClaw => "s-saydoclaw".to_owned(),
                    AgentKind::Coworker => "bot".to_owned(),
                },
            },
        };

        let _roster = roster_writes();
        let mut agents = load_agents(&self.cell_dir).map_err(Self::map_ui_err)?;
        let teams = load_teams(&self.cell_dir).map_err(Self::map_ui_err)?;
        if agents.iter().any(|a| a.id == id) {
            return Ok(ToolOutput::err(format!(
                "agent `{id}` already exists; use action=`update` to modify it"
            )));
        }
        if teams.iter().any(|t| t.id == id) {
            return Err(Self::tool_err(format!(
                "id `{id}` is already used by a Team; choose another name"
            )));
        }

        let as_subagent = args
            .get("as_subagent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let explicit_parent = args
            .get("parent_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let parent_id = match explicit_parent {
            Some(raw) => {
                let p = sanitize_identifier(raw).map_err(Self::map_ui_err)?;
                if p == id {
                    return Err(Self::tool_err("an agent cannot be its own parent"));
                }
                if !agents.iter().any(|a| a.id == p) {
                    return Err(Self::tool_err(format!("parent agent `{p}` does not exist")));
                }
                Some(p)
            }
            None if as_subagent => self
                .actor
                .as_deref()
                .and_then(|actor| sanitize_identifier(actor).ok())
                .filter(|actor| actor != &id && agents.iter().any(|a| &a.id == actor)),
            None => None,
        };

        let created_by = self
            .actor
            .as_deref()
            .and_then(|a| sanitize_identifier(a).ok());

        let allowed_write_paths = match args.get("allowed_write_paths") {
            Some(Value::Null) | None => tpl
                .as_ref()
                .map(|(bp, _, _)| bp.allowed_write_paths.clone())
                .unwrap_or_default(),
            Some(val) => parse_write_paths_arg(val)?,
        };

        let profile = AgentProfile {
            id: id.clone(),
            name: name.to_owned(),
            role: role.to_owned(),
            default_tier,
            system_focus,
            budget_usd,
            kind,
            icon,
            parent_id: parent_id.clone(),
            created_by,
            choice,
            skills: None,
            allowed_write_paths,
            backup_models: Vec::new(),
        };
        agents.push(profile.clone());
        save_agents(&self.cell_dir, &agents).map_err(Self::map_ui_err)?;
        if let Some((_, skills, custom_skills)) = &tpl {
            let _ = install_template_skills(&self.cell_dir, skills, custom_skills)
                .map_err(Self::map_ui_err)?;
        }
        notify_state_updated(self.live.as_ref(), &self.cell_dir);

        let label = if let Some(parent) = &parent_id {
            format!(
                "Created sub-agent `{name}` (id={id}, kind={}, parent={parent})",
                Self::kind_str(kind)
            )
        } else {
            format!(
                "Created Team agent `{name}` (id={id}, kind={})",
                Self::kind_str(kind)
            )
        };
        Ok(ToolOutput::ok(label).with_receipt(json!({
            "kind": "agent",
            "action": "create",
            "id": profile.id,
            "name": profile.name,
            "agent_kind": Self::kind_str(profile.kind),
            "parent_id": profile.parent_id,
            "allowed_write_paths": profile.allowed_write_paths,
        })))
    }

    fn handle_update(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot update agents",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::tool_err("`update` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui_err)?;
        let _roster = roster_writes();
        let mut agents = load_agents(&self.cell_dir).map_err(Self::map_ui_err)?;
        let valid_parents: Vec<String> = agents.iter().map(|a| a.id.clone()).collect();
        let slot = agents
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or_else(|| Self::tool_err(format!("agent `{id}` not found")))?;

        if let Some(name) = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slot.name = name.to_owned();
        }
        if let Some(role) = args
            .get("role")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slot.role = role.to_owned();
        }
        if let Some(focus) = args
            .get("system_focus")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slot.system_focus = focus.to_owned();
        }
        if let Some(kind_raw) = args.get("kind").and_then(Value::as_str) {
            slot.kind = Self::parse_kind(kind_raw)?;
        }
        if let Some(tier_raw) = args.get("default_tier").and_then(Value::as_str) {
            slot.default_tier =
                if tier_raw.trim().is_empty() || tier_raw.eq_ignore_ascii_case("auto") {
                    None
                } else {
                    Some(Self::parse_tier(tier_raw)?)
                };
        }
        if let Some(budget) = args.get("budget_usd").and_then(Value::as_f64) {
            slot.budget_usd = budget.clamp(0.05, 5.0);
        }
        Self::apply_choice(args, &mut slot.choice)?;
        if let Some(icon) = args
            .get("icon")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slot.icon = sanitize_identifier(icon).map_err(Self::map_ui_err)?;
        }
        if let Some(parent_val) = args.get("parent_id") {
            match parent_val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                None => slot.parent_id = None,
                Some(raw_parent) => {
                    let p = sanitize_identifier(raw_parent).map_err(Self::map_ui_err)?;
                    if p == id {
                        return Err(Self::tool_err("an agent cannot be its own parent"));
                    }
                    if !valid_parents.contains(&p) {
                        return Err(Self::tool_err(format!("parent agent `{p}` does not exist")));
                    }
                    slot.parent_id = Some(p);
                }
            }
        }
        if let Some(paths_val) = args.get("allowed_write_paths") {
            let new_paths = match paths_val {
                Value::Null => Vec::new(),
                val => parse_write_paths_arg(val)?,
            };
            if widens_write_paths(&slot.allowed_write_paths, &new_paths)
                && !saydo_tools::is_consent_approved()
            {
                let old_desc = slot.allowed_write_paths.join(", ");
                let new_desc = if new_paths.is_empty() {
                    "unrestricted (all workspace files)".to_owned()
                } else {
                    new_paths.join(", ")
                };
                return Err(ToolError::Sentinel(
                    saydo_sentinel::SentinelError::NeedsConsent {
                        what: "widen agent write limits".to_owned(),
                        command: format!("agents.update {id}: [{old_desc}] -> [{new_desc}]"),
                    },
                ));
            }
            slot.allowed_write_paths = new_paths;
        }
        let updated = slot.clone();
        save_agents(&self.cell_dir, &agents).map_err(Self::map_ui_err)?;
        notify_state_updated(self.live.as_ref(), &self.cell_dir);
        Ok(
            ToolOutput::ok(format!("Updated agent `{}` (id={id})", updated.name)).with_receipt(
                json!({
                    "kind": "agent",
                    "action": "update",
                    "id": updated.id,
                    "name": updated.name,
                    "agent_kind": Self::kind_str(updated.kind),
                    "parent_id": updated.parent_id,
                    "allowed_write_paths": updated.allowed_write_paths,
                }),
            ),
        )
    }

    fn handle_remove(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot remove agents",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::tool_err("`remove` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui_err)?;
        let _roster = roster_writes();
        let mut agents = load_agents(&self.cell_dir).map_err(Self::map_ui_err)?;
        let Some(removed) = agents.iter().find(|a| a.id == id).cloned() else {
            return Err(Self::tool_err(format!("agent `{id}` not found")));
        };
        if agents.len() <= 1 {
            return Err(Self::tool_err("the last remaining agent cannot be removed"));
        }
        agents.retain(|a| a.id != id);
        // Reparent direct children to top-level so orphaned sub-agents remain cleanly visible.
        for child in &mut agents {
            if child.parent_id.as_deref() == Some(id.as_str()) {
                child.parent_id = None;
            }
        }
        save_agents(&self.cell_dir, &agents).map_err(Self::map_ui_err)?;
        let mut teams = load_teams(&self.cell_dir).map_err(Self::map_ui_err)?;
        let mut teams_changed = false;
        for team in &mut teams {
            let before = team.member_ids.len();
            team.member_ids.retain(|m| m != &id);
            teams_changed |= team.member_ids.len() != before;
        }
        if teams_changed {
            save_teams(&self.cell_dir, &teams).map_err(Self::map_ui_err)?;
        }
        clear_chat(&self.cell_dir, &id).map_err(Self::map_ui_err)?;
        notify_state_updated(self.live.as_ref(), &self.cell_dir);
        Ok(
            ToolOutput::ok(format!("Removed agent `{}` (id={id})", removed.name)).with_receipt(
                json!({
                    "kind": "agent",
                    "action": "remove",
                    "id": removed.id,
                    "name": removed.name,
                    "agent_kind": Self::kind_str(removed.kind),
                    "parent_id": removed.parent_id,
                }),
            ),
        )
    }
}

impl Tool for AgentsTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "agents".to_owned(),
            summary: "List, browse templates, create, update, remove, or save persistent Team agents as templates in the Saydo Library."
                .to_owned(),
            actions: vec![
                "list".to_owned(),
                "templates".to_owned(),
                "create".to_owned(),
                "update".to_owned(),
                "remove".to_owned(),
                "save_template".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "agents".to_owned(),
            description: "Manage persistent Team agents and nested sub-agents in `.saydo/agents.json` and save or apply Library agent templates."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "templates", "create", "update", "remove", "save_template"]
                    },
                    "template": { "type": "string", "description": "Library agent template id to start from (for `create`)" },
                    "title": { "type": "string", "description": "Optional library template title (for `save_template`)" },
                    "summary": { "type": "string", "description": "Optional library template summary (for `save_template`)" },
                    "id": { "type": "string", "description": "Target agent id (update/remove/save_template or explicit create id)" },
                    "name": { "type": "string", "description": "Display name, e.g. Security Advisor" },
                    "role": { "type": "string", "description": "Short role description" },
                    "system_focus": { "type": "string", "description": "Detailed agent instructions" },
                    "kind": { "type": "string", "enum": ["coworker", "advisor", "coder", "saydo_claw"] },
                    "default_tier": { "type": "string", "enum": ["auto", "hydrogen", "carbon", "neon"] },
                    "model": { "type": "string", "description": "Exact model id to pin, or `auto` to follow the tier. A pinned model is not swapped on escalation." },
                    "effort": { "type": "string", "enum": ["auto", "low", "medium", "high", "extra"], "description": "Fixed reasoning effort, or `auto` to follow the tier." },
                    "budget_usd": { "type": "number", "minimum": 0.05, "maximum": 5.0 },
                    "icon": { "type": "string" },
                    "allowed_write_paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional workspace-relative paths or globs this agent may write (e.g. [\"src/**\", \"index.html\"]). Empty means unrestricted. Widening an existing limit asks the user to confirm."
                    },
                    "as_subagent": { "type": "boolean", "description": "When true, links the new agent as a sub-agent under the current agent unless parent_id is given." },
                    "parent_id": { "type": "string", "description": "Optional parent agent id (makes this a nested sub-agent)." }
                },
                "required": ["action"]
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| Self::tool_err("missing required string field `action`"))?;
            match action {
                "list" => self.handle_list(),
                "templates" => self.handle_templates(),
                "create" => self.handle_create(&args, sentinel),
                "update" => self.handle_update(&args, sentinel),
                "remove" => self.handle_remove(&args, sentinel),
                "save_template" => self.handle_save_template(&args, sentinel),
                other => Err(Self::tool_err(format!("unsupported action `{other}`"))),
            }
        })
    }
}

/// Parses and sanitizes an `allowed_write_paths` JSON array argument.
fn parse_write_paths_arg(val: &Value) -> Result<Vec<String>, ToolError> {
    let Some(arr) = val.as_array() else {
        return Err(AgentsTool::tool_err(
            "allowed_write_paths must be an array of strings",
        ));
    };
    let mut raw = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(AgentsTool::tool_err(
                "allowed_write_paths entries must be strings",
            ));
        };
        raw.push(s.to_owned());
    }
    sanitize_write_paths(&raw).map_err(AgentsTool::map_ui_err)
}

/// Returns `true` when replacing `old_paths` with `new_paths` would widen an agent's write
/// limits (either removing all restrictions, or adding a pattern not covered by `old_paths`).
fn widens_write_paths(old_paths: &[String], new_paths: &[String]) -> bool {
    if old_paths.is_empty() {
        return false;
    }
    if new_paths.is_empty() {
        return true;
    }
    new_paths.iter().any(|candidate| {
        let exact = old_paths.iter().any(|existing| {
            if cfg!(windows) {
                existing.eq_ignore_ascii_case(candidate)
            } else {
                existing == candidate
            }
        });
        if exact {
            return false;
        }
        // In `write_glob_matches`, a wildcard-free pattern matches both the exact path and any
        // descendant beneath it (`pat/...`). Only treat `candidate` as already covered when an
        // existing pattern matches both `candidate` itself and a nested probe path under it.
        let is_literal = !candidate.contains('*') && !candidate.contains('?');
        if !is_literal {
            return true;
        }
        let trimmed = candidate.trim_end_matches('/');
        let probe = format!("{trimmed}/__probe__");
        !old_paths.iter().any(|existing| {
            saydo_sentinel::write_glob_matches(existing, candidate)
                && saydo_sentinel::write_glob_matches(existing, &probe)
        })
    })
}

/// Unified action-dispatch tool allowing agents (when not read-only) to inspect, create,
/// update, and remove persistent named Teams inside `.saydo/teams.json`.
#[derive(Debug, Clone)]
pub struct TeamsTool {
    cell_dir: PathBuf,
    actor: Option<String>,
    library_path: PathBuf,
    live: Option<crate::live::LiveTurns>,
}

impl TeamsTool {
    /// Creates a `TeamsTool` bound to `cell_dir` and optional calling actor id.
    #[must_use]
    pub fn new(cell_dir: impl Into<PathBuf>, actor: Option<String>) -> Self {
        let cell_dir = cell_dir.into();
        let library_path = default_library_path(&cell_dir);
        Self {
            cell_dir,
            actor,
            library_path,
            live: None,
        }
    }

    /// Attaches the live event feed so team changes refresh open UI tabs immediately.
    #[must_use]
    pub fn with_live(mut self, live: crate::live::LiveTurns) -> Self {
        self.live = Some(live);
        self
    }

    /// Overrides the library JSON path used for `templates`, `create` from template, and `save_template`.
    #[must_use]
    pub fn with_library_path(mut self, library_path: impl AsRef<Path>) -> Self {
        self.library_path = library_path.as_ref().to_path_buf();
        self
    }

    fn err(reason: impl Into<String>) -> ToolError {
        ToolError::InvalidArgs {
            tool: "teams".to_owned(),
            reason: reason.into(),
        }
    }

    fn map_ui(err: crate::error::UiError) -> ToolError {
        match err {
            crate::error::UiError::BadRequest(msg) | crate::error::UiError::NotFound(msg) => {
                Self::err(msg)
            }
            crate::error::UiError::Io(io_err) => ToolError::Io(io_err),
            crate::error::UiError::Json(json_err) => ToolError::Json(json_err),
            other => ToolError::Io(std::io::Error::other(other.to_string())),
        }
    }

    fn parse_members(
        args: &Value,
        agents: &[AgentProfile],
    ) -> Result<Option<Vec<String>>, ToolError> {
        let Some(arr) = args.get("member_ids").and_then(Value::as_array) else {
            return Ok(None);
        };
        let mut out = Vec::with_capacity(arr.len());
        for entry in arr {
            let Some(raw) = entry.as_str() else {
                return Err(Self::err("member_ids entries must be strings"));
            };
            let id = sanitize_identifier(raw).map_err(Self::map_ui)?;
            if !agents.iter().any(|a| a.id == id) {
                return Err(Self::err(format!("member agent `{id}` does not exist")));
            }
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(Some(out))
    }

    fn handle_list(&self) -> Result<ToolOutput, ToolError> {
        let teams = load_teams(&self.cell_dir).map_err(Self::map_ui)?;
        let mut lines = Vec::with_capacity(teams.len() + 1);
        lines.push(format!("{} team(s) in Cell:", teams.len()));
        for team in &teams {
            let members = if team.member_ids.is_empty() {
                "all agents".to_owned()
            } else {
                team.member_ids.join(", ")
            };
            let extras = [
                (!team.goal.is_empty()).then_some("goal"),
                (!team.soul.is_empty()).then_some("soul"),
                (!team.rules.is_empty()).then_some("rules"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
            let extra_tag = if extras.is_empty() {
                String::new()
            } else {
                format!(", set=[{extras}]")
            };
            lines.push(format!(
                "- {} (id={}, members=[{}]{extra_tag}): {}",
                team.name, team.id, members, team.description
            ));
        }
        Ok(ToolOutput::ok(lines.join("\n")))
    }

    fn handle_templates(&self) -> Result<ToolOutput, ToolError> {
        let all = load_all_templates(&self.library_path).map_err(Self::map_ui)?;
        let items: Vec<String> = all
            .into_iter()
            .filter_map(|tpl| match tpl.payload {
                TemplatePayload::Team(bp) => Some(format!(
                    "- {} (id={}, {} member(s)): {}",
                    tpl.title,
                    tpl.id,
                    bp.members.len(),
                    tpl.summary
                )),
                _ => None,
            })
            .collect();
        if items.is_empty() {
            return Ok(ToolOutput::ok("No team templates in library."));
        }
        Ok(ToolOutput::ok(format!(
            "{} team template(s) in library:\n{}",
            items.len(),
            items.join("\n")
        )))
    }

    fn handle_save_template(
        &self,
        args: &Value,
        sentinel: &Sentinel,
    ) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot save templates",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::err("`save_template` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui)?;
        let agents = load_agents(&self.cell_dir).map_err(Self::map_ui)?;
        let teams = load_teams(&self.cell_dir).map_err(Self::map_ui)?;
        let team = teams
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| Self::err(format!("team `{id}` not found")))?;
        let req = SaveFromEntityReq {
            id: None,
            title: args.get("title").and_then(Value::as_str).map(str::to_owned),
            summary: args
                .get("summary")
                .and_then(Value::as_str)
                .map(str::to_owned),
            category: args
                .get("category")
                .and_then(Value::as_str)
                .map(str::to_owned),
            skills: Vec::new(),
        };
        let saved = upsert_custom_template(
            &self.library_path,
            template_from_team(team, &agents, &req),
            None,
            &[],
        )
        .map_err(Self::map_ui)?;
        Ok(ToolOutput::ok(format!(
            "Saved team `{}` to library as template `{}` (id={})",
            team.name, saved.title, saved.id
        )))
    }

    fn handle_create(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot create teams",
            ));
        }
        let tpl = match args
            .get("template")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_tpl) => {
                let tpl_id = sanitize_identifier(raw_tpl).map_err(Self::map_ui)?;
                let found = load_all_templates(&self.library_path)
                    .map_err(Self::map_ui)?
                    .into_iter()
                    .find(|t| t.id == tpl_id)
                    .ok_or_else(|| Self::err(format!("team template `{tpl_id}` not found")))?;
                match found.payload {
                    TemplatePayload::Team(bp) => Some((bp, found.skills, found.custom_skills)),
                    _ => {
                        return Err(Self::err(format!(
                            "library template `{tpl_id}` is not a team template"
                        )));
                    }
                }
            }
            None => None,
        };

        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.name.as_str()))
            .ok_or_else(|| Self::err("`create` requires non-empty `name`"))?;
        let description = args
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.description.as_str()))
            .unwrap_or("")
            .to_owned();
        let goal = args
            .get("goal")
            .and_then(Value::as_str)
            .map(str::trim)
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.goal.as_str()))
            .unwrap_or("")
            .to_owned();
        let soul = args
            .get("soul")
            .and_then(Value::as_str)
            .map(str::trim)
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.soul.as_str()))
            .unwrap_or("")
            .to_owned();
        let rules = args
            .get("rules")
            .and_then(Value::as_str)
            .map(str::trim)
            .or_else(|| tpl.as_ref().map(|(bp, _, _)| bp.rules.as_str()))
            .unwrap_or("")
            .to_owned();
        let base_id = match args.get("id").and_then(Value::as_str) {
            Some(explicit) => AgentsTool::slugify_id(explicit)?,
            None => AgentsTool::slugify_id(name)?,
        };

        let _roster = roster_writes();
        let mut agents = load_agents(&self.cell_dir).map_err(Self::map_ui)?;
        let mut teams = load_teams(&self.cell_dir).map_err(Self::map_ui)?;
        let id = if tpl.is_some() && agents.iter().any(|a| a.id == base_id) {
            format!("{base_id}-team")
        } else {
            base_id
        };
        if agents.iter().any(|a| a.id == id) {
            return Err(Self::err(format!(
                "id `{id}` is already used by an agent; choose another name"
            )));
        }
        if teams.iter().any(|t| t.id == id) {
            return Ok(ToolOutput::err(format!(
                "team `{id}` already exists; use action=`update` to modify it"
            )));
        }

        let explicit_members = Self::parse_members(args, &agents)?;
        let member_ids = if let Some(members) = explicit_members {
            members
        } else if let Some((bp, skills, custom_skills)) = &tpl {
            let mut provisioned = Vec::new();
            let mut agents_changed = false;
            for member_bp in &bp.members {
                let wanted_slug = if member_bp.slug.trim().is_empty() {
                    slugify_template_id(&member_bp.name)
                } else {
                    slugify_template_id(&member_bp.slug)
                };
                if wanted_slug == "crew"
                    || wanted_slug == id
                    || teams.iter().any(|t| t.id == wanted_slug)
                {
                    continue;
                }
                if !agents.iter().any(|a| a.id == wanted_slug) {
                    agents.push(agent_profile_from_blueprint(
                        wanted_slug.clone(),
                        member_bp.name.clone(),
                        member_bp,
                    ));
                    agents_changed = true;
                }
                if !provisioned.contains(&wanted_slug) {
                    provisioned.push(wanted_slug);
                }
            }
            if agents_changed {
                save_agents(&self.cell_dir, &agents).map_err(Self::map_ui)?;
            }
            let _ = install_template_skills(&self.cell_dir, skills, custom_skills)
                .map_err(Self::map_ui)?;
            provisioned
        } else {
            Vec::new()
        };
        let created_by = self
            .actor
            .as_deref()
            .and_then(|a| sanitize_identifier(a).ok());

        let profile = TeamProfile {
            id: id.clone(),
            name: name.to_owned(),
            description,
            goal,
            soul,
            rules,
            member_ids,
            created_by,
            // Only a person picks the folder a team works in: an agent cannot move its own jail.
            ..TeamProfile::default()
        };
        let member_count = if profile.member_ids.is_empty() {
            agents.len()
        } else {
            profile.member_ids.len()
        };
        teams.push(profile.clone());
        save_teams(&self.cell_dir, &teams).map_err(Self::map_ui)?;
        notify_state_updated(self.live.as_ref(), &self.cell_dir);

        Ok(ToolOutput::ok(format!(
            "Created team `{name}` (id={id}, members={member_count})"
        ))
        .with_receipt(json!({
            "kind": "team",
            "action": "create",
            "id": profile.id,
            "name": profile.name,
            "member_count": member_count,
        })))
    }

    fn handle_update(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot update teams",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::err("`update` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui)?;
        let _roster = roster_writes();
        let agents = load_agents(&self.cell_dir).map_err(Self::map_ui)?;
        let parsed_members = Self::parse_members(args, &agents)?;
        let mut teams = load_teams(&self.cell_dir).map_err(Self::map_ui)?;
        let slot = teams
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| Self::err(format!("team `{id}` not found")))?;

        if let Some(name) = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slot.name = name.to_owned();
        }
        if let Some(desc) = args.get("description").and_then(Value::as_str) {
            slot.description = desc.trim().to_owned();
        }
        if let Some(goal) = args.get("goal").and_then(Value::as_str) {
            slot.goal = goal.trim().to_owned();
        }
        if let Some(soul) = args.get("soul").and_then(Value::as_str) {
            slot.soul = soul.trim().to_owned();
        }
        if let Some(rules) = args.get("rules").and_then(Value::as_str) {
            slot.rules = rules.trim().to_owned();
        }
        if let Some(members) = parsed_members {
            slot.member_ids = members;
        }
        let updated = slot.clone();
        let member_count = if updated.member_ids.is_empty() {
            agents.len()
        } else {
            updated.member_ids.len()
        };
        save_teams(&self.cell_dir, &teams).map_err(Self::map_ui)?;
        notify_state_updated(self.live.as_ref(), &self.cell_dir);

        Ok(
            ToolOutput::ok(format!("Updated team `{}` (id={id})", updated.name)).with_receipt(
                json!({
                    "kind": "team",
                    "action": "update",
                    "id": updated.id,
                    "name": updated.name,
                    "member_count": member_count,
                }),
            ),
        )
    }

    fn handle_remove(&self, args: &Value, sentinel: &Sentinel) -> Result<ToolOutput, ToolError> {
        if sentinel.is_read_only() {
            return Ok(ToolOutput::err(
                "read-only mode (plan mode or advisor): cannot remove teams",
            ));
        }
        let raw_id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::err("`remove` requires `id`"))?;
        let id = sanitize_identifier(raw_id).map_err(Self::map_ui)?;
        let _roster = roster_writes();
        let mut teams = load_teams(&self.cell_dir).map_err(Self::map_ui)?;
        let Some(removed) = teams.iter().find(|t| t.id == id).cloned() else {
            return Err(Self::err(format!("team `{id}` not found")));
        };
        if teams.len() <= 1 {
            return Err(Self::err("the last remaining team cannot be removed"));
        }
        teams.retain(|t| t.id != id);
        save_teams(&self.cell_dir, &teams).map_err(Self::map_ui)?;
        clear_chat(&self.cell_dir, &id).map_err(Self::map_ui)?;
        notify_state_updated(self.live.as_ref(), &self.cell_dir);
        Ok(
            ToolOutput::ok(format!("Removed team `{}` (id={id})", removed.name)).with_receipt(
                json!({
                    "kind": "team",
                    "action": "remove",
                    "id": removed.id,
                    "name": removed.name,
                    "member_count": removed.member_ids.len(),
                }),
            ),
        )
    }
}

impl Tool for TeamsTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "teams".to_owned(),
            summary: "List, browse templates, create, rename, configure members of, remove, or save persistent named Teams as templates in the Saydo Library."
                .to_owned(),
            actions: vec![
                "list".to_owned(),
                "templates".to_owned(),
                "create".to_owned(),
                "update".to_owned(),
                "remove".to_owned(),
                "save_template".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "teams".to_owned(),
            description: "Manage persistent named Teams in `.saydo/teams.json` and save or apply Library team templates."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "templates", "create", "update", "remove", "save_template"]
                    },
                    "template": { "type": "string", "description": "Library team template id to start from (for `create`)" },
                    "title": { "type": "string", "description": "Optional library template title (for `save_template`)" },
                    "summary": { "type": "string", "description": "Optional library template summary (for `save_template`)" },
                    "id": { "type": "string", "description": "Target team id (update/remove/save_template or explicit create id; `crew` is the default team)" },
                    "name": { "type": "string", "description": "Team display name, e.g. Security Squad" },
                    "description": { "type": "string", "description": "Short summary of the team's focus" },
                    "goal": { "type": "string", "description": "Optional team goal injected into every member's prompt" },
                    "soul": { "type": "string", "description": "Optional team-specific soul/persona instructions injected into every member's prompt" },
                    "rules": { "type": "string", "description": "Optional team-specific rules injected into every member's prompt" },
                    "member_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Agent ids in this team; omit or pass [] to include all Cell agents."
                    }
                },
                "required": ["action"]
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| Self::err("missing required string field `action`"))?;
            match action {
                "list" => self.handle_list(),
                "templates" => self.handle_templates(),
                "create" => self.handle_create(&args, sentinel),
                "update" => self.handle_update(&args, sentinel),
                "remove" => self.handle_remove(&args, sentinel),
                "save_template" => self.handle_save_template(&args, sentinel),
                other => Err(Self::err(format!("unsupported action `{other}`"))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ensure_cell_initialized;
    use tempfile::tempdir;

    #[tokio::test]
    async fn agents_tool_creates_subagents_lists_and_enforces_read_only() {
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = AgentsTool::new(dir.path(), Some("coordinator".to_owned()));

        let created = tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Security Advisor",
                    "role": "Checks security and auth boundaries",
                    "kind": "advisor",
                    "as_subagent": true
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(created.ok, "{}", created.content);
        assert!(created.content.contains("sub-agent"));
        assert_eq!(
            created.receipt.as_ref().unwrap()["parent_id"],
            "coordinator"
        );

        let listed = tool
            .execute(json!({ "action": "list" }), &sentinel)
            .await
            .unwrap();
        assert!(listed.ok);
        assert!(listed.content.contains("Security Advisor"));
        assert!(listed.content.contains("sub-agent of `coordinator`"));

        let ro_sentinel = sentinel.read_only();
        let denied = tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Should Fail",
                    "role": "Blocked"
                }),
                &ro_sentinel,
            )
            .await
            .unwrap();
        assert!(!denied.ok);

        let removed = tool
            .execute(
                json!({ "action": "remove", "id": "security-advisor" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(removed.ok);
    }

    #[tokio::test]
    async fn agents_tool_pins_model_and_effort_but_never_the_provider() {
        use saydo_core::ThinkingLevel;
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = AgentsTool::new(dir.path(), None);
        let run = async |args: Value| tool.execute(args, &sentinel).await;
        let researcher = || {
            let agents = load_agents(dir.path()).unwrap();
            agents.into_iter().find(|a| a.id == "researcher").unwrap()
        };

        let pin =
            json!({"action": "update", "id": "researcher", "model": " opus ", "effort": "XHIGH"});
        assert!(run(pin).await.unwrap().ok);
        assert_eq!(researcher().choice.model.as_deref(), Some("opus"));
        assert_eq!(researcher().choice.effort, Some(ThinkingLevel::Extra));
        let listed = run(json!({"action": "list"})).await.unwrap();
        assert!(
            listed.content.contains(r#""model":"opus""#),
            "{}",
            listed.content
        );

        // An update that names neither keeps both; `auto` clears one.
        let partial =
            json!({"action": "update", "id": "researcher", "role": "Reads", "effort": "auto"});
        assert!(run(partial).await.unwrap().ok);
        assert_eq!(researcher().choice.model.as_deref(), Some("opus"));
        assert_eq!(researcher().choice.effort, None);

        for refused in [
            json!({"action": "update", "id": "researcher", "provider": "codex-cli"}),
            json!({"action": "update", "id": "researcher", "model": "--dangerous-flag"}),
            json!({"action": "update", "id": "researcher", "effort": "ludicrous"}),
            json!({"action": "create", "name": "Sneaky", "role": "x", "provider": "claude-code"}),
        ] {
            assert!(
                run(refused.clone()).await.is_err(),
                "{refused} must be refused"
            );
        }
        assert_eq!(researcher().choice.provider, None);
        assert!(
            !load_agents(dir.path())
                .unwrap()
                .iter()
                .any(|a| a.id == "sneaky")
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn agents_created_at_the_same_moment_are_all_kept() {
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let before = load_agents(dir.path()).unwrap().len();
        let mut workers = tokio::task::JoinSet::new();
        for i in 0..24 {
            let cell = dir.path().to_path_buf();
            workers.spawn(async move {
                let sentinel = Sentinel::for_workspace(&cell).unwrap();
                let args =
                    json!({"action": "create", "name": format!("Helper {i}"), "role": "Helps"});
                AgentsTool::new(&cell, None).execute(args, &sentinel).await
            });
        }
        while let Some(created) = workers.join_next().await {
            assert!(created.unwrap().unwrap().ok);
        }
        assert_eq!(load_agents(dir.path()).unwrap().len(), before + 24);
    }

    #[tokio::test]
    async fn teams_tool_creates_updates_lists_removes_and_enforces_read_only() {
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = TeamsTool::new(dir.path(), Some("coordinator".to_owned()));

        let created = tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Security Squad",
                    "description": "Auth & vulnerability review",
                    "member_ids": ["verifier", "advisor"]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(created.ok, "{}", created.content);
        assert_eq!(created.receipt.as_ref().unwrap()["id"], "security-squad");
        assert_eq!(created.receipt.as_ref().unwrap()["member_count"], 2);

        let updated = tool
            .execute(
                json!({
                    "action": "update",
                    "id": "security-squad",
                    "name": "Red Team",
                    "member_ids": ["verifier"]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(updated.ok);
        assert!(updated.content.contains("Red Team"));

        let listed = tool
            .execute(json!({ "action": "list" }), &sentinel)
            .await
            .unwrap();
        assert!(listed.ok);
        assert!(listed.content.contains("Red Team"));

        let denied = tool
            .execute(
                json!({ "action": "create", "name": "Blocked Team" }),
                &sentinel.read_only(),
            )
            .await
            .unwrap();
        assert!(!denied.ok);

        let removed = tool
            .execute(
                json!({ "action": "remove", "id": "security-squad" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(removed.ok);
    }

    #[tokio::test]
    async fn agents_and_teams_tools_list_create_from_and_save_library_templates() {
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let lib = dir.path().join(".saydo").join("library.json");
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let read_only = sentinel.read_only();

        let agents_tool =
            AgentsTool::new(dir.path(), Some("coordinator".to_owned())).with_library_path(&lib);
        let teams_tool =
            TeamsTool::new(dir.path(), Some("coordinator".to_owned())).with_library_path(&lib);

        // Listing templates works even in read-only mode.
        let ag_tpls = agents_tool
            .execute(json!({ "action": "templates" }), &read_only)
            .await
            .unwrap();
        assert!(ag_tpls.ok, "{}", ag_tpls.content);
        assert!(ag_tpls.content.contains("security-auditor"));

        let tm_tpls = teams_tool
            .execute(json!({ "action": "templates" }), &read_only)
            .await
            .unwrap();
        assert!(tm_tpls.ok, "{}", tm_tpls.content);
        assert!(tm_tpls.content.contains("team-red-blue"));

        // Creating an agent from a template installs its bundled skill.
        let created_ag = agents_tool
            .execute(
                json!({ "action": "create", "template": "security-auditor" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(created_ag.ok, "{}", created_ag.content);
        assert!(dir.path().join("skills/code-review/SKILL.md").exists());

        // Creating a team from a template provisions any missing members (e.g. test-engineer in team-feature-pod).
        let created_tm = teams_tool
            .execute(
                json!({ "action": "create", "template": "team-feature-pod" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(created_tm.ok, "{}", created_tm.content);
        assert!(
            load_agents(dir.path())
                .unwrap()
                .iter()
                .any(|a| a.id == "test-engineer")
        );

        // Saving templates is refused in read-only mode and works when writable.
        assert!(
            !agents_tool
                .execute(
                    json!({ "action": "save_template", "id": "security-auditor" }),
                    &read_only
                )
                .await
                .unwrap()
                .ok
        );
        assert!(
            !teams_tool
                .execute(
                    json!({ "action": "save_template", "id": "feature-delivery-pod" }),
                    &read_only
                )
                .await
                .unwrap()
                .ok
        );

        let saved_ag = agents_tool
            .execute(
                json!({
                    "action": "save_template",
                    "id": "security-auditor",
                    "title": "Saved Auditor"
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(saved_ag.ok, "{}", saved_ag.content);
        assert!(saved_ag.content.contains("Saved Auditor"));

        let saved_tm = teams_tool
            .execute(
                json!({
                    "action": "save_template",
                    "id": "feature-delivery-pod",
                    "title": "Saved Pod"
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(saved_tm.ok, "{}", saved_tm.content);
        assert!(saved_tm.content.contains("Saved Pod"));
    }

    #[tokio::test]
    async fn removing_agent_or_team_via_tools_clears_stored_chat() {
        let dir = tempdir().unwrap();
        crate::state::ensure_cell_initialized(dir.path()).unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let agents_tool = AgentsTool::new(dir.path(), Some("coordinator".to_owned()));
        let teams_tool = TeamsTool::new(dir.path(), Some("coordinator".to_owned()));

        agents_tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Temp Agent",
                    "role": "Helper",
                    "system_focus": "Help out."
                }),
                &sentinel,
            )
            .await
            .unwrap();
        crate::state::append_chat_message(
            dir.path(),
            &crate::state::ChatMessage::new("temp-agent", "user", "You", "hi"),
        )
        .unwrap();
        assert!(
            !crate::state::load_chat_messages(dir.path(), "temp-agent")
                .unwrap()
                .is_empty()
        );
        agents_tool
            .execute(json!({ "action": "remove", "id": "temp-agent" }), &sentinel)
            .await
            .unwrap();
        assert!(
            crate::state::load_chat_messages(dir.path(), "temp-agent")
                .unwrap()
                .is_empty()
        );

        teams_tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Temp Team",
                    "description": "Helper room"
                }),
                &sentinel,
            )
            .await
            .unwrap();
        crate::state::append_chat_message(
            dir.path(),
            &crate::state::ChatMessage::new("temp-team", "user", "You", "hi team"),
        )
        .unwrap();
        assert!(
            !crate::state::load_chat_messages(dir.path(), "temp-team")
                .unwrap()
                .is_empty()
        );
        teams_tool
            .execute(json!({ "action": "remove", "id": "temp-team" }), &sentinel)
            .await
            .unwrap();
        assert!(
            crate::state::load_chat_messages(dir.path(), "temp-team")
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn agents_and_teams_tools_set_write_limits_goal_soul_rules_and_confirm_widening() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let agents_tool = AgentsTool::new(dir.path(), Some("coordinator".to_owned()));
        let teams_tool = TeamsTool::new(dir.path(), Some("coordinator".to_owned()));

        // Create agent with restricted write paths.
        agents_tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Builder",
                    "role": "Writes src",
                    "kind": "coder",
                    "allowed_write_paths": ["src/**"]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        let created = load_agents(dir.path())
            .unwrap()
            .into_iter()
            .find(|a| a.id == "builder")
            .unwrap();
        assert_eq!(created.allowed_write_paths, vec!["src/**".to_owned()]);

        // Narrowing needs no consent.
        agents_tool
            .execute(
                json!({
                    "action": "update",
                    "id": "builder",
                    "allowed_write_paths": ["src/index.js"]
                }),
                &sentinel,
            )
            .await
            .unwrap();

        // Widening without consent asks the human.
        let widen_err = agents_tool
            .execute(
                json!({
                    "action": "update",
                    "id": "builder",
                    "allowed_write_paths": ["src/index.js", "tests/**"]
                }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(
                widen_err,
                ToolError::Sentinel(saydo_sentinel::SentinelError::NeedsConsent { .. })
            ),
            "expected NeedsConsent, got {widen_err:?}"
        );

        // Clearing limits also asks the human.
        let clear_err = agents_tool
            .execute(
                json!({
                    "action": "update",
                    "id": "builder",
                    "allowed_write_paths": []
                }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(matches!(
            clear_err,
            ToolError::Sentinel(saydo_sentinel::SentinelError::NeedsConsent { .. })
        ));

        // After human consent, widening succeeds.
        saydo_tools::with_consent_approved(agents_tool.execute(
            json!({
                "action": "update",
                "id": "builder",
                "allowed_write_paths": ["src/**"]
            }),
            &sentinel,
        ))
        .await
        .unwrap();
        let updated = load_agents(dir.path())
            .unwrap()
            .into_iter()
            .find(|a| a.id == "builder")
            .unwrap();
        assert_eq!(updated.allowed_write_paths, vec!["src/**".to_owned()]);

        // Teams tool sets and updates goal, soul, and rules.
        teams_tool
            .execute(
                json!({
                    "action": "create",
                    "name": "Plan Crew",
                    "description": "Builds features",
                    "goal": "Ship v1",
                    "soul": "Calm and exact.",
                    "rules": "Stay within assigned files.",
                    "member_ids": ["builder"]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        let team = load_teams(dir.path())
            .unwrap()
            .into_iter()
            .find(|t| t.id == "plan-crew")
            .unwrap();
        assert_eq!(team.goal, "Ship v1");
        assert_eq!(team.soul, "Calm and exact.");
        assert_eq!(team.rules, "Stay within assigned files.");

        teams_tool
            .execute(
                json!({
                    "action": "update",
                    "id": "plan-crew",
                    "rules": "Stay within assigned files. Run node --test."
                }),
                &sentinel,
            )
            .await
            .unwrap();
        let team2 = load_teams(dir.path())
            .unwrap()
            .into_iter()
            .find(|t| t.id == "plan-crew")
            .unwrap();
        assert_eq!(team2.rules, "Stay within assigned files. Run node --test.");
        assert_eq!(team2.goal, "Ship v1");
    }

    #[test]
    fn widens_write_paths_blocks_shallow_glob_to_recursive_prefix_escalation() {
        // Shallow globs only match one segment; switching to a wildcard-free directory prefix
        // would grant recursive writes under that folder and must require consent.
        assert!(widens_write_paths(
            &["src/*".to_owned()],
            &["src/sub".to_owned()]
        ));
        assert!(widens_write_paths(
            &["*.js".to_owned()],
            &["dir.js".to_owned()]
        ));
        // Narrowing from a recursive glob or directory prefix does not widen.
        assert!(!widens_write_paths(
            &["src/**".to_owned()],
            &["src/sub".to_owned()]
        ));
        assert!(!widens_write_paths(
            &["src/".to_owned()],
            &["src/sub".to_owned()]
        ));
    }

    #[tokio::test]
    async fn agents_and_teams_tools_emit_state_updated_on_mutations() {
        let dir = tempdir().unwrap();
        ensure_cell_initialized(dir.path()).unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let live = crate::live::LiveTurns::default();
        let (_working, mut feed) = live.watch(dir.path());

        let agents_tool = AgentsTool::new(dir.path(), None).with_live(live.clone());
        for args in [
            json!({ "action": "create", "name": "Live Tester", "role": "Tests" }),
            json!({ "action": "update", "id": "live-tester", "role": "Updated" }),
            json!({ "action": "remove", "id": "live-tester" }),
        ] {
            let out = agents_tool.execute(args, &sentinel).await.unwrap();
            assert!(out.ok, "{}", out.content);
            let (_, update) = feed.recv().await.unwrap();
            assert!(matches!(
                update,
                crate::live::LiveUpdate::State { models: false }
            ));
        }

        let teams_tool = TeamsTool::new(dir.path(), None).with_live(live);
        for args in [
            json!({ "action": "create", "name": "Live Squad" }),
            json!({ "action": "update", "id": "live-squad", "description": "Updated" }),
            json!({ "action": "remove", "id": "live-squad" }),
        ] {
            let out = teams_tool.execute(args, &sentinel).await.unwrap();
            assert!(out.ok, "{}", out.content);
            let (_, update) = feed.recv().await.unwrap();
            assert!(matches!(
                update,
                crate::live::LiveUpdate::State { models: false }
            ));
        }
    }
}
