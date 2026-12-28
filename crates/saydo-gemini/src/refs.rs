//! Loss-free pass-by-reference for tool output (UTP v0.2).
//!
//! Three strict rules keep it safe, cache-friendly, and session-safe:
//! 1. Only tool output is touched. User messages, agent role text, `[RUNTIME_TAIL ...]`,
//!    system prefixes, and model turns never change.
//! 2. A reference may only replace text the model has already seen in full in this request
//!    or resumed session. Unseen text is never hidden behind an unopenable tag.
//! 3. The result for message `i` depends only on messages `0..=i`. Earlier messages are
//!    never rewritten, so prompt caches and `--resume` sessions stay valid.

use crate::types::{Message, ModelRequest, ToolCall};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How tool output is shortened before a request leaves the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceMode {
    /// Send everything as it is.
    #[default]
    Off,
    /// Replace repeated or slightly-edited tool output that already appeared earlier.
    Repeats,
    /// `Repeats`, plus an outline instead of the full text for long files read in one go.
    Slices,
}

/// Shorter repeats are cheaper to send than to explain.
const MIN_REPEAT_CHARS: usize = 400;
const MIN_SLICE_CHARS: usize = 3_000;
const MIN_SLICE_LINES: usize = 60;
const HEAD_LINES: usize = 25;
const TAIL_LINES: usize = 8;
const MAX_OUTLINE: usize = 40;

#[derive(Debug, Clone)]
struct Seen {
    label: String,
    text: String,
    /// Known to be in the model's context: written by it, or confirmed by `SessionMemory::sent`.
    confirmed: bool,
}

fn read_target(call: Option<&ToolCall>) -> Option<(&str, bool)> {
    let call = call.filter(|c| c.name == "fs")?;
    let get = |key: &str| call.arguments.get(key);
    if get("action")?.as_str()? != "read" {
        return None;
    }
    let whole = get("start_line").is_none() && get("end_line").is_none();
    Some((get("path")?.as_str()?, whole))
}

fn repeat_of(output: &str, seen: &[Seen]) -> Option<String> {
    let lines: Vec<&str> = output.lines().collect();
    let mut best: Option<(usize, String)> = None;
    for old in seen.iter().rev() {
        if old.text == output {
            return Some(format!(
                "[unchanged: identical to {} above, {} lines]",
                old.label,
                lines.len()
            ));
        }
        let old_lines: Vec<&str> = old.text.lines().collect();
        let max = lines.len().min(old_lines.len());
        let head = (0..max).take_while(|&i| lines[i] == old_lines[i]).count();
        let tail = (0..max - head)
            .take_while(|&i| lines[lines.len() - 1 - i] == old_lines[old_lines.len() - 1 - i])
            .count();
        let kept: usize = lines[..head]
            .iter()
            .chain(&lines[lines.len() - tail..])
            .map(|l| l.len() + 1)
            .sum();
        if kept < MIN_REPEAT_CHARS || kept * 2 < output.len() {
            continue;
        }
        if best.as_ref().is_some_and(|(k, _)| *k >= kept) {
            continue;
        }
        let from = head + 1;
        let to = lines.len() - tail;
        let body: String = lines[head..to]
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{}: {l}\n", from + i))
            .collect();
        let mut text = format!(
            "[{} lines. Same as {} above, except",
            lines.len(),
            old.label
        );
        if to < from {
            text.push_str(&format!(
                " that {} old lines after line {head} are gone]",
                old_lines.len() - head - tail
            ));
        } else {
            text.push_str(&format!(
                " lines {from}-{to}, which replace old lines {from}-{}]\n{body}",
                old_lines.len() - tail
            ));
        }
        if text.len() < output.len() {
            best = Some((kept, text));
        }
    }
    best.map(|(_, text)| text)
}

