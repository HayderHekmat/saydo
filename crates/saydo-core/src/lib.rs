#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

//! Core domain types, expenditure circuit breakers, and tamper-evident event ledger for Saydo.

pub mod budget;
pub mod domain;
pub mod error;
pub mod ledger;

pub use budget::{BudgetBreaker, BudgetLimit, BudgetSnapshot};
pub use domain::{
    CostRates, ElementTier, GoalLineage, KeyMode, ModelChoice, PriorTurn, Provider, ProviderKind,
    ProviderSpec, TaskSpec, ThinkingLevel, TokenUsage, api_equivalent_rates, claude_takes_effort,
    env_flag, openai_takes_effort, rates_for_model, strip_utf8_bom,
};
pub use error::CoreError;
pub use ledger::{EventKind, EventLedger, LedgerEntry};
