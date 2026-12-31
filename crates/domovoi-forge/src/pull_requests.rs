//! What the pull request clients take and give beside the records.

use crate::gh::lenient::{Fields, Loose, Scalar};
use crate::gh::{self, GhError};
use crate::pull_request_failure::Provider;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Project routing
// ---------------------------------------------------------------------------

/// The project and the GitHub repository a pull request is read through:
/// the project's own checkout of it, or another's, or (for github.com) none.
#[derive(Clone, Debug)]
pub struct Supported {
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
    pub repository: String,
    pub host: String,
    /// The driver the host is read through.
    pub provider: Provider,
}

impl Supported {
    pub fn cwd(&self) -> Option<&str> {
        Some(self.workspace_root.as_str())
    }

    /// `(accountId, viewer)` of the account the host is read as.
    pub async fn identity(&self) -> Result<(String, String), GhError> {
        match self.provider {
            Provider::GitHub => gh::identity(self.cwd(), &self.host).await,
            Provider::GitLab => crate::glab::identity(self.cwd(), &self.host).await,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    pub old_path: Option<String>,
    pub change: &'static str,
    pub patch: Option<String>,
}

#[derive(Serialize)]
pub struct ChangedFiles {
    pub files: Vec<ChangedFile>,
    pub truncated: bool,
}

/// A place in a diff (`PullRequestReviewPosition`): an `added` line by its
/// new number, a `deleted` one by its old, a `context` line by the one of its `side`.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewPosition {
    pub kind: Loose<String>,
    pub new_line: Loose<u64>,
    pub old_line: Loose<u64>,
    pub side: Loose<String>,
}

/// A comment of a review being submitted (`PullRequestReviewCommentDraft`);
/// with a `startPosition`, on the lines from there to `position`.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewCommentDraft {
    /// Handed on to GitHub as it came.
    pub path: Loose<Scalar>,
    /// The name the file had before the change (GitLab resolves a place against both sides).
    pub old_path: Loose<String>,
    pub body: Loose<Scalar>,
    pub position: Fields<ReviewPosition>,
    pub start_position: Fields<ReviewPosition>,
}
