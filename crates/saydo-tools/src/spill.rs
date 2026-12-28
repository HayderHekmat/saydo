//! Content-addressed spill-to-Cell guard for oversized tool outputs with pure-Rust JSON/JSONL
//! structural schema inference.
//!
//! Keeps huge MCP or shell payloads out of the model context window without permanently losing
//! data: the full scrubbed output is written atomically under `.saydo/dumps/<sha256_12>.<ext>`
//! (readable via `fs.read` / `fs.search`, protected from agent writes by `Sentinel`), and the
//! model receives a compact preview plus an inferred structural schema.

use crate::fs_tool::sha256_hex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Workspace-relative directory holding spilled tool outputs (inside `.saydo/`, gitignored and
/// read-only to agents under `Sentinel`).
pub const DUMPS_SUBDIR: &str = ".saydo/dumps";

/// Leading marker emitted on every rendered spill notice.
pub const SPILLED_OUTPUT_PREFIX: &str = "[OUTPUT SPILLED:";

/// Default combined tool output threshold across parallel calls in one turn (~10,000 tokens).
pub const DEFAULT_SPILL_BATCH_CHARS: usize = 40_000;

/// Maximum bytes written to a single spilled dump file (matches `fs_tool`'s 1 MiB read limit
/// so `fs.read` and `fs.search` can always inspect spilled dumps).
const MAX_DUMP_BYTES: usize = 1_048_576;
/// Maximum number of dump files retained in `.saydo/dumps/` (oldest pruned on new writes).
const MAX_DUMP_FILES: usize = 100;

/// Maximum nesting depth visited during JSON schema inference.
const MAX_SCHEMA_DEPTH: usize = 6;
/// Maximum object keys emitted per object level in a schema summary.
const MAX_SCHEMA_KEYS: usize = 16;
/// Maximum array elements sampled when merging item schemas.
const MAX_ARRAY_SAMPLE: usize = 32;
/// Maximum JSONL lines sampled for schema inference.
const MAX_JSONL_SAMPLE: usize = 32;
/// Minimum preview budget (head + tail combined) shown inline when spilling.
const MIN_PREVIEW_CHARS: usize = 300;
/// Maximum preview budget (head + tail combined) shown inline when spilling.
const MAX_PREVIEW_CHARS: usize = 1_600;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Result of spilling an oversized tool output to `.saydo/dumps/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpillSummary {
    /// Workspace-relative POSIX path (e.g., `.saydo/dumps/a1b2c3d4e5f6.json`).
    pub relative_path: String,
    /// Character count of the original output before spilling.
    pub original_chars: usize,
    /// Characters kept out of the prompt (`original_chars - rendered_chars`).
    pub saved_chars: u64,
    /// Optional inferred JSON or JSONL structural schema.
    pub schema_preview: Option<String>,
    /// Compact replacement text returned to the model.
    pub rendered: String,
}

/// Writes `content` atomically to `<workspace_root>/.saydo/dumps/<sha256_12>.<ext>` and returns
/// a compact preview with an inferred structural schema (when JSON/JSONL) and inspection hints.
///
/// Callers must pass output that has already been scrubbed by `Sentinel`.
pub fn spill_tool_output(
    workspace_root: &Path,
    tool_name: &str,
    content: &str,
    preview_budget_chars: usize,
) -> io::Result<SpillSummary> {
    let original_chars = content.chars().count();
    let hash = sha256_hex(content.as_bytes());
    let short_hash = &hash[..12.min(hash.len())];

    let (ext, schema_preview) = detect_format_and_schema(content);
    let file_name = format!("{short_hash}.{ext}");
    let relative_path = format!("{DUMPS_SUBDIR}/{file_name}");

    let dumps_dir = workspace_root.join(".saydo").join("dumps");
    fs::create_dir_all(&dumps_dir)?;
    let target = dumps_dir.join(&file_name);

    let (disk_bytes, truncated_on_disk) = cap_dump_bytes(content);

    // Content-addressed: skip rewriting if the exact dump is already on disk.
    let already_present = fs::metadata(&target)
        .map(|m| m.len() == disk_bytes.len() as u64)
        .unwrap_or(false);
    if !already_present {
        let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dumps_dir.join(format!(".{short_hash}.{nonce}.tmp"));
        fs::write(&tmp, &disk_bytes)?;
        if let Err(err) = fs::rename(&tmp, &target) {
            // Concurrent writer may have already placed the identical content-addressed file.
            let _ = fs::remove_file(&tmp);
            if !target.exists() {
                return Err(err);
            }
        }
        prune_old_dumps(&dumps_dir, MAX_DUMP_FILES, &target);
    }

    let lines = content
        .lines()
        .count()
        .max(usize::from(!content.is_empty()));
    let est_tokens = (content.len() as u64).div_ceil(4);
    let preview_cap = preview_budget_chars.clamp(MIN_PREVIEW_CHARS, MAX_PREVIEW_CHARS);
    let head_len = preview_cap * 2 / 3;
    let tail_len = preview_cap.saturating_sub(head_len);

    let head: String = content.chars().take(head_len).collect();
    let tail: String = if original_chars > head_len + tail_len {
        content
            .chars()
            .skip(original_chars.saturating_sub(tail_len))
            .collect()
    } else {
        String::new()
    };

    let mut rendered = String::new();
    let trunc_note = if truncated_on_disk {
        " (dump truncated to 1 MiB for fs.read/fs.search)"
    } else {
        ""
    };
    rendered.push_str(&format!(
        "{SPILLED_OUTPUT_PREFIX} {tool_name} returned {original_chars} chars (~{est_tokens} tokens, {lines} lines); saved to `{relative_path}`{trunc_note} — chars elided from prompt]\n"
    ));
    if let Some(schema) = &schema_preview {
        rendered.push_str("Schema: ");
        rendered.push_str(schema);
        rendered.push('\n');
    }
    rendered.push_str(&format!(
        "Inspect with `fs.search` (path=\"{relative_path}\", query=\"...\") or `fs.read` (path=\"{relative_path}\", start_line=1, end_line=80).\n"
    ));
    rendered.push_str("--- head ---\n");
    rendered.push_str(&head);
    if !tail.is_empty() {
        rendered.push_str("\n--- tail ---\n");
        rendered.push_str(&tail);
    }

    let rendered_chars = rendered.chars().count();
    let saved_chars = original_chars.saturating_sub(rendered_chars) as u64;

    Ok(SpillSummary {
        relative_path,
        original_chars,
        saved_chars,
        schema_preview,
        rendered,
    })
}

/// Detects whether `content` is JSON, JSONL, or plain text and returns `(extension, schema)`.
fn detect_format_and_schema(content: &str) -> (&'static str, Option<String>) {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return ("txt", None);
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(val) = serde_json::from_str::<Value>(trimmed)
    {
        return ("json", Some(infer_json_schema(&val)));
    }
    if let Some(schema) = infer_jsonl_schema(trimmed) {
        return ("jsonl", Some(schema));
    }
    ("txt", None)
}

/// Infers a compact structural schema from a `serde_json::Value` in pure Rust.
#[must_use]
pub fn infer_json_schema(value: &Value) -> String {
    infer_node(value, 0).render()
}

/// Infers a schema when `text` is newline-delimited JSON (at least 2 non-empty JSON lines).
fn infer_jsonl_schema(text: &str) -> Option<String> {
    let mut non_empty = 0usize;
    let mut merged: Option<SchemaNode> = None;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        non_empty += 1;
        if non_empty <= MAX_JSONL_SAMPLE {
            if !line.starts_with('{') && !line.starts_with('[') {
                return None;
            }
            let parsed: Value = serde_json::from_str(line).ok()?;
            let node = infer_node(&parsed, 0);
            merged = Some(match merged {
                Some(acc) => merge_nodes(acc, node),
                None => node,
            });
        }
    }

    if non_empty < 2 {
        return None;
    }
    merged.map(|node| format!("jsonl(lines={non_empty}): {}", node.render()))
}

#[derive(Debug, Clone)]
enum SchemaNode {
    Null,
    Bool,
    Integer,
    Number,
    String,
    Any,
    Array {
        len: usize,
        item: Option<Box<SchemaNode>>,
    },
    Object {
        /// Key -> (field schema, optional flag when absent in some sampled elements).
        fields: BTreeMap<String, (SchemaNode, bool)>,
        omitted_keys: usize,
    },
    Union(Vec<SchemaNode>),
}

impl SchemaNode {
    fn tag(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool => 1,
            Self::Integer => 2,
            Self::Number => 3,
            Self::String => 4,
            Self::Array { .. } => 5,
            Self::Object { .. } => 6,
            Self::Union(_) => 7,
            Self::Any => 8,
        }
    }

    fn render(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool => "boolean".to_owned(),
            Self::Integer => "integer".to_owned(),
            Self::Number => "number".to_owned(),
            Self::String => "string".to_owned(),
            Self::Any => "any".to_owned(),
            Self::Array { len, item } => match item {
                Some(inner) => format!("[{}] (len={len})", inner.render()),
                None => format!("[] (len={len})"),
            },
            Self::Object {
                fields,
                omitted_keys,
            } => {
                let mut parts: Vec<String> = fields
                    .iter()
                    .map(|(k, (v, opt))| {
                        let q = if *opt { "?" } else { "" };
                        format!("{k}{q}: {}", v.render())
                    })
                    .collect();
                if *omitted_keys > 0 {
                    parts.push(format!("... +{omitted_keys} keys"));
                }
                format!("{{ {} }}", parts.join(", "))
            }
            Self::Union(variants) => {
                let parts: Vec<String> = variants.iter().map(Self::render).collect();
                parts.join(" | ")
            }
        }
    }
}

fn infer_node(value: &Value, depth: usize) -> SchemaNode {
    match value {
        Value::Null => SchemaNode::Null,
        Value::Bool(_) => SchemaNode::Bool,
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                SchemaNode::Integer
            } else {
                SchemaNode::Number
            }
        }
        Value::String(_) => SchemaNode::String,
        Value::Array(items) if depth >= MAX_SCHEMA_DEPTH => SchemaNode::Array {
            len: items.len(),
            item: (!items.is_empty()).then(|| Box::new(SchemaNode::Any)),
        },
        Value::Object(map) if depth >= MAX_SCHEMA_DEPTH => SchemaNode::Object {
            fields: BTreeMap::new(),
            omitted_keys: map.len(),
        },
        Value::Array(items) => {
            let mut merged: Option<SchemaNode> = None;
            for item in items.iter().take(MAX_ARRAY_SAMPLE) {
                let node = infer_node(item, depth + 1);
                merged = Some(match merged {
                    Some(acc) => merge_nodes(acc, node),
                    None => node,
                });
            }
            SchemaNode::Array {
                len: items.len(),
                item: merged.map(Box::new),
            }
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let omitted_keys = keys.len().saturating_sub(MAX_SCHEMA_KEYS);
            let mut fields = BTreeMap::new();
            for key in keys.into_iter().take(MAX_SCHEMA_KEYS) {
                if let Some(val) = map.get(key) {
                    fields.insert(key.clone(), (infer_node(val, depth + 1), false));
                }
            }
            SchemaNode::Object {
                fields,
                omitted_keys,
            }
        }
    }
}

fn merge_nodes(left: SchemaNode, right: SchemaNode) -> SchemaNode {
    match (left, right) {
        (SchemaNode::Any, _) | (_, SchemaNode::Any) => SchemaNode::Any,
        (SchemaNode::Null, SchemaNode::Null) => SchemaNode::Null,
        (SchemaNode::Bool, SchemaNode::Bool) => SchemaNode::Bool,
        (SchemaNode::Integer, SchemaNode::Integer) => SchemaNode::Integer,
        (SchemaNode::Integer | SchemaNode::Number, SchemaNode::Integer | SchemaNode::Number) => {
            SchemaNode::Number
        }
        (SchemaNode::String, SchemaNode::String) => SchemaNode::String,
        (
            SchemaNode::Array {
                len: l_len,
                item: l_item,
            },
            SchemaNode::Array {
                len: r_len,
                item: r_item,
            },
        ) => {
            let item = match (l_item, r_item) {
                (Some(a), Some(b)) => Some(Box::new(merge_nodes(*a, *b))),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            SchemaNode::Array {
                len: l_len.max(r_len),
                item,
            }
        }
        (
            SchemaNode::Object {
                fields: mut l_fields,
                omitted_keys: l_omit,
            },
            SchemaNode::Object {
                fields: mut r_fields,
                omitted_keys: r_omit,
            },
        ) => {
            let mut merged = BTreeMap::new();
            let mut extra = 0usize;
            // Keys present in `left`
            for (k, (l_node, l_opt)) in std::mem::take(&mut l_fields) {
                if let Some((r_node, r_opt)) = r_fields.remove(&k) {
                    merged.insert(k, (merge_nodes(l_node, r_node), l_opt || r_opt));
                } else {
                    merged.insert(k, (l_node, true));
                }
            }
            // Keys only in `right`
            for (k, (r_node, _)) in r_fields {
                if merged.len() < MAX_SCHEMA_KEYS {
                    merged.insert(k, (r_node, true));
                } else {
                    extra += 1;
                }
            }
            SchemaNode::Object {
                fields: merged,
                omitted_keys: l_omit.max(r_omit) + extra,
            }
        }
        (a, b) => {
            let mut variants = Vec::new();
            push_union(&mut variants, a);
            push_union(&mut variants, b);
            variants.sort_by_key(SchemaNode::tag);
            SchemaNode::Union(variants)
        }
    }
}

fn push_union(variants: &mut Vec<SchemaNode>, node: SchemaNode) {
    if let SchemaNode::Union(inner) = node {
        for item in inner {
            push_union(variants, item);
        }
        return;
    }
    let tag = node.tag();
    if let Some(existing) = variants.iter_mut().find(|v| v.tag() == tag) {
        let prev = std::mem::replace(existing, SchemaNode::Null);
        *existing = merge_nodes(prev, node);
    } else if matches!(node, SchemaNode::Integer | SchemaNode::Number)
        && let Some(existing) = variants
            .iter_mut()
            .find(|v| matches!(v, SchemaNode::Integer | SchemaNode::Number))
    {
        *existing = SchemaNode::Number;
    } else {
        variants.push(node);
    }
}

/// Caps dump file bytes at `MAX_DUMP_BYTES` on a UTF-8 boundary with a truncation footer so
/// `fs.read` and `fs.search` (which enforce a 1 MiB file cap) can always open the saved dump.
fn cap_dump_bytes(content: &str) -> (Vec<u8>, bool) {
    if content.len() <= MAX_DUMP_BYTES {
        return (content.as_bytes().to_vec(), false);
    }
    const FOOTER: &str = "\n[... dump truncated at 1 MiB]\n";
    let mut end = MAX_DUMP_BYTES.saturating_sub(FOOTER.len());
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = Vec::with_capacity(end + FOOTER.len());
    out.extend_from_slice(&content.as_bytes()[..end]);
    out.extend_from_slice(FOOTER.as_bytes());
    (out, true)
}

/// Best-effort FIFO retention cap for `.saydo/dumps/` so old dumps do not grow without bound.
/// Never deletes `keep` (the dump just written) even on filesystem `mtime` ties.
fn prune_old_dumps(dumps_dir: &Path, max_files: usize, keep: &Path) {
    let Ok(entries) = fs::read_dir(dumps_dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            if name.to_string_lossy().starts_with('.') {
                return None;
            }
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, e.path()))
        })
        .collect();
    if files.len() <= max_files {
        return;
    }
    let to_remove = files.len() - max_files;
    files.sort_by_key(|(mtime, _)| *mtime);
    for (_, path) in files.iter().filter(|(_, p)| p != keep).take(to_remove) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn infers_nested_json_schema_with_optional_fields_and_array_lengths() {
        let payload = json!({
            "total": 2,
            "items": [
                { "id": 1, "title": "First", "score": 9.5, "tags": ["rust"] },
                { "id": 2, "title": "Second", "score": 10, "extra": true }
            ]
        });
        let schema = infer_json_schema(&payload);
        assert_eq!(
            schema,
            "{ items: [{ extra?: boolean, id: integer, score: number, tags?: [string] (len=1), title: string }] (len=2), total: integer }"
        );
    }

    #[test]
    fn spills_large_json_atomically_and_deduplicates_by_content_hash() {
        let dir = tempdir().unwrap();
        let items: Vec<Value> = (0..200)
            .map(|i| json!({ "id": i, "name": format!("issue-{i}"), "body": "a".repeat(120) }))
            .collect();
        let body = serde_json::to_string_pretty(&json!({ "issues": items })).unwrap();
        assert!(body.len() > 24_000);

        let first = spill_tool_output(dir.path(), "mcp.call", &body, 800).unwrap();
        let second = spill_tool_output(dir.path(), "mcp.call", &body, 800).unwrap();

        assert_eq!(first.relative_path, second.relative_path);
        assert!(first.relative_path.starts_with(".saydo/dumps/"));
        assert!(first.relative_path.ends_with(".json"));
        assert!(first.saved_chars > 20_000);
        assert!(
            first
                .schema_preview
                .as_deref()
                .unwrap_or_default()
                .contains("issues: [{ body: string, id: integer, name: string }] (len=200)")
        );
        assert!(first.rendered.contains("OUTPUT SPILLED"));
        assert!(first.rendered.contains("fs.search"));

        let saved_on_disk = fs::read_to_string(dir.path().join(&first.relative_path)).unwrap();
        assert_eq!(saved_on_disk, body);
    }

    #[test]
    fn spills_jsonl_and_utf8_text_safely() {
        let dir = tempdir().unwrap();
        let mut jsonl = String::new();
        for i in 0..50 {
            jsonl.push_str(&format!("{{\"seq\":{i},\"msg\":\"café-{i}\"}}\n"));
        }
        let spilled = spill_tool_output(dir.path(), "shell.exec", &jsonl, 400).unwrap();
        assert!(spilled.relative_path.ends_with(".jsonl"));
        assert_eq!(
            spilled.schema_preview.as_deref(),
            Some("jsonl(lines=50): { msg: string, seq: integer }")
        );

        let plain = "é".repeat(5_000);
        let spilled_txt = spill_tool_output(dir.path(), "shell.exec", &plain, 400).unwrap();
        assert!(spilled_txt.relative_path.ends_with(".txt"));
        assert!(spilled_txt.schema_preview.is_none());
        assert!(spilled_txt.saved_chars > 3_000);
    }

    #[test]
    fn caps_oversized_dumps_to_one_mib_for_fs_read_compatibility() {
        let dir = tempdir().unwrap();
        let huge = "a".repeat(MAX_DUMP_BYTES + 8_192);
        let spilled = spill_tool_output(dir.path(), "shell.exec", &huge, 400).unwrap();
        let on_disk = fs::read(dir.path().join(&spilled.relative_path)).unwrap();
        assert!(on_disk.len() <= MAX_DUMP_BYTES);
        assert!(spilled.rendered.contains("truncated to 1 MiB"));
        assert!(
            String::from_utf8(on_disk)
                .unwrap()
                .ends_with("truncated at 1 MiB]\n")
        );
    }

    #[test]
    fn prune_old_dumps_evicts_oldest_while_keeping_target() {
        let dir = tempdir().unwrap();
        let mut paths = Vec::new();
        for i in 0..5 {
            let p = dir.path().join(format!("dump_{i}.txt"));
            fs::write(&p, format!("payload {i}")).unwrap();
            paths.push(p);
        }
        let keep = &paths[0];
        prune_old_dumps(dir.path(), 2, keep);
        let remaining: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(remaining.len(), 2);
        assert!(
            keep.exists(),
            "the newly written target must never be pruned"
        );
    }

    #[test]
    fn plain_numeric_lines_are_classified_as_txt_not_jsonl() {
        let dir = tempdir().unwrap();
        let numeric = (1..=40)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let spilled = spill_tool_output(dir.path(), "shell.exec", &numeric, 400).unwrap();
        assert!(
            spilled.relative_path.ends_with(".txt"),
            "plain numeric output must not be misclassified as .jsonl: {}",
            spilled.relative_path
        );
        assert!(spilled.schema_preview.is_none());
    }
}
