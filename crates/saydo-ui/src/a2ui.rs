//! A2UI v1.0 support for Saydo: validated declarative UI surfaces, the `ui` agent tool,
//! client-action handling, and real-state hydration for `saydo.catalog/v1` components.
//!
//! Surfaces are stored as plain JSON files under `<cell>/.saydo/surfaces/<id>.json`.
//! All payloads pass through strict parsing/integrity/cycle checks, an explicit catalog
//! allowlist, offline media URL checks, and `Sentinel` output scrubbing before persistence
//! or broadcast over `/api/events`.

use crate::error::UiError;
use crate::live::LiveTurns;
use crate::state::{CellConfig, sanitize_identifier};
use saydo_core::EventLedger;
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::Sentinel;
use saydo_tools::{Tool, ToolError, ToolFuture, ToolOutput, vcs_summary};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_GLOBAL_DEPTH: usize = 50;
const MAX_FUNC_CALL_DEPTH: usize = 5;

/// Client capabilities advertised at `/api/a2ui/capabilities`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClientCapabilities {
    #[serde(default, rename = "supportedCatalogIds")]
    pub supported_catalog_ids: Vec<String>,
    #[serde(
        default,
        rename = "inlineCatalogs",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub inline_catalogs: Vec<Value>,
}

/// A single A2UI v1.0 server-to-client message envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A2uiMessage {
    pub version: String,
    #[serde(flatten)]
    pub payload: A2uiPayload,
}

