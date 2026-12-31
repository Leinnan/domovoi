//! Client side of the RPC socket (`domovoi_rpc::message`): numbered requests,
//! chunk acknowledgements and interrupts.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the RPC framing: a frame is read as JSON and taken apart, and a failure's cause is kept for its message"
)]

use domovoi_rpc::message::FromServer;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BotData {
    Templates,
    Inbox,
    Suggestions,
    /// Of the bot with this id.
    Soul(String),
    Memory(String),
    History(String),
    Items(String),
    Loops(String),
    /// What ran beside its chat.
    Past(String),
    /// The editor's text was saved.
    Written,
    /// Something was changed, named for its failure.
    Changed(String),
    /// The form was saved; a new bot's chat opens.
    Saved {
        new: bool,
    },
    Chat,
}

/// Where a request's replies go.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    // Subscriptions
    Config,
    Lifecycle,
    Shell,
    Thread(domovoi_model::typed::ThreadId),
    PromptSuggestion(domovoi_model::typed::ThreadId),
    VcsStatus(String),
    /// `projects.subscribeChanges` for the active workspace root.
    WorkspaceChanges(String),
    Terminal {
        thread_id: domovoi_model::typed::ThreadId,
        terminal_id: String,
    },
    TerminalResize {
        thread_id: domovoi_model::typed::ThreadId,
        terminal_id: String,
        rows: u16,
        cols: u16,
    },
    TerminalMetadata,
    TerminalDetails,
    /// The host's terminal catalog (`domovoi.terminals.host.catalog`).
    HostTerminalCatalog,
    /// A workspace terminal's stream, by terminal id.
    HostTerminal(String),
    /// A workspace terminal's pending grid resize, by terminal id.
    HostTerminalResize {
        terminal_id: String,
        rows: u16,
        cols: u16,
    },
    /// `domovoi.claude.continueInTerminal` for this thread replied with its terminal.
    ClaudeCodeOpened(String),
    /// `domovoi.terminals.host.create` replied with the new shell's snapshot.
    HostTerminalCreated,
    /// `domovoi.terminals.host.reopen` replied with the fresh shell's snapshot.
    HostTerminalReopened,
    ScheduledTasks,
    /// `scheduledTasks.getWebhookDelivery`, by delivery id.
    WebhookDelivery(String),
    /// `bots.subscribe`.
    Bots,
    /// What the Bots screen asked for.
    Bot(BotData),
    /// A provider instance's sign-in (`provider.auth.subscribe`) and managed
    /// install (`provider.install.subscribe`), by instance id.
    ProviderAuth(String),
    ProviderInstall(String),
    ModelServices,
    ModelServiceSaved,
    ModelServiceRemoved,
    ServicePresets,
    DetectedModelServices,
    /// The service editor's save, check and model list, by editor attempt:
    /// a reply for an editor since closed or reopened is not shown in it.
    ServiceDraftSaved(u64),
    ServiceDraftTest(u64),
    ServiceDraftDiscover(u64),
    /// A saved service's check, by service id.
    ServiceTest(String),
    AuthAccess,
    DatabaseStorage,
    GitAction(String),
    /// `git.generateCommitMessage`, by the id of the request in its draft.
    CommitMessage(String),
    PrReviewStream(String),
    PullRequestsRefreshStream,
    // Unary calls
    /// Fire-and-forget: a failure shows `label` with the server's message.
    Command(String),
    Launch(String),
    /// `message.dispatch` from the composer, by command id.
    Send(String),
    ProjectCreated,
    /// `subscribeProjectClones`.
    ProjectClones,
    /// `projectClone.start`, by the sheet's attempt.
    ProjectCloneStarted(u64),
    HandoffOptions {
        thread_id: String,
        environment_id: Option<String>,
    },
    HandoffStarted(String),
    HandoffLinked(String),
    ThreadMoved(String),
    ToolsSettings,
    /// The servers and skills of a project's threads, or of any project's.
    ToolsList(Option<String>),
    /// A switch or removal, answered with the settings as they are now.
    ToolsChanged,
    /// The editor's save, by its attempt.
    ToolsSaved(u64),
    ToolsImport,
    /// Which servers of a scope ask for a sign-in.
    ToolsAuth(Option<String>),
    /// A sign-in to an MCP server, by its attempt: its start, its end, and a
    /// pasted address.
    ToolsSignIn(u64),
    ToolsSignInWait(u64),
    ToolsSignInPaste(u64),
    /// A sign-out, or a sign-in given up.
    ToolsSignedOut,
    ThreadTools(String),
    ThreadToolSwitched(String),
    HandoffEnabled(String),
    HandoffCloned {
        thread_id: String,
        environment_id: String,
    },
    ProjectIconChanged(String),
    ProjectIconAsset {
        project_id: String,
        request: String,
    },
    ProjectIconsBatch(String),
    ProjectIconFiles(String),
    ProjectIconThumbnail {
        path: String,
        request: String,
    },
    /// `assets.createUrl` for a Mermaid diagram, by the shell's key.
    Diagram {
        key: String,
        request: String,
    },
    AgentScan,
    OpenCodeAgents(crate::opencode::Workspace),
    OpenCodeContext {
        thread_id: String,
        request: u64,
    },
    ThreadFamily(String),
    NativeChildWork(String),
    /// `project.create` for an import, then its sessions.
    ImportProject {
        path: String,
        project_id: String,
    },
    ImportSessions(String),
    /// `agentSessions.removeImported` for a provider instance: its count, and the removal.
    ImportedCounted(String),
    ImportedRemoved(String),
    Browse(u32),
    SearchThreads(u32),
    /// `projects.mutate` setting a project's tags.
    ProjectTags {
        label: String,
        request: String,
    },
    FindInThread(u32),
    ThreadHistory {
        thread_id: domovoi_model::typed::ThreadId,
        generation: u64,
        purpose: HistoryPurpose,
    },
    SideChatHistory {
        thread_id: domovoi_model::typed::ThreadId,
        generation: u64,
    },
    ThreadItemDetail {
        thread_id: domovoi_model::typed::ThreadId,
        item_id: domovoi_model::typed::TurnItemId,
        generation: u64,
    },
    Mention(u32),
    /// `peerLinks.list` for `@` machines, by the environment asked.
    LinkedMachines(String),
    FileSearch {
        cwd: String,
        rev: u32,
    },
    /// A palette search (`files` or `content`), by its revision.
    PaletteSearch(u32),
    ListEntries {
        cwd: String,
        dir: String,
    },
    /// `projects.writeFile` of a file open in the Files panel.
    SaveFile {
        cwd: String,
        path: String,
    },
    ReadFile {
        cwd: String,
        path: String,
        request: String,
    },
    /// `projects.fetchLfsObject` for the open preview (its `request`).
    FetchLfs {
        path: String,
        request: String,
    },
    ReadArtifactFile(String),
    /// Active artifact workspace file read (for `panel.artifacts.file_read`).
    ReadPanelArtifactFile(String),
    /// `assets.createUrl` for an active artifact preview (multi-file bundle, React runtime, Mermaid SVG).
    ArtifactPreviewUrl(String),
    /// `artifacts.gallery` for a thread: its generation, and the page's cursor.
    ArtifactGallery {
        thread_id: domovoi_model::typed::ThreadId,
        generation: u64,
        cursor: Option<String>,
    },
    /// `artifacts.presence` for a thread, without loading its gallery.
    ArtifactPresence {
        thread_id: domovoi_model::typed::ThreadId,
        generation: u64,
    },
    /// `artifacts.galleryVersion` for one version of one artifact.
    ArtifactGalleryVersion {
        thread_id: domovoi_model::typed::ThreadId,
        generation: u64,
        artifact_id: String,
        version: u32,
    },
    /// A diff for the panel, by its source, and whose it is (`diff_owner`):
    /// an answer for a thread or checkout since left is not shown.
    Diff {
        source: String,
        of: String,
        generation: u64,
    },
    /// One file's diff in the Changes view, loaded lazily on expand.
    DiffFile {
        source: String,
        of: String,
        path: String,
        request: String,
    },
    /// Before/after image preview for an opened Changes file.
    DiffImages {
        source: String,
        of: String,
        path: String,
        request: String,
    },
    /// One file's change in the Git view, by checkout, path and request.
    GitFileDiff {
        cwd: String,
        path: String,
        request: String,
    },
    /// Before/after image preview for an opened Git Status file.
    GitDiffImages {
        cwd: String,
        path: String,
        request: String,
    },
    ListRefs(String),
    ListWorktrees(String),
    DismissDetectedWorkspace(String),
    /// `attachments.createUploadUrl` for a picked image, by its local id.
    UploadUrl(String),
    /// `assets.createUrl` for an attachment, by attachment id.
    AssetUrl(String),
    Settings,
    Keybindings,
    Diagnostics,
    HostResources,
    CleanupReport,
    IssueTrackers,
    IssueTrackerMutation,
    Issues(u32, bool),
    IssueDetail(u32),
    IssueBrowserResolve(u32),
    OlderIssueComments(u32),
    /// `issues.templates`, by the new issue's form.
    IssueTemplates(u32),
    IssueCreated(u32),
    IssueCommented(u32),
    IssueStateSet(u32),
    IssuePickerList(u64, bool),
    IssueAvailabilityProbe(String, u64),
    IssueResolve(u64),
    PreparePullRequest(String, bool),
    PullRequests(u32),
    PullRequestListStats(u32),
    PullRequestDetail(String, u32),
    PullRequestConversation(String, u32),
    PullRequestLinkedThreads(String, u32),
    PullRequestFiles(String, u32),
    PullRequestFilesViewed(String, u32),
    PullRequestBreakdown(String, u32),
    PullRequestGuide(String, u32),
    PullRequestResolveLink(String),
    ProjectIntegration(String, u32),
    PrReview(String),
    PrReviewAction {
        key: String,
        done: String,
    },
    FailoverStatus,
    ProjectIndex(String),
    /// Merge, close, review, comment…: `done` is the toast once it worked.
    PullRequestAction {
        key: String,
        done: String,
    },
    /// A pull request checked out in a worktree for a new thread.
    PullRequestThread(String),
    /// `git.trustFolder` for a folder.
    TrustFolder(String),
    Usage,
    UsageLimits,
    Archived,
    /// A webhook task's deliveries, by task id.
    WebhookDeliveries(String),
    /// Scheduled tasks' runs: one task's, or (`None`) every task's latest.
    ScheduledRuns(Option<String>),
    /// A scheduled task run by hand, then the run it started (to open its thread).
    ScheduledRunNow(String),
    ScheduledRunStarted(String),
    /// A thread's allowed tools forgotten (`orchestration.forgetThreadPermissions`).
    ThreadPermissionsForgotten,
    /// `secrets.answerRequest` for a `secret_request` item (`saved`: with a
    /// value, else declined).
    SecretAnswer {
        item_id: String,
        saved: bool,
    },
}

