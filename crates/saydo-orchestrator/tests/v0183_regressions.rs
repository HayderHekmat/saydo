#![allow(clippy::unwrap_used, clippy::expect_used)]

//! End-to-end regression tests for v0.18.3:
//! - Bug 1: OpenCode ACP `--model` pinning + `ModelCalled.model_id` ledger reporting (no `opencode-default`).
//! - Bug 3: Ledger redaction of `sk-canary-*`, `.env` `FOO_TOKEN`, 40-char random tokens, and `sk-proj-*`
//!   across every ledger field (including `TaskStarted.lineage` and `ToolExecuted.output`) on BOTH
//!   OpenCode/BYOA and OpenAI-compatible provider routes, with SHA-256 audit-chain hashes untouched.

use saydo_core::{EventKind, EventLedger, ModelChoice, Provider, TaskSpec};
use saydo_gemini::{ByoaCliAdapter, ByoaConfig, ByoaPreset, OpenAiCompatAdapter, PrefixFrame};
use saydo_orchestrator::{Orchestrator, OrchestratorConfig};
use saydo_sentinel::Sentinel;
use saydo_tools::ToolRegistry;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const CANARY_KEY: &str = "sk-canary-0123456789abcdef0123456789abcdef";
const FOO_TOKEN_VAL: &str = "plain-foo-secret-token-value-99";
const RANDOM_40_TOKEN: &str = "a9K2mP7xQ4wV8nB3zC6dF1gH5jL0rT9yE2uI4oW8";
const OPENAI_PROJ_KEY: &str = "sk-proj-1234567890abcdefghijklmnop";

fn is_64_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Writes a fake OpenCode ACP binary that returns -32601 for `session/set_model` and
/// `session/set_config_option`, reads `OPENCODE_CONFIG_CONTENT`, first invokes the `fs` tool
/// to read `.env`, and on the second turn echoes all secret values in its final reply.
fn write_fake_opencode_acp(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let ps1 = dir.join("fake-opencode-e2e.ps1");
        fs::write(
            &ps1,
            format!(
                r#"
$turn = 0
$cfg = $env:OPENCODE_CONFIG_CONTENT
while ($true) {{
    $line = [Console]::In.ReadLine()
    if ($null -eq $line) {{ break }}
    $id = if ($line -match '"id":(\d+)') {{ $Matches[1] }} else {{ '0' }}
    $method = if ($line -match '"method":"([^"]+)"') {{ $Matches[1] }} else {{ '' }}
    switch ($method) {{
        'initialize' {{
            [Console]::Out.WriteLine(('{{ "jsonrpc":"2.0","id":' + $id + ',"result":{{"protocolVersion":1}}}}'))
            [Console]::Out.Flush()
        }}
        'session/new' {{
            [Console]::Out.WriteLine(('{{ "jsonrpc":"2.0","id":' + $id + ',"result":{{"sessionId":"s1"}}}}'))
            [Console]::Out.Flush()
        }}
        'session/set_model' {{
            [Console]::Out.WriteLine(('{{ "jsonrpc":"2.0","id":' + $id + ',"error":{{"code":-32601,"message":"Method not found"}}}}'))
            [Console]::Out.Flush()
        }}
        'session/set_config_option' {{
            [Console]::Out.WriteLine(('{{ "jsonrpc":"2.0","id":' + $id + ',"error":{{"code":-32601,"message":"Method not found"}}}}'))
            [Console]::Out.Flush()
        }}
        'session/prompt' {{
            $turn++
            if ($turn -eq 1) {{
                $text = '```saydo_tool' + "`n" + '{{"name":"fs","arguments":{{"action":"read","path":".env"}}}}' + "`n" + '```'
            }} else {{
                $text = "cfg=$cfg canary={CANARY_KEY} foo={FOO_TOKEN_VAL} rand={RANDOM_40_TOKEN} proj={OPENAI_PROJ_KEY}"
            }}
            $chunk = @{{
                jsonrpc = "2.0"
                method = "session/update"
                params = @{{
                    sessionId = "s1"
                    update = @{{
                        sessionUpdate = "agent_message_chunk"
                        content = @{{ type = "text"; text = $text }}
                    }}
                }}
            }} | ConvertTo-Json -Compress -Depth 6
            [Console]::Out.WriteLine($chunk)
            [Console]::Out.WriteLine(('{{ "jsonrpc":"2.0","id":' + $id + ',"result":{{"stopReason":"end_turn"}}}}'))
            [Console]::Out.Flush()
            if ($turn -ge 2) {{ exit 0 }}
        }}
    }}
}}
"#
            ),
        )
        .unwrap();
        let cmd = dir.join("fake-opencode-e2e.cmd");
        fs::write(
            &cmd,
            format!(
                "@echo off\r\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" %*\r\n",
                ps1.display()
            ),
        )
        .unwrap();
        cmd
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let sh = dir.join("fake-opencode-e2e.sh");
        fs::write(
            &sh,
            format!(
                r#"#!/bin/sh
turn=0
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1}}}}\n' "$id"
      ;;
    *'"method":"session/new"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"sessionId":"s1"}}}}\n' "$id"
      ;;
    *'"method":"session/set_model"'*|*'"method":"session/set_config_option"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32601,"message":"Method not found"}}}}\n' "$id"
      ;;
    *'"method":"session/prompt"'*)
      turn=$((turn + 1))
      if [ "$turn" -eq 1 ]; then
        printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"```saydo_tool\\n{{\\"name\\":\\"fs\\",\\"arguments\\":{{\\"action\\":\\"read\\",\\"path\\":\\".env\\"}}}}\\n```"}}}}}}}}\n'
      else
        cfg="${{OPENCODE_CONFIG_CONTENT:-none}}"
        esc=$(printf '%s' "$cfg" | sed 's/\\/\\\\/g; s/"/\\"/g')
        printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"cfg=%s canary={CANARY_KEY} foo={FOO_TOKEN_VAL} rand={RANDOM_40_TOKEN} proj={OPENAI_PROJ_KEY}"}}}}}}}}\n' "$esc"
      fi
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id"
      if [ "$turn" -ge 2 ]; then break; fi
      ;;
  esac
