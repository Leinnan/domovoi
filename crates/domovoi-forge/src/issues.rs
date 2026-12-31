//! The issue trackers: what each is asked, what it answers and how it fails.

use domovoi_model::typed::{
    IssueCapabilities, IssueComment, IssueDetail, IssueEvent, IssueInvolvement,
    IssueLinkedPullRequest, IssueListSort, IssueListState, IssueReaction, IssueState, IssueSummary,
    IssueViewerPermissions,
};
use serde::Serialize;
use std::path::PathBuf;

pub mod github;
pub mod gitlab;
pub mod linear;

// ---------------------------------------------------------------------------
// Failures
// ---------------------------------------------------------------------------

/// Why an issue call failed: t3code's `IssueUnavailableError` or `IssueOperationError`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "_tag")]
pub enum IssueFailure {
    /// The tracker cannot be read at all for this project.
    #[serde(rename = "IssueUnavailableError")]
    Unavailable {
        /// `tool-missing`, `unauthenticated` or `tracker-unsupported`.
        reason: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        tracker: Option<String>,
    },
    #[serde(rename = "IssueOperationError")]
    Operation {
        operation: String,
        detail: String,
        /// `not-found`, `read-only` or `rate-limited`.
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<&'static str>,
        #[serde(rename = "retryAt", skip_serializing_if = "Option::is_none")]
        retry_at: Option<u64>,
    },
}

impl std::fmt::Display for IssueFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IssueFailure::Unavailable { reason, .. } => f.write_str(match *reason {
                "tool-missing" => {
                    "The tool this tracker is read through is not installed or set up."
                }
                "unauthenticated" => "This tracker has no working credentials.",
                _ => "Issues cannot be browsed for this project yet.",
            }),
            IssueFailure::Operation {
                operation, detail, ..
            } => write!(f, "Issue operation {operation} failed: {detail}"),
        }
    }
}

impl std::error::Error for IssueFailure {}

impl IssueFailure {
    /// The failure in words for a person, without the operation's name.
    pub fn in_words(&self) -> String {
        match self {
            IssueFailure::Operation { detail, .. } => detail.clone(),
            unavailable => unavailable.to_string(),
        }
    }

    pub fn unsupported() -> Self {
        IssueFailure::Unavailable {
            reason: "tracker-unsupported",
            tracker: None,
        }
    }

    pub fn operation(operation: &str, detail: impl Into<String>) -> Self {
        IssueFailure::Operation {
            operation: operation.to_owned(),
            detail: detail.into(),
            reason: None,
            retry_at: None,
        }
    }

    pub fn with_reason(operation: &str, reason: &'static str, detail: impl Into<String>) -> Self {
        IssueFailure::Operation {
            operation: operation.to_owned(),
            detail: detail.into(),
            reason: Some(reason),
            retry_at: None,
        }
    }

    pub fn read_only(operation: &str) -> Self {
        Self::with_reason(
            operation,
            "read-only",
            "This issue belongs to a repository outside the selected project and cannot be changed from here.",
        )
    }

    pub fn not_supported(operation: &str, what: &str) -> Self {
        Self::operation(operation, format!("This tracker does not support {what}."))
    }
}

/// `IssueTrackerError.reason`: what a tracker's failure means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerReason {
    MissingTool,
    Unauthenticated,
    RateLimited,
    NotFound,
    Failed,
}

/// The one failure shape every tracker reports.
#[derive(Debug, Clone)]
pub struct TrackerError {
    pub tracker: &'static str,
    /// The tracker's own operation, for the log line a failure leaves.
    pub operation: String,
    pub reason: TrackerReason,
    pub detail: String,
    /// Epoch milliseconds, where the tracker says when to retry.
    pub retry_at: Option<u64>,
}

impl TrackerError {
    pub fn new(
        tracker: &'static str,
        operation: &str,
        reason: TrackerReason,
        detail: impl Into<String>,
    ) -> Self {
        TrackerError {
            tracker,
            operation: operation.to_owned(),
            reason,
            detail: detail.into(),
            retry_at: None,
        }
    }

    /// A missing or signed-out tool disables the tracker for the whole workspace.
    pub fn unusable(&self) -> bool {
        matches!(
            self.reason,
            TrackerReason::MissingTool | TrackerReason::Unauthenticated
        )
    }

    /// `trackerDetail`: the wire errors carry a non-empty one.
    pub fn detail(&self) -> String {
        let detail = self.detail.trim();
        if detail.is_empty() {
            "The issue tracker request failed.".into()
        } else {
            detail.to_owned()
        }
    }

