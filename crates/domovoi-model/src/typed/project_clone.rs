//! Cloning a repository into a project (`projectClone.*`,
//! `subscribeProjectClones`, `sourceControl.cloneRepository`).

use super::common::Timestamp;
use super::ids::ProjectId;
use serde::{Deserialize, Serialize};

/// A repository on its host (`SourceControlRepositoryInfo`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceControlRepositoryInfo {
    /// A source control provider kind (`github`, `gitlab`, …): an open set of names.
    pub provider: String,
    pub name_with_owner: String,
    pub url: String,
    pub ssh_url: String,
}

/// How a client asks for a repository to be reached (`SourceControlCloneProtocol`).
/// Any text but `ssh` and `https` is `auto`: ssh first, https when ssh is refused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneProtocol {
    #[default]
    Auto,
    Ssh,
    Https,
}

impl<'de> Deserialize<'de> for CloneProtocol {
    fn deserialize<D: serde::Deserializer<'de>>(sent: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(sent)?.as_str() {
            "ssh" => CloneProtocol::Ssh,
            "https" => CloneProtocol::Https,
            _ => CloneProtocol::Auto,
        })
    }
}

/// What to clone and where: an address, or a repository of a provider by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneRepositoryInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    pub destination_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<CloneProtocol>,
}

/// `projectClone.start`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCloneStartInput {
    pub project_id: ProjectId,
    pub title: String,
    #[serde(flatten)]
    pub clone: CloneRepositoryInput,
}

/// The result of `projectClone.start` (`ProjectCloneStartResult`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCloneStartResult {
    /// The project the clone belongs to: the one asked for, or the one already on the folder.
    pub project_id: ProjectId,
    pub cwd: String,
    /// Where the clone comes from, without credentials.
    pub remote_url: String,
    /// `null` for a clone asked for by URL.
    pub repository: Option<SourceControlRepositoryInfo>,
}

/// What `git clone` is doing (`ProjectCloneStage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneStage {
    /// Before git reports anything.
    Connecting,
    Counting,
    Receiving,
    Resolving,
    Checkout,
}

/// Whether a tracked clone still runs, and how it ended (`ProjectClonePhase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectClonePhase {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// A project's clone as clients see it (`ProjectCloneSnapshot`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCloneSnapshot {
    pub project_id: ProjectId,
    /// Where the clone comes from, without credentials.
    pub remote_url: String,
    pub destination_path: String,
    /// `null` for a clone asked for by URL.
    pub repository: Option<SourceControlRepositoryInfo>,
    pub phase: ProjectClonePhase,
    pub stage: CloneStage,
    /// How far the stage is, 0 to 100, when git says.
    pub percent: Option<u64>,
    /// What git adds to the percentage (sizes, speed), cut short.
    pub detail: Option<String>,
    /// Git has printed nothing for a while.
    pub stalled: bool,
    /// Why the clone failed, cut short.
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    /// Grows with every change to any clone: the newer of two snapshots has the higher one.
    pub sequence: u64,
}
