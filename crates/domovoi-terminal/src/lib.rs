//! The terminals the server runs: shells on PTYs, their output, saved history and activity.
//!
//! The server re-exports the module at its root.

#[cfg(unix)]
use domovoi_sys::process;
use domovoi_sys::{db, programs, time_fmt, util};

pub mod terminal;
