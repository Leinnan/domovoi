//! When a thread deserves the user's attention: the client posts a local
//! notification, the server a push to devices whose app is closed.

use super::message::MessageRole;
use super::provider::RuntimeRequestKind;
use super::pull_request::{
    PullRequestChecksState, PullRequestLinkSource, PullRequestReviewDecision, PullRequestState,
};
use super::shell::{ActivityRunStatus, ShellThreadStatus, ThreadShell};
use serde::{Deserialize, Serialize};

/// What a thread's row in a list says the thread is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellStatus {
    /// It waits on the user: an approval or a question.
    Approval,
    Working,
    Failed,
    /// Its latest run was interrupted or cancelled.
    Interrupted,
    Completed,
    Idle,
}

impl ShellStatus {
    /// The name the apps know this status by.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Working => "working",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
            Self::Completed => "completed",
            Self::Idle => "idle",
        }
    }
}

/// The status a thread's shell shows. A pending request comes first, then
/// work under way, then how the latest run ended.
pub fn shell_status(shell: &ThreadShell) -> ShellStatus {
    let busy = matches!(
        shell.activity_run_status,
        Some(Some(
            ActivityRunStatus::Waiting | ActivityRunStatus::Running | ActivityRunStatus::Starting
        ))
    );
    if shell.pending_runtime_request.is_some() || shell.pending_secret_request.is_some() {
        ShellStatus::Approval
    } else if shell.active_run_id.is_some() || busy {
        ShellStatus::Working
    } else {
        match shell.status {
            ShellThreadStatus::Failed => ShellStatus::Failed,
            ShellThreadStatus::Interrupted | ShellThreadStatus::Cancelled => {
                ShellStatus::Interrupted
            }
            ShellThreadStatus::Completed => ShellStatus::Completed,
            ShellThreadStatus::Running
            | ShellThreadStatus::Starting
            | ShellThreadStatus::Waiting
            | ShellThreadStatus::Preparing => ShellStatus::Working,
            ShellThreadStatus::Idle
            | ShellThreadStatus::Queued
            | ShellThreadStatus::RolledBack
            | ShellThreadStatus::Other(_) => ShellStatus::Idle,
        }
    }
}

/// What kind of event a notification describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeCategory {
    Approval,
    Question,
    Secret,
    PlanReady,
    Failed,
    RateLimited,
    Completed,
    SnoozeWoke,
    PullRequest,
}

/// How urgently a notification should interrupt the user on iOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeUrgency {
    TimeSensitive,
    Active,
    Passive,
}

impl NoticeUrgency {
    pub const fn as_apns_level(self) -> &'static str {
        match self {
            Self::TimeSensitive => "time-sensitive",
            Self::Active => "active",
            Self::Passive => "passive",
        }
    }

    pub const fn relevance_score(self) -> f64 {
        match self {
            Self::TimeSensitive => 1.0,
            Self::Active => 0.7,
            Self::Passive => 0.3,
        }
    }
}

/// Rich notification specification combining category, body copy, and urgency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoticeSpec {
    pub category: NoticeCategory,
    pub body: &'static str,
    pub urgency: NoticeUrgency,
}

// ---- what a device wants to hear of ----

/// How a device wants to be alerted for a given event category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlertMode {
    TimeSensitive,
    #[default]
    Active,
    Passive,
    Off,
}

/// Which Live Activity model a device prefers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveActivityPolicy {
    #[default]
    Fleet,
    PinnedOnly,
    AttentionOnly,
    Off,
}

/// How much detail a device allows in Live Activities (SpringBoard renders
/// them directly without passing through `UNNotificationServiceExtension`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrivacyLevel {
    #[default]
    Full,
    Redacted,
    Minimal,
}

/// What a device wants to be alerted of, and how: each app keeps its own and
/// tells the servers that push to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DevicePushPrefs {
    pub paused_until_ms: Option<i64>,
    pub approvals: AlertMode,
    pub questions: AlertMode,
    pub secrets: AlertMode,
    pub plan_ready: AlertMode,
    pub failures: AlertMode,
    pub completions: AlertMode,
    pub min_completion_secs: u32,
    pub pull_requests: AlertMode,
    pub live_activity_mode: LiveActivityPolicy,
    pub live_activity_privacy: PrivacyLevel,
    pub live_activity_linger_secs: u32,
    pub muted_threads: Vec<String>,
    pub muted_projects: Vec<String>,
}