/// Typed payload of a server-to-client A2UI message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum A2uiPayload {
    CreateSurface(CreateSurfacePayload),
    UpdateComponents(UpdateComponentsPayload),
    UpdateDataModel(UpdateDataModelPayload),
    DeleteSurface(DeleteSurfacePayload),
    CallFunction(CallFunctionPayload),
    ActionResponse(ActionResponsePayload),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSurfacePayload {
    pub create_surface: CreateSurfaceData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSurfaceData {
    pub surface_id: String,
    pub catalog_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_properties: Option<Value>,
    #[serde(default)]
    pub send_data_model: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_model: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateComponentsPayload {
    pub update_components: UpdateComponentsData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateComponentsData {
    pub surface_id: String,
    pub components: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDataModelPayload {
    pub update_data_model: UpdateDataModelData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDataModelData {
    pub surface_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSurfacePayload {
    pub delete_surface: DeleteSurfaceData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSurfaceData {
    pub surface_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallFunctionPayload {
    pub call_function: Value,
    pub function_call_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResponsePayload {
    pub action_response: Value,
}

/// Client-to-server A2UI v1.0 message envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientMessage {
    pub version: String,
    #[serde(flatten)]
    pub payload: ClientPayload,
}

/// Typed payload of a client-to-server A2UI message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ClientPayload {
    Action(ActionPayload),
    FunctionResponse(FunctionResponsePayload),
    Error(ErrorPayload),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionPayload {
    pub action: ActionData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionData {
    pub name: String,
    pub surface_id: String,
    pub source_component_id: String,
    pub timestamp: String,
    pub context: HashMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub want_response: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionResponsePayload {
    pub function_response: FunctionResponseData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionResponseData {
    pub function_call_id: String,
    pub call: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub error: ErrorData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorData {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_call_id: Option<String>,
}

/// Wire protocol version supported by Saydo.
pub const A2UI_PROTOCOL_VERSION: &str = "1.0";
/// Standard A2UI v1.0 Basic Catalog URI.
pub const BASIC_CATALOG_ID: &str =
    "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";
/// Saydo domain catalog URI (`SaydoDiffCard`, `SaydoFileRef`, `SaydoPlanCard`, `SaydoMetricsRow`).
pub const SAYDO_CATALOG_ID: &str = "https://saydo.local/catalogs/saydo/v1/catalog.json";

/// Pre-approved A2UI v1.0 Basic Catalog component names.
pub const BASIC_COMPONENTS: &[&str] = &[
    "Text",
    "Row",
    "Column",
    "Button",
    "TextField",
    "Card",
    "Divider",
    "List",
    "CheckBox",
    "Icon",
    "Tabs",
    "Modal",
    "Slider",
    "ChoicePicker",
    "DateTimeInput",
    "Image",
    "Video",
    "AudioPlayer",
];

/// Saydo-native catalog components backed strictly by real server state.
pub const SAYDO_COMPONENTS: &[&str] = &[
    "SaydoDiffCard",
    "SaydoFileRef",
    "SaydoPlanCard",
    "SaydoMetricsRow",
];

const MAX_SURFACE_COMPONENTS: usize = 250;
const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
const MEDIA_COMPONENTS: &[&str] = &["Image", "Video", "AudioPlayer"];
const SAFE_DATA_IMAGE_PREFIXES: &[&str] = &[
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
    "data:image/gif;base64,",
];

// shortcut: process-wide lock for surface persistence; upgrade to per-cell locks if concurrent surface writes become hot.
fn surface_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Returns Saydo's advertised A2UI v1.0 client capabilities.
#[must_use]
pub fn client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        supported_catalog_ids: vec![BASIC_CATALOG_ID.to_owned(), SAYDO_CATALOG_ID.to_owned()],
        inline_catalogs: Vec::new(),
    }
}

/// Returns `true` if `catalog_id` is accepted by Saydo.
#[must_use]
pub fn is_supported_catalog(catalog_id: &str) -> bool {
    let trimmed = catalog_id.trim();
    trimmed.is_empty() || trimmed == BASIC_CATALOG_ID || trimmed == SAYDO_CATALOG_ID
}

/// Returns `true` if `name` is in the Basic Catalog or `saydo.catalog/v1`.
#[must_use]
pub fn is_allowed_component(name: &str) -> bool {
    BASIC_COMPONENTS.contains(&name) || SAYDO_COMPONENTS.contains(&name)
}

/// Persisted snapshot of one A2UI surface stored in `<cell>/.saydo/surfaces/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A2uiSurfaceState {
    pub schema_version: String,
    pub surface_id: String,
    pub channel_id: String,
    pub actor: String,
    pub catalog_id: String,
    #[serde(default)]
    pub components: Vec<Value>,
    #[serde(default = "empty_object")]
    pub data_model: Value,
    #[serde(default)]
    pub send_data_model: bool,
    pub updated_at_ms: u64,
    /// Server-hydrated read-only facts for `saydo.catalog/v1` components (never persisted as truth).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saydo_state: Option<Value>,
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

fn surfaces_root(cell_dir: &Path) -> PathBuf {
    cell_dir.join(".saydo").join("surfaces")
}

fn surface_path(cell_dir: &Path, surface_id: &str) -> Result<PathBuf, UiError> {
    let clean = sanitize_identifier(surface_id)?;
    Ok(surfaces_root(cell_dir).join(format!("{clean}.json")))
}

fn is_safe_media_url(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    if SAFE_DATA_IMAGE_PREFIXES
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return true;
    }
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
        || lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("data:")
    {
        return false;
    }
    // Allow only relative local paths without parent traversal.
    let rel = Path::new(s);
    !rel.is_absolute()
        && !s.contains('\\')
        && rel.components().all(|c| !matches!(c, Component::ParentDir))
}

fn extract_component_type(comp: &Value) -> Option<&str> {
    let obj = comp.as_object()?;
    if let Some(name) = obj.get("component").and_then(Value::as_str) {
        return Some(name);
    }
    if let Some(nested) = obj.get("component").and_then(Value::as_object) {
        return nested.keys().next().map(String::as_str);
    }
    None
}

fn extract_string_or_literal(val: &Value) -> Option<&str> {
    if let Some(s) = val.as_str() {
        return Some(s);
    }
    let obj = val.as_object()?;
    obj.get("literalString")
        .or_else(|| obj.get("literal"))
        .and_then(Value::as_str)
}

fn validate_components(components: &[Value], allow_dangling: bool) -> Result<(), UiError> {
    if components.len() > MAX_SURFACE_COMPONENTS {
        return Err(UiError::BadRequest(format!(
            "A2UI surface exceeds limit of {MAX_SURFACE_COMPONENTS} components"
        )));
    }
    for comp in components {
        let comp_type = extract_component_type(comp).ok_or_else(|| {
            UiError::BadRequest(
                "A2UI component entry must specify a string `component` type".to_owned(),
            )
        })?;
        if !is_allowed_component(comp_type) {
            return Err(UiError::BadRequest(format!(
                "A2UI component `{comp_type}` is not in Saydo's approved catalog"
            )));
        }
        let Some(obj) = comp.as_object() else {
            continue;
        };
        if obj
            .get("id")
            .and_then(Value::as_str)
            .is_none_or(|id| id.trim().is_empty())
        {
            return Err(UiError::BadRequest(
                "A2UI component entry must have a non-empty string `id`".to_owned(),
            ));
        }
        if MEDIA_COMPONENTS.contains(&comp_type)
            && let Some(url) = obj.get("url").and_then(extract_string_or_literal)
            && !is_safe_media_url(url)
        {
            return Err(UiError::BadRequest(format!(
                "External media URL blocked in `{comp_type}`: only local relative paths or data:image URIs are allowed"
            )));
        }
        if let Err(err) = validate_recursion_and_paths(comp) {
            return Err(UiError::BadRequest(format!(
                "A2UI component validation failed: {err}"
            )));
        }
    }
    check_component_graph(components, allow_dangling)
}

fn is_valid_relaxed_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'~' => {
                if i + 1 >= bytes.len() || !matches!(bytes[i + 1], b'0' | b'1') {
                    return false;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    true
}

fn validate_recursion_and_paths(data: &Value) -> Result<(), String> {
    fn walk(item: &Value, depth: usize, func_depth: usize) -> Result<(), String> {
        if depth > MAX_GLOBAL_DEPTH {
            return Err(format!("global nesting depth exceeds {MAX_GLOBAL_DEPTH}"));
        }
        match item {
            Value::Array(arr) => {
                for x in arr {
                    walk(x, depth + 1, func_depth)?;
                }
            }
            Value::Object(map) => {
                let next_func_depth = if map.contains_key("call") && map.contains_key("args") {
                    if func_depth + 1 > MAX_FUNC_CALL_DEPTH {
                        return Err(format!("function call depth exceeds {MAX_FUNC_CALL_DEPTH}"));
                    }
                    func_depth + 1
                } else {
                    func_depth
                };
                for (k, v) in map {
                    if k == "path"
                        && let Some(p) = v.as_str()
                        && !is_valid_relaxed_path(p)
                    {
                        return Err(format!("invalid path syntax `{p}`"));
                    }
                    walk(v, depth + 1, next_func_depth)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    walk(data, 0, 0)
}

fn extract_component_refs(component: &Value) -> Vec<(String, String)> {
    let mut refs = Vec::new();
    let Some(obj) = component.as_object() else {
        return refs;
    };
    for key in ["child", "activeTab", "trigger", "content"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            refs.push((s.to_owned(), key.to_owned()));
        }
    }
    for key in ["tabs", "tabItems"] {
        if let Some(items) = obj.get(key).and_then(Value::as_array) {
            for (i, item) in items.iter().enumerate() {
                if let Some(cid) = item.get("child").and_then(Value::as_str) {
                    refs.push((cid.to_owned(), format!("{key}[{i}].child")));
                }
            }
        }
    }
    if let Some(val) = obj.get("children") {
        match val {
            Value::Array(arr) => {
                for (i, item) in arr.iter().enumerate() {
                    if let Some(s) = item.as_str() {
                        refs.push((s.to_owned(), format!("children[{i}]")));
                    }
                }
            }
            Value::Object(o) => {
                if let Some(cid) = o.get("componentId").and_then(Value::as_str) {
                    refs.push((cid.to_owned(), "children.componentId".to_owned()));
                }
            }
            _ => {}
        }
    }
    refs
}

fn check_component_graph(components: &[Value], allow_dangling: bool) -> Result<(), UiError> {
    let mut ids: HashSet<&str> = HashSet::new();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut errors = Vec::new();

    for comp in components {
        let Some(id) = comp.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !ids.insert(id) {
            errors.push(format!("duplicate component id `{id}`"));
        }
        adj.entry(id).or_default();
    }

    if !allow_dangling {
        if !ids.contains("root") {
            errors.push("missing `root` component".to_owned());
        }
        for comp in components {
            let cid = comp.get("id").and_then(Value::as_str).unwrap_or("Unknown");
            for (ref_id, field) in extract_component_refs(comp) {
                if !ids.contains(ref_id.as_str()) {
                    errors.push(format!(
                        "component `{cid}` field `{field}` references unknown `{ref_id}`"
                    ));
                }
            }
        }
    }

    for comp in components {
        let Some(cid) = comp.get("id").and_then(Value::as_str) else {
            continue;
        };
        for (ref_id, field) in extract_component_refs(comp) {
            if ref_id == cid {
                errors.push(format!("component `{cid}` self-references via `{field}`"));
                continue;
            }
            if let Some(target) = ids.get(ref_id.as_str()) {
                adj.entry(cid).or_default().push(target);
            }
        }
    }

    fn dfs<'a>(
        node: &'a str,
        adj: &HashMap<&'a str, Vec<&'a str>>,
        visited: &mut HashSet<&'a str>,
        on_stack: &mut HashSet<&'a str>,
        depth: usize,
        errors: &mut Vec<String>,
    ) {
        if depth > MAX_GLOBAL_DEPTH {
            errors.push(format!(
                "component `{node}` exceeds maximum depth {MAX_GLOBAL_DEPTH}"
            ));
            return;
        }
        visited.insert(node);
        on_stack.insert(node);
        if let Some(neighbors) = adj.get(node) {
            for &nb in neighbors {
                if !visited.contains(nb) {
                    dfs(nb, adj, visited, on_stack, depth + 1, errors);
                } else if on_stack.contains(nb) {
                    errors.push(format!("circular reference involving `{node}` -> `{nb}`"));
                }
            }
        }
        on_stack.remove(node);
    }

    let mut nodes: Vec<&str> = ids.iter().copied().collect();
    nodes.sort_unstable();
    let mut visited = HashSet::new();
    let mut on_stack = HashSet::new();
    for node in nodes {
        if !visited.contains(node) {
            dfs(node, &adj, &mut visited, &mut on_stack, 0, &mut errors);
        }
    }

    if !errors.is_empty() {
        return Err(UiError::BadRequest(format!(
            "A2UI component graph invalid: {}",
            errors.join("; ")
        )));
    }
    Ok(())
}

fn strip_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut in_str = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                in_str = false;
            }
            let c = input[i..].chars().next().unwrap_or('\0');
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        if ch == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
            continue;
        }
        if ch == b',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && matches!(bytes[j], b'}' | b']') {
                i += 1;
                continue;
            }
        }
        let c = input[i..].chars().next().unwrap_or('\0');
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn strip_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let inner = rest.split_once('\n').map_or(rest, |(_, after)| after);
        inner.trim().strip_suffix("```").unwrap_or(inner).trim()
    } else {
        trimmed
    }
}

fn parse_and_fix(body: &str) -> Result<Vec<Value>, String> {
    let parsed: Value = serde_json::from_str(body)
        .or_else(|_| serde_json::from_str(&strip_trailing_commas(body)))
        .map_err(|e| e.to_string())?;
    Ok(match parsed {
        Value::Array(items) => items,
        single => vec![single],
    })
}

/// Re-validates a merged surface component list for missing root, dangling refs, and cycles.
pub(crate) fn validate_merged_components(components: &[Value]) -> Result<(), UiError> {
    if components.len() > MAX_SURFACE_COMPONENTS {
        return Err(UiError::BadRequest(format!(
            "A2UI surface exceeds limit of {MAX_SURFACE_COMPONENTS} components"
        )));
    }
    check_component_graph(components, false)
}

/// Validates a parsed [`A2uiMessage`] against Saydo's supported catalogs and safety rules.
pub fn validate_message(msg: &A2uiMessage) -> Result<(), UiError> {
    if msg.version.trim() != A2UI_PROTOCOL_VERSION && msg.version.trim() != "0.9" {
        return Err(UiError::BadRequest(format!(
            "Unsupported A2UI protocol version `{}` (expected `{A2UI_PROTOCOL_VERSION}`)",
            msg.version
        )));
    }
    match &msg.payload {
        A2uiPayload::CreateSurface(p) => {
            let _ = sanitize_identifier(&p.create_surface.surface_id)?;
            if !is_supported_catalog(&p.create_surface.catalog_id) {
                return Err(UiError::BadRequest(format!(
                    "Unsupported A2UI catalog `{}`",
                    p.create_surface.catalog_id
                )));
            }
            if let Some(comps) = &p.create_surface.components {
                validate_components(comps, false)?;
            }
        }
        A2uiPayload::UpdateComponents(p) => {
            let _ = sanitize_identifier(&p.update_components.surface_id)?;
            validate_components(&p.update_components.components, true)?;
        }
        A2uiPayload::UpdateDataModel(p) => {
            let _ = sanitize_identifier(&p.update_data_model.surface_id)?;
            if let Some(path) = &p.update_data_model.path
                && !path.is_empty()
                && !path.starts_with('/')
            {
                return Err(UiError::BadRequest(format!(
                    "A2UI data model path `{path}` must be a JSON Pointer starting with `/`"
                )));
            }
            if let Some(val) = &p.update_data_model.value
                && validate_recursion_and_paths(val).is_err()
            {
                return Err(UiError::BadRequest(
                    "A2UI data model payload failed recursion check".to_owned(),
                ));
            }
        }
        A2uiPayload::DeleteSurface(p) => {
            let _ = sanitize_identifier(&p.delete_surface.surface_id)?;
        }
        A2uiPayload::CallFunction(_) | A2uiPayload::ActionResponse(_) => {}
    }
    Ok(())
}

/// Parses and validates a JSON, JSONL, or array payload with lightweight recovery
/// (fenced blocks and trailing commas) for minor LLM formatting slips.
pub fn parse_and_validate_messages(raw: &str) -> Result<Vec<A2uiMessage>, UiError> {
    if raw.len() > MAX_PAYLOAD_BYTES {
        return Err(UiError::BadRequest(format!(
            "A2UI payload exceeds {MAX_PAYLOAD_BYTES} bytes"
        )));
    }
    let stripped = strip_code_fence(raw);
    let values = match parse_and_fix(stripped) {
        Ok(vals) => vals,
        Err(first_err) => {
            let lines: Vec<&str> = stripped
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            if lines.len() <= 1 {
                return Err(UiError::BadRequest(format!(
                    "Invalid A2UI JSON payload: {first_err}"
                )));
            }
            let mut parsed = Vec::with_capacity(lines.len());
            for line in lines {
                let mut items = parse_and_fix(line)
                    .map_err(|e| UiError::BadRequest(format!("Invalid A2UI JSONL line: {e}")))?;
                parsed.append(&mut items);
            }
            parsed
        }
    };
    if values.is_empty() {
        return Err(UiError::BadRequest(
            "A2UI payload contained no messages".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity(values.len());
    for val in values {
        let normalized = ensure_envelope_version(val);
        let msg: A2uiMessage = serde_json::from_value(normalized)
            .map_err(|e| UiError::BadRequest(format!("Invalid A2UI message envelope: {e}")))?;
        validate_message(&msg)?;
        out.push(msg);
    }
    Ok(out)
}

fn ensure_envelope_version(mut val: Value) -> Value {
    if let Some(obj) = val.as_object_mut()
        && !obj.contains_key("version")
    {
        obj.insert("version".to_owned(), json!(A2UI_PROTOCOL_VERSION));
    }
    val
}

/// Validates a declarative `kind: "a2ui"` Roam plugin entry file (`surface.jsonl` or JSON array),
/// including the merged component graph for every surface in multi-message sequences.
pub fn validate_a2ui_plugin_file(content: &str) -> Result<usize, UiError> {
    let msgs = parse_and_validate_messages(content)?;
    let mut by_surface: HashMap<String, Vec<Value>> = HashMap::new();
    for msg in &msgs {
        match &msg.payload {
            A2uiPayload::CreateSurface(p) => {
                let comps = p.create_surface.components.clone().unwrap_or_default();
                by_surface.insert(p.create_surface.surface_id.clone(), comps);
            }
            A2uiPayload::UpdateComponents(p) => {
                let comps = by_surface
                    .entry(p.update_components.surface_id.clone())
                    .or_default();
                merge_components(comps, &p.update_components.components);
            }
            _ => {}
        }
    }
    for comps in by_surface.values() {
        if !comps.is_empty() {
            validate_merged_components(comps)?;
        }
    }
    Ok(msgs.len())
}

/// Applies an RFC 6901 JSON Pointer update to `root`.
pub fn apply_json_pointer(root: &mut Value, path: &str, value: Option<Value>) {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        if let Some(v) = value {
            *root = v;
        } else {
            *root = empty_object();
        }
        return;
    }
    let segments: Vec<String> = trimmed
        .trim_start_matches('/')
        .split('/')
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect();
    if segments.is_empty() {
        return;
    }
    if !root.is_object() {
        *root = empty_object();
    }
    let mut cur = root;
    for seg in &segments[..segments.len() - 1] {
        if !cur.is_object() {
            *cur = empty_object();
        }
        let Some(map) = cur.as_object_mut() else {
            return;
        };
        cur = map.entry(seg.clone()).or_insert_with(empty_object);
    }
    let Some(last) = segments.last() else {
        return;
    };
    if let Some(map) = cur.as_object_mut() {
        match value {
            Some(v) => {
                map.insert(last.clone(), v);
            }
            None => {
                map.remove(last);
            }
        }
    }
}

pub(crate) fn merge_components(existing: &mut Vec<Value>, incoming: &[Value]) {
    for next in incoming {
        let Some(id) = next.get("id").and_then(Value::as_str) else {
            continue;
        };
        if let Some(slot) = existing
            .iter_mut()
            .find(|c| c.get("id").and_then(Value::as_str) == Some(id))
        {
            *slot = next.clone();
        } else {
            existing.push(next.clone());
        }
    }
}

fn write_surface_atomic(path: &Path, surface: &A2uiSurfaceState) -> Result<(), UiError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut to_store = surface.clone();
    to_store.saydo_state = None;
    let body = serde_json::to_string_pretty(&to_store)?;
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Loads one surface from disk.
pub fn load_surface(cell_dir: &Path, surface_id: &str) -> Result<A2uiSurfaceState, UiError> {
    let path = surface_path(cell_dir, surface_id)?;
    let raw = std::fs::read_to_string(&path)
        .map_err(|_| UiError::NotFound(format!("A2UI surface `{surface_id}` was not found")))?;
    let surface: A2uiSurfaceState = serde_json::from_str(saydo_core::strip_utf8_bom(&raw))?;
    Ok(surface)
}

/// Loads all persisted surfaces for `cell_dir`, optionally filtered by `channel_id`.
pub fn load_surfaces(
    cell_dir: &Path,
    channel_filter: Option<&str>,
) -> Result<Vec<A2uiSurfaceState>, UiError> {
    let root = surfaces_root(cell_dir);
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(surface) =
                serde_json::from_str::<A2uiSurfaceState>(saydo_core::strip_utf8_bom(&raw))
        {
            if let Some(ch) = channel_filter
                && surface.channel_id != ch
            {
                continue;
            }
            out.push(surface);
        }
    }
    out.sort_by_key(|s| s.updated_at_ms);
    Ok(out)
}

/// Deletes a persisted surface by ID. Returns `true` if a file was removed.
pub fn delete_surface(cell_dir: &Path, surface_id: &str) -> Result<bool, UiError> {
    let _guard = surface_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = surface_path(cell_dir, surface_id)?;
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

/// Validates and applies one [`A2uiMessage`] to `<cell>/.saydo/surfaces/`.
/// Returns the target `surface_id` (if applicable) and the normalized wire JSON.
pub fn apply_message(
    cell_dir: &Path,
    channel_id: &str,
    actor: &str,
    msg: &A2uiMessage,
) -> Result<(Option<String>, Value), UiError> {
    validate_message(msg)?;
    let _guard = surface_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let wire = serde_json::to_value(msg)?;
    match &msg.payload {
        A2uiPayload::CreateSurface(p) => {
            let cs: &CreateSurfaceData = &p.create_surface;
            let clean_id = sanitize_identifier(&cs.surface_id)?;
            let path = surface_path(cell_dir, &clean_id)?;
            let surface = A2uiSurfaceState {
                schema_version: A2UI_PROTOCOL_VERSION.to_owned(),
                surface_id: clean_id.clone(),
                channel_id: channel_id.to_owned(),
                actor: actor.to_owned(),
                catalog_id: if cs.catalog_id.trim().is_empty() {
                    BASIC_CATALOG_ID.to_owned()
                } else {
                    cs.catalog_id.clone()
                },
                components: cs.components.clone().unwrap_or_default(),
                data_model: cs.data_model.clone().unwrap_or_else(empty_object),
                send_data_model: cs.send_data_model,
                updated_at_ms: now_ms(),
                saydo_state: None,
            };
            write_surface_atomic(&path, &surface)?;
            Ok((Some(clean_id), wire))
        }
        A2uiPayload::UpdateComponents(p) => {
            let uc: &UpdateComponentsData = &p.update_components;
            let clean_id = sanitize_identifier(&uc.surface_id)?;
            let path = surface_path(cell_dir, &clean_id)?;
            let mut surface = load_surface_unlocked(&path, &clean_id, channel_id, actor);
            merge_components(&mut surface.components, &uc.components);
            validate_merged_components(&surface.components)?;
            surface.actor = actor.to_owned();
            surface.updated_at_ms = now_ms();
            write_surface_atomic(&path, &surface)?;
            Ok((Some(clean_id), wire))
        }
        A2uiPayload::UpdateDataModel(p) => {
            let ud: &UpdateDataModelData = &p.update_data_model;
            let clean_id = sanitize_identifier(&ud.surface_id)?;
            let path = surface_path(cell_dir, &clean_id)?;
            let mut surface = load_surface_unlocked(&path, &clean_id, channel_id, actor);
            let target_path = ud.path.as_deref().unwrap_or("/");
            apply_json_pointer(&mut surface.data_model, target_path, ud.value.clone());
            check_data_model_size(&surface.data_model)?;
            surface.updated_at_ms = now_ms();
            write_surface_atomic(&path, &surface)?;
            Ok((Some(clean_id), wire))
        }
        A2uiPayload::DeleteSurface(p) => {
            let clean_id = sanitize_identifier(&p.delete_surface.surface_id)?;
            let path = surface_path(cell_dir, &clean_id)?;
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            Ok((Some(clean_id), wire))
        }
        A2uiPayload::CallFunction(_) | A2uiPayload::ActionResponse(_) => Ok((None, wire)),
    }
}

fn load_surface_unlocked(
    path: &Path,
    surface_id: &str,
    channel_id: &str,
    actor: &str,
) -> A2uiSurfaceState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| {
            serde_json::from_str::<A2uiSurfaceState>(saydo_core::strip_utf8_bom(&raw)).ok()
        })
        .unwrap_or_else(|| A2uiSurfaceState {
            schema_version: A2UI_PROTOCOL_VERSION.to_owned(),
            surface_id: surface_id.to_owned(),
            channel_id: channel_id.to_owned(),
            actor: actor.to_owned(),
            catalog_id: BASIC_CATALOG_ID.to_owned(),
            components: Vec::new(),
            data_model: empty_object(),
            send_data_model: false,
            updated_at_ms: now_ms(),
            saydo_state: None,
        })
}

/// Applies a client-to-server A2UI message (`action`, `functionResponse`, or `error`),
/// updating the target surface's data model snapshot if provided.
pub fn record_client_action(
    cell_dir: &Path,
    msg: &ClientMessage,
    data_model_patch: Option<&Value>,
) -> Result<(String, Option<String>, String), UiError> {
    match &msg.payload {
        ClientPayload::Action(p) => {
            let clean_id = sanitize_identifier(&p.action.surface_id)?;
            let _guard = surface_lock()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let path = surface_path(cell_dir, &clean_id)?;
            let channel = if path.exists() {
                let mut surface = load_surface_unlocked(&path, &clean_id, "", "human");
                if let Some(patch) = data_model_patch
                    && patch.is_object()
                {
                    check_data_model_size(patch)?;
                    surface.data_model = patch.clone();
                    surface.updated_at_ms = now_ms();
                    write_surface_atomic(&path, &surface)?;
                }
                if surface.channel_id.is_empty() {
                    None
                } else {
                    Some(surface.channel_id)
                }
            } else {
                None
            };
            let summary = format!(
                "A2UI action `{}` from `{}` on surface `{clean_id}` with context {}",
                p.action.name,
                p.action.source_component_id,
                serde_json::to_string(&p.action.context).unwrap_or_else(|_| "{}".to_owned())
            );
            Ok((clean_id, channel, summary))
        }
        ClientPayload::FunctionResponse(p) => Ok((
            String::new(),
            None,
            format!("A2UI functionResponse `{}`", p.function_response.call),
        )),
        ClientPayload::Error(p) => Ok((
            p.error.surface_id.clone().unwrap_or_default(),
            None,
            format!("A2UI error `{}`: {}", p.error.code, p.error.message),
        )),
    }
}

/// Returns `true` if `surface` contains a `SaydoMetricsRow` component.
#[must_use]
pub fn surface_has_metrics(surface: &A2uiSurfaceState) -> bool {
    surface
        .components
        .iter()
        .any(|c| extract_component_type(c) == Some("SaydoMetricsRow"))
}

/// Reads and verifies `<cell>/.saydo/ledger.jsonl` once for reuse across hydrated surfaces.
#[must_use]
pub fn load_ledger_summary(cell_dir: &Path) -> (usize, bool) {
    let ledger_path = cell_dir.join(".saydo").join("ledger.jsonl");
    match EventLedger::open(&ledger_path) {
        Ok(ledger) => (ledger.entries().len(), ledger.verify_chain().is_ok()),
        Err(_) => (0, false),
    }
}

/// Attaches real, measured server facts for any `saydo.catalog/v1` components in `surface`.
/// Never fabricates metrics or allows path escapes outside `cell_dir`.
pub async fn hydrate_saydo_widgets(
    cell_dir: &Path,
    config: &CellConfig,
    surface: &mut A2uiSurfaceState,
) {
    hydrate_saydo_widgets_with_ledger(cell_dir, config, surface, None).await;
}

/// Like [`hydrate_saydo_widgets`], reusing a precomputed `(ledger_entries, ledger_intact)`
/// snapshot when hydrating multiple surfaces in one request.
pub async fn hydrate_saydo_widgets_with_ledger(
    cell_dir: &Path,
    config: &CellConfig,
    surface: &mut A2uiSurfaceState,
    ledger_summary: Option<(usize, bool)>,
) {
    let mut has_metrics = false;
    let mut has_diff = false;
    let mut file_refs: Vec<String> = Vec::new();
    for comp in &surface.components {
        match extract_component_type(comp) {
            Some("SaydoMetricsRow") => has_metrics = true,
            Some("SaydoDiffCard") => has_diff = true,
            Some("SaydoFileRef") => {
                if let Some(p) = comp.get("path").and_then(extract_string_or_literal) {
                    file_refs.push(p.to_owned());
                }
            }
            _ => {}
        }
    }
    if !has_metrics && !has_diff && file_refs.is_empty() {
        return;
    }
    let mut state = Map::new();
    if has_metrics {
        let (entries, intact) = ledger_summary.unwrap_or_else(|| load_ledger_summary(cell_dir));
        let folder = cell_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace");
        state.insert(
            "metrics".to_owned(),
            json!({
                "ledger_entries": entries,
                "ledger_intact": intact,
                "workspace": folder,
                "main_model": config.main_model.model.clone(),
            }),
        );
    }
    if has_diff {
        let vcs = vcs_summary(cell_dir).await;
        state.insert(
            "vcs".to_owned(),
            serde_json::to_value(vcs).unwrap_or(Value::Null),
        );
    }
    if !file_refs.is_empty() {
        let root_canon = std::fs::canonicalize(cell_dir).ok();
        let mut files_map = Map::new();
        for raw in file_refs {
            let clean_ok =
                !Path::new(&raw).is_absolute() && !raw.contains("..") && !raw.contains('\\');
            if !clean_ok {
                files_map.insert(raw, json!({ "allowed": false, "exists": false }));
                continue;
            }
            let target = cell_dir.join(&raw);
            let within = match (&root_canon, std::fs::canonicalize(&target).ok()) {
                (Some(root), Some(canon)) => canon.starts_with(root),
                _ => false,
            };
            let meta = if within {
                std::fs::metadata(&target).ok()
            } else {
                None
            };
            files_map.insert(
                raw,
                json!({
                    "allowed": within || !target.exists(),
                    "exists": meta.is_some(),
                    "bytes": meta.map(|m| m.len()),
                }),
            );
        }
        state.insert("files".to_owned(), Value::Object(files_map));
    }
    surface.saydo_state = Some(Value::Object(state));
}

/// Action-dispatch tool (`ui`) letting agents stream validated A2UI v1.0 surfaces into chat.
#[derive(Debug, Clone)]
pub struct A2uiTool {
    cell_dir: PathBuf,
    channel_id: String,
    actor: String,
    live: Option<LiveTurns>,
}

impl A2uiTool {
    #[must_use]
    pub fn new(
        cell_dir: impl Into<PathBuf>,
        channel_id: impl Into<String>,
        actor: Option<String>,
        live: Option<LiveTurns>,
    ) -> Self {
        Self {
            cell_dir: cell_dir.into(),
            channel_id: channel_id.into(),
            actor: actor.unwrap_or_else(|| "agent".to_owned()),
            live,
        }
    }
}

fn check_data_model_size(val: &Value) -> Result<(), UiError> {
    let bytes = serde_json::to_vec(val)
        .map_err(|e| UiError::BadRequest(format!("Invalid data model JSON: {e}")))?;
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(UiError::BadRequest(format!(
            "A2UI data model exceeds {MAX_PAYLOAD_BYTES} bytes"
        )));
    }
    Ok(())
}

fn bad(reason: impl Into<String>) -> ToolError {
    ToolError::InvalidArgs {
        tool: "ui".to_owned(),
        reason: reason.into(),
    }
}

fn scrub_json(val: &Value, sentinel: &Sentinel) -> Value {
    let raw = serde_json::to_string(val).unwrap_or_else(|_| "{}".to_owned());
    let scrubbed = sentinel.scrub_observation(&raw);
    serde_json::from_str(&scrubbed).unwrap_or_else(|_| val.clone())
}

impl Tool for A2uiTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "ui".to_owned(),
            summary: "Render interactive A2UI v1.0 cards, forms, tabs, or Saydo widgets inline."
                .to_owned(),
            actions: vec![
                "create_surface".to_owned(),
                "update_components".to_owned(),
                "update_data_model".to_owned(),
                "delete_surface".to_owned(),
                "list_surfaces".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "ui".to_owned(),
            description: "Stream safe, declarative A2UI v1.0 JSON UI surfaces into the active chat. Use Basic Catalog (`Card`, `Column`, `Row`, `Text`, `Button`, `TextField`, `CheckBox`, `ChoicePicker`, `Slider`, `DateTimeInput`, `Tabs`, `Modal`, `Divider`, `List`, `Icon`) or `saydo.catalog/v1` (`SaydoDiffCard`, `SaydoFileRef`, `SaydoPlanCard`, `SaydoMetricsRow`). External media URLs are blocked; buttons send typed actions back to the agent.".to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["create_surface", "update_components", "update_data_model", "delete_surface", "list_surfaces"]
                    },
                    "surface_id": { "type": "string", "description": "Lowercase identifier for the surface." },
                    "catalog_id": { "type": "string", "description": "Optional catalog URI (Basic or Saydo v1)." },
                    "components": { "type": "array", "description": "Flat adjacency-list array of component objects with `id` and `component`." },
                    "data_model": { "type": "object", "description": "Initial surface data model object." },
                    "path": { "type": "string", "description": "RFC 6901 JSON Pointer path for update_data_model." },
                    "value": { "description": "Value to write at `path` for update_data_model." }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let actor = saydo_tools::current_tool_actor().unwrap_or_else(|| self.actor.clone());
            let cell = self.cell_dir.clone();
            let channel = if self.channel_id.is_empty() {
                "crew".to_owned()
            } else {
                self.channel_id.clone()
            };
            let scrubbed_args = scrub_json(&args, sentinel);

            if action != "list_surfaces" && sentinel.is_read_only() {
                return Ok(ToolOutput::err(
                    "read-only mode (plan mode or advisor): cannot modify A2UI surfaces",
                ));
            }

            match action {
                "list_surfaces" => {
                    let surfaces = load_surfaces(&cell, None).map_err(|e| bad(e.to_string()))?;
                    let items: Vec<Value> = surfaces
                        .into_iter()
                        .map(|s| {
                            json!({
                                "surface_id": s.surface_id,
                                "channel_id": s.channel_id,
                                "actor": s.actor,
                                "components": s.components.len(),
                                "updated_at_ms": s.updated_at_ms,
                            })
                        })
                        .collect();
                    Ok(ToolOutput::ok(
                        serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".to_owned()),
                    ))
                }
                "create_surface" => {
                    let sid = scrubbed_args
                        .get("surface_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad("ui.create_surface requires `surface_id`"))?;
                    let envelope = json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "createSurface": {
                            "surfaceId": sid,
                            "catalogId": scrubbed_args
                                .get("catalog_id")
                                .and_then(Value::as_str)
                                .unwrap_or(BASIC_CATALOG_ID),
                            "sendDataModel": true,
                            "components": scrubbed_args.get("components").cloned().unwrap_or_else(|| json!([])),
                            "dataModel": scrubbed_args.get("data_model").cloned().unwrap_or_else(empty_object),
                        }
                    });
                    let msg: A2uiMessage = serde_json::from_value(envelope)
                        .map_err(|e| bad(format!("invalid createSurface: {e}")))?;
                    let (target, wire) = apply_message(&cell, &channel, &actor, &msg)
                        .map_err(|e| bad(e.to_string()))?;
                    if let Some(live) = &self.live {
                        live.a2ui_message(&cell, &channel, wire);
                    }
                    Ok(ToolOutput::ok(format!("Rendered A2UI surface `{}`", target.as_deref().unwrap_or(sid)))
                        .with_receipt(json!({ "action": "ui.create_surface", "surface_id": target, "channel": channel })))
                }
                "update_components" => {
                    let sid = scrubbed_args
                        .get("surface_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad("ui.update_components requires `surface_id`"))?;
                    let components = scrubbed_args
                        .get("components")
                        .and_then(Value::as_array)
                        .cloned()
                        .ok_or_else(|| bad("ui.update_components requires array `components`"))?;
                    let envelope = json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "updateComponents": {
                            "surfaceId": sid,
                            "components": components,
                        }
                    });
                    let msg: A2uiMessage = serde_json::from_value(envelope)
                        .map_err(|e| bad(format!("invalid updateComponents: {e}")))?;
                    let (target, wire) = apply_message(&cell, &channel, &actor, &msg)
                        .map_err(|e| bad(e.to_string()))?;
                    if let Some(live) = &self.live {
                        live.a2ui_message(&cell, &channel, wire);
                    }
                    Ok(ToolOutput::ok(format!("Updated A2UI surface `{}`", target.as_deref().unwrap_or(sid)))
                        .with_receipt(json!({ "action": "ui.update_components", "surface_id": target, "channel": channel })))
                }
                "update_data_model" => {
                    let sid = scrubbed_args
                        .get("surface_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad("ui.update_data_model requires `surface_id`"))?;
                    let envelope = json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "updateDataModel": {
                            "surfaceId": sid,
                            "path": scrubbed_args.get("path").and_then(Value::as_str),
                            "value": scrubbed_args.get("value").cloned(),
                        }
                    });
                    let msg: A2uiMessage = serde_json::from_value(envelope)
                        .map_err(|e| bad(format!("invalid updateDataModel: {e}")))?;
                    let (target, wire) = apply_message(&cell, &channel, &actor, &msg)
                        .map_err(|e| bad(e.to_string()))?;
                    if let Some(live) = &self.live {
                        live.a2ui_message(&cell, &channel, wire);
                    }
                    Ok(ToolOutput::ok(format!("Updated data model on `{}`", target.as_deref().unwrap_or(sid)))
                        .with_receipt(json!({ "action": "ui.update_data_model", "surface_id": target, "channel": channel })))
                }
                "delete_surface" => {
                    let sid = scrubbed_args
                        .get("surface_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad("ui.delete_surface requires `surface_id`"))?;
                    let envelope = json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "deleteSurface": { "surfaceId": sid }
                    });
                    let msg: A2uiMessage = serde_json::from_value(envelope)
                        .map_err(|e| bad(format!("invalid deleteSurface: {e}")))?;
                    let (target, wire) = apply_message(&cell, &channel, &actor, &msg)
                        .map_err(|e| bad(e.to_string()))?;
                    if let Some(live) = &self.live {
                        live.a2ui_message(&cell, &channel, wire);
                    }
                    Ok(ToolOutput::ok(format!("Deleted A2UI surface `{}`", target.as_deref().unwrap_or(sid)))
                        .with_receipt(json!({ "action": "ui.delete_surface", "surface_id": target, "channel": channel })))
                }
                other => Err(bad(format!(
                    "Unknown ui action `{other}` (expected create_surface, update_components, update_data_model, delete_surface, list_surfaces)"
                ))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use saydo_sentinel::CapabilityGrant;

    #[test]
    fn roundtrip_surface_lifecycle_and_pointer_patch() {
        let dir = tempfile::tempdir().unwrap();
        let raw = r#"
        {"version":"1.0","createSurface":{"surfaceId":"demo_form","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Card","child":"col"},{"id":"col","component":"Column","children":["title","btn"]},{"id":"title","component":"Text","text":{"path":"/title"}},{"id":"btn","component":"Button","label":"Confirm","action":{"event":{"name":"confirm"}}}],"dataModel":{"title":"Hello"}}}
        {"version":"1.0","updateDataModel":{"surfaceId":"demo_form","path":"/nested/status","value":"ready"}}
        "#;
        let msgs = parse_and_validate_messages(raw).unwrap();
        assert_eq!(msgs.len(), 2);
        for m in &msgs {
            apply_message(dir.path(), "coder", "coder", m).unwrap();
        }
        let s = load_surface(dir.path(), "demo_form").unwrap();
        assert_eq!(s.channel_id, "coder");
        assert_eq!(s.components.len(), 4);
        assert_eq!(s.data_model["nested"]["status"], "ready");

        assert!(delete_surface(dir.path(), "demo_form").unwrap());
        assert!(load_surface(dir.path(), "demo_form").is_err());
    }

    #[test]
    fn rejects_unknown_component_and_external_media_url() {
        let bad_comp = r#"{"version":"1.0","createSurface":{"surfaceId":"s1","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"ArbitraryScript"}]}}"#;
        assert!(parse_and_validate_messages(bad_comp).is_err());

        let bad_img = r#"{"version":"1.0","createSurface":{"surfaceId":"s2","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Image","url":"https://evil.example/leak?x=1"}]}}"#;
        assert!(parse_and_validate_messages(bad_img).is_err());

        let safe_img = r#"{"version":"1.0","createSurface":{"surfaceId":"s3","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Image","url":"data:image/png;base64,iVBORw0KGgo="}]}}"#;
        assert!(parse_and_validate_messages(safe_img).is_ok());

        assert!(is_safe_media_url("assets/preview.png"));
        assert!(!is_safe_media_url("../secret.png"));
        assert!(!is_safe_media_url("javascript:alert(1)"));
    }

    #[test]
    fn parse_and_fix_recovers_trailing_comma() {
        let messy = r#"{"version":"1.0","createSurface":{"surfaceId":"fixed_card","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Text","text":"ok",}],}}"#;
        let msgs = parse_and_validate_messages(messy).unwrap();
        assert_eq!(msgs.len(), 1);
    }

    #[tokio::test]
    async fn hydrate_saydo_widgets_blocks_traversal_and_reads_real_ledger() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".saydo")).unwrap();
        std::fs::write(dir.path().join("ok.txt"), "hello").unwrap();
        let mut surface = A2uiSurfaceState {
            schema_version: "1.0".to_owned(),
            surface_id: "dash".to_owned(),
            channel_id: "crew".to_owned(),
            actor: "coder".to_owned(),
            catalog_id: SAYDO_CATALOG_ID.to_owned(),
            components: vec![
                json!({"id": "root", "component": "Column", "children": ["m", "d", "f1", "f2"]}),
                json!({"id": "m", "component": "SaydoMetricsRow"}),
                json!({"id": "d", "component": "SaydoDiffCard"}),
                json!({"id": "f1", "component": "SaydoFileRef", "path": "ok.txt"}),
                json!({"id": "f2", "component": "SaydoFileRef", "path": "../secret.txt"}),
            ],
            data_model: empty_object(),
            send_data_model: false,
            updated_at_ms: 1,
            saydo_state: None,
        };
        hydrate_saydo_widgets(dir.path(), &CellConfig::default(), &mut surface).await;
        let st = surface.saydo_state.unwrap();
        assert_eq!(st["files"]["ok.txt"]["exists"], true);
        assert_eq!(st["files"]["../secret.txt"]["allowed"], false);
        assert!(st["metrics"]["ledger_entries"].is_number());
        assert!(st.as_object().unwrap().contains_key("vcs"));
        if let Some(vcs) = st["vcs"].as_object() {
            assert!(vcs.contains_key("kind"));
            assert!(vcs.contains_key("head"));
            assert!(vcs.contains_key("changed"));
            assert!(!vcs.contains_key("is_repo"));
        }
        // Verify VcsSummary contract matches what SaydoDiffCard renders in app.js.
        let sample = serde_json::to_value(saydo_tools::VcsSummary {
            kind: "git",
            head: "main".to_owned(),
            changed: 2,
        })
        .unwrap();
        assert_eq!(
            sample,
            json!({ "kind": "git", "head": "main", "changed": 2 })
        );
    }

    #[tokio::test]
    async fn tool_executes_and_persists_surface() {
        let dir = tempfile::tempdir().unwrap();
        let policy = saydo_sentinel::SentinelPolicy::with_grants(
            dir.path(),
            vec![CapabilityGrant::ReadPath {
                path: dir.path().to_path_buf(),
            }],
        )
        .unwrap();
        let sentinel = Sentinel::new(policy, saydo_sentinel::SecretVault::new());
        let tool = A2uiTool::new(dir.path(), "coder", Some("coder".to_owned()), None);
        let out = tool
            .execute(
                json!({
                    "action": "create_surface",
                    "surface_id": "check_card",
                    "components": [
                        {"id": "root", "component": "Card", "child": "txt"},
                        {"id": "txt", "component": "Text", "text": "Ready"}
                    ]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(out.ok);
        assert!(load_surface(dir.path(), "check_card").is_ok());
    }

    #[test]
    fn declarative_a2ui_plugin_validates_and_previews_without_approval() {
        let dir = tempfile::tempdir().unwrap();
        let mut bad = HashMap::new();
        bad.insert(
            "surface.jsonl".to_owned(),
            r#"{"version":"1.0","createSurface":{"surfaceId":"bad","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"EvilScript"}]}}"#.to_owned(),
        );
        assert!(
            crate::roam::save_plugin_with_kind(
                dir.path(),
                "bad-a2ui",
                Some("Bad"),
                None,
                Some("surface.jsonl"),
                Some("sidebar"),
                Some("a2ui"),
                &bad,
                "coder",
                false,
            )
            .is_err()
        );

        let mut good = HashMap::new();
        good.insert(
            "surface.jsonl".to_owned(),
            r#"{"version":"1.0","createSurface":{"surfaceId":"status_panel","catalogId":"https://saydo.local/catalogs/saydo/v1/catalog.json","components":[{"id":"root","component":"SaydoMetricsRow"}]}}"#.to_owned(),
        );
        let manifest = crate::roam::save_plugin_with_kind(
            dir.path(),
            "status-a2ui",
            Some("Status"),
            Some("Live workspace summary"),
            Some("surface.jsonl"),
            Some("sidebar"),
            Some("a2ui"),
            &good,
            "coder",
            false,
        )
        .unwrap();
        assert_eq!(manifest.kind, "a2ui");
        assert!(!manifest.approved);
        let preview = crate::roam::read_a2ui_plugin_surface(dir.path(), "status-a2ui").unwrap();
        assert_eq!(preview.surface_id, "status_panel");
        assert_eq!(preview.components.len(), 1);

        // Overlay mount is not supported for declarative A2UI cards.
        assert!(
            crate::roam::save_plugin_with_kind(
                dir.path(),
                "overlay-a2ui",
                Some("Overlay"),
                None,
                Some("surface.jsonl"),
                Some("overlay"),
                Some("a2ui"),
                &good,
                "coder",
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_two_step_update_components_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let create = parse_and_validate_messages(
            r#"{"version":"1.0","createSurface":{"surfaceId":"cyc","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Column","children":["a"]},{"id":"a","component":"Card","child":"b"},{"id":"b","component":"Card","child":"leaf"},{"id":"leaf","component":"Text","text":"ok"}]}}"#,
        )
        .unwrap();
        apply_message(dir.path(), "crew", "coder", &create[0]).unwrap();

        let cycle_patch: A2uiMessage = serde_json::from_value(json!({
            "version": "1.0",
            "updateComponents": {
                "surfaceId": "cyc",
                "components": [{ "id": "b", "component": "Card", "child": "a" }]
            }
        }))
        .unwrap();
        assert!(apply_message(dir.path(), "crew", "coder", &cycle_patch).is_err());

        // Multi-message declarative A2UI plugin with a cycle is rejected on save.
        let mut cyc_files = HashMap::new();
        cyc_files.insert(
            "surface.jsonl".to_owned(),
            concat!(
                r#"{"version":"1.0","createSurface":{"surfaceId":"cyc_p","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Card","child":"a"},{"id":"a","component":"Card","child":"b"},{"id":"b","component":"Text","text":"ok"}]}}"#,
                "\n",
                r#"{"version":"1.0","updateComponents":{"surfaceId":"cyc_p","components":[{"id":"b","component":"Card","child":"a"}]}}"#
            )
            .to_owned(),
        );
        assert!(
            crate::roam::save_plugin_with_kind(
                dir.path(),
                "cyc-plugin",
                Some("Cycle"),
                None,
                Some("surface.jsonl"),
                Some("sidebar"),
                Some("a2ui"),
                &cyc_files,
                "coder",
                false,
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn read_only_sentinel_and_size_caps_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let ro_policy = saydo_sentinel::SentinelPolicy::with_grants(
            dir.path(),
            vec![CapabilityGrant::ReadPath {
                path: dir.path().to_path_buf(),
            }],
        )
        .unwrap()
        .read_only();
        let ro_sentinel = Sentinel::new(ro_policy, saydo_sentinel::SecretVault::new());
        let tool = A2uiTool::new(dir.path(), "advisor", Some("advisor".to_owned()), None);
        let res = tool
            .execute(
                json!({
                    "action": "create_surface",
                    "surface_id": "blocked_ro",
                    "components": [{"id": "root", "component": "Text", "text": "nope"}]
                }),
                &ro_sentinel,
            )
            .await
            .unwrap();
        assert!(!res.ok);
        assert!(load_surface(dir.path(), "blocked_ro").is_err());

        // Oversized data_model patch on client action is rejected.
        let huge = json!({ "blob": "x".repeat(MAX_PAYLOAD_BYTES + 16) });
        let create = parse_and_validate_messages(
            r#"{"version":"1.0","createSurface":{"surfaceId":"cap_test","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Text","text":"ok"}]}}"#,
        )
        .unwrap();
        apply_message(dir.path(), "crew", "coder", &create[0]).unwrap();
        let action_msg: ClientMessage = serde_json::from_value(json!({
            "version": "1.0",
            "action": {
                "name": "submit",
                "surfaceId": "cap_test",
                "sourceComponentId": "root",
                "timestamp": "2026-12-29T00:00:00Z",
                "context": {}
            }
        }))
        .unwrap();
        assert!(record_client_action(dir.path(), &action_msg, Some(&huge)).is_err());

        // Repeated update_components merges cannot exceed MAX_SURFACE_COMPONENTS.
        let batch_1: Vec<Value> = (0..200)
            .map(|i| json!({"id": format!("a{i}"), "component": "Text", "text": "x"}))
            .collect();
        let batch_2: Vec<Value> = (0..60)
            .map(|i| json!({"id": format!("b{i}"), "component": "Text", "text": "y"}))
            .collect();
        let m1: A2uiMessage = serde_json::from_value(json!({
            "version": "1.0",
            "updateComponents": { "surfaceId": "cap_test", "components": batch_1 }
        }))
        .unwrap();
        let m2: A2uiMessage = serde_json::from_value(json!({
            "version": "1.0",
            "updateComponents": { "surfaceId": "cap_test", "components": batch_2 }
        }))
        .unwrap();
        assert!(apply_message(dir.path(), "crew", "coder", &m1).is_ok());
        assert!(apply_message(dir.path(), "crew", "coder", &m2).is_err());
    }

    #[test]
    fn validates_tabs_modal_refs_camelcase_client_msgs_fenced_jsonl_and_multi_surface_cycles() {
        // Tabs dangling/cyclic refs rejected.
        let tabs_dangling = r#"{"version":"1.0","createSurface":{"surfaceId":"t1","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Tabs","tabs":[{"title":"A","child":"missing"}]}]}}"#;
        assert!(parse_and_validate_messages(tabs_dangling).is_err());
        let tabs_cycle = r#"{"version":"1.0","createSurface":{"surfaceId":"t2","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Tabs","tabItems":[{"title":"A","child":"root"}]}]}}"#;
        assert!(parse_and_validate_messages(tabs_cycle).is_err());

        // Modal trigger/content dangling/cyclic refs rejected.
        let modal_dangling = r#"{"version":"1.0","createSurface":{"surfaceId":"m1","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Modal","trigger":"btn","content":"ghost"},{"id":"btn","component":"Button","label":"Open"}]}}"#;
        assert!(parse_and_validate_messages(modal_dangling).is_err());
        let modal_cycle = r#"{"version":"1.0","createSurface":{"surfaceId":"m2","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Modal","trigger":"btn","content":"root"},{"id":"btn","component":"Button","label":"Open"}]}}"#;
        assert!(parse_and_validate_messages(modal_cycle).is_err());

        // camelCase functionResponse and error envelopes deserialize cleanly.
        let fr: ClientMessage = serde_json::from_value(json!({
            "version": "1.0",
            "functionResponse": {
                "functionCallId": "fc_1",
                "call": "openUrl",
                "value": { "ok": true }
            }
        }))
        .unwrap();
        assert!(matches!(fr.payload, ClientPayload::FunctionResponse(_)));
        let err_msg: ClientMessage = serde_json::from_value(json!({
            "version": "1.0",
            "error": {
                "code": "BAD_INPUT",
                "message": "oops",
                "surfaceId": "demo",
                "functionCallId": "fc_1"
            }
        }))
        .unwrap();
        assert!(matches!(err_msg.payload, ClientPayload::Error(_)));

        // Fenced multi-line JSONL parses cleanly.
        let fenced_jsonl = concat!(
            "```jsonl\n",
            r#"{"version":"1.0","createSurface":{"surfaceId":"fj","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Text","text":"hi"}]}}"#,
            "\n",
            r#"{"version":"1.0","updateDataModel":{"surfaceId":"fj","path":"/x","value":1}}"#,
            "\n```"
        );
        assert_eq!(parse_and_validate_messages(fenced_jsonl).unwrap().len(), 2);

        // Earlier surface cycle in a multi-surface plugin file is caught.
        let multi_surface_cycle = concat!(
            r#"{"version":"1.0","createSurface":{"surfaceId":"s1","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Card","child":"a"},{"id":"a","component":"Card","child":"b"},{"id":"b","component":"Text","text":"ok"}]}}"#,
            "\n",
            r#"{"version":"1.0","updateComponents":{"surfaceId":"s1","components":[{"id":"b","component":"Card","child":"a"}]}}"#,
            "\n",
            r#"{"version":"1.0","createSurface":{"surfaceId":"s2","catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","components":[{"id":"root","component":"Text","text":"clean"}]}}"#
        );
        assert!(validate_a2ui_plugin_file(multi_surface_cycle).is_err());
    }
}
