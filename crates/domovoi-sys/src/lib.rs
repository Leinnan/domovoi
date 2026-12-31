//! What domovoi-server stands on: starting processes and finding programs, files
//! and permissions, time, the SQLite database and JSON-RPC over pipes.
//!
//! Nothing here knows the server. The server re-exports these modules at its
//! root, so it names them `crate::util`, `crate::db` and so on.

pub mod cron;
pub mod db;
pub mod jsonrpc;
pub mod never;
pub mod process;
pub mod programs;
pub mod push_crypto;
pub mod shell_env;
pub mod time_fmt;
pub mod untrusted;
pub mod util;
#[cfg(windows)]
pub mod win;
