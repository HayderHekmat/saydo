use std::str::FromStr;

use crate::base60::is_valid_handle60;
use crate::error::UtpError;
use crate::model::{Budget, Header, LineRange, RefItem, Role, Stance, Step, Tablet, Verification};

/// Parses and strictly validates a UTP v0.1 5-field uniform tablet frame in O(|T|) time.
pub fn parse_tablet(input: &str) -> Result<Tablet, UtpError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(UtpError::EmptyFrame);
    }

    let mut lines = trimmed.lines().enumerate().peekable();

    // 1. T#<id>
    let Some((idx, line)) = lines.next() else {
        return Err(UtpError::EmptyFrame);
    };
    let id = parse_tablet_id(idx + 1, line.trim())?;

    // 2. H: <FROM>-><TO> OP:<00..59>
    let Some((idx, line)) = lines.next() else {
        return Err(UtpError::MissingSection { section: "H:" });
    };
    let header = parse_header(idx + 1, line.trim())?;

    // 3. B: Q:<01..60>/60 PRI:<01..60>/60
    let Some((idx, line)) = lines.next() else {
        return Err(UtpError::MissingSection { section: "B:" });
    };
    let budget = parse_budget(idx + 1, line.trim())?;

    // 4. R: <#ref1 #ref2[start..end] | NONE>
    let Some((idx, line)) = lines.next() else {
        return Err(UtpError::MissingSection { section: "R:" });
    };
    let refs = parse_refs(idx + 1, line.trim())?;

    // 5. P:
    let Some((idx, line)) = lines.next() else {
        return Err(UtpError::MissingSection { section: "P:" });
    };
    if line.trim() != "P:" {
        return Err(UtpError::UnexpectedLine {
            line: idx + 1,
            expected: "P:",
            found: line.trim().to_owned(),
        });
    }

    let mut steps = Vec::new();
    let verification_line = loop {
        let Some((idx, raw_line)) = lines.next() else {
            return Err(UtpError::MissingSection { section: "S:" });
        };
        let stripped = raw_line.trim();
        if stripped.is_empty() {
            return Err(UtpError::InvalidStep {
                line: idx + 1,
                detail: "blank line inside P: block".to_owned(),
            });
        }
        if stripped.starts_with("S:") {
            break (idx + 1, stripped);
        }
        let step = parse_step(idx + 1, stripped, steps.len() + 1)?;
        steps.push(step);
    };

    if steps.is_empty() {
        return Err(UtpError::EmptyProcedure);
    }

    // 6. S: <check_1> + <check_2> [SIG:<11-char-handle>]
    let verification = parse_verification(verification_line.0, verification_line.1)?;

    // Reject trailing non-empty lines after S:
    if let Some((idx, extra)) = lines.next() {
        return Err(UtpError::UnexpectedLine {
            line: idx + 1,
            expected: "end of frame",
            found: extra.trim().to_owned(),
        });
    }

    Ok(Tablet {
        id,
        header,
        budget,
        refs,
        steps,
        verification,
    })
}

fn parse_tablet_id(line_no: usize, line: &str) -> Result<String, UtpError> {
    let Some(rest) = line.strip_prefix("T#") else {
        return Err(UtpError::UnexpectedLine {
            line: line_no,
            expected: "T#<id>",
            found: line.to_owned(),
        });
    };
    if rest.is_empty() || rest.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(UtpError::InvalidTabletId {
            line: line_no,
            detail: "id must be non-empty without whitespace".to_owned(),
        });
    }
    if !rest
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(UtpError::InvalidTabletId {
            line: line_no,
            detail: format!("invalid characters in tablet id '{rest}'"),
        });
    }
    Ok(rest.to_owned())
}

fn parse_header(line_no: usize, line: &str) -> Result<Header, UtpError> {
    let Some(rest) = line.strip_prefix("H:") else {
        return Err(UtpError::UnexpectedLine {
            line: line_no,
            expected: "H: <FROM>-><TO> OP:<00..59>",
            found: line.to_owned(),
        });
    };
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() != 2 {
        return Err(UtpError::InvalidHeader {
            detail: format!("expected '<FROM>-><TO> OP:<00..59>', got '{rest}'"),
        });
    }

    let Some((from_str, to_str)) = parts[0].split_once("->") else {
        return Err(UtpError::InvalidHeader {
            detail: format!("missing '->' in route '{}'", parts[0]),
        });
    };
    let from = Role::from_str(from_str)?;
    let to = Role::from_str(to_str)?;

    let Some(op_str) = parts[1].strip_prefix("OP:") else {
        return Err(UtpError::InvalidHeader {
            detail: format!("expected 'OP:<00..59>', got '{}'", parts[1]),
        });
    };
    if op_str.len() != 2 || !op_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UtpError::InvalidOpCode {
            value: op_str.to_owned(),
        });
    }
    let op: u8 = op_str.parse().map_err(|_| UtpError::InvalidOpCode {
        value: op_str.to_owned(),
    })?;
    if op > 59 {
        return Err(UtpError::InvalidOpCode {
            value: op_str.to_owned(),
        });
    }

    Ok(Header { from, to, op })
}

