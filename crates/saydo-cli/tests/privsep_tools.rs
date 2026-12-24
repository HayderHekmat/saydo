#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use saydo_sentinel::{CommandAuthority, CoreToToolsFrame, SessionKey, ToolsToCoreFrame};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use tempfile::tempdir;

#[test]
fn privsep_tools_worker_enforces_signed_commands_replay_tamper_and_workspace_jail() {
    let outside = tempdir().unwrap();
    let workspace = tempdir().unwrap();
    let secret_file = outside.path().join("outside_secret.txt");
    std::fs::write(&secret_file, "TOP_SECRET_OUTSIDE").unwrap();
    std::fs::write(workspace.path().join("hello.txt"), "hello from privsep").unwrap();

    let session_id = "privsep-it-1";
    let key = SessionKey::from_bytes([0x5A; 32]);
    let mut auth = CommandAuthority::new(session_id, key.clone());

    let mut child = Command::new(env!("CARGO_BIN_EXE_saydo"))
        .args([
            "__privsep-tools",
            "--dir",
            workspace.path().to_str().unwrap(),
            "--session-id",
            session_id,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    // Hand off ephemeral 32-byte session key on line 1 of stdin.
    writeln!(stdin, "{}", key.to_hex()).unwrap();
    stdin.flush().unwrap();

    let mut send_frame = |frame: &CoreToToolsFrame| -> ToolsToCoreFrame {
        let line = serde_json::to_string(frame).unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        let mut resp = String::new();
        stdout.read_line(&mut resp).unwrap();
        serde_json::from_str(&resp).unwrap()
    };

    // 1. Valid signed `fs.read` inside workspace succeeds.
    let args1 = r#"{"action":"read","path":"hello.txt"}"#.to_owned();
    let cap1 = auth.mint("fs", &args1).unwrap();
    let r1 = send_frame(&CoreToToolsFrame {
        capability: cap1.clone(),
        args_canonical: args1.clone(),
    });
    assert!(r1.ok, "expected valid signed fs.read to succeed: {r1:?}");
    assert!(r1.output.contains("hello from privsep"));

    // 2. Replaying cap1 is rejected.
    let r_replay = send_frame(&CoreToToolsFrame {
        capability: cap1,
        args_canonical: args1,
    });
    assert!(!r_replay.ok);
    assert!(r_replay.output.contains("out-of-order or replayed"));

    // 3. Tampered arguments for cap2 are rejected (note: verifier seq does NOT advance).
    let args2 = r#"{"action":"read","path":"hello.txt"}"#.to_owned();
    let cap2 = auth.mint("fs", &args2).unwrap();
    let r_tamper = send_frame(&CoreToToolsFrame {
        capability: cap2,
        args_canonical: r#"{"action":"read","path":"other.txt"}"#.to_owned(),
    });
    assert!(!r_tamper.ok);
    assert!(r_tamper.output.contains("tampered"));

    // 4. Signed attempt to read outside workspace is denied by Sentinel jail.
    // Re-sync authority seq with verifier (verifier is still at seq 2).
    let mut auth2 = CommandAuthority::new(session_id, key);
    let _ = auth2.mint("fs", "{}").unwrap(); // skip seq 1
    let escape_args = serde_json::json!({
        "action": "read",
        "path": secret_file.to_string_lossy()
    })
    .to_string();
    let cap_escape = auth2.mint("fs", &escape_args).unwrap();
    let r_escape = send_frame(&CoreToToolsFrame {
        capability: cap_escape,
        args_canonical: escape_args,
    });
    assert!(!r_escape.ok);
    assert!(!r_escape.output.contains("TOP_SECRET_OUTSIDE"));

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}
