//! The money balance of the account behind a model service's key.
//!
//! The shared account-report collector in [`super::reports`] owns the
//! scheduling, persistence and credential isolation for balances and coding
//! plan usage. These entry points keep the balance API unchanged.

pub use super::reports::balance::*;
