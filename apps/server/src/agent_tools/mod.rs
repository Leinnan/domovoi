//! MCP servers and skill switches the user gives to every agent.
//!
//! `agent-tools.json` in the server's data folder says what they are; the
//! values marked sensitive are in the server's secret store, one entry per
//! server, and leave it only for the process of an agent. Nothing here
//! writes an agent's own config ([`import`] reads them).

pub mod agents;
pub mod import;
pub mod oauth;
mod rpc;

pub use rpc::register;

use crate::mcp::forward;
use domovoi_model::typed::{
    AgentToolSettings, McpAuthState, McpServerEntry, McpServerRemoveInput, McpServerSaveInput,
    McpTransport, McpVariable, ProjectId, SkillSwitchInput, ThreadToolOverrides,
    mcp_server_name_refusal,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, RwLock};

const FILE: &str = "agent-tools.json";

static WRITING: Mutex<()> = Mutex::new(());

/// The saved settings. A file that cannot be read is an error, not an empty
/// list, so nothing is saved over it.
pub fn settings(userdata: &Path) -> Result<AgentToolSettings, String> {
    match std::fs::read_to_string(userdata.join(FILE)) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|e| format!("{FILE} could not be read: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AgentToolSettings::default()),
        Err(e) => Err(format!("{FILE} could not be read: {e}")),
    }
}

/// Changes the settings under a lock, from the file as it is now.
fn update(
    userdata: &Path,
    change: impl FnOnce(&mut AgentToolSettings) -> Result<(), String>,
) -> Result<AgentToolSettings, String> {
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut next = settings(userdata)?;
    change(&mut next)?;
    next.projects
        .retain(|_, own| !own.mcp_servers.is_empty() || !own.skills.is_empty());
    let text = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
    let path = userdata.join(FILE);
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir_all(userdata)
        .and_then(|()| {
            use std::io::Write;
            let mut out = crate::util::create_private(&tmp, false)?;
            out.write_all(text.as_bytes())?;
            out.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("Could not save {FILE}: {e}"))?;
    Ok(next)
}

type Values = BTreeMap<String, String>;

/// The secret store's name for one server's values.
fn secret_name(project: Option<&ProjectId>, server: &str) -> String {
    let whose = format!("{}\n{server}", project.map_or("", |id| id.as_str()));
    format!("mcp-server-{}", crate::util::sha256_hex(whose.as_bytes()))
}

fn secrets(userdata: &Path, project: Option<&ProjectId>, server: &str) -> Values {
    crate::secrets::server_secret(userdata, &secret_name(project, server))
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn forget(userdata: &Path, project: Option<&ProjectId>, server: &str) {
    if let Err(e) = crate::secrets::remove_server_secret(userdata, &secret_name(project, server)) {
        tracing::warn!(server, "an MCP server's secrets were not removed: {e}");
    }
}

fn servers_of<'a>(
    settings: &'a mut AgentToolSettings,
    project: Option<&ProjectId>,
) -> &'a mut BTreeMap<String, McpServerEntry> {
    match project {
        Some(id) => &mut settings.projects.entry(id.clone()).or_default().mcp_servers,
        None => &mut settings.mcp_servers,
    }
}

/// Where a server's secrets go: they are entered again when this changes, so
/// that nobody who can edit a server can have a saved value sent elsewhere.
fn destination(transport: &McpTransport) -> String {
    match transport {
        McpTransport::Stdio { command, .. } => command.clone(),
        McpTransport::Http { url, .. } => url::Url::parse(url)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_else(|_| url.clone()),
    }
}

