//! The MCP servers the agents load from their own config files, as Domovoi
//! would save them. The files are only read. A value written in one stays
//! there: the person enters it again, since a copy would be a second place
//! it has to be kept safe and changed in. Plain references to environment
//! variables come along.

#![expect(
    clippy::disallowed_types,
    reason = "the agents' own config files, of which each names a few keys"
)]

use domovoi_model::typed::{
    AgentMcpServer, AgentMcpServerSource, AgentMcpServers, MCP_SERVER_NAME_MAX, McpTransport,
    McpVariable, mcp_server_name_refusal,
};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

type Object = Map<String, Value>;

/// One server as one file states it.
struct Found {
    name: String,
    transport: Result<McpTransport, String>,
    dropped: Vec<String>,
    disabled: bool,
    project: Option<String>,
}

type Parse = fn(&str) -> Option<Vec<Found>>;

fn files(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<(&'static str, PathBuf, Parse)> {
    let dir = |variable: &str, fallback: &str| {
        env(variable)
            .filter(|dir| !dir.trim().is_empty())
            .map_or_else(|| home.join(fallback), PathBuf::from)
    };
    let opencode = dir("XDG_CONFIG_HOME", ".config").join("opencode");
    vec![
        (
            "Claude",
            dir("CLAUDE_CONFIG_DIR", "").join(".claude.json"),
            claude,
        ),
        (
            "Codex",
            dir("CODEX_HOME", ".codex").join("config.toml"),
            codex,
        ),
        ("OpenCode", opencode.join("opencode.json"), open_code),
        ("OpenCode", opencode.join("opencode.jsonc"), open_code),
        (
            "Antigravity",
            home.join(".gemini")
                .join("antigravity")
                .join("mcp_config.json"),
            antigravity,
        ),
    ]
}

/// Every server the agents' files name; one that several name alike is
/// listed once. `taken` are the names already in use.
pub fn list(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    taken: &[String],
) -> AgentMcpServers {
    let tilde = |path: &str| match Path::new(path).strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() => {
            Path::new("~").join(rest).to_string_lossy().into_owned()
        }
        _ => path.to_owned(),
    };
    let mut servers: Vec<(String, AgentMcpServer)> = vec![];
    for (agent, path, parse) in files(home, env) {
        // A file the agent could not read either names nothing.
        let Some(found) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| parse(&text))
        else {
            continue;
        };
        for server in found {
            let source = AgentMcpServerSource {
                agent: agent.to_owned(),
                file: tilde(&path.to_string_lossy()),
                project: server.project.as_deref().map(tilde),
                disabled: server.disabled,
            };
            let (transport, unsupported) = match server.transport {
                Ok(transport) => (Some(transport), None),
                Err(why) => (None, Some(why)),
            };
            let same = servers.iter_mut().find(|(name, known)| {
                *name == server.name
                    && known.transport == transport
                    && known.unsupported == unsupported
            });
            if let Some((_, known)) = same {
                known.sources.push(source);
                for setting in server.dropped {
                    if !known.dropped.contains(&setting) {
                        known.dropped.push(setting);
                    }
                }
                continue;
            }
            let name = free_name(&server.name, |name| {
                taken.iter().any(|taken| taken == name)
                    || servers.iter().any(|(_, known)| known.name == name)
            });
            servers.push((
                server.name,
                AgentMcpServer {
                    name,
                    transport,
                    unsupported,
                    dropped: server.dropped,
                    sources: vec![source],
                },
            ));
        }
    }
    AgentMcpServers {
        servers: servers.into_iter().map(|(_, server)| server).collect(),
    }
}

/// A name Domovoi takes for a server an agent calls `name`.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
            base.push(c);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let base: String = base
        .trim_start_matches(|c: char| !c.is_ascii_lowercase())
        .chars()
        .take(MCP_SERVER_NAME_MAX - 4)
        .collect();
    let base = match base.trim_end_matches('-') {
        "" => "server",
        base => base,
    };
    let fits = |name: &str| mcp_server_name_refusal(name).is_none() && !taken(name);
    std::iter::once(base.to_owned())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|name| fits(name))
        .unwrap_or_default()
}

