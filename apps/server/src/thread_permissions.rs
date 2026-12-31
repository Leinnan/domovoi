//! What a thread's "Allow for Thread" answers allowed, kept past the
//! provider session that asked (Domovoi's own: t3code keeps them only for
//! the session). A thread that runs every day (a scheduled task) is asked
//! once, not on every run.
//!
//! Claude's allow rules go to each new session of the thread as
//! `--allowedTools`; Antigravity's are matched here, since it offers no
//! lasting answer. Other providers keep their own grants.

#![expect(
    clippy::disallowed_types,
    reason = "Claude's permission updates, as its CLI sends and reads them"
)]

use crate::store::Store;
use rusqlite::params;
use serde_json::Value;

pub const CLAUDE: &str = "claudeAgent";
/// Commands allowed for a thread word for word, which Domovoi matches
/// itself: given to Claude as a rule, a command with a `*` in it would allow
/// more than the command that was shown.
pub const CLAUDE_COMMANDS: &str = "claudeAgent.command";

/// How one provider's rules are kept: which kinds of rule they are, and the
/// tool that runs its commands.
pub struct Rules {
    pub tools: &'static str,
    pub commands: &'static str,
    pub shell: &'static str,
}

pub const CLAUDE_RULES: Rules = Rules {
    tools: CLAUDE,
    commands: CLAUDE_COMMANDS,
    shell: "Bash",
};

/// Antigravity offers no lasting answer of its own, so Domovoi keeps all of
/// them and answers each request it makes for this once.
pub const ANTIGRAVITY_RULES: Rules = Rules {
    tools: "antigravity",
    commands: "antigravity.command",
    shell: "run_command",
};

impl Rules {
    /// The rule that allows `tool` with `input` again in its thread, and which
    /// kind of rule it is: the exact command for the shell, the tool itself
    /// for any other. `None` for a command with no text.
    pub fn rule_for(&self, tool: &str, input: &Value) -> Option<(&'static str, String)> {
        match input["command"].as_str().map(str::trim) {
            Some(command) if tool == self.shell && !command.is_empty() => {
                Some((self.commands, format!("{tool}({command})")))
            }
            _ if tool == self.shell || tool.is_empty() || tool.contains([',', '(']) => None,
            _ => Some((self.tools, tool.to_owned())),
        }
    }

    /// Whether one of `rules` (as [`Rules::rule_for`] makes them) allows
    /// `request` (Claude's `can_use_tool` shape): a bare `Tool` rule allows the
    /// tool, `Bash(cmd)` only that exact command. Other rules with content are
    /// Claude's to read.
    pub fn allows(&self, rules: &[String], request: &Value) -> bool {
        let Some(tool) = request["tool_name"].as_str().filter(|t| !t.is_empty()) else {
            return false;
        };
        let command = request["input"]["command"].as_str();
        rules.iter().any(|rule| match rule.split_once('(') {
            None => rule == tool,
            Some((name, content)) => {
                name == self.shell
                    && tool == self.shell
                    && content
                        .strip_suffix(')')
                        .is_some_and(|c| Some(c) == command)
            }
        })
    }

    /// Everything `thread_id`'s earlier answers allowed, tools and commands.
    pub fn kept(&self, thread_id: &str) -> Vec<String> {
        let Some(store) = store() else {
            return vec![];
        };
        let mut kept = rules(store, thread_id, self.tools);
        kept.extend(rules(store, thread_id, self.commands));
        kept
    }

    /// Allows requests like this one from now on: `granted` is what the
    /// session goes by, and a `lasting` rule is there for the thread's later
    /// sessions too.
    pub fn allow(
        &self,
        granted: &std::sync::Mutex<Vec<String>>,
        thread_id: &str,
        tool: &str,
        input: &Value,
        lasting: bool,
    ) {
        let Some((kind, rule)) = self.rule_for(tool, input) else {
            return;
        };
        if lasting && let Some(store) = store() {
            remember(store, thread_id, kind, std::slice::from_ref(&rule));
        }
        let mut granted = crate::util::locked(granted);
        if !granted.contains(&rule) {
            granted.push(rule);
        }
    }
}

/// Keeps `rules` for `thread_id`'s later sessions of `provider`.
pub fn remember(store: &Store, thread_id: &str, provider: &str, rules: &[String]) {
    if rules.is_empty() {
        return;
    }
    let now = crate::time_fmt::iso_now();
    let kept = store.db().with(|c| {
        for rule in rules {
            c.execute(
                "INSERT OR IGNORE INTO thread_permission_rules VALUES (?1, ?2, ?3, ?4)",
                params![thread_id, provider, rule, now],
            )?;
        }
        Ok(())
    });
    if let Err(e) = kept {
        tracing::warn!(%thread_id, "could not keep a thread's allowed tools: {e}");
    }
}

/// What `thread_id`'s earlier answers allowed `provider`, oldest first.
pub fn rules(store: &Store, thread_id: &str, provider: &str) -> Vec<String> {
    store
        .db()
        .read(|c| {
            let mut st = c.prepare("SELECT rule FROM thread_permission_rules WHERE thread_id = ?1 AND provider = ?2 ORDER BY added_at, rule")?;
            st.query_map(params![thread_id, provider], |r| r.get::<_, String>(0))?.collect()
        })
        .unwrap_or_default()
}