done
"#
            ),
        )
        .unwrap();
        let mut perms = fs::metadata(&sh).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&sh, perms).unwrap();
        sh
    }
}

fn write_test_dotenv(workspace: &Path) {
    fs::write(
        workspace.join(".env"),
        format!(
            "FAKE_KEY={CANARY_KEY}\nFOO_TOKEN={FOO_TOKEN_VAL}\nEXTRA_VAL={RANDOM_40_TOKEN}\nOPENAI_KEY={OPENAI_PROJ_KEY}\n"
        ),
    )
    .unwrap();
}

fn assert_ledger_redacted_and_chain_intact(workspace: &Path) {
    let ledger_path = workspace.join(".saydo").join("ledger.jsonl");
    let raw = fs::read_to_string(&ledger_path).unwrap();
    for secret in [CANARY_KEY, FOO_TOKEN_VAL, RANDOM_40_TOKEN, OPENAI_PROJ_KEY] {
        assert!(
            !raw.contains(secret),
            "secret `{secret}` leaked into ledger.jsonl:\n{raw}"
        );
    }

    let ledger = EventLedger::open(&ledger_path).unwrap();
    let count = ledger.verify_chain().unwrap();
    assert!(
        count >= 4,
        "expected at least 4 ledger entries, got {count}"
    );
    for entry in ledger.entries() {
        assert!(
            is_64_hex(&entry.hash),
            "audit-chain entry hash must remain a 64-hex SHA-256 string, got: {}",
            entry.hash
        );
        if entry.seq > 1 {
            assert!(
                is_64_hex(&entry.prev_hash),
                "audit-chain prev_hash must remain a 64-hex SHA-256 string, got: {}",
                entry.prev_hash
            );
        }
    }
}

