//! The code index: files, symbols, imports and manifests of a project.
//!
//! The server re-exports the module at its root.

#[cfg(test)]
use domovoi_sys::util;
use domovoi_sys::{db, process, time_fmt};

pub mod indexer;