/// Forgets everything `thread_id`'s answers allowed; returns how many rules went.
pub fn forget(store: &Store, thread_id: &str) -> usize {
    store
        .db()
        .with(|c| {
            c.execute(
                "DELETE FROM thread_permission_rules WHERE thread_id = ?1",
                params![thread_id],
            )
        })
        .unwrap_or(0)
}

/// The store, once the server runs (a provider session reads and writes through it).
pub fn store() -> Option<&'static Store> {
    crate::state::STATE.get().map(|state| &state.store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use serde_json::json;

    #[test]
    fn allow_rules_are_kept_per_thread_and_provider_until_forgotten() {
        let rules = [
            "WebFetch(domain:allegro.pl)".to_owned(),
            "WebSearch".to_owned(),
        ];
        let store = Store::new(Db::open_in_memory().unwrap());
        remember(&store, "t1", CLAUDE, &rules);
        remember(&store, "t1", CLAUDE, &["WebSearch".to_owned()]);
        assert_eq!(
            super::rules(&store, "t1", CLAUDE),
            ["WebFetch(domain:allegro.pl)", "WebSearch"],
            "each once"
        );
        assert!(super::rules(&store, "t2", CLAUDE).is_empty());
        assert!(super::rules(&store, "t1", "codex").is_empty());
        assert_eq!(forget(&store, "t1"), 2);
        assert!(super::rules(&store, "t1", CLAUDE).is_empty());

        // What Domovoi derives itself when a request is allowed for the thread.
        assert_eq!(
            CLAUDE_RULES.rule_for("Bash", &json!({ "command": "rm -rf build/*" })),
            Some((CLAUDE_COMMANDS, "Bash(rm -rf build/*)".to_owned())),
            "a command is matched by Domovoi, word for word"
        );
        assert_eq!(
            CLAUDE_RULES.rule_for("mcp__github__get_issue", &json!({ "number": 7 })),
            Some((CLAUDE, "mcp__github__get_issue".to_owned()))
        );
        assert_eq!(CLAUDE_RULES.rule_for("Bash", &json!({})), None);
        let (_, rule) = CLAUDE_RULES
            .rule_for("Bash", &json!({ "command": "rm -rf build/*" }))
            .unwrap();
        assert!(CLAUDE_RULES.allows(
            &[rule.clone()],
            &json!({ "tool_name": "Bash", "input": { "command": "rm -rf build/*" } })
        ));
        assert!(
            !CLAUDE_RULES.allows(
                &[rule],
                &json!({ "tool_name": "Bash", "input": { "command": "rm -rf build/x" } })
            ),
            "not what a wildcard would match"
        );
    }

    #[test]
    fn a_kept_rule_allows_its_tool_or_its_exact_command() {
        let rules = [
            "Edit".to_owned(),
            "Bash(npm test)".to_owned(),
            "WebFetch(domain:allegro.pl)".to_owned(),
        ];
        let request = |tool: &str, input: Value| json!({ "subtype": "can_use_tool", "tool_name": tool, "input": input });
        assert!(CLAUDE_RULES.allows(&rules, &request("Edit", json!({ "file_path": "/a.swift" }))));
        assert!(
            !CLAUDE_RULES.allows(
                &rules,
                &request("Write", json!({ "file_path": "/a.swift" }))
            ),
            "another tool"
        );
        assert!(CLAUDE_RULES.allows(&rules, &request("Bash", json!({ "command": "npm test" }))));
        assert!(
            !CLAUDE_RULES.allows(
                &rules,
                &request("Bash", json!({ "command": "npm test && rm -rf /" }))
            ),
            "only that command"
        );
        assert!(
            !CLAUDE_RULES.allows(
                &rules,
                &request("WebFetch", json!({ "url": "https://allegro.pl" }))
            ),
            "left to Claude"
        );
        assert!(!CLAUDE_RULES.allows(&rules, &json!({ "subtype": "can_use_tool" })));
        assert!(!CLAUDE_RULES.allows(&[], &request("Edit", json!({}))));
    }

    #[test]
    fn antigravitys_rules_name_its_own_shell() {
        let ask =
            |command: &str| json!({ "tool_name": "run_command", "input": { "command": command } });
        let (kind, rule) = ANTIGRAVITY_RULES
            .rule_for("run_command", &json!({ "command": "just check" }))
            .unwrap();
        assert_eq!(kind, "antigravity.command");
        let rules = [rule];
        assert!(ANTIGRAVITY_RULES.allows(&rules, &ask("just check")));
        assert!(!ANTIGRAVITY_RULES.allows(&rules, &ask("just check && rm -rf /")));
        assert!(
            !CLAUDE_RULES.allows(&rules, &ask("just check")),
            "not Claude's shell"
        );
        assert_eq!(ANTIGRAVITY_RULES.rule_for("run_command", &json!({})), None);
        assert_eq!(
            ANTIGRAVITY_RULES.rule_for("mcp__github__get_issue", &json!({ "command": "x" })),
            Some(("antigravity", "mcp__github__get_issue".to_owned()))
        );
    }
}