/// Tidies what was sent and says what is wrong with it.
fn checked(transport: &mut McpTransport) -> Result<(), String> {
    let header = matches!(transport, McpTransport::Http { .. });
    match transport {
        McpTransport::Stdio { command, .. } => {
            *command = command.trim().to_owned();
            if command.is_empty() {
                return Err("Enter the command that starts the server.".into());
            }
        }
        McpTransport::Http { url, .. } => {
            *url = url.trim().to_owned();
            // An address can itself come from the environment.
            if !url.contains("${") {
                let parsed = url::Url::parse(url)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
                    .ok_or("Enter the server's http or https address.")?;
                if !parsed.username().is_empty() || parsed.password().is_some() {
                    return Err("Put a name and password in a header, not in the address.".into());
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    for variable in transport.variables_mut() {
        variable.name = variable.name.trim().to_owned();
        let name = &variable.name;
        let fits = !name.is_empty()
            && name.chars().all(|c| {
                c.is_ascii_alphanumeric() || c == '_' || (header && "!#$%&'*+-.^`|~".contains(c))
            });
        if !fits {
            return Err(format!("“{name}” cannot name a variable or a header."));
        }
        if variable.value.contains(['\0', '\r']) || (header && variable.value.contains('\n')) {
            return Err(format!(
                "The value of {name} has characters it cannot have."
            ));
        }
        let key = if header {
            name.to_ascii_lowercase()
        } else {
            name.clone()
        };
        if !seen.insert(key) {
            return Err(format!("{name} is there twice."));
        }
    }
    Ok(())
}

/// Saves one server, its sensitive values in the secret store.
pub fn save(userdata: &Path, input: McpServerSaveInput) -> Result<AgentToolSettings, String> {
    let McpServerSaveInput {
        project_id,
        name,
        previous_name,
        mut server,
    } = input;
    let project = project_id.as_ref();
    let name = name.trim().to_owned();
    if let Some(why) = mcp_server_name_refusal(&name) {
        return Err(why.into());
    }
    let previous = previous_name.unwrap_or_else(|| name.clone());
    if server.transport.is_none() && project.is_none() {
        return Err("Say how the server is reached.".into());
    }
    if let Some(transport) = &mut server.transport {
        checked(transport)?;
    }
    server.oauth_client_id = server
        .oauth_client_id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty());
    // A sign-in stays with the name, the place and the app it was made for.
    let mut keeps_sign_in = false;
    let saved = update(userdata, |settings| {
        let servers = servers_of(settings, project);
        if previous != name && servers.contains_key(&name) {
            return Err(format!("There is already a server called {name}."));
        }
        let before = servers.remove(&previous);
        let kept = secrets(userdata, project, &previous);
        let same_place = before
            .as_ref()
            .and_then(|entry| entry.transport.as_ref())
            .zip(server.transport.as_ref())
            .is_some_and(|(old, new)| destination(old) == destination(new));
        keeps_sign_in = previous == name
            && same_place
            && before.is_some_and(|before| before.oauth_client_id == server.oauth_client_id);
        let mut values = Values::new();
        for variable in server.transport.iter_mut().flat_map(|t| t.variables_mut()) {
            let sent = std::mem::take(&mut variable.value);
            let held = variable.saved;
            variable.saved = variable.sensitive;
            if !variable.sensitive {
                if held && sent.is_empty() {
                    return Err(format!("Enter the value of {} again.", variable.name));
                }
                variable.value = sent;
                continue;
            }
            let value = match kept.get(&variable.name) {
                _ if !sent.is_empty() => sent,
                Some(value) if held && same_place => value.clone(),
                _ if held => {
                    return Err(format!(
                        "Enter the value of {} again: a saved value is only used where it was saved for.",
                        variable.name
                    ));
                }
                _ => return Err(format!("Enter the value of {}.", variable.name)),
            };
            values.insert(variable.name.clone(), value);
        }
        if !values.is_empty() {
            let text = serde_json::to_string(&values).map_err(|e| e.to_string())?;
            crate::secrets::set_server_secret(userdata, &secret_name(project, &name), &text)
                .map_err(|e| format!("Could not store the server's secrets: {e}"))?;
        }
        if values.is_empty() {
            forget(userdata, project, &name);
        }
        servers.insert(name.clone(), server);
        Ok(())
    })?;
    if previous != name {
        forget(userdata, project, &previous);
    }
    if !keeps_sign_in {
        oauth::forget(&oauth::Key::new(userdata, project, &previous));
    }
    Ok(saved)
}

pub fn remove(userdata: &Path, input: &McpServerRemoveInput) -> Result<AgentToolSettings, String> {
    let project = input.project_id.as_ref();
    let saved = update(userdata, |settings| {
        servers_of(settings, project)
            .remove(&input.name)
            .map(|_| ())
            .ok_or_else(|| format!("There is no server called {}.", input.name))
    })?;
    forget(userdata, project, &input.name);
    oauth::forget(&oauth::Key::new(userdata, project, &input.name));
    Ok(saved)
}

pub fn set_skill(userdata: &Path, input: SkillSwitchInput) -> Result<AgentToolSettings, String> {
    let name = input.name.trim().to_owned();
    if name.is_empty() {
        return Err("Name the skill.".into());
    }
    update(userdata, |settings| {
        match &input.project_id {
            Some(project) => {
                let skills = &mut settings.projects.entry(project.clone()).or_default().skills;
                skills.retain(|skill, _| !skill.eq_ignore_ascii_case(&name));
                if let Some(on) = input.enabled {
                    skills.insert(name, on);
                }
            }
            None => {
                let off = &mut settings.disabled_skills;
                off.retain(|skill| !skill.eq_ignore_ascii_case(&name));
                if input.enabled == Some(false) {
                    off.push(name);
                    off.sort();
                }
            }
        }
        Ok(())
    })
}

/// Forgets what a deleted project set.
pub fn forget_project(userdata: &Path, project: &ProjectId) {
    let Some(own) = settings(userdata)
        .ok()
        .and_then(|settings| settings.projects.get(project).cloned())
    else {
        return;
    };
    for name in own.mcp_servers.keys() {
        forget(userdata, Some(project), name);
        oauth::forget(&oauth::Key::new(userdata, Some(project), name));
    }
    if let Err(e) = update(userdata, |settings| {
        settings.projects.remove(project);
        Ok(())
    }) {
        tracing::warn!("a deleted project's tools were not removed: {e}");
    }
}

/// A server or skill as a thread gets it, and how the settings have it.
pub struct Switch {
    pub settings: bool,
    /// The thread's own.
    pub thread: Option<bool>,
    pub enabled: bool,
}

/// The servers defined for a project's threads and how each is switched,
/// and the skills something switches. Names no settings define are skipped:
/// a thread switches servers, it never defines one.
#[expect(
    clippy::type_complexity,
    reason = "two maps by name, read in two places"
)]
pub fn switches<'a>(
    settings: &'a AgentToolSettings,
    project: Option<&ProjectId>,
    thread: Option<&ThreadToolOverrides>,
) -> (
    BTreeMap<String, (Switch, &'a McpTransport, bool)>,
    BTreeMap<String, Switch>,
) {
    let own = project.and_then(|id| settings.projects.get(id));
    let mut servers = BTreeMap::new();
    let in_project = own.into_iter().flat_map(|own| &own.mcp_servers);
    let names: BTreeSet<&String> = settings
        .mcp_servers
        .keys()
        .chain(in_project.map(|(name, _)| name))
        .collect();
    for name in names {
        let everywhere = settings.mcp_servers.get(name);
        let here = own.and_then(|own| own.mcp_servers.get(name));
        let replaced = here.and_then(|entry| entry.transport.as_ref());
        let Some(transport) = replaced.or(everywhere.and_then(|entry| entry.transport.as_ref()))
        else {
            continue;
        };
        let set = here.or(everywhere).is_some_and(|entry| entry.enabled);
        let own = thread
            .and_then(|thread| thread.mcp_servers.get(name))
            .copied();
        let switch = Switch {
            settings: set,
            thread: own,
            enabled: own.unwrap_or(set),
        };
        servers.insert(name.clone(), (switch, transport, replaced.is_some()));
    }
    let mut skills: BTreeMap<String, Switch> = BTreeMap::new();
    let mut put = |name: &str, on: bool, in_settings: bool| {
        // Agents find a skill whatever its case.
        let key = skills
            .keys()
            .find(|known| known.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| name.to_owned());
        let switch = skills.entry(key).or_insert(Switch {
            settings: true,
            thread: None,
            enabled: true,
        });
        switch.enabled = on;
        if in_settings {
            switch.settings = on;
        } else {
            switch.thread = Some(on);
        }
    };
    for name in &settings.disabled_skills {
        put(name, false, true);
    }
    for (name, on) in own.into_iter().flat_map(|own| &own.skills) {
        put(name, *on, true);
    }
    for (name, on) in thread.into_iter().flat_map(|thread| &thread.skills) {
        put(name, *on, false);
    }
    (servers, skills)
}

/// One server for an agent's process: its values in place.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct ResolvedServer {
    pub name: String,
    pub transport: McpTransport,
}

