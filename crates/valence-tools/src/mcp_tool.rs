use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use crate::shell_tool::remove_model_keys;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

/// Time limit for one whole server exchange (start, handshake, request).
const EXCHANGE_TIMEOUT_SECS: u64 = 30;
/// Maximum characters of server output returned to the model.
const MAX_OUTPUT_CHARS: usize = 100_000;
/// Maximum characters of a tool description shown by `tools`.
const MAX_SUMMARY_CHARS: usize = 120;

/// Operator-configured MCP server reachable over the stdio transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    /// Name the agent uses for the server; also the `McpServer` capability grant name.
    pub name: String,
    /// Program to start.
    pub command: String,
    /// Arguments passed to the program.
    #[serde(default)]
    pub args: Vec<String>,
    /// Server tools that only read. In read-only mode (plan mode, advisors) an agent may call
    /// these and nothing else on this server.
    #[serde(default)]
    pub read_only_tools: Vec<String>,
}

/// Query tools of `codebase-memory-mcp` that do not change the graph or the workspace.
const CODE_GRAPH_QUERIES: &[&str] = &[
    "search_graph",
    "trace_path",
    "get_code_snippet",
    "get_file_outline",
    "query_graph",
    "get_architecture",
    "search_code",
    "get_graph_schema",
    "list_projects",
    "index_status",
    "check_index_coverage",
];

/// Unified MCP client tool (`servers`, `tools`, `call`): one compact tool with lazy discovery,
/// so server tool schemas stay out of the prompt.
#[derive(Debug, Clone)]
pub struct McpTool {
    servers: Vec<McpServerConfig>,
}

impl McpTool {
    /// Creates an `McpTool` for the operator-configured `servers`.
    #[must_use]
    pub fn new(servers: Vec<McpServerConfig>) -> Self {
        Self { servers }
    }

    fn server_names(&self) -> String {
        let names: Vec<&str> = self.servers.iter().map(|s| s.name.as_str()).collect();
        names.join(", ")
    }
}

/// Returns the `codegraph` server config when the `codebase-memory-mcp` binary is installed:
/// at `%LOCALAPPDATA%\Programs\codebase-memory-mcp\` on Windows, or anywhere on `PATH`.
#[must_use]
pub fn codebase_memory_preset() -> Option<McpServerConfig> {
    let exe = format!("codebase-memory-mcp{}", std::env::consts::EXE_SUFFIX);
    let on_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|dir| dir.join(&exe));
    local_install_path()
        .into_iter()
        .chain(on_path)
        .find(|path| path.is_file())
        .map(|path| McpServerConfig {
            name: "codegraph".to_owned(),
            command: path.to_string_lossy().into_owned(),
            args: Vec::new(),
            read_only_tools: CODE_GRAPH_QUERIES.iter().map(|t| (*t).to_owned()).collect(),
        })
}

/// The first part of the server's command line that is a file inside `root`. Such a file can
/// be rewritten by the agent and would then run outside the command allow list.
fn file_inside_workspace<'a>(config: &'a McpServerConfig, root: &Path) -> Option<&'a str> {
    let root = root.canonicalize().ok()?;
    std::iter::once(&config.command)
        .chain(&config.args)
        .map(String::as_str)
        .find(|part| {
            root.join(part)
                .canonicalize()
                .is_ok_and(|full| full.is_file() && full.starts_with(&root))
        })
}

/// Default Windows install location of `codebase-memory-mcp` (`None` on other platforms).
fn local_install_path() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("Programs")
            .join("codebase-memory-mcp")
            .join("codebase-memory-mcp.exe"),
    )
}