/// Whether `value` is only a reference, alone or after an auth scheme. A
/// default (`${TOKEN:-sk-…}`) or other text can hold the secret itself.
fn reference(value: &str) -> bool {
    let name = ["Bearer ", "Basic ", "Token "]
        .iter()
        .find_map(|scheme| value.strip_prefix(scheme))
        .unwrap_or(value)
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'));
    name.is_some_and(|name| super::is_variable(name.strip_prefix("env:").unwrap_or(name)))
}

fn variable(name: &str, value: &str) -> McpVariable {
    let reference = reference(value);
    McpVariable {
        name: name.to_owned(),
        value: if reference {
            value.to_owned()
        } else {
            String::new()
        },
        sensitive: !reference,
        saved: false,
    }
}

fn variables(record: Option<&Value>) -> Vec<McpVariable> {
    record
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some(variable(name, value.as_str()?)))
        .collect()
}

/// Whether an option or a query parameter of this name holds a secret.
fn names_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace(['-', '_'], "");
    ["key", "token", "secret", "password", "auth"]
        .iter()
        .any(|part| name.ends_with(part))
}

/// The server a command line starts. The value of an option such as
/// `--api-key` becomes a variable of the server, for the person to enter.
fn stdio(command: &str, args: Option<&Value>, mut env: Vec<McpVariable>) -> McpTransport {
    let mut out: Vec<String> = vec![];
    let mut hide = |option: &str, value: &str| {
        if value.contains("${") && !value.contains(":-") {
            return value.to_owned();
        }
        let name = option
            .trim_start_matches('-')
            .replace('-', "_")
            .to_uppercase();
        if !env.iter().any(|known| known.name == name) {
            env.push(variable(&name, ""));
        }
        format!("${{{name}}}")
    };
    let mut option: Option<String> = None;
    for arg in args
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let secret = |name: &str| {
            let name = name.trim_start_matches('-');
            names_secret(name) && super::is_variable(&name.replace('-', "_"))
        };
        match (option.take(), arg.split_once('=')) {
            (Some(option), _) if !arg.starts_with('-') => out.push(hide(&option, arg)),
            (_, Some((name, value))) if arg.starts_with('-') && secret(name) => {
                let value = hide(name, value);
                out.push(format!("{name}={value}"));
            }
            _ => {
                option = (arg.starts_with('-') && secret(arg)).then(|| arg.to_owned());
                out.push(arg.to_owned());
            }
        }
    }
    McpTransport::Stdio {
        command: command.to_owned(),
        args: out,
        env,
    }
}

/// The server at an address, without the credentials written in it.
fn http(address: &str, headers: Vec<McpVariable>, dropped: &mut Vec<String>) -> McpTransport {
    let mut url = address.to_owned();
    if let Ok(mut parsed) = url::Url::parse(address) {
        let mut cut = false;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            dropped.push("the name and password in its address".into());
            cut = true;
        }
        let (secret, kept): (Vec<_>, Vec<_>) = parsed
            .query_pairs()
            .into_owned()
            .partition(|(name, value)| names_secret(name) && !reference(value));
        if !secret.is_empty() {
            dropped.extend(
                secret
                    .iter()
                    .map(|(name, _)| format!("{name} in its address")),
            );
            parsed.set_query(None);
            if !kept.is_empty() {
                parsed.query_pairs_mut().extend_pairs(kept);
            }
            cut = true;
        }
        if cut {
            url = parsed.into();
        }
    }
    McpTransport::Http { url, headers }
}

fn beyond(entry: &Object, known: &[&str]) -> Vec<String> {
    entry
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .cloned()
        .collect()
}

fn text<'a>(entry: &'a Object, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

fn is(entry: &Object, key: &str, value: bool) -> bool {
    entry.get(key).and_then(Value::as_bool) == Some(value)
}

/// Claude's `.claude.json`: the user's servers, then each project's own.
fn claude(file: &str) -> Option<Vec<Found>> {
    const KNOWN: [&str; 6] = ["type", "command", "args", "env", "url", "headers"];
    let file: Object = serde_json::from_str(file).ok()?;
    let servers = |held: Option<&Value>, project: Option<&String>| -> Vec<Found> {
        held.and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, entry)| {
                let entry = entry.as_object()?;
                let mut dropped = beyond(entry, &KNOWN);
                let transport = if let Some(command) = text(entry, "command") {
                    Ok(stdio(
                        command,
                        entry.get("args"),
                        variables(entry.get("env")),
                    ))
                } else if text(entry, "type") == Some("sse") {
                    Err("It speaks SSE, which Domovoi does not.".to_owned())
                } else {
                    let headers = variables(entry.get("headers"));
                    Ok(http(text(entry, "url")?, headers, &mut dropped))
                };
                Some(Found {
                    name: name.clone(),
                    transport,
                    dropped,
                    disabled: false,
                    project: project.cloned(),
                })
            })
            .collect()
    };
    let mut out = servers(file.get("mcpServers"), None);
    for (folder, project) in file
        .get("projects")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        out.extend(servers(project.get("mcpServers"), Some(folder)));
    }
    Some(out)
}

