//! Validates every fenced ```` ```text ```` UTP tablet block starting with `T#` in
//! `README.md` and `docs/utp-protocol.md` against the real UTP v0.2 parser so docs
//! cannot drift from the grammar.
//!
//! Supported preceding HTML comment markers (on the non-empty line right before the fence):
//! - `<!-- utp-example: invalid -->`: asserts that parsing fails with `OP:51` (`OP_ERR_PARSE`).
//! - `<!-- utp-example: grammar -->`: skips abstract BNF templates (e.g. `T#<id>`).

use std::fs;
use std::path::PathBuf;
use utp_core::{parse_tablet, OP_ERR_PARSE};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[derive(Debug)]
struct DocBlock {
    file: String,
    start_line: usize,
    marker: Option<String>,
    content: String,
}

fn extract_utp_blocks(rel_path: &str) -> Vec<DocBlock> {
    let full = repo_root().join(rel_path);
    let raw = fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", full.display()));
    let lines: Vec<&str> = raw.lines().collect();

    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == "```text" {
            // Find the nearest non-empty line before the opening fence for an optional marker.
            let mut marker = None;
            let mut j = i;
            while j > 0 {
                j -= 1;
                let prev = lines[j].trim();
                if prev.is_empty() {
                    continue;
                }
                if let Some(rest) = prev.strip_prefix("<!-- utp-example:") {
                    if let Some(val) = rest.strip_suffix("-->") {
                        marker = Some(val.trim().to_owned());
                    }
                }
                break;
            }

            let start_line = i + 2;
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() && lines[i].trim() != "```" {
                body.push(lines[i]);
                i += 1;
            }
            assert!(
                i < lines.len(),
                "{rel_path}:{start_line}: unclosed ```text fence"
            );

            let content = body.join("\n");
            if content.trim_start().starts_with("T#") {
                blocks.push(DocBlock {
                    file: rel_path.to_owned(),
                    start_line,
                    marker,
                    content,
                });
            }
        }
        i += 1;
    }
    blocks
}

#[test]
fn doc_utp_tablets_match_v02_grammar() {
    let files = ["README.md", "docs/utp-protocol.md"];
    let mut validated = 0usize;

    for rel in files {
        let blocks = extract_utp_blocks(rel);
        for block in blocks {
            match block.marker.as_deref() {
                Some("grammar") => continue,
                Some("invalid") => {
                    let err = parse_tablet(&block.content).unwrap_err_or_panic(&block);
                    assert_eq!(
                        err.op_code(),
                        OP_ERR_PARSE,
                        "{}:{}: expected OP:51 parse error, got {:?}",
                        block.file,
                        block.start_line,
                        err
                    );
                    validated += 1;
                }
                Some(other) => {
                    panic!(
                        "{}:{}: unknown utp-example marker `{other}`",
                        block.file, block.start_line
                    );
                }
                None => {
                    let tablet = parse_tablet(&block.content).unwrap_or_else(|e| {
                        panic!(
                            "{}:{}: invalid UTP v0.2 tablet ({}):\n{}\nError: {e}",
                            block.file,
                            block.start_line,
                            e.op_code(),
                            block.content
                        )
                    });
                    assert_eq!(
                        tablet.canonical(),
                        block.content.trim(),
                        "{}:{}: UTP tablet is not in canonical v0.2 spacing/formatting",
                        block.file,
                        block.start_line
                    );
                    validated += 1;
                }
            }
        }
    }

    assert!(
        validated >= 2,
        "expected at least 2 concrete UTP tablet examples across README.md and docs/utp-protocol.md, found {validated}"
    );
}

trait ExpectErrExt<T, E> {
    fn unwrap_err_or_panic(self, block: &DocBlock) -> E;
}

impl<T, E> ExpectErrExt<T, E> for Result<T, E> {
    fn unwrap_err_or_panic(self, block: &DocBlock) -> E {
        match self {
            Ok(_) => panic!(
                "{}:{}: expected invalid UTP tablet to fail parsing, but it succeeded:\n{}",
                block.file, block.start_line, block.content
            ),
            Err(e) => e,
        }
    }
}

#[test]
fn readme_t14_seal_matches_sts360_from_genesis() {
    let readme = fs::read_to_string(repo_root().join("README.md")).expect("read README.md");
    let blocks = extract_utp_blocks("README.md");
    let t14_block = blocks
        .iter()
        .find(|b| b.content.starts_with("T#14\n") && b.marker.is_none())
        .expect("README.md must contain concrete T#14 tablet");
    let tablet = parse_tablet(&t14_block.content).expect("T#14 must parse");
    let seal = utp_core::compute_sts360(&tablet.canonical_unsigned(), utp_core::GENESIS_STS360);
    assert_eq!(
        tablet.verification.signature.as_deref(),
        Some(seal.handle_60.as_str()),
        "README T#14 SIG must match real STS-360 handle computed from GENESIS_STS360 (expected `SIG:{}`)",
        seal.handle_60
    );
    assert!(
        readme.contains(&format!("SIG:{}", seal.handle_60)),
        "README.md missing computed SIG:{}",
        seal.handle_60
    );
}