impl std::fmt::Debug for ResolvedServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedServer")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What one thread's agent gets besides Domovoi's own tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadTools {
    pub servers: Vec<ResolvedServer>,
    /// Skills switched off.
    pub disabled_skills: Vec<String>,
    /// What could not be given to it, for the person to read.
    pub problems: Vec<String>,
    /// Changes with anything above, a secret included. Empty for nothing.
    pub fingerprint: String,
}

fn has_authorization(headers: &[McpVariable]) -> bool {
    headers
        .iter()
        .any(|header| header.name.eq_ignore_ascii_case("authorization"))
}

fn pairs(headers: &[McpVariable]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect()
}

/// A signed-in server is reached through Domovoi's own address, which sends
/// it the token; the agent gets neither that nor the server's headers.
fn through(
    key: oauth::Key,
    name: &str,
    transport: McpTransport,
    thread_id: &str,
) -> Result<McpTransport, String> {
    let McpTransport::Http { url, headers } = &transport else {
        return Ok(transport);
    };
    if has_authorization(headers) {
        return Ok(transport);
    }
    match oauth::state(&key, url) {
        Some(McpAuthState::Expired) => Err(format!(
            "The MCP server {name} was left out: sign in to it again in Tools."
        )),
        Some(McpAuthState::SignedIn) => {
            let upstream = forward::Upstream {
                url: url.clone(),
                headers: pairs(headers),
                repair: false,
                sign_in: Some(key),
            };
            let Some((url, token)) = forward::route_for(thread_id, upstream) else {
                return Ok(transport);
            };
            keep_out_of_logs(&token);
            Ok(McpTransport::Http {
                url,
                headers: vec![McpVariable {
                    name: "Authorization".into(),
                    value: format!("Bearer {token}"),
                    ..McpVariable::default()
                }],
            })
        }
        _ => Ok(transport),
    }
}

