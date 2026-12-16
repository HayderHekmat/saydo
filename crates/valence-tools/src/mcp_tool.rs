use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use crate::shell_tool::remove_model_keys;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::timeout;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;

/// Time limit for one request, including a server start when there is no live session.
const EXCHANGE_TIMEOUT_SECS: u64 = 30;
/// Time limit for the harness's own indexing of a folder.
const INDEX_TIMEOUT_SECS: u64 = 600;
/// Most pages of `tools/list` read from one server.
const MAX_TOOL_PAGES: usize = 20;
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

/// Name of the code-graph server preset in `valence.json`.
pub const CODE_GRAPH_SERVER: &str = "codegraph";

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
    /// Name of this folder in the code graph, told to the agent in the tool description.
    code_graph_project: Option<String>,
}

impl McpTool {
    /// Creates an `McpTool` for the operator-configured `servers`.
    #[must_use]
    pub fn new(servers: Vec<McpServerConfig>) -> Self {
        Self {
            servers,
            code_graph_project: None,
        }
    }

    /// Tells agents under which project name the folder is indexed in the code graph, so they
    /// can query it without listing the server's projects first.
    #[must_use]
    pub fn with_code_graph_project(mut self, project: impl Into<String>) -> Self {
        self.code_graph_project = Some(project.into());
        self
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
            name: CODE_GRAPH_SERVER.to_owned(),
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
        let code_graph = self.code_graph_project.as_ref().map_or_else(String::new, |project| {
            format!(
                " The code graph knows this folder as project `{project}`: pass that as `project`. If the server does not know the project, index it once: `index_repository` with `repo_path` `.`, `name` `{project}` and `mode` `fast`."
            )
        });
        ToolSchema {
            name: "mcp".to_owned(),
            description: format!(
                "Use operator-configured MCP servers. `servers` lists them. Use `tools` first to see a server's tools and their arguments, then `call` one with `tool` and `arguments`.{code_graph}"
            ),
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

            let limit = Duration::from_secs(EXCHANGE_TIMEOUT_SECS);
            let cwd = sentinel.workspace_root();
            let answer = if action == "tools" {
                list_tools(config, cwd, limit).await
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
                let params = json!({ "name": tool, "arguments": arguments });
                request(config, cwd, "tools/call", params, limit).await
            };
            let result = match answer {
                Ok(result) => result,
                Err(reason) => {
                    return Ok(ToolOutput::err(format!("mcp server `{server}`: {reason}")));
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

/// Name under which the harness indexes `cell_dir` in a code graph: the same for a folder path
/// every time, so the UI that indexes and the agent that queries agree on it.
#[must_use]
pub fn code_graph_project(cell_dir: &Path) -> String {
    let path = cell_dir
        .canonicalize()
        .unwrap_or_else(|_| cell_dir.to_path_buf());
    // FNV-1a: stable across Rust versions, unlike `DefaultHasher`.
    let hash = path
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    // Letters and digits in single-dash groups: the server rewrites names with repeated
    // dashes, and the name agents are told must be the name it stores.
    let folder = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let hash = format!("{:08x}", hash & 0xffff_ffff);
    let words: Vec<&str> = std::iter::once("valence")
        .chain(
            folder
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
                .take(6),
        )
        .chain(std::iter::once(hash.as_str()))
        .collect();
    words.join("-")
}

/// Indexes `cell_dir` in the code graph server `config` under `code_graph_project(cell_dir)`
/// and returns that name. This is the operator's side (the UI switch); agents use the tool.
pub async fn index_code_graph(config: &McpServerConfig, cell_dir: &Path) -> Result<String, String> {
    let project = code_graph_project(cell_dir);
    let params = json!({
        "name": "index_repository",
        "arguments": { "repo_path": ".", "mode": "fast", "name": project }
    });
    let limit = Duration::from_secs(INDEX_TIMEOUT_SECS);
    let (ok, text) = call_text(&request(config, cell_dir, "tools/call", params, limit).await?);
    // The server reports some failures as an `error` field in an otherwise normal result, and
    // it may store the folder under a name it rewrote.
    let body = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    let stored = body.get("project").and_then(Value::as_str);
    match body.get("error") {
        Some(error) => Err(error.to_string()),
        None if !ok => Err(text),
        None if stored.is_some_and(|stored| stored != project) => Err(format!(
            "the server stored this folder as `{}`, not `{project}`",
            stored.unwrap_or_default()
        )),
        None => Ok(project),
    }
}

/// Why a request failed.
enum Failure {
    /// The server process or its pipes failed: the session is unusable.
    Broken(String),
    /// The server answered with a JSON-RPC error: the session is fine.
    Refused(String),
}

/// A running stdio server after the MCP handshake. Dropping it ends the process.
struct Session {
    _child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    last_id: u64,
}

type SessionSlot = Arc<tokio::sync::Mutex<Option<Session>>>;

/// Live sessions, one per server command line and working folder, so a call does not pay the
/// server's start and handshake again.
// ponytail: no idle timeout. A session ends when its server exits, a call times out,
// `close_mcp_sessions` runs or this process ends (the server sees its input close).
static SESSIONS: LazyLock<std::sync::Mutex<HashMap<String, SessionSlot>>> =
    LazyLock::new(Default::default);

fn session_slot(config: &McpServerConfig, cwd: &Path) -> SessionSlot {
    let key = format!(
        "{}\0{}\0{}",
        cwd.display(),
        config.command,
        config.args.join("\0")
    );
    let mut sessions = SESSIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(sessions.entry(key).or_default())
}

/// Ends every live MCP server session. Call it after the server list changed.
pub fn close_mcp_sessions() {
    SESSIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

impl Session {
    /// Starts the server and performs the MCP handshake.
    async fn start(config: &McpServerConfig, cwd: &Path) -> Result<Self, Failure> {
        let mut cmd = Command::new(&config.command);
        cmd.args(&config.args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        remove_model_keys(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| Failure::Broken(format!("failed to start `{}`: {e}", config.command)))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Failure::Broken("child stdio unavailable".to_owned()));
        };
        let mut session = Self {
            _child: child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            last_id: 0,
        };
        let hello = json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "valence", "version": env!("CARGO_PKG_VERSION") }
        });
        session.call("initialize", hello).await?;
        session
            .send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;
        Ok(session)
    }

    /// Sends one request and waits for its `result`.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        self.last_id += 1;
        let id = self.last_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        self.read_response(id).await
    }

    /// Writes one newline-delimited JSON-RPC message.
    async fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let line = format!("{message}\n");
        let written = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        };
        written
            .await
            .map_err(|e| Failure::Broken(format!("write failed: {e}")))
    }

    /// Reads stdout lines until the response with `id` arrives; log lines, notifications,
    /// server-initiated requests and answers to abandoned requests are skipped.
    async fn read_response(&mut self, id: u64) -> Result<Value, Failure> {
        loop {
            let line = self
                .lines
                .next_line()
                .await
                .map_err(|e| Failure::Broken(format!("read failed: {e}")))?
                .ok_or_else(|| {
                    Failure::Broken("server closed its output before responding".to_owned())
                })?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) != Some(id)
                || message.get("method").is_some()
            {
                continue;
            }
            if let Some(error) = message.get("error") {
                let detail = error.get("message").and_then(Value::as_str);
                return Err(Failure::Refused(
                    detail.unwrap_or("request failed").to_owned(),
                ));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// Sends one request on the server's live session, starting the server when there is none.
/// A session that breaks or runs out of time is dropped. When the broken session was left
/// over from an earlier call, the request is tried once more on a fresh one.
async fn request(
    config: &McpServerConfig,
    cwd: &Path,
    method: &str,
    params: Value,
    limit: Duration,
) -> Result<Value, String> {
    let slot = session_slot(config, cwd);
    let mut session = slot.lock().await;
    let mut retried = false;
    loop {
        let reused = session.is_some();
        let exchange = async {
            if session.is_none() {
                *session = Some(Session::start(config, cwd).await?);
            }
            let Some(live) = session.as_mut() else {
                return Err(Failure::Broken("no session".to_owned()));
            };
            live.call(method, params.clone()).await
        };
        // Bound to a name so the borrow of `session` ends before it is cleared below.
        let outcome = timeout(limit, exchange).await;
        match outcome {
            Ok(Ok(result)) => return Ok(result),
            Ok(Err(Failure::Refused(reason))) => return Err(reason),
            Ok(Err(Failure::Broken(reason))) => {
                *session = None;
                if !reused || retried {
                    return Err(reason);
                }
                retried = true;
            }
            Err(_) => {
                *session = None;
                return Err(format!("timed out after {}s", limit.as_secs()));
            }
        }
    }
}

/// Reads every page of `tools/list` (the server's `nextCursor`), up to `MAX_TOOL_PAGES`.
async fn list_tools(
    config: &McpServerConfig,
    cwd: &Path,
    limit: Duration,
) -> Result<Value, String> {
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_TOOL_PAGES {
        let params = cursor
            .as_ref()
            .map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        let page = request(config, cwd, "tools/list", params, limit).await?;
        if let Some(items) = page.get("tools").and_then(Value::as_array) {
            tools.extend(items.iter().cloned());
        }
        cursor = page
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(json!({ "tools": tools }))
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

    /// Not a check of its own: this is the fake MCP server the session test starts, by running
    /// this test binary with `--ignored --exact`. It serves stdin until that closes.
    #[test]
    #[ignore = "helper process for one_session_serves_many_calls"]
    fn fake_mcp_server() {
        use std::io::{BufRead, IsTerminal};
        if std::io::stdin().is_terminal() {
            return;
        }
        // A fresh line, whatever the test harness printed before.
        println!();
        for line in std::io::stdin().lock().lines() {
            let Ok(message) = serde_json::from_str::<Value>(&line.unwrap_or_default()) else {
                continue;
            };
            let Some(id) = message.get("id") else {
                continue;
            };
            let params = &message["params"];
            let result = match (message["method"].as_str(), params["name"].as_str()) {
                (Some("tools/list"), _) if params["cursor"] == "page-2" => {
                    json!({"tools": [{"name": "beta"}]})
                }
                (Some("tools/list"), _) => {
                    json!({"tools": [{"name": "alpha"}], "nextCursor": "page-2"})
                }
                (Some("tools/call"), Some("die")) => std::process::exit(0),
                (Some("tools/call"), Some("refuse")) => {
                    println!(
                        "{}",
                        json!({"jsonrpc": "2.0", "id": id, "error": {"message": "no such thing"}})
                    );
                    continue;
                }
                (Some("tools/call"), _) => {
                    json!({"content": [{"type": "text", "text": std::process::id().to_string()}]})
                }
                _ => json!({}),
            };
            println!("{}", json!({"jsonrpc": "2.0", "id": id, "result": result}));
        }
    }

    #[tokio::test]
    async fn one_session_serves_many_calls_and_a_dead_server_is_restarted() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::McpServer {
            name: "fake".to_owned(),
        });
        let helper = [
            "--exact",
            "mcp_tool::tests::fake_mcp_server",
            "--ignored",
            "--nocapture",
        ];
        let tool = McpTool::new(vec![McpServerConfig {
            name: "fake".to_owned(),
            command: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: helper.iter().map(|arg| (*arg).to_owned()).collect(),
            read_only_tools: Vec::new(),
        }]);
        let run = async |args: Value| tool.execute(args, &sentinel).await.unwrap();
        let call = |name: &str| json!({"action": "call", "server": "fake", "tool": name});

        // The server answers with its process id: two calls, one process.
        let first = run(call("pid")).await;
        assert!(
            first.ok && first.content.parse::<u32>().is_ok(),
            "{}",
            first.content
        );
        assert_eq!(run(call("pid")).await.content, first.content);

        // Both pages of the tool list arrive.
        let listed = run(json!({"action": "tools", "server": "fake"})).await;
        assert!(listed.content.contains("alpha(") && listed.content.contains("beta("));

        // A refusal is an error for the agent, not a reason to restart the server.
        let refused = run(call("refuse")).await;
        assert!(!refused.ok && refused.content.contains("no such thing"));
        assert_eq!(run(call("pid")).await.content, first.content);

        // A server that dies mid-call is reported, and the next call gets a new process.
        let died = run(call("die")).await;
        assert!(!died.ok, "{}", died.content);
        let after = run(call("pid")).await;
        assert!(
            after.ok && after.content != first.content,
            "{}",
            after.content
        );

        close_mcp_sessions();
    }

    #[test]
    fn a_folder_always_gets_the_same_code_graph_project_name() {
        let dir = tempdir().unwrap();
        let cell = dir.path().join("My Project");
        std::fs::create_dir(&cell).unwrap();
        let name = code_graph_project(&cell);
        assert!(name.starts_with("valence-my-project-"), "{name}");
        // Odd folder names still give single dashes only.
        let odd = dir.path().join(".tmp  X__y");
        std::fs::create_dir(&odd).unwrap();
        assert!(code_graph_project(&odd).starts_with("valence-tmp-x-y-"));
        assert!(!code_graph_project(Path::new("/")).contains("--"));
        assert_eq!(name, code_graph_project(&cell.join(".")));
        assert_ne!(name, code_graph_project(dir.path()));

        let described = McpTool::new(Vec::new())
            .with_code_graph_project(&name)
            .schema()
            .description;
        assert!(described.contains(&format!("project `{name}`")));
        assert!(
            !McpTool::new(Vec::new())
                .schema()
                .description
                .contains("code graph")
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

        // Opt-in round trip: it writes to the machine's code-graph store. Index a tiny folder
        // the way the UI does, find a symbol in it under the project name agents are told,
        // then delete the project. (`list_projects` is left out: it can take over 20 s.)
        if std::env::var("VALENCE_MCP_E2E").is_err() {
            eprintln!("skipped: set VALENCE_MCP_E2E=1 for the real call round trip");
            return;
        }
        let call = |tool_name: &str, arguments: Value| json!({"action": "call", "server": "codegraph", "tool": tool_name, "arguments": arguments});
        std::fs::write(
            dir.path().join("lib.rs"),
            "pub fn valence_greet() -> u8 { valence_helper() }\nfn valence_helper() -> u8 { 7 }\n",
        )
        .unwrap();
        let project = index_code_graph(&tool.servers[0], dir.path())
            .await
            .unwrap();
        assert_eq!(project, code_graph_project(dir.path()));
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
        assert!(found.ok, "{}", found.content);
        assert!(found.content.contains("valence_greet"), "{}", found.content);
        assert!(deleted.ok, "{}", deleted.content);
        eprintln!("ran: indexed, searched and deleted project {project}");
    }
}
