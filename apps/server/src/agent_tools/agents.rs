//! A thread's servers and skill switches in each agent's own shape.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "each agent's own configuration, as its CLI or protocol takes it"
)]

use super::{ResolvedServer, ThreadTools};
use domovoi_model::typed::{McpTransport, McpVariable};
use serde_json::{Map, Value, json};

/// Name and value pairs of a server's variables, as a JSON object.
fn object(variables: &[McpVariable]) -> Value {
    Value::Object(
        variables
            .iter()
            .map(|v| (v.name.clone(), Value::String(v.value.clone())))
            .collect(),
    )
}

/// Entries of Claude's `mcpServers` (and pi's, which takes the same).
fn entry(server: &ResolvedServer, http_type: bool) -> Value {
    match &server.transport {
        McpTransport::Stdio { command, args, env } => {
            json!({ "command": command, "args": args, "env": object(env) })
        }
        McpTransport::Http { url, headers } if http_type => {
            json!({ "type": "http", "url": url, "headers": object(headers) })
        }
        McpTransport::Http { url, headers } => json!({ "url": url, "headers": object(headers) }),
    }
}

/// Claude's settings that hide the skills switched off.
pub fn claude_settings(tools: &ThreadTools) -> Option<Value> {
    if tools.disabled_skills.is_empty() {
        return None;
    }
    let off: Map<String, Value> = tools
        .disabled_skills
        .iter()
        .map(|name| (name.clone(), json!("off")))
        .collect();
    Some(json!({ "skillOverrides": off }))
}

/// Adds the servers and skill switches to a Codex thread's `config`.
pub fn codex(tools: &ThreadTools, config: &mut Value) {
    if !config.is_object() && !(tools.servers.is_empty() && tools.disabled_skills.is_empty()) {
        *config = json!({});
    }
    for server in &tools.servers {
        config[format!("mcp_servers.{}", server.name)] = match &server.transport {
            McpTransport::Stdio { command, args, env } => {
                json!({ "command": command, "args": args, "env": object(env) })
            }
            McpTransport::Http { url, headers } => {
                json!({ "url": url, "http_headers": object(headers) })
            }
        };
    }
    if !tools.disabled_skills.is_empty() {
        // Codex reads these rules beside the user's own `config.toml`.
        let off: Vec<Value> = tools
            .disabled_skills
            .iter()
            .map(|name| json!({ "name": name, "enabled": false }))
            .collect();
        config["skills"] = json!({ "config": off });
    }
}

/// ACP `mcpServers` entries, and what this agent cannot be given.
pub fn acp(tools: &ThreadTools, http: bool) -> (Vec<Value>, Vec<String>) {
    let pairs = |variables: &[McpVariable]| -> Vec<Value> {
        variables
            .iter()
            .map(|v| json!({ "name": v.name, "value": v.value }))
            .collect()
    };
    let (mut servers, mut problems) = (vec![], vec![]);
    for server in &tools.servers {
        match &server.transport {
            McpTransport::Stdio { command, args, env } => servers.push(
                json!({ "name": server.name, "command": command, "args": args, "env": pairs(env) }),
            ),
            McpTransport::Http { url, headers } if http => servers.push(
                json!({ "type": "http", "name": server.name, "url": url, "headers": pairs(headers) }),
            ),
            McpTransport::Http { .. } => problems.push(format!(
                "The MCP server {} was left out: this agent cannot use a server at a URL.",
                server.name
            )),
        }
    }
    (servers, problems)
}

/// One server as OpenCode registers it, with the name it gets there:
/// `dv`, four digits that change with its configuration, and its own name,
/// short enough that its tools' names stay within OpenCode's limit.
pub fn opencode(server: &ResolvedServer) -> (String, Value) {
    let config = match &server.transport {
        McpTransport::Stdio { command, args, env } => {
            let command: Vec<&String> = std::iter::once(command).chain(args).collect();
            json!({ "type": "local", "command": command, "environment": object(env) })
        }
        McpTransport::Http { url, headers } => {
            json!({ "type": "remote", "url": url, "headers": object(headers), "oauth": false })
        }
    };
    let digest = crate::util::sha256_hex(format!("{}\n{config}", server.name).as_bytes());
    let short: String = server.name.chars().take(24).collect();
    (format!("dv{}-{short}", &digest[..4]), config)
}