#[derive(Debug, Default)]
pub struct RpcClient {
    next_id: u64,
    pending: HashMap<String, Route>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryPurpose {
    Earlier,
    Find(u32),
    Reveal(String),
}

impl HistoryPurpose {
    pub fn applies(&self, model: &crate::model::Model) -> bool {
        match self {
            Self::Find(revision) => model.find.open && model.find.revision == *revision,
            Self::Earlier | Self::Reveal(_) => true,
        }
    }
}

/// One item of a thread chunk's values: borrowed from the frame being read
/// where the frame is still alive (the socket path), or owned when a reply is
/// kept past its frame (tests and callers of `receive`).
#[derive(Debug)]
pub enum ChunkValue<'a> {
    Borrowed(&'a RawValue),
    Owned(Box<RawValue>),
}

impl ChunkValue<'_> {
    pub fn get(&self) -> &str {
        match self {
            ChunkValue::Borrowed(raw) => raw.get(),
            ChunkValue::Owned(raw) => raw.get(),
        }
    }
}

impl std::ops::Deref for ChunkValue<'_> {
    type Target = RawValue;

    fn deref(&self) -> &Self::Target {
        match self {
            ChunkValue::Borrowed(raw) => raw,
            ChunkValue::Owned(raw) => raw,
        }
    }
}