/// The tools of the thread `thread_id` of `project`, with its own switches.
pub fn resolve(
    userdata: &Path,
    project: Option<&ProjectId>,
    thread: Option<&ThreadToolOverrides>,
    thread_id: &str,
) -> ThreadTools {
    let settings = match settings(userdata) {
        Ok(settings) => settings,
        Err(problem) => {
            return ThreadTools {
                fingerprint: problem.clone(),
                problems: vec![problem],
                ..ThreadTools::default()
            };
        }
    };
    let environment = |name: &str| std::env::var(name).ok();
    let (servers, skills) = switches(&settings, project, thread);
    let mut tools = ThreadTools::default();
    for (name, (switch, transport, in_project)) in servers {
        if !switch.enabled {
            continue;
        }
        let scope = project.filter(|_| in_project);
        let values = secrets(userdata, scope, &name);
        let reached = filled(transport, &values, &environment)
            .map_err(|missing| {
                format!("The MCP server {name} was left out: {missing} has no value.")
            })
            .and_then(|transport| {
                let key = oauth::Key::new(userdata, scope, &name);
                through(key, &name, transport, thread_id)
            });
        match reached {
            Ok(transport) => tools.servers.push(ResolvedServer { name, transport }),
            Err(problem) => tools.problems.push(problem),
        }
    }
    tools.disabled_skills = skills
        .into_iter()
        .filter(|(_, switch)| !switch.enabled)
        .map(|(name, _)| name)
        .collect();
    if !tools.servers.is_empty() || !tools.disabled_skills.is_empty() || !tools.problems.is_empty()
    {
        let all = serde_json::to_string(&(&tools.servers, &tools.disabled_skills, &tools.problems))
            .unwrap_or_default();
        tools.fingerprint = crate::util::sha256_hex(all.as_bytes());
    }
    tools
}

/// Values an agent was given that no log may hold ([`masked`]).
static GIVEN: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

/// `line` (JSON) without the secret values agents were given: one can come
/// back in an answer that repeats its configuration.
pub fn masked(line: String) -> String {
    let given = GIVEN.read().unwrap_or_else(|e| e.into_inner());
    given.iter().fold(line, |line, value| {
        if line.contains(value.as_str()) {
            line.replace(value, "[secret]")
        } else {
            line
        }
    })
}