/// Every name [`opencode`] can give, as an OpenCode rule's action.
pub const OPENCODE_SERVERS: &str = "dv????-*";

/// What the bundled pi extension reads ([`crate::pi_rpc::environment`]),
/// and what pi cannot be given. Pi reads `${..}` in a value as a variable
/// and a leading `!` as a command, and has no way to write either plainly.
pub fn pi(tools: &ThreadTools) -> (Option<String>, Vec<String>) {
    let (mut servers, mut problems) = (Map::new(), vec![]);
    for server in &tools.servers {
        if server
            .transport
            .variables()
            .iter()
            .any(|v| v.value.contains("${") || v.value.starts_with('!'))
        {
            problems.push(format!(
                "The MCP server {} was left out: pi would change one of its values.",
                server.name
            ));
            continue;
        }
        servers.insert(server.name.clone(), entry(server, false));
    }
    if servers.is_empty() && tools.disabled_skills.is_empty() {
        return (None, problems);
    }
    let all = json!({ "servers": servers, "disabledSkills": tools.disabled_skills });
    (Some(all.to_string()), problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, value: &str) -> McpVariable {
        McpVariable {
            name: name.into(),
            value: value.into(),
            ..McpVariable::default()
        }
    }

    fn both() -> ThreadTools {
        ThreadTools {
            servers: vec![
                ResolvedServer {
                    name: "files".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "files".into()],
                        env: vec![variable("KEY", "k")],
                    },
                },
                ResolvedServer {
                    name: "web".into(),
                    transport: McpTransport::Http {
                        url: "https://x.test/mcp".into(),
                        headers: vec![variable("Authorization", "Bearer t")],
                    },
                },
            ],
            disabled_skills: vec!["deploy".into()],
            ..ThreadTools::default()
        }
    }

    #[test]
    fn each_agent_gets_both_kinds_of_server_in_its_own_shape() {
        let tools = both();
        assert_eq!(
            claude_settings(&tools),
            Some(json!({ "skillOverrides": { "deploy": "off" } }))
        );

        let mut config = json!({ "mcp_servers.domovoi": {} });
        codex(&tools, &mut config);
        assert_eq!(
            config,
            json!({
                "mcp_servers.domovoi": {},
                "mcp_servers.files": { "command": "npx", "args": ["-y", "files"], "env": { "KEY": "k" } },
                "mcp_servers.web": { "url": "https://x.test/mcp", "http_headers": { "Authorization": "Bearer t" } },
                "skills": { "config": [{ "name": "deploy", "enabled": false }] },
            })
        );
        let mut nothing = Value::Null;
        codex(&ThreadTools::default(), &mut nothing);
        assert_eq!(nothing, Value::Null);

        let (servers, problems) = acp(&tools, true);
        assert_eq!(
            servers,
            [
                json!({ "name": "files", "command": "npx", "args": ["-y", "files"], "env": [{ "name": "KEY", "value": "k" }] }),
                json!({ "type": "http", "name": "web", "url": "https://x.test/mcp", "headers": [{ "name": "Authorization", "value": "Bearer t" }] }),
            ]
        );
        assert!(problems.is_empty());
        let (servers, problems) = acp(&tools, false);
        assert_eq!((servers.len(), problems.len()), (1, 1));

        let (name, config) = opencode(&tools.servers[0]);
        assert!(name.starts_with("dv") && name.ends_with("-files"), "{name}");
        assert_eq!(
            config,
            json!({ "type": "local", "command": ["npx", "-y", "files"], "environment": { "KEY": "k" } })
        );

        let pi: Value = serde_json::from_str(&pi(&tools).0.unwrap()).unwrap();
        assert_eq!(pi["disabledSkills"], json!(["deploy"]));
        assert_eq!(pi["servers"]["web"]["url"], "https://x.test/mcp");
    }

    #[test]
    fn pi_is_not_given_a_value_it_would_read_otherwise() {
        let mut tools = both();
        tools.servers[0].transport.variables_mut()[0].value = "!rm".into();
        tools.servers[1].transport.variables_mut()[0].value = "a${B}".into();
        let (sent, problems) = pi(&tools);
        assert_eq!(problems.len(), 2);
        assert!(!sent.unwrap().contains("rm"));
    }
}