/// Codex's `[mcp_servers.<name>]` tables.
fn codex(file: &str) -> Option<Vec<Found>> {
    const KNOWN: [&str; 9] = [
        "command",
        "args",
        "env",
        "env_vars",
        "url",
        "bearer_token_env_var",
        "http_headers",
        "env_http_headers",
        "enabled",
    ];
    let file: Object = toml::from_str(file).ok()?;
    let servers = file.get("mcp_servers").and_then(Value::as_object);
    let from_environment = |name: &str, value: String| McpVariable {
        name: name.to_owned(),
        value,
        ..McpVariable::default()
    };
    let found = servers.into_iter().flatten().filter_map(|(name, entry)| {
        let entry = entry.as_object()?;
        let mut dropped = beyond(entry, &KNOWN);
        let transport = if let Some(command) = text(entry, "command") {
            let mut env = variables(entry.get("env"));
            let passed = entry.get("env_vars").and_then(Value::as_array);
            for name in passed.into_iter().flatten().filter_map(Value::as_str) {
                // Codex skips one that is not set; so does an empty default.
                if !env.iter().any(|known| known.name == name) {
                    env.push(from_environment(name, format!("${{{name}:-}}")));
                }
            }
            stdio(command, entry.get("args"), env)
        } else {
            let address = text(entry, "url")?;
            let mut headers = variables(entry.get("http_headers"));
            let mut add = |name: &str, value: String| {
                let there = |known: &McpVariable| known.name.eq_ignore_ascii_case(name);
                if !headers.iter().any(there) {
                    headers.push(from_environment(name, value));
                }
            };
            if let Some(token) = text(entry, "bearer_token_env_var") {
                add("Authorization", format!("Bearer ${{{token}}}"));
            }
            let named = entry.get("env_http_headers").and_then(Value::as_object);
            for (header, variable) in named.into_iter().flatten() {
                if let Some(variable) = variable.as_str() {
                    add(header, format!("${{{variable}:-}}"));
                }
            }
            http(address, headers, &mut dropped)
        };
        Some(Found {
            name: name.clone(),
            transport: Ok(transport),
            dropped,
            disabled: is(entry, "enabled", false),
            project: None,
        })
    });
    Some(found.collect())
}

/// OpenCode's `mcp` record, in JSON with comments.
fn open_code(file: &str) -> Option<Vec<Found>> {
    const KNOWN: [&str; 6] = [
        "type",
        "command",
        "environment",
        "enabled",
        "url",
        "headers",
    ];
    // OpenCode writes a variable of the environment as `{env:NAME}`.
    let file = plain_json(file).replace("{env:", "${env:");
    let file: Object = serde_json::from_str(&file).ok()?;
    let servers = file.get("mcp").and_then(Value::as_object);
    let found = servers.into_iter().flatten().filter_map(|(name, entry)| {
        let entry = entry.as_object()?;
        let mut dropped = beyond(entry, &KNOWN);
        let transport = if let Some(line) = entry.get("command").and_then(Value::as_array) {
            let (command, args) = line.split_first()?;
            let args = Value::Array(args.to_vec());
            let env = variables(entry.get("environment"));
            stdio(command.as_str()?, Some(&args), env)
        } else {
            let headers = variables(entry.get("headers"));
            http(text(entry, "url")?, headers, &mut dropped)
        };
        Some(Found {
            name: name.clone(),
            transport: Ok(transport),
            dropped,
            disabled: is(entry, "enabled", false),
            project: None,
        })
    });
    Some(found.collect())
}

