//! Crux core of the Domovoi clients: pairs with a server, keeps the
//! shell (projects + threads), the selected thread, terminals, diffs, files,
//! git status and settings in sync over its RPC socket, and turns user intents into
//! orchestration commands. Shells render the view model and run effects.
//!
//! The thread projection rules are `domovoi_model`'s, the same ones domovoi-server uses.

boltffi::scaffolding!();

mod agent_tools;
pub mod app;
mod artifacts;
pub mod client;
mod commit_draft;
pub mod companion;
pub mod copy;
pub mod delta;
pub mod diagrams;
pub mod diff;
pub mod environments;
pub mod ffi;
pub mod ffi_local;
#[cfg(feature = "remote")]
pub mod ffi_remote;
pub mod gallery;
mod handoff;
pub mod highlight;
pub mod host_terminals;
mod issues;
pub mod local;
pub mod machine_warning;
pub mod markdown;
pub mod model;
mod model_prefs;
pub mod notification_prefs;
pub mod notify;
pub mod offline;
mod opencode;
pub mod present;
pub mod project_icons;
mod prompt_suggestions;
mod pull_request_sheet;
pub mod replies;
pub mod requests;
pub mod rpc;
mod services;
pub mod settings;
pub mod side_chat;
pub mod sidebar;
pub mod socket;
pub mod store;
pub mod subagents;
pub mod terminal;
mod thread_move;
mod thread_session;
mod tools;
pub mod tunnel;
pub mod update;
pub mod view;

pub use app::*;
pub use crux_core::Core;
pub use model::Model;