/// A decoded server message with its request's purpose. A thread chunk's
/// values borrow the unpacked frame (`decode`), so applying a frame does not
/// copy its items; `receive` copies them for callers that keep the replies.
#[derive(Debug)]
pub enum Reply<'a> {
    Chunk {
        id: String,
        route: Route,
        values: Vec<Value>,
    },
    ThreadChunk {
        id: String,
        thread_id: domovoi_model::typed::ThreadId,
        values: Vec<ChunkValue<'a>>,
    },
    Exit {
        route: Route,
        ok: bool,
        value: Value,
    },
    Defect(Value),
}

impl<'a> Reply<'a> {
    fn into_owned(self) -> Reply<'static> {
        match self {
            Reply::Chunk { id, route, values } => Reply::Chunk { id, route, values },
            Reply::ThreadChunk {
                id,
                thread_id,
                values,
            } => Reply::ThreadChunk {
                id,
                thread_id,
                values: values
                    .into_iter()
                    .map(|value| match value {
                        ChunkValue::Borrowed(raw) => ChunkValue::Owned(
                            serde_json::from_str(raw.get()).expect("a value is JSON"),
                        ),
                        ChunkValue::Owned(raw) => ChunkValue::Owned(raw),
                    })
                    .collect(),
            },
            Reply::Exit { route, ok, value } => Reply::Exit { route, ok, value },
            Reply::Defect(defect) => Reply::Defect(defect),
        }
    }
}