fn parse_budget(line_no: usize, line: &str) -> Result<Budget, UtpError> {
    let Some(rest) = line.strip_prefix("B:") else {
        return Err(UtpError::UnexpectedLine {
            line: line_no,
            expected: "B: Q:<01..60>/60 PRI:<01..60>/60",
            found: line.to_owned(),
        });
    };
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() != 2 {
        return Err(UtpError::InvalidBudget {
            detail: format!("expected 'Q:<01..60>/60 PRI:<01..60>/60', got '{rest}'"),
        });
    }

    let quota = parse_sexagesimal_ratio(parts[0], "Q")?;
    let priority = parse_sexagesimal_ratio(parts[1], "PRI")?;

    Ok(Budget { quota, priority })
}

fn parse_sexagesimal_ratio(token: &str, field: &'static str) -> Result<u8, UtpError> {
    let prefix = format!("{field}:");
    let Some(after_prefix) = token.strip_prefix(&prefix) else {
        return Err(UtpError::InvalidBudget {
            detail: format!("expected '{field}:<01..60>/60', got '{token}'"),
        });
    };
    let Some(num_str) = after_prefix.strip_suffix("/60") else {
        return Err(UtpError::InvalidBudget {
            detail: format!("budget '{token}' must use '/60' denominator"),
        });
    };
    if num_str.is_empty() || num_str.len() > 2 || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UtpError::InvalidBudget {
            detail: format!("invalid numerator '{num_str}' in '{token}'"),
        });
    }
    let val: u16 = num_str.parse().map_err(|_| UtpError::InvalidBudget {
        detail: format!("invalid integer '{num_str}' in '{token}'"),
    })?;
    if !(1..=60).contains(&val) {
        return Err(UtpError::BudgetOutOfRange { field, value: val });
    }
    Ok(val as u8)
}

fn parse_refs(line_no: usize, line: &str) -> Result<Vec<RefItem>, UtpError> {
    let Some(rest) = line.strip_prefix("R:") else {
        return Err(UtpError::UnexpectedLine {
            line: line_no,
            expected: "R: <#ref1 #ref2[start..end] | NONE>",
            found: line.to_owned(),
        });
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(UtpError::InvalidReference {
            token: String::new(),
            detail: "R: cannot be empty; use 'R: NONE' if no references".to_owned(),
        });
    }
    if rest == "NONE" {
        return Ok(Vec::new());
    }

    let mut refs = Vec::new();
    for token in rest.split_whitespace() {
        if token == "NONE" {
            return Err(UtpError::InvalidReference {
                token: token.to_owned(),
                detail: "'NONE' cannot be combined with other references".to_owned(),
            });
        }
        refs.push(parse_single_ref(token)?);
    }
    Ok(refs)
}

fn parse_single_ref(token: &str) -> Result<RefItem, UtpError> {
    if !token.starts_with('#') {
        return Err(UtpError::InvalidReference {
            token: token.to_owned(),
            detail: "reference must start with '#'".to_owned(),
        });
    }

    let (id_part, range) = if let Some(bracket_idx) = token.find('[') {
        if !token.ends_with(']') {
            return Err(UtpError::InvalidReference {
                token: token.to_owned(),
                detail: "unclosed '[' in line range".to_owned(),
            });
        }
        let id_str = &token[..bracket_idx];
        let range_inner = &token[bracket_idx + 1..token.len() - 1];
        let Some((start_str, end_str)) = range_inner.split_once("..") else {
            return Err(UtpError::InvalidReference {
                token: token.to_owned(),
                detail: "line range must be formatted as [start..end]".to_owned(),
            });
        };
        let start: usize = start_str.parse().map_err(|_| UtpError::InvalidReference {
            token: token.to_owned(),
            detail: format!("invalid start line '{start_str}'"),
        })?;
        let end: usize = end_str.parse().map_err(|_| UtpError::InvalidReference {
            token: token.to_owned(),
            detail: format!("invalid end line '{end_str}'"),
        })?;
        if start < 1 || end < start {
            return Err(UtpError::InvalidRange {
                token: token.to_owned(),
                start,
                end,
            });
        }
        (id_str, Some(LineRange { start, end }))
    } else {
        (token, None)
    };

    if id_part.len() < 2
        || !id_part[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(UtpError::InvalidReference {
            token: token.to_owned(),
            detail: "reference identifier after '#' must be non-empty alphanumeric/._-".to_owned(),
        });
    }

    Ok(RefItem {
        id: id_part.to_owned(),
        range,
    })
}

