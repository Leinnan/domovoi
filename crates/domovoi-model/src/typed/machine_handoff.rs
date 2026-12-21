//! Cross-machine transfers of a thread. Separate from provider context handoffs.
use super::{InteractionMode, ModelSelection, RuntimeMode, ThreadId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MachineHandoffPhase {
    Proposed,
    Pending,
    Preparing,
    Transferring,
    Departed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoff {
    pub id: String,
    pub phase: MachineHandoffPhase,
    pub environment_id: Option<String>,
    pub continuation_prompt: Option<String>,
    pub destination: Option<MachineHandoffDestination>,
    pub destination_thread_id: Option<ThreadId>,
    pub error: Option<String>,
}

impl MachineHandoff {
    pub fn locked(&self) -> bool {
        matches!(
            self.phase,
            MachineHandoffPhase::Preparing
                | MachineHandoffPhase::Transferring
                | MachineHandoffPhase::Departed
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffDestination {
    pub repository: String,
    pub environment_id: String,
    pub project_id: String,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    pub continuation_prompt: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffStart {
    pub thread_id: ThreadId,
    pub proposal_id: Option<String>,
    pub destination: MachineHandoffDestination,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffQuery {
    pub thread_id: ThreadId,
    pub environment_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffCancel {
    pub thread_id: ThreadId,
    pub handoff_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffOptions {
    pub repository: String,
    pub clone_url: String,
    pub peers: Vec<MachineHandoffPeer>,
    pub target: Option<MachineHandoffTarget>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffPeer {
    pub environment_id: String,
    pub label: String,
    pub writable: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffTarget {
    pub projects: Vec<MachineHandoffProject>,
    pub models: Vec<MachineHandoffModel>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffProject {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineHandoffModel {
    pub selection: ModelSelection,
    pub label: String,
    pub driver: String,
    pub plan_mode: bool,
    pub runtime_modes: Option<Vec<RuntimeMode>>,
}