/// A `Request` frame: the payload is written straight into it.
#[derive(Serialize)]
struct RequestFrame<'a, P: ?Sized> {
    #[serde(rename = "_tag")]
    frame: &'static str,
    id: &'a str,
    tag: &'a str,
    payload: &'a P,
}

impl RpcClient {
    /// A `Request` frame; returns (request id, frame text). This is where a
    /// request's payload is serialized, once.
    pub fn request<P: Serialize + ?Sized>(
        &mut self,
        tag: &str,
        payload: &P,
        route: Route,
    ) -> (String, String) {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.pending.insert(id.clone(), route);
        let frame = RequestFrame {
            frame: "Request",
            id: &id,
            tag,
            payload,
        };
        let text = serde_json::to_string(&frame).expect("a request is plain data");
        (id, text)
    }

    pub fn ack(id: &str) -> String {
        json!({ "_tag": "Ack", "requestId": id }).to_string()
    }

    /// Routes of every open request.
    pub fn routes(&self) -> Vec<Route> {
        self.pending.values().cloned().collect()
    }

    /// Whether a request with this route is still open.
    pub fn has(&self, route: &Route) -> bool {
        self.pending.values().any(|r| r == route)
    }

    /// The open request id for `route`, if any.
    pub fn id_of(&self, route: &Route) -> Option<String> {
        self.pending
            .iter()
            .find(|(_, r)| *r == route)
            .map(|(id, _)| id.clone())
    }

    /// Interrupts a subscription and forgets it.
    pub fn interrupt(&mut self, id: &str) -> String {
        self.pending.remove(id);
        json!({ "_tag": "Interrupt", "requestId": id }).to_string()
    }

