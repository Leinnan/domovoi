//! The forges and trackers the server speaks to: GitHub, GitLab and Linear,
//! their pull requests and issues, and the records its clients are sent.
//!
//! The request handlers are the server's (`rpc/source_control`, `rpc/issues`).

use domovoi_sys::util;
use domovoi_vcs::{gh, glab};

pub mod github;
pub mod gitlab;
pub mod issues;
pub mod pull_request_failure;
pub mod pull_request_records;
pub mod pull_requests;
pub mod tokens;
