#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Host-side Sentinel capability firewall, canonical path-traversal jail,
//! surrogate secret substitution, and bidirectional observation scrubbing.

pub mod error;
pub mod guard;
pub mod policy;
pub mod vault;

pub use error::SentinelError;
pub use guard::Sentinel;
pub use policy::{ActionRequest, CapabilityGrant, SentinelPolicy};
pub use vault::SecretVault;
