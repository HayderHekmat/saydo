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

    /// The command is allowed in general, but this form deletes, replaces or ends something
    /// and needs the person's OK first; `command` is the whole command, which an `ExecPrefix`
    /// grant of exactly that text allows once.
    #[error(
        "`{what}` deletes, replaces or ends something; `{command}` runs with your OK, or under \
         an allowed prefix that names the form (Settings, Safety)"
    )]
    NeedsConsent {
        /// The destructive form, such as `git push --force`.
        what: String,
        /// The command as it was asked for.
        command: String,
    },

    /// Underlying filesystem canonicalization I/O error.
    #[error("sentinel I/O error: {0}")]
    Io(#[from] std::io::Error),
}
