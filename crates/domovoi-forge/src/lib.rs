//! The forges and trackers the server speaks to: GitHub, GitLab and Linear,
//! their pull requests and issues, and the records its clients are sent.
//!
//! The request handlers are the server's (`rpc/source_control`, `rpc/issues`).

use domovoi_sys::util;
use domovoi_vcs::{gh, glab};

/// Makes ring the process's TLS provider, unless one is set already. reqwest's
/// rustls backend, as iroh brings it, comes without one.
#[expect(
    deprecated,
    reason = "rustls deprecates ring for lacking post-quantum key exchange; \
              aws-lc-rs would change the build on every target"
)]
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub mod github;
pub mod gitlab;
pub mod issues;
pub mod pull_request_failure;
pub mod pull_request_records;
pub mod pull_requests;
pub mod tokens;