fn is_landmark(line: &str) -> bool {
    let t = line.trim_start();
    if line.len() - t.len() > 4 {
        return false;
    }
    [
        "fn ",
        "pub ",
        "function ",
        "async ",
        "class ",
        "def ",
        "export ",
        "module.",
        "impl ",
        "struct ",
        "enum ",
        "interface ",
        "type ",
        "const ",
        "# ",
        "## ",
        "### ",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

fn outline(path: &str, output: &str) -> Option<String> {
    let lines: Vec<&str> = output.lines().collect();
    if output.len() < MIN_SLICE_CHARS || lines.len() < MIN_SLICE_LINES {
        return None;
    }
    let first_hidden = HEAD_LINES + 1;
    let last_hidden = lines.len() - TAIL_LINES;
    let marks: Vec<String> = lines[HEAD_LINES..last_hidden]
        .iter()
        .enumerate()
        .filter(|(_, l)| is_landmark(l))
        .take(MAX_OUTLINE)
        .map(|(i, l)| {
            let short: String = l.chars().take(90).collect();
            format!("{}: {short}", first_hidden + i)
        })
        .collect();
    let mut text = lines[..HEAD_LINES].join("\n");
    text.push_str(&format!(
        "\n[NOT SHOWN: lines {first_hidden}-{last_hidden} of {} in {path}. You have not seen them. Before you use or judge them, find them with fs search, or read them with fs read start_line/end_line]\n",
        lines.len()
    ));
    if !marks.is_empty() {
        text.push_str("[outline of the hidden lines]\n");
        text.push_str(&marks.join("\n"));
        text.push('\n');
    }
    text.push_str(&lines[lines.len() - TAIL_LINES..].join("\n"));
    (text.len() < output.len()).then_some(text)
}

/// Returns the shortened request, or `None` when nothing changes.
#[must_use]
pub fn shorten(request: &ModelRequest, mode: ReferenceMode) -> Option<ModelRequest> {
    if mode == ReferenceMode::Off {
        return None;
    }
    let messages = shorten_from(&request.messages, 0, &mut Vec::new(), mode)?;
    let mut out = request.clone();
    out.messages = messages;
    Some(out)
}

/// Shortens tool output in `messages[start..]` and adds what stays whole to `seen`.
fn shorten_from(
    messages: &[Message],
    start: usize,
    seen: &mut Vec<Seen>,
    mode: ReferenceMode,
) -> Option<Vec<Message>> {
    let mut out: Option<Vec<Message>> = None;
    let mut calls: HashMap<&str, &ToolCall> = HashMap::new();
    for (m, message) in messages.iter().enumerate() {
        for call in &message.tool_calls {
            calls.insert(&call.id, call);
            // The model wrote this text itself, so a later read of the file is a repeat.
            if m + 1 >= start
                && call.name == "fs"
                && call.arguments.get("action").and_then(|a| a.as_str()) == Some("write")
                && let (Some(path), Some(body)) = (
                    call.arguments.get("path").and_then(|a| a.as_str()),
                    call.arguments.get("content").and_then(|a| a.as_str()),
                )
            {
                seen.push(Seen {
                    label: format!("what you wrote to {path}"),
                    text: body.to_owned(),
                    confirmed: true,
                });
            }
        }
        if m < start {
            continue;
        }
        for (r, result) in message.tool_results.iter().enumerate() {
            if !result.ok || result.output.len() < MIN_REPEAT_CHARS {
                continue;
            }
            let target = read_target(calls.get(result.call_id.as_str()).copied());
            let mut short = repeat_of(&result.output, seen);
            if short.is_none()
                && mode == ReferenceMode::Slices
                && let Some((path, true)) = target
            {
                short = outline(path, &result.output);
            }
            match short {
                Some(text) => {
                    out.get_or_insert_with(|| messages.to_vec())[m].tool_results[r].output = text;
                }
                // Only text that was really sent in full may be pointed to later.
                None => seen.push(Seen {
                    label: target.map_or_else(
                        || format!("the {} result", result.name),
                        |(path, _)| format!("the read of {path}"),
                    ),
                    text: result.output.clone(),
                    confirmed: false,
                }),
            }
        }
    }
    out
}

/// Past this size a CLI may summarise its own history, so nothing old counts as visible.
const MAX_SESSION_CHARS: usize = 300_000;

/// What one resumed CLI session has received in full. Saydo drops old tool output from a chat,
/// but the session behind `--resume` still holds it.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionMemory {
    seen: Vec<Seen>,
    sent_chars: usize,
}

impl SessionMemory {
    /// Shortens the turns about to be sent; `turns[..start]` are already in the session.
    pub(crate) fn shorten(&mut self, turns: &[Message], start: usize) -> Option<Vec<Message>> {
        if self.sent_chars > MAX_SESSION_CHARS {
            *self = Self::default();
        }
        shorten_from(turns, start, &mut self.seen, ReferenceMode::Repeats)
    }

    /// Call with the final prompt: output that was cut on the way does not count as seen.
    pub(crate) fn sent(&mut self, prompt: &str) {
        self.sent_chars += prompt.len();
        let mut fresh = std::mem::take(&mut self.seen);
        fresh.retain_mut(|s| {
            let ok = s.confirmed || prompt.contains(s.text.trim_end());
            s.confirmed |= ok;
            ok
        });
        self.seen = fresh;
    }
}

/// `SAYDO_SESSION_REFS=1` turns on references inside resumed CLI sessions even when UTP config is off.
pub(crate) fn session_refs_enabled() -> bool {
    std::env::var_os("SAYDO_SESSION_REFS").is_some_and(|v| !v.is_empty() && v != "0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Role, ToolResult};
    use serde_json::json;

    fn text(n: usize) -> String {
        (1..=n)
            .map(|i| format!("line {i} of the harbour log\n"))
            .collect()
    }
    fn turn(id: usize, args: serde_json::Value, output: &str) -> [Message; 2] {
        let id = format!("c{id}");
        let mut call = Message::text(Role::Model, "");
        call.tool_calls.push(ToolCall {
            id: id.clone(),
            name: "fs".into(),
            arguments: args,
        });
        let mut result = Message::text(Role::Tool, "");
        result.tool_results.push(ToolResult {
            call_id: id,
            name: "fs".into(),
            ok: true,
            output: output.to_owned(),
            images: Vec::new(),
        });
        [call, result]
    }
    fn request(turns: Vec<[Message; 2]>) -> ModelRequest {
        let mut r: ModelRequest = serde_json::from_value(json!({
            "tier": "hydrogen", "thinking_level": "low", "system_prefix": "s",
            "prefix_fingerprint": "f", "messages": [], "hydrated_tools": []
        }))
        .expect("request");
        r.messages
            .push(Message::text(Role::User, format!("{}\nTASK", text(80))));
        r.messages.extend(turns.into_iter().flatten());
        r
    }
    fn read(path: &str) -> serde_json::Value {
        json!({"action": "read", "path": path})
    }

    #[test]
    fn user_text_and_first_sight_stay_whole() {
        let r = request(vec![turn(1, read("a"), &text(50))]);
        assert!(shorten(&r, ReferenceMode::Repeats).is_none());
        let s = shorten(&r, ReferenceMode::Slices);
        assert!(s.is_none(), "50 lines are below the slice limit");
    }

    #[test]
    fn repeats_and_small_changes_point_back() {
        let old = text(80);
        let new = old.replace("line 40 of", "line forty of");
        let r = request(vec![
            turn(1, read("a"), &old),
            turn(2, read("a"), &old),
            turn(3, json!({"action":"read","path":"a"}), &new),
        ]);
        let s = shorten(&r, ReferenceMode::Repeats).expect("shorter");
        assert_eq!(s.messages[0], r.messages[0]);
        assert_eq!(s.messages[2], r.messages[2]);
        assert!(
            s.messages[4].tool_results[0]
                .output
                .contains("identical to the read of a")
        );
        let d = &s.messages[6].tool_results[0].output;
        assert!(
            d.contains("40: line forty of") && d.contains("lines 40-40"),
            "{d}"
        );
    }

    #[test]
    fn earlier_messages_never_change_when_the_chat_grows() {
        let turns = [
            turn(1, read("a"), &text(200)),
            turn(
                2,
                json!({"action":"write","path":"b","content":text(90)}),
                "wrote",
            ),
            turn(3, read("b"), &text(90)),
            turn(4, read("a"), &text(200)),
        ];
        for mode in [ReferenceMode::Repeats, ReferenceMode::Slices] {
            let mut before: Vec<Message> = Vec::new();
            for n in 1..=turns.len() {
                let r = request(turns[..n].to_vec());
                let now = shorten(&r, mode).unwrap_or(r).messages;
                assert_eq!(&now[..before.len()], &before[..]);
                before = now;
            }
        }
    }

    #[test]
    fn a_hidden_part_is_never_called_seen() {
        let r = request(vec![
            turn(1, read("a"), &text(200)),
            turn(2, read("a"), &text(200)),
        ]);
        let s = shorten(&r, ReferenceMode::Slices).expect("shorter");
        for i in [2, 4] {
            let o = &s.messages[i].tool_results[0].output;
            assert!(o.contains("NOT SHOWN: lines 26-192 of 200 in a"), "{o}");
        }
    }

    #[test]
    fn a_session_remembers_what_the_chat_dropped() {
        let mut mem = SessionMemory::default();
        let first = request(vec![turn(1, read("a"), &text(80))]).messages;
        assert!(mem.shorten(&first, 0).is_none());
        mem.sent(&text(80));
        let next = request(vec![turn(2, read("a"), &text(80))]).messages;
        let short = mem.shorten(&next, 2).expect("shorter");
        assert!(
            short[2].tool_results[0]
                .output
                .contains("identical to the read of a")
        );
    }

    #[test]
    fn a_session_never_points_to_output_that_was_cut() {
        let mut mem = SessionMemory::default();
        let first = request(vec![turn(1, read("a"), &text(80))]).messages;
        mem.shorten(&first, 0);
        mem.sent("only the head was sent");
        let next = request(vec![turn(2, read("a"), &text(80))]).messages;
        assert!(mem.shorten(&next, 2).is_none());
    }
}