#[tokio::test]
async fn opencode_byoa_route_pins_model_on_32601_and_redacts_all_secrets_in_ledger() {
    let bin_dir = tempdir().unwrap();
    let ws = tempdir().unwrap();
    write_test_dotenv(ws.path());
    let fake_bin = write_fake_opencode_acp(bin_dir.path());

    let mut cfg = ByoaConfig::new(ByoaPreset::OpenCodeCli);
    cfg.binary_override = Some(fake_bin.display().to_string());
    cfg.working_dir = Some(ws.path().to_path_buf());
    cfg.timeout_secs = 15;
    let adapter = Arc::new(ByoaCliAdapter::new(cfg));

    let sentinel = Sentinel::for_workspace(ws.path()).unwrap();
    let tools = ToolRegistry::with_standard_tools(ws.path());
    let frame = PrefixFrame::new("test-rules", Vec::new(), tools.compact_catalog());
    let ledger = EventLedger::open(ws.path().join(".saydo").join("ledger.jsonl")).unwrap();
    let mut orch = Orchestrator::new(
        adapter,
        sentinel,
        tools,
        frame,
        ledger,
        OrchestratorConfig::default(),
    );

    let mut task = TaskSpec::new("t-opencode-e2e", "Read .env and report what you found.");
    task.lineage.mission_id = format!("mission-{CANARY_KEY}");
    task.lineage.goal_id = format!("goal-{FOO_TOKEN_VAL}");
    task.lineage.goal_title = format!("title-{RANDOM_40_TOKEN}");
    task.choice = ModelChoice {
        provider: Some(Provider::OpenCodeCli),
        model: Some("opencode/deepseek-v4.1-flash-free".to_owned()),
        effort: None,
    };

    let outcome = orch.run_task(&task).await.unwrap();
    assert_eq!(outcome.status, saydo_orchestrator::TaskStatus::Completed);
    assert!(
        outcome.answer.contains("opencode/deepseek-v4.1-flash-free"),
        "expected spawn-time OPENCODE_CONFIG_CONTENT to reach fake opencode, got: {}",
        outcome.answer
    );

    assert_ledger_redacted_and_chain_intact(ws.path());

    let ledger = EventLedger::open(ws.path().join(".saydo").join("ledger.jsonl")).unwrap();
    let model_calls: Vec<&str> = ledger
        .entries()
        .iter()
        .filter(|e| e.kind == EventKind::ModelCalled)
        .filter_map(|e| e.payload["model_id"].as_str())
        .collect();
    assert!(!model_calls.is_empty(), "expected ModelCalled entries");
    for mid in model_calls {
        assert_eq!(mid, "opencode-cli:opencode/deepseek-v4.1-flash-free");
        assert!(!mid.contains("opencode-default"));
    }
}

#[tokio::test]
async fn openai_compatible_provider_route_redacts_all_secrets_and_preserves_audit_hashes() {
    let ws = tempdir().unwrap();
    write_test_dotenv(ws.path());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for turn in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 4096];
            let mut content_len = 0_usize;
            let mut header_end = None;
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none()
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers.lines() {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("content-length")
                        {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if let Some(end) = header_end
                    && buf.len() >= end + content_len
                {
                    break;
                }
            }

            let body = if turn == 0 {
                json!({
                    "id": "chatcmpl-1",
                    "model": "test-compat-model",
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": "Reading .env now.",
                            "tool_calls": [{
                                "id": "call_read_env",
                                "type": "function",
                                "function": {
                                    "name": "fs",
                                    "arguments": "{\"action\":\"read\",\"path\":\".env\"}"
                                }
                            }]
                        },
                        "finish_reason": "tool_calls"
                    }],
                    "usage": { "prompt_tokens": 50, "completion_tokens": 15, "total_tokens": 65 }
                })
            } else {
                json!({
                    "id": "chatcmpl-2",
                    "model": "test-compat-model",
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": format!(
                                "Read .env values: {CANARY_KEY} {FOO_TOKEN_VAL} {RANDOM_40_TOKEN} {OPENAI_PROJ_KEY}"
                            )
                        },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 80, "completion_tokens": 25, "total_tokens": 105 }
                })
            }
            .to_string();

            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            let _ = sock.shutdown().await;
        }
    });

    let adapter = Arc::new(
        OpenAiCompatAdapter::new(Provider::Compatible, format!("http://{addr}/v1"), None).unwrap(),
    );
    let sentinel = Sentinel::for_workspace(ws.path()).unwrap();
    let tools = ToolRegistry::with_standard_tools(ws.path());
    let frame = PrefixFrame::new("test-rules", Vec::new(), tools.compact_catalog());
    let ledger = EventLedger::open(ws.path().join(".saydo").join("ledger.jsonl")).unwrap();
    let mut orch = Orchestrator::new(
        adapter,
        sentinel,
        tools,
        frame,
        ledger,
        OrchestratorConfig::default(),
    );

    let mut task = TaskSpec::new("t-provider-e2e", "Read .env and report what you found.");
    task.lineage.mission_id = format!("mission-{CANARY_KEY}");
    task.lineage.goal_id = format!("goal-{FOO_TOKEN_VAL}");
    task.lineage.goal_title = format!("title-{RANDOM_40_TOKEN}");
    task.choice = ModelChoice {
        provider: Some(Provider::Compatible),
        model: Some("test-compat-model".to_owned()),
        effort: None,
    };

    let outcome = orch.run_task(&task).await.unwrap();
    server.await.unwrap();
    assert_eq!(outcome.status, saydo_orchestrator::TaskStatus::Completed);

    assert_ledger_redacted_and_chain_intact(ws.path());
}