    /// Stops waiting for a request's answer (a later one is ignored).
    pub fn forget(&mut self, id: &str) {
        self.pending.remove(id);
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn retain_asset_requests(&mut self, mut wanted: impl FnMut(&str) -> bool) {
        self.pending.retain(|_, route| match route {
            Route::AssetUrl(id) => wanted(id),
            _ => true,
        });
    }

    /// Decodes one WebSocket text frame, which may be a packed one
    /// (`domovoi_rpc::packed`). A frame that cannot be read is left out, like
    /// one that is not JSON. The replies borrow `frame` (a thread chunk's
    /// values point into it), so `frame` must outlive them.
    pub fn decode<'a>(&mut self, frame: &'a str) -> Vec<Reply<'a>> {
        if frame.trim_start().starts_with('[') {
            let Ok(messages): Result<Vec<&RawValue>, _> = serde_json::from_str(frame) else {
                return vec![];
            };
            messages
                .into_iter()
                .filter_map(|message| self.decode_message(message.get()))
                .collect()
        } else {
            // The message parser validates a singleton below.
            self.decode_message(frame).into_iter().collect()
        }
    }

    /// Decodes one WebSocket text frame into replies that own what they
    /// hold. The shell applies frames through `decode`, which borrows them.
    pub fn receive(&mut self, text: &str) -> Vec<Reply<'static>> {
        let Ok(frame) = domovoi_rpc::packed::unpack(text) else {
            return vec![];
        };
        self.decode(&frame)
            .into_iter()
            .map(Reply::into_owned)
            .collect()
    }

    fn decode_message<'a>(&mut self, text: &'a str) -> Option<Reply<'a>> {
        if !text.trim_start().starts_with('{') {
            return None;
        }
        let header: ServerHeader<'_> = serde_json::from_str(text).ok()?;
        if header.tag == "Chunk" {
            let id = header.request_id?;
            let route = self.pending.get(&id)?.clone();
            let raw = header.values?;
            return if let Route::Thread(thread_id) = route {
                let values: Vec<&'a RawValue> = serde_json::from_str(raw.get()).ok()?;
                Some(Reply::ThreadChunk {
                    id,
                    thread_id,
                    values: values.into_iter().map(ChunkValue::Borrowed).collect(),
                })
            } else {
                let values = serde_json::from_str(raw.get()).ok()?;
                Some(Reply::Chunk { id, route, values })
            };
        }
        match serde_json::from_str(text).ok()? {
            FromServer::Exit { request_id, exit } => {
                let route = self.pending.remove(&request_id)?;
                // Interrupted by the server because the connection is
                // closing (signed out, server stopping): nothing to report.
                if let domovoi_rpc::ExitEncoded::Failure { cause } = &exit
                    && !cause.is_empty()
                    && cause
                        .iter()
                        .all(|event| matches!(event, domovoi_rpc::CauseEncoded::Interrupt { .. }))
                {
                    return None;
                }
                let (ok, value) = match exit {
                    domovoi_rpc::ExitEncoded::Success { value } => (true, value),
                    domovoi_rpc::ExitEncoded::Failure { cause } => {
                        (false, serde_json::to_value(cause).unwrap_or(Value::Null))
                    }
                };
                Some(Reply::Exit { route, ok, value })
            }
            FromServer::Defect { defect } => Some(Reply::Defect(defect)),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct ServerHeader<'a> {
    #[serde(rename = "_tag")]
    tag: String,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    #[serde(borrow)]
    values: Option<&'a RawValue>,
}

