use thiserror::Error;

/// Protocol error codes defined by UTP v0.1.
pub const OP_ERR_PARSE: u8 = 51;
pub const OP_ERR_REF: u8 = 52;

/// Typed errors for UTP v0.1 parsing, validation, Base-60 encoding, and reference resolution.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UtpError {
    #[error("empty tablet frame")]
    EmptyFrame,

    #[error("invalid tablet id on line {line}: {detail}")]
    InvalidTabletId { line: usize, detail: String },

    #[error("missing required section '{section}'")]
    MissingSection { section: &'static str },

    #[error("unexpected line {line}: expected {expected}, found '{found}'")]
    UnexpectedLine {
        line: usize,
        expected: &'static str,
        found: String,
    },

    #[error("invalid header: {detail}")]
    InvalidHeader { detail: String },

    #[error("invalid role '{role}'; expected one of P, C, R, T, V, X")]
    InvalidRole { role: String },

    #[error("invalid OP code '{value}'; must be 00..=59")]
    InvalidOpCode { value: String },

    #[error("invalid budget line: {detail}")]
    InvalidBudget { detail: String },

    #[error("budget field '{field}' value {value} out of range 1..=60")]
    BudgetOutOfRange { field: &'static str, value: u16 },

    #[error("invalid reference token '{token}': {detail}")]
    InvalidReference { token: String, detail: String },

    #[error(
        "invalid line range in '{token}': [{start}..{end}] requires start >= 1 and end >= start"
    )]
    InvalidRange {
        token: String,
        start: usize,
        end: usize,
    },

    #[error("invalid procedure step on line {line}: {detail}")]
    InvalidStep { line: usize, detail: String },

    #[error("invalid epistemic stance on line {line}: {detail}; expected '@', '~#<ref>', or '?'")]
    InvalidStance { line: usize, detail: String },

    #[error("invalid verb '{verb}' on line {line}; must be ASCII uppercase letters and '_' only")]
    InvalidVerb { line: usize, verb: String },

    #[error("procedure section P: requires at least one step")]
    EmptyProcedure,

    #[error("verification section S: requires at least one predicate")]
    EmptyVerification,

    #[error("invalid signature handle '{handle}'; must be exactly 11 Base-60 characters")]
    InvalidSignatureHandle { handle: String },

    #[error("invalid Base-60 character '{ch}'")]
    InvalidBase60Char { ch: char },

    #[error("invalid Base-60 length: expected {expected}, got {actual}")]
    InvalidBase60Length { expected: usize, actual: usize },

    #[error("Base-60 decoded integer overflows target width of {bytes} bytes")]
    Base60Overflow { bytes: usize },

    #[error("missing reference '{id}'")]
    MissingReference { id: String },

    #[error(
        "reference '{id}' line range [{start}..{end}] out of bounds (total lines: {total_lines})"
    )]
    LineRangeOutOfBounds {
        id: String,
        start: usize,
        end: usize,
        total_lines: usize,
    },
}

impl UtpError {
    /// Maps the error to its UTP v0.1 protocol OP code (`OP:51` for parse/validation, `OP:52` for reference resolution).
    #[must_use]
    pub const fn op_code(&self) -> u8 {
        match self {
            Self::MissingReference { .. } | Self::LineRangeOutOfBounds { .. } => OP_ERR_REF,
            _ => OP_ERR_PARSE,
        }
    }
}