fn parse_step(line_no: usize, line: &str, expected_index: usize) -> Result<Step, UtpError> {
    let Some((num_str, rest)) = line.split_once('.') else {
        return Err(UtpError::InvalidStep {
            line: line_no,
            detail: format!("expected '<n>. <stance> <UPPER_VERB> [args]', got '{line}'"),
        });
    };
    let index: usize = num_str.trim().parse().map_err(|_| UtpError::InvalidStep {
        line: line_no,
        detail: format!("invalid step number '{num_str}'"),
    })?;
    if index != expected_index {
        return Err(UtpError::InvalidStep {
            line: line_no,
            detail: format!("expected step index {expected_index}, got {index}"),
        });
    }

    let rest = rest.trim();
    if rest.is_empty() {
        return Err(UtpError::InvalidStance {
            line: line_no,
            detail: "missing stance prefix after step number".to_owned(),
        });
    }

    // Strict LL(1) 1-byte lookahead on disjoint FIRST sets: {'@'}, {'~'}, {'?'}.
    let (stance_tok, after_stance) = match rest.find(|c: char| c.is_ascii_whitespace()) {
        Some(pos) => (&rest[..pos], rest[pos..].trim()),
        None => {
            return Err(UtpError::InvalidStep {
                line: line_no,
                detail: format!("missing verb after stance '{rest}'"),
            });
        }
    };

    let stance = match stance_tok.as_bytes().first().copied() {
        Some(b'@') if stance_tok == "@" => Stance::Assert,
        Some(b'?') if stance_tok == "?" => Stance::Open,
        Some(b'~') => {
            let ref_part = &stance_tok[1..];
            if ref_part.is_empty() {
                return Err(UtpError::InvalidStance {
                    line: line_no,
                    detail: "attribution '~' requires a #<ref> handle".to_owned(),
                });
            }
            let ref_item = parse_single_ref(ref_part).map_err(|e| UtpError::InvalidStance {
                line: line_no,
                detail: e.to_string(),
            })?;
            Stance::Attribute(ref_item)
        }
        _ => {
            return Err(UtpError::InvalidStance {
                line: line_no,
                detail: format!("unexpected token '{stance_tok}'"),
            });
        }
    };

    if after_stance.is_empty() {
        return Err(UtpError::InvalidStep {
            line: line_no,
            detail: "missing verb after stance prefix".to_owned(),
        });
    }

    let (verb, args) = match after_stance.find(|c: char| c.is_ascii_whitespace()) {
        Some(pos) => {
            let v = &after_stance[..pos];
            let a = after_stance[pos..].trim();
            (
                v,
                if a.is_empty() {
                    None
                } else {
                    Some(a.to_owned())
                },
            )
        }
        None => (after_stance, None),
    };

    if verb.is_empty()
        || !verb.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        || !verb.bytes().any(|b| b.is_ascii_uppercase())
    {
        return Err(UtpError::InvalidVerb {
            line: line_no,
            verb: verb.to_owned(),
        });
    }

    Ok(Step {
        index,
        stance,
        verb: verb.to_owned(),
        args,
    })
}

fn parse_verification(line_no: usize, line: &str) -> Result<Verification, UtpError> {
    let Some(rest) = line.strip_prefix("S:") else {
        return Err(UtpError::UnexpectedLine {
            line: line_no,
            expected: "S: <check_1> + <check_2> [SIG:<11-char-handle>]",
            found: line.to_owned(),
        });
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(UtpError::EmptyVerification);
    }

    // Check for optional trailing SIG:<11-char-handle>
    let (checks_part, signature) = if let Some(sig_idx) = rest.rfind("SIG:") {
        let before = &rest[..sig_idx];
        // Ensure SIG: is either at start or preceded by whitespace
        if sig_idx == 0 || before.ends_with(char::is_whitespace) {
            let handle = rest[sig_idx + 4..].trim();
            if !is_valid_handle60(handle) {
                return Err(UtpError::InvalidSignatureHandle {
                    handle: handle.to_owned(),
                });
            }
            (before.trim(), Some(handle.to_owned()))
        } else {
            (rest, None)
        }
    } else {
        (rest, None)
    };

    if checks_part.is_empty() {
        return Err(UtpError::EmptyVerification);
    }

    let mut checks = Vec::new();
    for raw in checks_part.split('+') {
        let check = raw.trim();
        if check.is_empty() {
            return Err(UtpError::EmptyVerification);
        }
        checks.push(check.to_owned());
    }

    if checks.is_empty() {
        return Err(UtpError::EmptyVerification);
    }

    Ok(Verification { checks, signature })
}