impl Default for DevicePushPrefs {
    fn default() -> Self {
        Self {
            paused_until_ms: None,
            approvals: AlertMode::TimeSensitive,
            questions: AlertMode::TimeSensitive,
            secrets: AlertMode::TimeSensitive,
            plan_ready: AlertMode::Active,
            failures: AlertMode::Active,
            completions: AlertMode::Passive,
            min_completion_secs: 20,
            pull_requests: AlertMode::Passive,
            live_activity_mode: LiveActivityPolicy::Fleet,
            live_activity_privacy: PrivacyLevel::Full,
            live_activity_linger_secs: 120,
            muted_threads: Vec::new(),
            muted_projects: Vec::new(),
        }
    }
}

impl DevicePushPrefs {
    pub fn is_paused(&self, now_ms: i64) -> bool {
        self.paused_until_ms.is_some_and(|until| until > now_ms)
    }

    pub fn is_muted(&self, thread_id: &str, project_id: &str) -> bool {
        self.muted_threads.iter().any(|t| t == thread_id)
            || (!project_id.is_empty() && self.muted_projects.iter().any(|p| p == project_id))
    }

    pub fn mode_for(&self, category: NoticeCategory) -> AlertMode {
        match category {
            NoticeCategory::Approval => self.approvals,
            NoticeCategory::Question => self.questions,
            NoticeCategory::Secret => self.secrets,
            NoticeCategory::PlanReady => self.plan_ready,
            NoticeCategory::Failed => self.failures,
            NoticeCategory::RateLimited => AlertMode::Passive,
            NoticeCategory::Completed => self.completions,
            NoticeCategory::SnoozeWoke => AlertMode::Active,
            NoticeCategory::PullRequest => self.pull_requests,
        }
    }

    /// Clamps device privacy by the server's hard `--apns-private-alerts` ceiling.
    pub fn effective_privacy(&self, server_private: bool) -> PrivacyLevel {
        if server_private && self.live_activity_privacy == PrivacyLevel::Full {
            PrivacyLevel::Redacted
        } else {
            self.live_activity_privacy
        }
    }

    /// Whether this device is alerted of `about`, and how urgently.
    pub fn decide(&self, about: &NoticeAbout<'_>, now_ms: i64) -> Option<NoticeUrgency> {
        if self.is_paused(now_ms) || self.is_muted(about.thread_id, about.project_id) {
            return None;
        }
        if about.category == NoticeCategory::Completed && about.turn_secs < self.min_completion_secs
        {
            return None;
        }
        match self.mode_for(about.category) {
            AlertMode::Off => None,
            AlertMode::Passive => Some(NoticeUrgency::Passive),
            AlertMode::Active => Some(NoticeUrgency::Active),
            AlertMode::TimeSensitive => Some(NoticeUrgency::TimeSensitive),
        }
    }
}

/// What a notification is about, as [`DevicePushPrefs::decide`] weighs it.
#[derive(Clone, Copy, Debug)]
pub struct NoticeAbout<'a> {
    pub category: NoticeCategory,
    pub thread_id: &'a str,
    pub project_id: &'a str,
    /// How long the turn that ended took; 0 when that is not known.
    pub turn_secs: u32,
}

/// Richer classification for a thread moving from `previous` to `shell`'s
/// current status. `previous` being `None` never notifies.
/// Whether a reply is the token an agent answers when a turn has nothing worth
/// the owner's attention: `NO_REPLY` alone, at most emphasized or punctuated.
/// A sentence that mentions it is not.
pub fn is_silence_reply(text: &str) -> bool {
    text.trim()
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '`' | '*' | '_' | '.' | '!'))
        == "NO_REPLY"
}

/// Whether the last thing a thread shows is its agent saying there is nothing
/// to say: no notification, and nothing unread.
pub fn ends_silently(shell: &ThreadShell) -> bool {
    shell
        .latest_visible_message
        .as_ref()
        .is_some_and(|m| m.role == MessageRole::Assistant && is_silence_reply(&m.text))
}

