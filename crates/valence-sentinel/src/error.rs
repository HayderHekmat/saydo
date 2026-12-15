use thiserror::Error;

/// Errors raised by `Sentinel` capability enforcement and secret mediation.
#[derive(Debug, Error)]
pub enum SentinelError {
    /// Action denied by default-deny capability policy.
    #[error("capability denied for {action}: {reason}")]
    CapabilityDenied {
        /// Requested action category.
        action: String,
        /// Explanation of why it was rejected.
        reason: String,
    },

    /// Path resolved outside permitted workspace or grant subtree.
    #[error("path traversal / jail escape blocked for `{path}`: {reason}")]
    PathEscape {
        /// Offending raw path.
        path: String,
        /// Reason for rejection.
        reason: String,
    },

    /// Surrogate secret handle missing or unauthorized for the target/tool.
    #[error("secret access denied for handle `{handle}`: {reason}")]
    SecretDenied {
        /// Surrogate handle name.
        handle: String,
        /// Reason for rejection.
        reason: String,
    },

    /// Underlying filesystem canonicalization I/O error.
    #[error("sentinel I/O error: {0}")]
    Io(#[from] std::io::Error),
}