/// Antigravity's `mcp_config.json`.
fn antigravity(file: &str) -> Option<Vec<Found>> {
    const KNOWN: [&str; 6] = ["command", "args", "env", "url", "serverUrl", "headers"];
    if file.trim().is_empty() {
        return Some(vec![]);
    }
    let file: Object = serde_json::from_str(file).ok()?;
    let servers = file.get("mcpServers").and_then(Value::as_object)?;
    let found = servers.iter().filter_map(|(name, entry)| {
        let entry = entry.as_object()?;
        let mut dropped = beyond(entry, &KNOWN);
        let transport = if let Some(command) = text(entry, "command") {
            Ok(stdio(
                command,
                entry.get("args"),
                variables(entry.get("env")),
            ))
        } else {
            let url = text(entry, "url").or_else(|| text(entry, "serverUrl"))?;
            Ok(http(url, variables(entry.get("headers")), &mut dropped))
        };
        Some(Found {
            name: name.clone(),
            transport,
            dropped,
            disabled: is(entry, "disabled", true),
            project: None,
        })
    });
    Some(found.collect())
}

/// JSON without the comments and trailing commas its writers allow.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => while chars.next_if(|c| *c != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            ('}' | ']', _) => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            _ => {
                quoted = c == '"';
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_servers_are_offered_without_what_is_secret_in_them() {
        let home = std::env::temp_dir().join(format!("domovoi-import-{}", crate::util::new_uuid()));
        let write = |file: &str, text: &str| {
            let path = home.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            ".claude.json",
            r#"{ "mcpServers": {
                "My Docs": { "type": "http", "url": "https://u:sk-1@docs.example/mcp?api_key=sk-2&v=1",
                    "headers": { "Authorization": "Bearer ${DOCS}", "X-Key": "sk-3" }, "timeout": 5 },
                "old": { "type": "sse", "url": "https://old.example" },
                "run": { "command": "npx", "args": ["-y", "run", "--api-key", "sk-4", "--token=sk-5"], "env": { "A": "sk-6" } } },
              "projects": { "/w/site": { "mcpServers": { "run": { "command": "other" } } } } }"#,
        );
        write(
            ".codex/config.toml",
            "[mcp_servers.run]\ncommand = \"npx\"\nargs = [\"-y\", \"run\", \"--api-key\", \"sk-4\", \"--token=sk-5\"]\nenabled = false\n[mcp_servers.run.env]\nA = \"sk-7\"\n[mcp_servers.web]\nurl = \"https://web.example\"\nbearer_token_env_var = \"WEB\"\n",
        );
        write(
            ".config/opencode/opencode.jsonc",
            "{ // mine\n \"mcp\": { \"local\": { \"type\": \"local\", \"command\": [\"serve\", \"// no comment\"], \"environment\": { \"K\": \"{env:KEY}\" }, }, }, /* end */ }",
        );
        let listed = list(&home, &|_| None, &["web".into()]);
        let said = serde_json::to_string(&listed).unwrap();
        assert!(!said.contains("sk-"), "{said}");
        let by_name = |name: &str| {
            listed
                .servers
                .iter()
                .find(|server| server.name == name)
                .unwrap_or_else(|| panic!("no {name} in {said}"))
        };
        let docs = by_name("my-docs");
        assert_eq!(
            docs.transport.as_ref().unwrap().summary(),
            "https://docs.example/mcp?v=1"
        );
        let headers = docs.transport.as_ref().unwrap().variables();
        assert_eq!(headers[0].value, "Bearer ${DOCS}");
        assert!(headers[1].sensitive && headers[1].value.is_empty());
        assert!(docs.dropped.contains(&"timeout".to_owned()));
        assert!(by_name("old").unsupported.is_some());
        let run = by_name("run");
        assert_eq!(run.sources.len(), 2, "the same in Claude and Codex");
        assert!(run.sources[1].disabled);
        assert_eq!(
            run.transport.as_ref().unwrap().summary(),
            "npx -y run --api-key ${API_KEY} --token=${TOKEN}"
        );
        assert_eq!(
            by_name("run-2").sources[0].project.as_deref(),
            Some("/w/site")
        );
        let web = by_name("web-2").transport.as_ref().unwrap();
        assert_eq!(web.variables()[0].value, "Bearer ${WEB}");
        let local = by_name("local").transport.as_ref().unwrap();
        assert_eq!(local.summary(), "serve // no comment");
        assert_eq!(local.variables()[0].value, "${env:KEY}");
        let _ = std::fs::remove_dir_all(home);
    }
}