/// Keeps `value` out of the logs from here on. One of a few characters is
/// left: it would blank ordinary text.
fn keep_out_of_logs(value: &str) {
    if value.len() < 6 {
        return;
    }
    let quoted = serde_json::to_string(value).unwrap_or_default();
    let quoted = quoted.trim_matches('"');
    let known = GIVEN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains(quoted);
    if !known && !quoted.is_empty() {
        GIVEN
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(quoted.to_owned());
    }
}

/// `transport` with its saved values and the variables its text names, or
/// the name of one that has no value.
fn filled(
    transport: &McpTransport,
    saved: &Values,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<McpTransport, String> {
    let mut out = transport.clone();
    let mut own = Values::new();
    for variable in out.variables_mut() {
        if variable.sensitive {
            variable.value = saved
                .get(&variable.name)
                .cloned()
                .ok_or_else(|| variable.name.clone())?;
            keep_out_of_logs(&variable.value);
        } else {
            let value = expanded(&variable.value, environment)?;
            // What a variable of this machine holds is as likely a secret.
            if value != variable.value {
                keep_out_of_logs(&value);
            }
            variable.value = value;
        }
        (variable.sensitive, variable.saved) = (false, false);
        own.insert(variable.name.clone(), variable.value.clone());
    }
    let lookup = |name: &str| own.get(name).cloned().or_else(|| environment(name));
    match &mut out {
        McpTransport::Stdio { command, args, .. } => {
            *command = expanded(command, &lookup)?;
            for arg in args {
                *arg = expanded(arg, &lookup)?;
            }
        }
        McpTransport::Http { url, .. } => *url = expanded(url, &lookup)?,
    }
    Ok(out)
}

/// `text` with each `${NAME}`, `${NAME:-default}` or `${env:NAME}` replaced,
/// or the name of one that is not set.
fn expanded(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let Some((inside, after)) = from[2..].split_once('}') else {
            rest = from;
            break;
        };
        let inside = inside.strip_prefix("env:").unwrap_or(inside);
        let (name, default) = match inside.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (inside, None),
        };
        if is_variable(name) {
            // As in a shell, a default also stands in for an empty value.
            let value = lookup(name).filter(|value| default.is_none() || !value.is_empty());
            match value.or_else(|| default.map(str::to_owned)) {
                Some(value) => out.push_str(&value),
                None => return Err(name.to_owned()),
            }
        } else {
            out.push_str(&from[..from.len() - after.len()]);
        }
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

fn is_variable(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::McpVariable;

    fn temp() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-tools-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn http(url: &str, value: &str, saved: bool) -> McpServerEntry {
        McpServerEntry {
            enabled: true,
            oauth_client_id: None,
            transport: Some(McpTransport::Http {
                url: url.into(),
                headers: vec![McpVariable {
                    name: "Authorization".into(),
                    value: value.into(),
                    sensitive: true,
                    saved,
                }],
            }),
        }
    }

    fn input(name: &str, previous: Option<&str>, server: McpServerEntry) -> McpServerSaveInput {
        McpServerSaveInput {
            project_id: None,
            name: name.into(),
            previous_name: previous.map(Into::into),
            server,
        }
    }

    #[test]
    fn a_secret_is_kept_apart_and_used_only_where_it_was_saved_for() {
        let dir = temp();
        let secret = "Bearer very-secret";
        let shown = save(
            &dir,
            input("docs", None, http("https://a.example/mcp", secret, false)),
        );
        let shown = serde_json::to_string(&shown.unwrap()).unwrap();
        assert!(!shown.contains("very-secret") && shown.contains("\"saved\":true"));
        let file = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!file.contains("very-secret"));

        // Renamed, and moved within its site: the value stays.
        let moved = http("https://a.example/v2", "", true);
        save(&dir, input("docs2", Some("docs"), moved)).unwrap();
        let tools = resolve(&dir, None, None, "t");
        assert_eq!(tools.servers[0].transport.variables()[0].value, secret);
        assert!(!format!("{tools:?}").contains("very-secret"));
        assert!(secrets(&dir, None, "docs").is_empty());

        let elsewhere = http("https://b.example/mcp", "", true);
        assert!(save(&dir, input("docs2", None, elsewhere)).is_err());
        assert_eq!(
            resolve(&dir, None, None, "t"),
            tools,
            "a refusal changes nothing"
        );

        remove(
            &dir,
            &McpServerRemoveInput {
                project_id: None,
                name: "docs2".into(),
            },
        )
        .unwrap();
        assert!(secrets(&dir, None, "docs2").is_empty());
        assert_eq!(resolve(&dir, None, None, "t"), ThreadTools::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_project_and_then_the_thread_switch_servers_and_skills() {
        let dir = temp();
        let stdio = |command: &str| McpServerEntry {
            enabled: true,
            oauth_client_id: None,
            transport: Some(McpTransport::Stdio {
                command: command.into(),
                args: vec!["--home=${DOMOVOI_TEST_UNSET:-/h}".into()],
                env: vec![],
            }),
        };
        save(&dir, input("one", None, stdio("one"))).unwrap();
        save(&dir, input("two", None, stdio("two"))).unwrap();
        let project: ProjectId = "p".into();
        for (name, server) in [
            (
                "one",
                McpServerEntry {
                    enabled: false,
                    oauth_client_id: None,
                    transport: None,
                },
            ),
            ("two", stdio("other")),
        ] {
            save(
                &dir,
                McpServerSaveInput {
                    project_id: Some(project.clone()),
                    ..input(name, None, server)
                },
            )
            .unwrap();
        }
        let skill = |project: Option<&ProjectId>, name: &str, enabled| SkillSwitchInput {
            project_id: project.cloned(),
            name: name.into(),
            enabled,
        };
        set_skill(&dir, skill(None, "Review", Some(false))).unwrap();
        set_skill(&dir, skill(None, "plan", Some(false))).unwrap();
        set_skill(&dir, skill(Some(&project), "review", Some(true))).unwrap();

        let commands = |tools: &ThreadTools| {
            tools
                .servers
                .iter()
                .map(|server| server.transport.summary())
                .collect::<Vec<_>>()
        };
        let everywhere = resolve(&dir, None, None, "t");
        assert_eq!(commands(&everywhere), ["one --home=/h", "two --home=/h"]);
        assert_eq!(everywhere.disabled_skills, ["Review", "plan"]);
        let here = resolve(&dir, Some(&project), None, "t");
        assert_eq!(commands(&here), ["other --home=/h"]);
        assert_eq!(here.disabled_skills, ["plan"]);
        let thread = ThreadToolOverrides {
            mcp_servers: [("one", true), ("two", false), ("unknown", true)]
                .map(|(name, on)| (name.to_owned(), on))
                .into(),
            skills: [("plan".to_owned(), true)].into(),
        };
        let own = resolve(&dir, Some(&project), Some(&thread), "t");
        assert_eq!(commands(&own), ["one --home=/h"]);
        assert!(own.disabled_skills.is_empty());
        assert_ne!(own.fingerprint, here.fingerprint);

        forget_project(&dir, &project);
        assert_eq!(commands(&resolve(&dir, Some(&project), None, "t")).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_server_without_a_value_it_names_is_left_out() {
        let dir = temp();
        let server = McpServerEntry {
            enabled: true,
            oauth_client_id: None,
            transport: Some(McpTransport::Stdio {
                command: "run".into(),
                args: vec![],
                env: vec![McpVariable {
                    name: "TOKEN".into(),
                    value: "${DOMOVOI_TEST_UNSET}".into(),
                    ..McpVariable::default()
                }],
            }),
        };
        save(&dir, input("needs", None, server)).unwrap();
        let tools = resolve(&dir, None, None, "t");
        assert!(tools.servers.is_empty());
        assert!(tools.problems[0].contains("DOMOVOI_TEST_UNSET"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_cannot_be_a_server_is_refused() {
        let dir = temp();
        for (name, url) in [
            ("domovoi", "https://a.example"),
            ("Docs", "https://a.example"),
            ("docs", "ftp://a.example"),
            ("docs", "https://me:pass@a.example"),
        ] {
            assert!(
                save(&dir, input(name, None, http(url, "x", false))).is_err(),
                "{name} {url}"
            );
        }
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        let kept = input("docs", None, http("https://a.example", "x", false));
        assert!(save(&dir, kept).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join(FILE)).unwrap(),
            "{ not json"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