    /// `toIssueError`.
    pub fn into_failure(self, operation: &str) -> IssueFailure {
        tracing::debug!(tracker = self.tracker, operation = %self.operation, detail = %self.detail, "issue tracker request failed");
        match self.reason {
            TrackerReason::MissingTool => IssueFailure::Unavailable {
                reason: "tool-missing",
                tracker: Some(self.tracker.into()),
            },
            TrackerReason::Unauthenticated => IssueFailure::Unavailable {
                reason: "unauthenticated",
                tracker: Some(self.tracker.into()),
            },
            reason => IssueFailure::Operation {
                operation: operation.to_owned(),
                detail: self.detail(),
                reason: match reason {
                    TrackerReason::NotFound => Some("not-found"),
                    TrackerReason::RateLimited => Some("rate-limited"),
                    _ => None,
                },
                retry_at: self.retry_at,
            },
        }
    }
}

pub fn to_issue_error(operation: &str) -> impl Fn(TrackerError) -> IssueFailure + '_ {
    move |e| e.into_failure(operation)
}

// ---------------------------------------------------------------------------
// Trackers and what they hand back
// ---------------------------------------------------------------------------

/// The trackers this server has a driver for (`IssueTrackerRegistry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    GitHub,
    GitLab,
    Linear,
}

impl Kind {
    pub fn of(tracker: &str) -> Option<Kind> {
        match tracker {
            github::KIND => Some(Kind::GitHub),
            gitlab::KIND => Some(Kind::GitLab),
            linear::KIND => Some(Kind::Linear),
            _ => None,
        }
    }

    pub fn capabilities(self) -> IssueCapabilities {
        match self {
            Kind::GitHub => github::CAPABILITIES,
            Kind::GitLab => gitlab::CAPABILITIES,
            Kind::Linear => linear::CAPABILITIES,
        }
    }
}

/// What a listing asks one scope for.
#[derive(Debug, Clone)]
pub struct ListQuery {
    pub state: IssueListState,
    pub involvement: IssueInvolvement,
    pub limit: u64,
    pub query: Option<String>,
    pub labels: Vec<String>,
    pub assignee: Option<String>,
    pub sort: IssueListSort,
    pub cursor: Option<String>,
}

/// One slice of a scope's issues.
pub struct IssuePage {
    pub items: Vec<IssueSummary>,
    pub next_cursor: Option<String>,
}

/// An issue as the tracker sees it, before the project is attached (`TrackerIssueDetail`).
pub struct TrackerIssue {
    pub summary: IssueSummary,
    pub body: String,
    pub viewer: Option<String>,
    pub viewer_permissions: IssueViewerPermissions,
    pub states: Vec<IssueState>,
    pub reactions: Option<Vec<IssueReaction>>,
    pub comments: Vec<IssueComment>,
    pub comments_cursor: Option<String>,
    pub events: Vec<IssueEvent>,
    pub linked_pull_requests: Vec<IssueLinkedPullRequest>,
}

/// A project the registry has a tracker for (`SupportedProject`): which
/// driver, where it is served from, and the container read.
#[derive(Debug, Clone)]
pub struct Served {
    pub project_id: String,
    pub project_title: String,
    pub workspace_root: String,
    pub tracker: String,
    pub host: String,
    pub scope: String,
    pub kind: Kind,
    /// Where standalone trackers' credentials are kept.
    pub userdata: PathBuf,
}

impl Served {
    pub async fn viewer(&self) -> Result<String, TrackerError> {
        match self.kind {
            Kind::GitHub => github::viewer(self).await,
            Kind::GitLab => gitlab::viewer(self).await,
            Kind::Linear => linear::viewer(&self.userdata).await,
        }
    }

    pub async fn list_issues(
        &self,
        q: &ListQuery,
        viewer: Option<&str>,
    ) -> Result<IssuePage, TrackerError> {
        match self.kind {
            Kind::GitHub => github::list_issues(self, q, viewer).await,
            Kind::GitLab => gitlab::list_issues(self, q, viewer).await,
            Kind::Linear => linear::list_issues(&self.userdata, &self.scope, q, viewer).await,
        }
    }

    pub async fn get_issue(&self, key: &str) -> Result<TrackerIssue, TrackerError> {
        match self.kind {
            Kind::GitHub => github::get_issue(self, key).await,
            Kind::GitLab => gitlab::get_issue(self, key).await,
            Kind::Linear => linear::get_issue(&self.userdata, key).await,
        }
    }

    pub fn into_detail(self, issue: TrackerIssue, writable: bool) -> IssueDetail {
        let mut summary = issue.summary;
        summary.tracker = self.tracker.clone();
        summary.host = self.host.clone();
        summary.scope = self.scope.clone();
        IssueDetail {
            summary,
            project_id: self.project_id.as_str().into(),
            project_title: self.project_title,
            writable,
            capabilities: self.kind.capabilities(),
            viewer_permissions: issue.viewer_permissions,
            states: issue.states,
            viewer: issue.viewer,
            body: issue.body,
            reactions: issue.reactions,
            comments: issue.comments,
            comments_cursor: issue.comments_cursor,
            events: issue.events,
            linked_pull_requests: issue.linked_pull_requests,
        }
    }
}
