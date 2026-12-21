//! What a subscription to one thread delivers: the thread as it is, then each
//! event as it happens.
//!
//! An item that is already parsed JSON is best decoded with
//! [`ThreadStreamItem::from_value`], which takes the JSON apart. `Deserialize`
//! on a `serde_json::Value` gives the same item but rebuilds the JSON first.

use super::checkpoint::{Checkpoint, CheckpointScope};
use super::common::Timestamp;
use super::context::{ContextHandoff, ContextTransfer};
use super::event::DomainEvent;
use super::ids::{ThreadId, TurnItemId};
use super::message::ConversationMessage;
use super::plan::PlanArtifact;
use super::provider::{ProviderSession, ProviderThread, ProviderTurn, RuntimeRequest};
use super::run::{ExecutionNode, Run, RunAttempt, Subagent};
use super::thread::AppThread;
use super::turn_item::TurnItem;
use super::wire::required;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

/// Everything a thread consists of: its record and each kind of its
/// records. The timeline as shown is derived from them
/// ([`super::Thread::visible_turn_items`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadProjection {
    pub thread: AppThread,
    pub runs: Vec<Arc<Run>>,
    pub attempts: Vec<Arc<RunAttempt>>,
    pub nodes: Vec<Arc<ExecutionNode>>,
    pub subagents: Vec<Arc<Subagent>>,
    pub provider_sessions: Vec<Arc<ProviderSession>>,
    pub provider_threads: Vec<Arc<ProviderThread>>,
    pub provider_turns: Vec<Arc<ProviderTurn>>,
    pub runtime_requests: Vec<Arc<RuntimeRequest>>,
    pub messages: Vec<Arc<ConversationMessage>>,
    pub plans: Vec<Arc<PlanArtifact>>,
    pub turn_items: Vec<Arc<TurnItem>>,
    pub checkpoint_scopes: Vec<Arc<CheckpointScope>>,
    pub checkpoints: Vec<Arc<Checkpoint>>,
    pub context_handoffs: Vec<Arc<ContextHandoff>>,
    pub context_transfers: Vec<Arc<ContextTransfer>>,
    pub updated_at: Timestamp,
}

impl ThreadProjection {
    /// The projection as a client is sent it: without the records only the
    /// server works with (attempts, execution nodes, provider sessions and
    /// turns, checkpoint scopes, context handoffs and transfers). A client
    /// shows none of them, and for a long thread they are thousands of records.
    /// Images inside tool results are left out too: a client loads them
    /// through their own URL (`tool-output-image`).
    pub fn for_client(mut self) -> Self {
        self.strip_inline_images();
        self.attempts = Vec::new();
        self.nodes = Vec::new();
        self.provider_sessions = Vec::new();
        self.provider_turns = Vec::new();
        self.checkpoint_scopes = Vec::new();
        self.context_handoffs = Vec::new();
        self.context_transfers = Vec::new();
        self
    }

    /// Removes legacy inline image bytes while keeping their asset descriptors.
    pub fn strip_inline_images(&mut self) {
        strip_inline_images(&mut self.turn_items);
    }
}

/// A thread as of one point in the server's log, which a subscription starts
/// from.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSnapshot {
    /// The last event the projection includes; events after it follow on the stream.
    pub snapshot_sequence: u64,
    pub projection: ThreadProjection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_before: Option<String>,
}

impl ThreadSnapshot {
    /// The snapshot in `fields`.
    fn decode<E: Error>(mut fields: Map<String, Value>) -> Result<Self, E> {
        Ok(Self {
            snapshot_sequence: required(&mut fields, "snapshotSequence")?,
            projection: required(&mut fields, "projection")?,
            history_before: fields
                .remove("historyBefore")
                .and_then(|value| value.as_str().map(str::to_owned)),
        })
    }
}

/// An older slice of the transcript, read at a single event watermark.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHistory {
    pub snapshot_sequence: u64,
    pub history_before: Option<String>,
    pub items: Vec<Arc<TurnItem>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<Arc<Subagent>>,
}

impl ThreadHistory {
    pub fn strip_inline_images(&mut self) {
        strip_inline_images(&mut self.items);
    }
}

fn strip_inline_images(items: &mut [Arc<TurnItem>]) {
    for item in items {
        if item.has_inline_images() {
            Arc::make_mut(item).strip_inline_images();
        }
    }
}

impl<'de> Deserialize<'de> for ThreadSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::decode(Map::deserialize(deserializer)?)
    }
}

/// One item of a subscription to a thread (`OrchestrationV2ThreadStreamItem`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadStreamItem {
    /// Everything recorded so far has been delivered; what follows is live.
    Synchronized,
    Snapshot(Box<ThreadSnapshot>),
    /// An event, with its place in the server's log.
    Event {
        sequence: u64,
        event: Box<DomainEvent>,
    },
    /// The event at `sequence` gave the turn item `item_id` a new version
    /// that is its last one with more text, and this is the text added: the
    /// item's growing text ([`TurnItem::growing_text`]) was `at` bytes long.
    /// A reply that streams is sent as its first version and then these, so
    /// each flush costs what it adds, not the whole reply so far. A replay of
    /// the log sends the events themselves.
    #[serde(rename_all = "camelCase")]
    Append {
        sequence: u64,
        thread_id: ThreadId,
        item_id: TurnItemId,
        at: u64,
        text: String,
        updated_at: Timestamp,
    },
}

impl ThreadStreamItem {
    /// The item that parsed JSON holds. The JSON is taken apart, not read:
    /// nothing in it is copied.
    pub fn from_value(item: Value) -> serde_json::Result<Self> {
        match item {
            Value::Object(fields) => Self::from_fields(fields),
            _ => Err(serde_json::Error::custom(
                "a thread stream item is an object",
            )),
        }
    }

    /// The item whose JSON object held `fields`.
    fn from_fields<E: Error>(mut fields: Map<String, Value>) -> Result<Self, E> {
        let kind = match fields.remove("kind") {
            Some(Value::String(kind)) => kind,
            Some(_) => return Err(E::custom("`kind` is not a string")),
            None => return Err(E::missing_field("kind")),
        };
        match kind.as_str() {
            "synchronized" => Ok(Self::Synchronized),
            "snapshot" => {
                ThreadSnapshot::decode(fields).map(|snapshot| Self::Snapshot(Box::new(snapshot)))
            }
            "event" => {
                let sequence = required(&mut fields, "sequence")?;
                match fields.remove("event") {
                    Some(Value::Object(event)) => Ok(Self::Event {
                        sequence,
                        event: Box::new(DomainEvent::from_fields(event)?),
                    }),
                    Some(_) => Err(E::custom("`event` is not an object")),
                    None => Err(E::missing_field("event")),
                }
            }
            "append" => Ok(Self::Append {
                sequence: required(&mut fields, "sequence")?,
                thread_id: required(&mut fields, "threadId")?,
                item_id: required(&mut fields, "itemId")?,
                at: required(&mut fields, "at")?,
                text: required(&mut fields, "text")?,
                updated_at: required(&mut fields, "updatedAt")?,
            }),
            other => Err(E::custom(format_args!(
                "unknown thread stream item kind `{other}`"
            ))),
        }
    }
}

impl<'de> Deserialize<'de> for ThreadStreamItem {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_fields(Map::deserialize(deserializer)?)
    }
}