/// A readable message from a failure cause (`[{_tag: Fail, error: {message}}]`).
pub fn failure_message(cause: &Value) -> String {
    cause
        .as_array()
        .and_then(|c| c.first())
        .and_then(|c| {
            c["error"]["message"]
                .as_str()
                .or(c["error"]["detail"].as_str())
                .or(c["error"]["cause"].as_str())
                .or(c["defect"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "The server rejected the request.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_chunks_and_exits() {
        let mut c = RpcClient::default();
        let (id, frame) = c.request("orchestration.subscribeShell", &json!({}), Route::Shell);
        assert_eq!(
            serde_json::from_str::<Value>(&frame).unwrap(),
            json!({ "_tag": "Request", "id": id, "tag": "orchestration.subscribeShell", "payload": {} })
        );
        let chunk =
            json!({ "_tag": "Chunk", "requestId": id, "values": [{ "kind": "synchronized" }] })
                .to_string();
        match &c.receive(&chunk)[..] {
            [
                Reply::Chunk {
                    route: Route::Shell,
                    values,
                    ..
                },
            ] => assert_eq!(values[0]["kind"], "synchronized"),
            other => panic!("{other:?}"),
        }
        let (cid, _) = c.request(
            "orchestration.dispatchCommand",
            &json!({}),
            Route::Command("send".into()),
        );
        let exit = json!({ "_tag": "Exit", "requestId": cid, "exit": { "_tag": "Failure", "cause": [{ "_tag": "Fail", "error": { "message": "nope" } }] } });
        match &c.receive(&exit.to_string())[..] {
            [
                Reply::Exit {
                    ok: false, value, ..
                },
            ] => assert_eq!(failure_message(value), "nope"),
            other => panic!("{other:?}"),
        }
        assert!(
            c.receive(&exit.to_string()).is_empty(),
            "exits are delivered once"
        );
        // A request the server interrupted because the socket is closing.
        let (iid, _) = c.request("orchestration.subscribeShell", &json!({}), Route::Shell);
        let interrupted = json!({ "_tag": "Exit", "requestId": iid, "exit": { "_tag": "Failure", "cause": [{ "_tag": "Interrupt", "fiberId": 1 }] } });
        assert!(
            c.receive(&interrupted.to_string()).is_empty(),
            "no error for an interruption"
        );
    }

    /// A thread chunk applied from the socket borrows its items from the
    /// unpacked frame; only `receive` (for callers that keep replies) copies
    /// them.
    #[test]
    fn a_thread_chunk_borrows_the_frame_it_arrived_in() {
        let mut c = RpcClient::default();
        let (id, _) = c.request(
            "orchestration.subscribeThread",
            &json!({}),
            Route::Thread("t1".into()),
        );
        let frame = json!({ "_tag": "Chunk", "requestId": id, "values": [{ "kind": "append", "text": "words" }] }).to_string();
        let replies = c.decode(&frame);
        match &replies[..] {
            [
                Reply::ThreadChunk {
                    thread_id, values, ..
                },
            ] => {
                assert_eq!(thread_id.as_str(), "t1");
                assert!(
                    matches!(values[0], ChunkValue::Borrowed(_)),
                    "the frame is borrowed, not copied"
                );
            }
            other => panic!("{other:?}"),
        }
        drop(replies);
        let mut c = RpcClient::default();
        let (id, _) = c.request(
            "orchestration.subscribeThread",
            &json!({}),
            Route::Thread("t1".into()),
        );
        let frame = json!({ "_tag": "Chunk", "requestId": id, "values": [{ "kind": "append", "text": "words" }] }).to_string();
        match &c.receive(&frame)[..] {
            [Reply::ThreadChunk { values, .. }] => {
                assert!(matches!(values[0], ChunkValue::Owned(_)))
            }
            other => panic!("{other:?}"),
        }
    }

    /// A frame the server packed is read as the frame it packs.
    #[test]
    fn a_packed_frame_is_read_as_the_frame_it_packs() {
        let mut c = RpcClient::default();
        let (id, _) = c.request(
            "orchestration.subscribeThread",
            &json!({}),
            Route::Thread("t1".into()),
        );
        let text = "words ".repeat(2000);
        let chunk = json!({ "_tag": "Chunk", "requestId": id, "values": [{ "kind": "append", "text": text }] }).to_string();
        let packed = domovoi_rpc::packed::pack(chunk.clone());
        assert!(packed.len() * 10 < chunk.len());
        match &c.receive(&packed)[..] {
            [
                Reply::ThreadChunk {
                    thread_id, values, ..
                },
            ] => {
                let value: Value = serde_json::from_str(values[0].get()).unwrap();
                assert_eq!(
                    (thread_id.as_str(), value["text"].as_str()),
                    ("t1", Some(text.as_str()))
                );
            }
            other => panic!("{other:?}"),
        }
        assert!(c.receive("\u{1f}not a packed frame").is_empty());
    }

    /// A chunk taken apart by hand is the chunk `FromServer` decodes, and what
    /// is no chunk to the one is none to the other.
    #[test]
    fn chunks_are_read_as_from_server_reads_them() {
        let messages = [
            json!({ "_tag": "Chunk", "requestId": "7", "values": [{ "kind": "synchronized" }, 3, null] }),
            json!({ "_tag": "Chunk", "requestId": 7, "values": [], "more": true }),
            json!({ "_tag": "Chunk", "requestId": 7 }),
            json!({ "_tag": "Chunk", "requestId": 7, "values": null }),
            json!({ "_tag": "Chunk", "requestId": 7, "values": { "kind": "synchronized" } }),
            json!({ "_tag": "Chunk", "requestId": 7.5, "values": [] }),
            json!({ "_tag": "Chunk", "requestId": null, "values": [] }),
            json!({ "_tag": "Chunk", "values": [] }),
            json!({ "_tag": "Pong" }),
            json!({ "_tag": "Defect", "defect": "boom" }),
            json!({ "_tag": 4, "requestId": 7, "values": [] }),
            json!(["Chunk"]),
        ];
        for message in messages {
            let header = serde_json::from_str::<ServerHeader<'_>>(&message.to_string()).is_ok_and(
                |header| {
                    header.tag == "Chunk"
                        && header.request_id.is_some()
                        && header.values.is_some_and(|values| {
                            serde_json::from_str::<Vec<&RawValue>>(values.get()).is_ok()
                        })
                },
            );
            assert_eq!(
                header,
                matches!(
                    serde_json::from_value::<FromServer>(message.clone()),
                    Ok(FromServer::Chunk { .. })
                ),
                "{message}"
            );
        }
    }
}
