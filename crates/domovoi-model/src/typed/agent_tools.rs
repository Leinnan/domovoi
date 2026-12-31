//! MCP servers and skill switches Domovoi applies to every agent's session.
//!
//! A server here is given to each session next to Domovoi's own; the agents'
//! config files are never written, and servers they name keep working.

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The longest name of an MCP server.
pub const MCP_SERVER_NAME_MAX: usize = 48;

/// Names of Domovoi's own servers, past and present, and of T3 Code's.
const RESERVED_MCP_SERVER_NAMES: [&str; 4] = ["domovoi", "t3", "t3-code", "t3-code-direct"];

/// Why `name` cannot name an MCP server. The rule is the subset every agent
/// takes as a key and as a part of its tools' names.
pub fn mcp_server_name_refusal(name: &str) -> Option<&'static str> {
    if RESERVED_MCP_SERVER_NAMES.contains(&name) {
        return Some("That name is Domovoi's own.");
    }
    let fits = name.len() <= MCP_SERVER_NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    (!fits).then_some(
        "A name starts with a letter and has only lowercase letters, digits, - and _ (48 at most).",
    )
}

/// An environment variable or HTTP header of an MCP server. The value of a
/// `sensitive` one goes to the server's secret store and never comes back:
/// clients see it empty with `saved`, and sending that keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpVariable {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub saved: bool,
}

/// How an MCP server is reached. Text in it may name a variable of the
/// server's environment: `${NAME}`, or `${NAME:-what to use without it}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<McpVariable>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: Vec<McpVariable>,
    },
}

impl McpTransport {
    pub fn variables(&self) -> &[McpVariable] {
        match self {
            McpTransport::Stdio { env, .. } => env,
            McpTransport::Http { headers, .. } => headers,
        }
    }

    pub fn variables_mut(&mut self) -> &mut Vec<McpVariable> {
        match self {
            McpTransport::Stdio { env, .. } => env,
            McpTransport::Http { headers, .. } => headers,
        }
    }

    /// What a row shows for it: its command line or address.
    pub fn summary(&self) -> String {
        match self {
            McpTransport::Stdio { command, args, .. } => std::iter::once(command)
                .chain(args)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            McpTransport::Http { url, .. } => url.clone(),
        }
    }
}

fn on() -> bool {
    true
}

/// One MCP server. In a project's own list it may have no transport: it then
/// only switches the server of that name on or off there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerEntry {
    #[serde(default = "on")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<McpTransport>,
    /// The client ID the user registered for this server's sign-in, for one
    /// that registers no apps by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
}

/// One server by where it is defined (`tools.signIn`, `tools.awaitSignIn`,
/// `tools.cancelSignIn`, `tools.signOut`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub name: String,
}

/// The result of `tools.signIn`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSignInStarted {
    /// The page to open in a browser.
    pub url: String,
    /// Where the browser ends up: an address of the server's own machine.
    pub redirect_uri: String,
}

/// `tools.completeSignIn`: the address a browser on another device ended on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSignInAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub name: String,
    pub address: String,
}

/// Whether a server asks for a sign-in, and has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpAuthState {
    /// It asks for none, or has a header of its own, or could not be asked.
    None,
    Required,
    SignedIn,
    /// It was signed in, and the sign-in no longer works.
    Expired,
}

/// `tools.serverAuth`: the servers defined in one place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerAuthInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
}

/// The result of `tools.serverAuth`: the servers at a URL, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerAuths {
    pub servers: BTreeMap<String, McpAuthState>,
}

/// What one project sets differently.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAgentTools {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mcp_servers: BTreeMap<String, McpServerEntry>,
    /// Skills switched on (`true`) or off here, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, bool>,
}

/// The result of `tools.settings`, and of every call that changes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolSettings {
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, McpServerEntry>,
    #[serde(default)]
    pub disabled_skills: Vec<String>,
    #[serde(default)]
    pub projects: BTreeMap<ProjectId, ProjectAgentTools>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentToolKind {
    McpServer,
    Skill,
}

/// A thread's own switches, by name; what it does not name follows the
/// settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadToolOverrides {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mcp_servers: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, bool>,
}

impl ThreadToolOverrides {
    pub fn is_empty(&self) -> bool {
        self.mcp_servers.is_empty() && self.skills.is_empty()
    }
}

/// `tools.saveServer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSaveInput {
    /// For one project; for all of them without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub name: String,
    /// What it was called, when this renames it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_name: Option<String>,
    pub server: McpServerEntry,
}

/// `tools.removeServer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerRemoveInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub name: String,
}

/// `tools.setSkill`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSwitchInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub name: String,
    /// Without it a project follows the settings again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// `tools.list`: what a thread's sessions get, or a new thread's in a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolsListInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
}

/// One server or skill as a session gets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolRow {
    pub name: String,
    /// A server's command line or address; what a skill is for.
    pub detail: String,
    /// On before the thread's own switches.
    pub settings_enabled: bool,
    /// The thread's own switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched: Option<bool>,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolsList {
    pub mcp_servers: Vec<AgentToolRow>,
    pub skills: Vec<AgentToolRow>,
}

/// Where an agent's own config names a server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMcpServerSource {
    /// "Claude", "Codex", "OpenCode".
    pub agent: String,
    /// The config file, with the home folder as `~`.
    pub file: String,
    /// The one project the agent loads it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

/// A server an agent loads from its own config, as Domovoi would save it. A
/// value written there stays there: it is left empty for the user to enter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMcpServer {
    /// A name Domovoi takes.
    pub name: String,
    /// Absent when Domovoi cannot use it, which `unsupported` explains.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<McpTransport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
    /// Settings of the agent Domovoi has no place for.
    pub dropped: Vec<String>,
    pub sources: Vec<AgentMcpServerSource>,
}

/// The result of `tools.agentMcpServers`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMcpServers {
    pub servers: Vec<AgentMcpServer>,
}
