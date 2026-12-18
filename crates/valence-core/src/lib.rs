#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Core domain types, expenditure circuit breakers, and tamper-evident event ledger for Valence.

pub mod budget;
pub mod domain;
pub mod error;
pub mod ledger;

pub use budget::{BudgetBreaker, BudgetLimit, BudgetSnapshot};
pub use domain::{
    CostRates, ElementTier, GoalLineage, ModelChoice, PriorTurn, Provider, TaskSpec, ThinkingLevel,
    TokenUsage, claude_takes_effort, openai_takes_effort, rates_for_model,
};
pub use error::CoreError;
pub use ledger::{EventKind, EventLedger, LedgerEntry};
