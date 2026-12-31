//! Git, `gh` and `glab` as the server drives them, and which folders hold a
//! fork's code nobody has trusted.
//!
//! The server re-exports these modules at its root.

#[cfg(windows)]
use domovoi_sys::win;
use domovoi_sys::{db, process, time_fmt, util};

pub mod folder_trust;
pub mod gh;
mod gix_repo;
pub use gix_repo::{Checkout, GitDirs, WorktreeEntry, checkout_of, git_dirs, list_worktrees};
pub mod glab;
pub mod lfs;
pub mod vcs;
pub mod vcs_ops;