impl Tool for McpTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "mcp".to_owned(),
            summary:
                "Operator-configured MCP servers (for example a code graph) via action dispatch."
                    .to_owned(),
            actions: vec!["servers".to_owned(), "tools".to_owned(), "call".to_owned()],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "mcp".to_owned(),
            description: "Use operator-configured MCP servers. `servers` lists them. Use `tools` first to see a server's tools and their arguments, then `call` one with `tool` and `arguments`. A code graph server answers only for indexed folders: if its project list lacks this workspace, call its `index_repository` tool once with `repo_path` set to `.` (mode `fast`)."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["servers", "tools", "call"] },
                    "server": { "type": "string", "description": "Configured server name (`tools`, `call`)" },
                    "tool": { "type": "string", "description": "Server tool name (`call`)" },
                    "arguments": { "type": "object", "description": "Arguments for the server tool (`call`)" }
                }
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let invalid = |reason: String| ToolError::InvalidArgs {
                tool: "mcp".to_owned(),
                reason,
            };
            let required = |key: &str| {
                args.get(key)
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid(format!("missing string `{key}`")))
            };

            let action = required("action")?;
            if action == "servers" {
                return Ok(ToolOutput::ok(if self.servers.is_empty() {
                    "no mcp servers configured".to_owned()
                } else {
                    self.server_names()
                }));
            }
            if !matches!(action, "tools" | "call") {
                return Err(invalid(format!("unsupported mcp action `{action}`")));
            }

            let server = required("server")?;
            let queries_only = sentinel.authorize_mcp(server).is_err();
            if queries_only {
                sentinel.authorize_mcp_queries(server)?;
            }
            let config = self
                .servers
                .iter()
                .find(|s| s.name == server)
                .ok_or_else(|| {
                    invalid(format!(
                        "unknown server `{server}`; configured: {}",
                        self.server_names()
                    ))
                })?;

            if let Some(part) = file_inside_workspace(config, sentinel.workspace_root()) {
                return Ok(ToolOutput::err(format!(
                    "mcp server `{server}` was not started: `{part}` is a file inside the agent's folder. Keep server programs outside it."
                )));
            }

            let (method, params) = if action == "tools" {
                ("tools/list", json!({}))
            } else {
                let tool = required("tool")?;
                if queries_only && !config.read_only_tools.iter().any(|t| t == tool) {
                    return Ok(ToolOutput::err(format!(
                        "read-only mode: `{tool}` on `{server}` is not marked read-only. Allowed here: {}",
                        config.read_only_tools.join(", ")
                    )));
                }
                let arguments = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
                if !arguments.is_object() {
                    return Err(invalid("`arguments` must be an object".to_owned()));
                }
                (
                    "tools/call",
                    json!({ "name": tool, "arguments": arguments }),
                )
            };

            let exchange = request(config, sentinel.workspace_root(), method, params);
            let result = match timeout(Duration::from_secs(EXCHANGE_TIMEOUT_SECS), exchange).await {
                Ok(Ok(result)) => result,
                Ok(Err(reason)) => {
                    return Ok(ToolOutput::err(format!("mcp server `{server}`: {reason}")));
                }
                Err(_) => {
                    return Ok(ToolOutput::err(format!(
                        "mcp server `{server}` timed out after {EXCHANGE_TIMEOUT_SECS}s"
                    )));
                }
            };

            Ok(if action == "tools" {
                ToolOutput::ok(cap_output(format_tools(&result)))
            } else {
                let (ok, content) = call_text(&result);
                ToolOutput {
                    ok,
                    content: cap_output(content),
                }
            })
        })
    }
}

/// Starts the server, performs the MCP handshake, sends one request and returns its `result`.
/// The process ends when this future completes or is dropped (stdin closes, `kill_on_drop`).
async fn request(
    config: &McpServerConfig,
    cwd: &Path,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let mut cmd = Command::new(&config.command);
    cmd.args(&config.args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    remove_model_keys(&mut cmd);
    // ponytail: one process per action call, so every call pays the server's start cost.
    // Keep one session per server alive when that cost matters.
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start `{}`: {e}", config.command))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("child stdio unavailable".to_owned());
    };
    let mut lines = BufReader::new(stdout).lines();

    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "valence", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    send(&mut stdin, &initialize).await?;
    read_response(&mut lines, 1).await?;
    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await?;
    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": method, "params": params }),
    )
    .await?;
    read_response(&mut lines, 2).await
}

/// Writes one newline-delimited JSON-RPC message.
async fn send(stdin: &mut ChildStdin, message: &Value) -> Result<(), String> {
    let line = format!("{message}\n");
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("write failed: {e}"))?;
    stdin
        .flush()
        .await
        .map_err(|e| format!("write failed: {e}"))
}

/// Reads stdout lines until the response with `id` arrives; log lines, notifications and
/// server-initiated requests are skipped.
async fn read_response(
    lines: &mut Lines<BufReader<ChildStdout>>,
    id: u64,
) -> Result<Value, String> {
    loop {
        let line = lines
            .next_line()
            .await
            .map_err(|e| format!("read failed: {e}"))?
            .ok_or("server closed its output before responding")?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message.get("id").and_then(Value::as_u64) != Some(id) || message.get("method").is_some()
        {
            continue;
        }
        if let Some(error) = message.get("error") {
            let detail = error.get("message").and_then(Value::as_str);
            return Err(detail.unwrap_or("request failed").to_owned());
        }
        return Ok(message.get("result").cloned().unwrap_or(Value::Null));
    }
}