pub fn rich_notice(previous: Option<ShellStatus>, shell: &ThreadShell) -> Option<NoticeSpec> {
    let previous = previous?;
    let status = shell_status(shell);
    if previous == status {
        return None;
    }
    match status {
        ShellStatus::Approval => {
            if shell.pending_secret_request.is_some() {
                Some(NoticeSpec {
                    category: NoticeCategory::Secret,
                    body: "Needs a secret",
                    urgency: NoticeUrgency::TimeSensitive,
                })
            } else if shell
                .pending_runtime_request
                .as_ref()
                .is_some_and(|p| p.kind == RuntimeRequestKind::UserInput)
            {
                Some(NoticeSpec {
                    category: NoticeCategory::Question,
                    body: "Needs your answer",
                    urgency: NoticeUrgency::TimeSensitive,
                })
            } else {
                Some(NoticeSpec {
                    category: NoticeCategory::Approval,
                    body: "Needs your approval",
                    urgency: NoticeUrgency::TimeSensitive,
                })
            }
        }
        ShellStatus::Completed if previous == ShellStatus::Working => {
            if ends_silently(shell) {
                None
            } else if shell.has_actionable_proposed_plan {
                Some(NoticeSpec {
                    category: NoticeCategory::PlanReady,
                    body: "Plan ready",
                    urgency: NoticeUrgency::Active,
                })
            } else {
                Some(NoticeSpec {
                    category: NoticeCategory::Completed,
                    body: "Finished",
                    urgency: NoticeUrgency::Passive,
                })
            }
        }
        ShellStatus::Failed => {
            let rate_limited = shell
                .limit_recovery
                .as_ref()
                .and_then(Option::as_ref)
                .is_some()
                || shell
                    .usage_limit_reset_at
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_some();
            if rate_limited {
                Some(NoticeSpec {
                    category: NoticeCategory::RateLimited,
                    body: "Paused for rate limit",
                    urgency: NoticeUrgency::Passive,
                })
            } else {
                Some(NoticeSpec {
                    category: NoticeCategory::Failed,
                    body: "Failed",
                    urgency: NoticeUrgency::Active,
                })
            }
        }
        _ => None,
    }
}

/// Urgency for a pull request notification message produced by `pull_request_notices`.
pub fn pull_request_notice_urgency(body: &str) -> NoticeUrgency {
    if body.starts_with("Checks failed") || body.starts_with("Changes requested") {
        NoticeUrgency::Active
    } else {
        NoticeUrgency::Passive
    }
}

/// The notification body for a thread moving from `previous` to `status`, if
/// the move deserves one. The first status seen (`previous` is `None`) never
/// does: it is the starting state, not a change.
pub fn notice(previous: Option<ShellStatus>, status: ShellStatus) -> Option<&'static str> {
    let previous = previous?;
    if previous == status {
        return None;
    }
    match status {
        ShellStatus::Approval => Some("Needs your approval"),
        ShellStatus::Completed if previous == ShellStatus::Working => Some("Finished"),
        ShellStatus::Failed => Some("Failed"),
        _ => None,
    }
}

/// What of a pull request a thread links a notification is made from: as
/// the server last read it from its host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSeen {
    /// `host/repository#number`, lowercased.
    pub key: String,
    pub number: u64,
    pub state: PullRequestState,
    pub checks: Option<PullRequestChecksState>,
    pub review: Option<PullRequestReviewDecision>,
    pub unresolved_review_threads: u64,
}

/// The pull requests a thread shows that have been read from their host.
pub fn pull_requests_seen(shell: &ThreadShell) -> Vec<PullRequestSeen> {
    shell
        .pull_requests
        .iter()
        .flatten()
        .filter(|link| link.source != PullRequestLinkSource::StackDismissed)
        .filter_map(|link| {
            let snapshot = link.snapshot.as_ref()?;
            Some(PullRequestSeen {
                key: format!("{}/{}#{}", link.host, link.repository, link.number).to_lowercase(),
                number: link.number,
                state: snapshot.state.clone(),
                checks: snapshot.checks_state.clone().flatten(),
                review: snapshot.review_decision.clone().flatten(),
                unresolved_review_threads: snapshot.unresolved_review_threads.unwrap_or(0),
            })
        })
        .collect()
}

