use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::UtpError;

/// Agent role identifier in UTP v0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Planner
    P,
    /// Coder
    C,
    /// Reviewer
    R,
    /// Tester
    T,
    /// Video / Media
    V,
    /// Proxy
    X,
}

impl Role {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::P => "P",
            Self::C => "C",
            Self::R => "R",
            Self::T => "T",
            Self::V => "V",
            Self::X => "X",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = UtpError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "P" => Ok(Self::P),
            "C" => Ok(Self::C),
            "R" => Ok(Self::R),
            "T" => Ok(Self::T),
            "V" => Ok(Self::V),
            "X" => Ok(Self::X),
            other => Err(UtpError::InvalidRole {
                role: other.to_owned(),
            }),
        }
    }
}

/// Routing and operation header (`H: <FROM>-><TO> OP:<00..59>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub from: Role,
    pub to: Role,
    pub op: u8,
}

/// Sexagesimal resource budget (`B: Q:<01..60>/60 PRI:<01..60>/60`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    pub quota: u8,
    pub priority: u8,
}

impl Budget {
    /// Computes exact integer token allocation `(pool * Q) / 60`.
    #[must_use]
    pub const fn max_tokens_for_session(self, pool: u32) -> u32 {
        ((pool as u64 * self.quota as u64) / 60) as u32
    }
}

/// 1-indexed inclusive line range `[start..end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
}

/// A Pass-by-Reference pointer with an optional 1-indexed inclusive line slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefItem {
    pub id: String,
    pub range: Option<LineRange>,
}

impl fmt::Display for RefItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.range {
            Some(r) => write!(f, "{}[{}..{}]", self.id, r.start, r.end),
            None => f.write_str(&self.id),
        }
    }
}

/// Epistemic stance prefix required on every UTP v0.2 procedure step (`P:`).
/// Preserves strict LL(1) disjoint `FIRST` sets (`'@'`, `'~'`, `'?'`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stance {
    /// `@`: Sending agent commits to this step or claim as its own assertion.
    Assert,
    /// `~<ref>`: Attributed to a peer tablet or source handle without committing to its truth value.
    Attribute(RefItem),
    /// `?`: Open question or unverified check with no commitment.
    Open,
}

impl fmt::Display for Stance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Assert => f.write_str("@"),
            Self::Attribute(r) => write!(f, "~{r}"),
            Self::Open => f.write_str("?"),
        }
    }
}

/// Counts of epistemic stances across a tablet's `P:` steps for assertion-aware evaluation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StanceSummary {
    pub asserted: usize,
    pub attributed: usize,
    pub open: usize,
}

/// A numbered procedural step in `P:` with mandatory UTP v0.2 epistemic stance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub index: usize,
    pub stance: Stance,
    pub verb: String,
    pub args: Option<String>,
}

/// Verification predicates and optional 11-char `STS-360` handle in `S:`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    pub checks: Vec<String>,
    pub signature: Option<String>,
}

/// A validated UTP v0.1 5-field uniform tablet frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tablet {
    pub id: String,
    pub header: Header,
    pub budget: Budget,
    pub refs: Vec<RefItem>,
    pub steps: Vec<Step>,
    pub verification: Verification,
}

impl Tablet {
    /// Exact integer token quota `(pool * Q) / 60`.
    #[must_use]
    pub const fn max_tokens_for_session(&self, pool: u32) -> u32 {
        self.budget.max_tokens_for_session(pool)
    }

    /// Returns counts of `@` (asserted), `~<ref>` (attributed), and `?` (open) steps.
    #[must_use]
    pub fn stance_counts(&self) -> StanceSummary {
        let mut summary = StanceSummary::default();
        for step in &self.steps {
            match step.stance {
                Stance::Assert => summary.asserted += 1,
                Stance::Attribute(_) => summary.attributed += 1,
                Stance::Open => summary.open += 1,
            }
        }
        summary
    }

    /// Returns a cloned tablet with `SIG:<handle_60>` attached.
    #[must_use]
    pub fn with_signature(&self, handle_60: String) -> Self {
        let mut cloned = self.clone();
        cloned.verification.signature = Some(handle_60);
        cloned
    }

    /// Canonical serialization preserving `SIG:<handle>` if present.
    /// Satisfies round-trip invariance: `parse_tablet(&t.canonical()) == Ok(t)`.
    #[must_use]
    pub fn canonical(&self) -> String {
        self.format_canonical(true)
    }

    /// Canonical serialization omitting any `SIG:<handle>` suffix.
    /// Used as the deterministic pre-image for `STS-360` sealing.
    #[must_use]
    pub fn canonical_unsigned(&self) -> String {
        self.format_canonical(false)
    }

    fn format_canonical(&self, include_sig: bool) -> String {
        let mut out = String::with_capacity(256);
        out.push_str("T#");
        out.push_str(&self.id);
        out.push('\n');

        out.push_str(&format!(
            "H: {}->{} OP:{:02}\n",
            self.header.from, self.header.to, self.header.op
        ));

        out.push_str(&format!(
            "B: Q:{:02}/60 PRI:{:02}/60\n",
            self.budget.quota, self.budget.priority
        ));

        out.push_str("R: ");
        if self.refs.is_empty() {
            out.push_str("NONE");
        } else {
            for (idx, item) in self.refs.iter().enumerate() {
                if idx > 0 {
                    out.push(' ');
                }
                out.push_str(&item.to_string());
            }
        }
        out.push('\n');

        out.push_str("P:\n");
        for step in &self.steps {
            match &step.args {
                Some(args) if !args.is_empty() => {
                    out.push_str(&format!(
                        "  {}. {} {} {}\n",
                        step.index, step.stance, step.verb, args
                    ));
                }
                _ => {
                    out.push_str(&format!(
                        "  {}. {} {}\n",
                        step.index, step.stance, step.verb
                    ));
                }
            }
        }

        out.push_str("S: ");
        out.push_str(&self.verification.checks.join(" + "));
        if include_sig {
            if let Some(sig) = &self.verification.signature {
                out.push_str(" SIG:");
                out.push_str(sig);
            }
        }
        out
    }
}

/// Resolves an optional 1-indexed inclusive line slice from a reference's text content.
pub fn resolve_ref_slice(
    id: &str,
    content: &str,
    range: Option<LineRange>,
) -> Result<String, UtpError> {
    let Some(range) = range else {
        return Ok(content.to_owned());
    };

    let lines: Vec<&str> = content.lines().collect();
    if range.start == 0 || range.end < range.start || range.end > lines.len() {
        return Err(UtpError::LineRangeOutOfBounds {
            id: id.to_owned(),
            start: range.start,
            end: range.end,
            total_lines: lines.len(),
        });
    }

    Ok(lines[range.start - 1..range.end].join("\n"))
}