/// Formats a `tools/list` result as one compact line per tool:
/// `name(arg*, arg): first sentence of the description`, where `*` marks a required argument.
fn format_tools(result: &Value) -> String {
    let Some(tools) = result.get("tools").and_then(Value::as_array) else {
        return "server returned no tools".to_owned();
    };
    let mut lines = vec!["tools (`*` = required argument):".to_owned()];
    for tool in tools {
        let Some(name) = tool.get("name").and_then(Value::as_str) else {
            continue;
        };
        let schema = tool.get("inputSchema");
        let required: Vec<&str> = schema
            .and_then(|s| s.get("required"))
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut arg_names: Vec<String> = schema
            .and_then(|s| s.get("properties"))
            .and_then(Value::as_object)
            .map(|props| {
                props
                    .keys()
                    .map(|key| {
                        let mark = if required.contains(&key.as_str()) {
                            "*"
                        } else {
                            ""
                        };
                        format!("{key}{mark}")
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Sorted so the output does not depend on serde_json's map ordering feature.
        arg_names.sort();
        let description = tool.get("description").and_then(Value::as_str);
        let first_line = description
            .unwrap_or("")
            .trim()
            .lines()
            .next()
            .unwrap_or("");
        let sentence = first_line
            .split_once(". ")
            .map_or(first_line, |(head, _)| head);
        let summary: String = sentence.chars().take(MAX_SUMMARY_CHARS).collect();
        lines.push(format!("{name}({}): {summary}", arg_names.join(", ")));
    }
    lines.join("\n")
}

/// Extracts the concatenated `content[].text` of a `tools/call` result and whether it succeeded
/// (`isError` absent or `false`).
fn call_text(result: &Value) -> (bool, String) {
    let texts: Vec<&str> = result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let ok = result.get("isError").and_then(Value::as_bool) != Some(true);
    (ok, texts.join("\n"))
}

/// Caps output at `MAX_OUTPUT_CHARS` characters.
fn cap_output(mut text: String) -> String {
    if let Some((idx, _)) = text.char_indices().nth(MAX_OUTPUT_CHARS) {
        text.truncate(idx);
        text.push_str("\n[truncated]");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use valence_sentinel::CapabilityGrant;

    #[test]
    fn formats_tool_list_compactly_and_extracts_call_text() {
        let listed = json!({"tools": [
            {
                "name": "search_graph",
                "description": "Search the code graph. Supports many filters.\nSecond line.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}},
                    "required": ["query"]
                }
            },
            {"name": "list_projects", "description": "é".repeat(300)}
        ]});
        let text = format_tools(&listed);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[1],
            "search_graph(limit, query*): Search the code graph"
        );
        assert_eq!(lines[2], format!("list_projects(): {}", "é".repeat(120)));
        assert_eq!(lines.len(), 3);

        let called = json!({"content": [
            {"type": "text", "text": "a"},
            {"type": "image", "data": "..."},
            {"type": "text", "text": "b"}
        ]});
        assert_eq!(call_text(&called), (true, "a\nb".to_owned()));
        let failed = json!({"isError": true, "content": [{"type": "text", "text": "boom"}]});
        assert_eq!(call_text(&failed), (false, "boom".to_owned()));

        assert_eq!(
            cap_output("é".repeat(MAX_OUTPUT_CHARS + 5)).chars().count(),
            MAX_OUTPUT_CHARS + 12
        );
    }

    #[tokio::test]
    async fn denies_without_grant_before_starting_any_process() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = McpTool::new(vec![McpServerConfig {
            name: "ghost".to_owned(),
            command: "valence-no-such-mcp-binary".to_owned(),
            args: Vec::new(),
            read_only_tools: vec!["peek".to_owned()],
        }]);
        let args = json!({"action": "tools", "server": "ghost"});

        // A spawn attempt would surface as a start failure, not as a Sentinel denial.
        let denied = tool.execute(args.clone(), &sentinel).await.unwrap_err();
        assert!(matches!(denied, ToolError::Sentinel(_)));

        sentinel.grant(CapabilityGrant::McpServer {
            name: "ghost".to_owned(),
        });
        let started = tool.execute(args, &sentinel).await.unwrap();
        assert!(!started.ok);
        assert!(started.content.contains("failed to start"));

        let listed = tool
            .execute(json!({"action": "servers"}), &sentinel)
            .await
            .unwrap();
        assert_eq!(listed.content, "ghost");

        // Read-only mode: only tools marked read-only get as far as starting the server.
        let read_only = sentinel.read_only();
        let call = |name: &str| json!({"action": "call", "server": "ghost", "tool": name});
        let refused = tool.execute(call("wipe"), &read_only).await.unwrap();
        assert!(
            refused.content.contains("read-only mode"),
            "{}",
            refused.content
        );
        let allowed = tool.execute(call("peek"), &read_only).await.unwrap();
        assert!(
            allowed.content.contains("failed to start"),
            "{}",
            allowed.content
        );

        // A server script inside the agent's folder is never started.
        std::fs::write(dir.path().join("server.js"), "// agent-writable").unwrap();
        let scripted = McpTool::new(vec![McpServerConfig {
            name: "ghost".to_owned(),
            command: "valence-no-such-mcp-binary".to_owned(),
            args: vec!["server.js".to_owned()],
            read_only_tools: Vec::new(),
        }]);
        let blocked = scripted.execute(call("peek"), &sentinel).await.unwrap();
        assert!(
            blocked.content.contains("inside the agent's folder"),
            "{}",
            blocked.content
        );
    }

    #[tokio::test]
    async fn lists_tools_of_the_real_code_graph_server_when_installed() {
        let Some(path) = local_install_path().filter(|p| p.is_file()) else {
            eprintln!("skipped: codebase-memory-mcp is not installed");
            return;
        };
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::McpServer {
            name: "codegraph".to_owned(),
        });
        let tool = McpTool::new(vec![McpServerConfig {
            name: "codegraph".to_owned(),
            command: path.to_string_lossy().into_owned(),
            args: Vec::new(),
            read_only_tools: Vec::new(),
        }]);

        let out = tool
            .execute(json!({"action": "tools", "server": "codegraph"}), &sentinel)
            .await
            .unwrap();
        assert!(out.ok, "{}", out.content);
        // The preset's read-only list must name real tools and none that change the store.
        for name in CODE_GRAPH_QUERIES {
            assert!(out.content.contains(name), "{name} is not a server tool");
        }
        for name in [
            "index_repository",
            "delete_project",
            "manage_adr",
            "ingest_traces",
        ] {
            assert!(
                !CODE_GRAPH_QUERIES.contains(&name),
                "{name} changes the store"
            );
        }
        eprintln!(
            "ran: real codebase-memory-mcp listed {} tools",
            out.content.lines().count() - 1
        );

        // Opt-in round trip: it takes about 20 s and writes to the machine's code-graph store.
        // List projects, index a tiny folder, find a symbol in it, then delete the project.
        if std::env::var("VALENCE_MCP_E2E").is_err() {
            eprintln!("skipped: set VALENCE_MCP_E2E=1 for the real call round trip");
            return;
        }
        let call = |tool_name: &str, arguments: Value| json!({"action": "call", "server": "codegraph", "tool": tool_name, "arguments": arguments});
        let projects = tool
            .execute(call("list_projects", json!({})), &sentinel)
            .await
            .unwrap();
        assert!(projects.ok, "{}", projects.content);
        std::fs::write(
            dir.path().join("lib.rs"),
            "pub fn valence_greet() -> u8 { valence_helper() }\nfn valence_helper() -> u8 { 7 }\n",
        )
        .unwrap();
        let project = format!("valence-e2e-{}", std::process::id());
        let indexed = tool
            .execute(
                call(
                    "index_repository",
                    json!({"repo_path": ".", "mode": "fast", "name": project}),
                ),
                &sentinel,
            )
            .await
            .unwrap();
        let found = tool
            .execute(
                call(
                    "search_graph",
                    json!({"project": project, "name_pattern": "valence_greet"}),
                ),
                &sentinel,
            )
            .await
            .unwrap();
        let deleted = tool
            .execute(
                call("delete_project", json!({"project": project})),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(indexed.ok, "{}", indexed.content);
        assert!(found.ok, "{}", found.content);
        assert!(found.content.contains("valence_greet"), "{}", found.content);
        assert!(deleted.ok, "{}", deleted.content);
        eprintln!("ran: indexed, searched and deleted project {project}");
    }
}