/// The notification bodies for a thread's pull requests moving from
/// `previous` to `next`: checks that failed, a review that arrived, a merge,
/// a close. A pull request first seen never notifies (it is the starting
/// state), and neither does anything about one that is no longer open.
pub fn pull_request_notices(previous: &[PullRequestSeen], next: &[PullRequestSeen]) -> Vec<String> {
    let mut notices = vec![];
    for now in next {
        let Some(before) = previous.iter().find(|seen| seen.key == now.key) else {
            continue;
        };
        let n = now.number;
        if before.state != now.state {
            match now.state {
                PullRequestState::Merged => notices.push(format!("Pull request #{n} merged")),
                PullRequestState::Closed => notices.push(format!("Pull request #{n} was closed")),
                _ => {}
            }
            continue;
        }
        if now.state != PullRequestState::Open {
            continue;
        }
        if now.checks == Some(PullRequestChecksState::Failing) && before.checks != now.checks {
            notices.push(format!("Checks failed on #{n}"));
        }
        if before.review != now.review {
            match now.review {
                Some(PullRequestReviewDecision::ChangesRequested) => {
                    notices.push(format!("Changes requested on #{n}"))
                }
                Some(PullRequestReviewDecision::Approved) => {
                    notices.push(format!("#{n} was approved"))
                }
                _ => {}
            }
        } else if now.unresolved_review_threads > before.unresolved_review_threads {
            notices.push(format!("New review comments on #{n}"));
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(
        number: u64,
        state: PullRequestState,
        checks: Option<PullRequestChecksState>,
        review: Option<PullRequestReviewDecision>,
        unresolved: u64,
    ) -> PullRequestSeen {
        PullRequestSeen {
            key: format!("github.com/a/b#{number}"),
            number,
            state,
            checks,
            review,
            unresolved_review_threads: unresolved,
        }
    }

    #[test]
    fn a_pull_request_notifies_of_what_happened_to_it_once() {
        use PullRequestChecksState::{Failing, Passing, Pending};
        use PullRequestReviewDecision::{Approved, ChangesRequested};
        use PullRequestState::{Closed, Merged, Open};
        let open = seen(7, Open, Some(Pending), None, 0);
        let none: [String; 0] = [];
        // First seen, and seen again unchanged: nothing.
        assert_eq!(pull_request_notices(&[], &[open.clone()]), none);
        assert_eq!(pull_request_notices(&[open.clone()], &[open.clone()]), none);
        // Checks: failing is news, passing is not, failing again after passing is.
        let failing = seen(7, Open, Some(Failing), None, 0);
        assert_eq!(
            pull_request_notices(&[open.clone()], &[failing.clone()]),
            ["Checks failed on #7"]
        );
        assert_eq!(
            pull_request_notices(&[failing.clone()], &[failing.clone()]),
            none
        );
        assert_eq!(
            pull_request_notices(&[failing.clone()], &[seen(7, Open, Some(Passing), None, 0)]),
            none
        );
        // Reviews: a decision, or new conversations without one.
        assert_eq!(
            pull_request_notices(
                &[open.clone()],
                &[seen(7, Open, Some(Pending), Some(ChangesRequested), 2)]
            ),
            ["Changes requested on #7"]
        );
        assert_eq!(
            pull_request_notices(
                &[open.clone()],
                &[seen(7, Open, Some(Pending), Some(Approved), 0)]
            ),
            ["#7 was approved"]
        );
        assert_eq!(
            pull_request_notices(&[open.clone()], &[seen(7, Open, Some(Pending), None, 1)]),
            ["New review comments on #7"]
        );
        assert_eq!(
            pull_request_notices(
                &[seen(7, Open, None, None, 3)],
                &[seen(7, Open, None, None, 1)]
            ),
            none,
            "resolving is not news"
        );
        // The end of it, alone: a merge with failing checks says it merged.
        assert_eq!(
            pull_request_notices(
                &[open.clone()],
                &[seen(7, Merged, Some(Failing), Some(Approved), 0)]
            ),
            ["Pull request #7 merged"]
        );
        assert_eq!(
            pull_request_notices(&[open.clone()], &[seen(7, Closed, None, None, 0)]),
            ["Pull request #7 was closed"]
        );
        assert_eq!(
            pull_request_notices(
                &[seen(7, Merged, None, None, 0)],
                &[seen(7, Merged, Some(Failing), None, 4)]
            ),
            none
        );
        // Each pull request of a thread by itself.
        let both = pull_request_notices(
            &[open.clone(), seen(8, Open, None, None, 0)],
            &[failing, seen(8, Merged, None, None, 0)],
        );
        assert_eq!(both, ["Checks failed on #7", "Pull request #8 merged"]);
        assert_eq!(
            pull_request_notice_urgency("Checks failed on #7"),
            NoticeUrgency::Active
        );
        assert_eq!(
            pull_request_notice_urgency("Changes requested on #7"),
            NoticeUrgency::Active
        );
        assert_eq!(
            pull_request_notice_urgency("Pull request #8 merged"),
            NoticeUrgency::Passive
        );
    }

    #[test]
    fn a_silence_reply_is_the_token_alone() {
        for silent in [
            "NO_REPLY",
            "  NO_REPLY\n",
            "`NO_REPLY`",
            "**NO_REPLY**",
            "NO_REPLY.",
            "_NO_REPLY_",
        ] {
            assert!(is_silence_reply(silent), "{silent:?}");
        }
        for said in [
            "",
            "no_reply",
            "NOREPLY",
            "I answered NO_REPLY before.",
            "NO_REPLY is the token",
        ] {
            assert!(!is_silence_reply(said), "{said:?}");
        }
    }

    #[test]
    fn rich_notice_classifies_secrets_plans_and_rate_limits() {
        let base: ThreadShell = serde_json::from_value(serde_json::json!({
            "createdBy": "user",
            "creationSource": "desktop",
            "id": "t1",
            "projectId": "p1",
            "title": "Test",
            "providerInstanceId": "claude",
            "modelSelection": { "instanceId": "claude", "model": "opus" },
            "runtimeMode": "approval-required",
            "interactionMode": "default",
            "branch": null,
            "worktreePath": null,
            "linkedPullRequest": null,
            "branchPullRequest": null,
            "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": "t1", "depth": 0 },
            "forkedFrom": null,
            "activeProviderThreadId": null,
            "latestRunId": null,
            "activeRunId": null,
            "status": "completed",
            "pendingRuntimeRequest": null,
            "latestVisibleMessage": null,
            "latestUserMessageAt": null,
            "hasActionableProposedPlan": false,
            "itemCount": 0,
            "visibleItemCount": 0,
            "createdAt": "1",
            "updatedAt": "1",
            "archivedAt": null,
            "settledOverride": null,
            "settledAt": null,
            "deletedAt": null
        }))
        .unwrap();

        let mut secret = base.clone();
        secret.pending_secret_request = Some("API_KEY".into());
        assert_eq!(shell_status(&secret), ShellStatus::Approval);
        assert_eq!(
            rich_notice(Some(ShellStatus::Working), &secret),
            Some(NoticeSpec {
                category: NoticeCategory::Secret,
                body: "Needs a secret",
                urgency: NoticeUrgency::TimeSensitive,
            })
        );

        let mut plan = base.clone();
        plan.has_actionable_proposed_plan = true;
        assert_eq!(
            rich_notice(Some(ShellStatus::Working), &plan),
            Some(NoticeSpec {
                category: NoticeCategory::PlanReady,
                body: "Plan ready",
                urgency: NoticeUrgency::Active,
            })
        );

        assert_eq!(
            rich_notice(Some(ShellStatus::Working), &base),
            Some(NoticeSpec {
                category: NoticeCategory::Completed,
                body: "Finished",
                urgency: NoticeUrgency::Passive,
            })
        );

        let mut limited = base.clone();
        limited.status = ShellThreadStatus::Failed;
        limited.usage_limit_reset_at = Some(Some(
            serde_json::from_value(serde_json::json!("2026-12-20T15:00:00Z")).unwrap(),
        ));
        assert_eq!(
            rich_notice(Some(ShellStatus::Working), &limited),
            Some(NoticeSpec {
                category: NoticeCategory::RateLimited,
                body: "Paused for rate limit",
                urgency: NoticeUrgency::Passive,
            })
        );

        let mut failed = base.clone();
        failed.status = ShellThreadStatus::Failed;
        assert_eq!(
            rich_notice(Some(ShellStatus::Working), &failed),
            Some(NoticeSpec {
                category: NoticeCategory::Failed,
                body: "Failed",
                urgency: NoticeUrgency::Active,
            })
        );
    }

    #[test]
    fn a_device_decides_what_it_is_alerted_of() {
        let prefs = DevicePushPrefs {
            questions: AlertMode::Off,
            min_completion_secs: 30,
            muted_threads: vec!["quiet".into()],
            muted_projects: vec!["p-quiet".into()],
            ..DevicePushPrefs::default()
        };
        let about = |category, thread_id, project_id, turn_secs| NoticeAbout {
            category,
            thread_id,
            project_id,
            turn_secs,
        };
        let approval = about(NoticeCategory::Approval, "t", "p", 0);
        assert_eq!(
            prefs.decide(&approval, 10),
            Some(NoticeUrgency::TimeSensitive)
        );
        let silenced = [
            about(NoticeCategory::Question, "t", "p", 0),
            about(NoticeCategory::Approval, "quiet", "p", 0),
            about(NoticeCategory::Approval, "t", "p-quiet", 0),
            about(NoticeCategory::Completed, "t", "p", 29),
        ];
        for about in silenced {
            assert_eq!(prefs.decide(&about, 10), None, "{about:?}");
        }
        let long = about(NoticeCategory::Completed, "t", "p", 30);
        assert_eq!(prefs.decide(&long, 10), Some(NoticeUrgency::Passive));
        let paused = DevicePushPrefs {
            paused_until_ms: Some(20),
            ..prefs
        };
        assert_eq!(paused.decide(&approval, 19), None);
        assert!(paused.decide(&approval, 20).is_some(), "the pause is over");
    }
}
