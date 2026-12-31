//! Claude Code as Domovoi runs it: through `claude-agent-acp`, the ACP
//! adapter over Anthropic's Agent SDK, which starts the `claude` it ships
//! with. Claude Code makes every request and holds every credential: Domovoi
//! reads no credential file or keychain entry, calls Anthropic for nothing,
//! and learns who is signed in by asking the adapter ([`account`]).
//!
//! This module holds what is Claude's own; the turns run in
//! [`crate::adapters::acp`].
//!
//! - **The runtime** ([`install`]): one pinned release of the adapter,
//!   installed by Domovoi and checked against the checksum this build records.
//! - **The launch** ([`launch`]): the adapter, the instance's environment over
//!   the server's, and nothing of a parent Claude Code session.
//! - **Who pays** ([`guarded`]): unless settings allow it
//!   (`claudeSubscriptionUse`), no request is made on a claude.ai
//!   subscription. A guarded adapter runs with `--hide-claude-auth` and
//!   decides that itself, session by session and prompt by prompt; Domovoi
//!   only keeps a subscription's token out of its environment, which the
//!   adapter would otherwise take as given on purpose. Work nobody is there
//!   for (scheduled tasks, wake-ups, retries) is attended by no one, and runs
//!   on a subscription only under `always`.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the adapter's ACP messages, read and written as it sends them"
)]

pub mod account;
pub mod background;
pub mod forms;
pub mod install;
pub mod mcp_sign_in;
pub mod models;
pub mod sign_in;
pub mod terminal;
pub mod writers;

use domovoi_model::typed::SubscriptionUse;
use serde_json::{Value, json};

/// Variables a Claude Code session sets for what it starts. A Domovoi server
/// started from inside one (a terminal of Claude Code's, an agent's shell)
/// inherits them, and a `claude` given them takes itself for a child of that
/// session: it reports the parent's entrypoint and session, and can fail to
/// find its own sign-in. No Claude process Domovoi starts sees them.
pub const REMOVED_ENV: [&str; 12] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_AGENT_SDK_VERSION",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
];

/// How the adapter names the point before a message of the user's
/// (`cursor_update`): a turn keeps the one before its own message, and a
/// conversation is cut there by copying the session up to it (`session/fork`).
pub const CURSOR: &str = "before:";

/// Whether a turn's kept reference is such a cursor (a turn from
/// before Domovoi used the adapter kept an assistant message's id instead).
pub fn is_cursor(reference: &str) -> bool {
    reference.starts_with(CURSOR)
}

/// Names Claude Code's own folder ([`config_dir`]).
const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
/// A claude.ai subscription's token (`claude setup-token`).
const SUBSCRIPTION_TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";
/// What names the account that pays. One an instance sets is the only one
/// its Claude sees: an inherited other would otherwise win or lose by Claude
/// Code's own order, and bill an account nobody chose here.
const CREDENTIALS: [&str; 3] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    SUBSCRIPTION_TOKEN,
];

/// How long a Claude process gets to end by itself once its input closes: it
/// may be renewing its sign-in, which a kill would lose.
pub const CLOSE_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Takes [`REMOVED_ENV`] out of what `cmd`'s process inherits.
pub fn scrub(cmd: &mut tokio::process::Command) {
    for name in REMOVED_ENV {
        cmd.env_remove(name);
    }
}

/// Whether instance `id` runs Claude through the adapter: Claude's own
/// instances, and any ACP registry instance of the adapter
/// (`agentId: "claude-acp"`), which is held to the same launch.
pub fn runs(id: &str) -> bool {
    match crate::providers::instance(id) {
        Some(c) if c.driver.as_str() == "acpRegistry" => c
            .config
            .is_some_and(|c| c["source"] != "local" && c["agentId"] == "claude-acp"),
        Some(c) => c.driver.as_str() == crate::providers::CLAUDE,
        None => id == crate::providers::CLAUDE,
    }
}

static SUBSCRIPTION_USE: std::sync::RwLock<Option<SubscriptionUse>> = std::sync::RwLock::new(None);

/// Remembers `claudeSubscriptionUse` of settings as loaded or saved.
pub fn remember_settings(settings: &domovoi_model::typed::ServerSettings) {
    background::remember_settings(settings);
    let changed = {
        let mut kept = SUBSCRIPTION_USE.write().unwrap_or_else(|e| e.into_inner());
        let changed = *kept != settings.claude_subscription_use;
        *kept = settings.claude_subscription_use.clone();
        changed
    };
    if changed {
        // The provider list says who may pay.
        account::forget_all();
    }
}

/// The folder an instance's Claude Code keeps its account in, with its
/// settings, skills and sessions: the instance's `CLAUDE_CONFIG_DIR`, else
/// the one every Claude Code here has. Two instances with one folder are one account.
pub fn config_dir(id: &str) -> std::path::PathBuf {
    crate::providers::instance(id)
        .and_then(|c| instance_config_dir(&c))
        .or_else(|| {
            std::env::var_os(CONFIG_DIR)
                .filter(|dir| !dir.is_empty())
                .map(Into::into)
        })
        .unwrap_or_else(|| crate::util::home_dir().join(".claude"))
}

/// The `CLAUDE_CONFIG_DIR` in an instance's environment.
pub fn instance_config_dir(
    instance: &domovoi_model::typed::ProviderInstanceConfig,
) -> Option<std::path::PathBuf> {
    instance
        .environment
        .iter()
        .flatten()
        .filter(|variable| variable.name == CONFIG_DIR)
        .filter_map(|variable| variable.value.as_deref())
        .map(str::trim)
        .rfind(|dir| !dir.is_empty())
        .map(home_expanded)
}

/// `~` as a shell reads it: Claude Code would take it for a folder's name.
fn home_expanded(dir: &str) -> std::path::PathBuf {
    match dir.strip_prefix('~') {
        Some("") => crate::util::home_dir(),
        Some(rest) if rest.starts_with(['/', '\\']) => crate::util::home_dir().join(&rest[1..]),
        _ => dir.into(),
    }
}

/// Every instance that is Claude Code's own: the built-in one, then those settings add.
pub fn instances() -> Vec<String> {
    let added = crate::providers::instances_of(crate::providers::CLAUDE)
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| id != crate::providers::CLAUDE);
    std::iter::once(crate::providers::CLAUDE.to_owned())
        .chain(added)
        .collect()
}

/// `claudeSubscriptionUse` as chosen; none while nobody has.
pub fn chosen_subscription_use() -> Option<SubscriptionUse> {
    SUBSCRIPTION_USE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// `claudeSubscriptionUse`: nothing is paid by a subscription until it is chosen.
pub fn subscription_use() -> SubscriptionUse {
    chosen_subscription_use().unwrap_or(SubscriptionUse::Never)
}

/// Whether work of this kind (`attended`: a person sent it) runs guarded:
/// refused on a claude.ai subscription.
pub fn guarded(attended: bool) -> bool {
    !subscription_use().allows(attended)
}

/// What an adapter process is started with.
#[derive(Clone, PartialEq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    /// Set for the process, over what it inherits.
    pub env: Vec<(String, String)>,
    /// Inherited variables it must not see.
    pub remove_env: Vec<String>,
    /// A subscription token was set and is withheld (a guarded launch).
    pub token_withheld: bool,
    /// Claude may not set itself to work later ([`Launch::without_schedules`]).
    pub unscheduled: bool,
}

/// Claude Code's switch for the work it schedules itself: `/loop`, cron jobs,
/// wake-ups. Set, it offers none and starts none it had.
const NO_SCHEDULES: &str = "CLAUDE_CODE_DISABLE_CRON";
/// The tools it schedules with, which are taken from it as well.
pub const SCHEDULING_TOOLS: [&str; 2] = ["CronCreate", "ScheduleWakeup"];

impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A DeepSeek launch carries its API key in the environment. Debug
        // output goes to logs and test failures, so print variable names only.
        f.debug_struct("Launch")
            .field("program", &self.program)
            .field("args", &self.args)
            .field(
                "env_names",
                &self.env.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            )
            .field("remove_env", &self.remove_env)
            .field("token_withheld", &self.token_withheld)
            .field("unscheduled", &self.unscheduled)
            .finish()
    }
}

impl Launch {
    /// The launch for a Claude that must not schedule work for itself:
    /// nobody attends that, and the account pays only for attended work.
    fn without_schedules(mut self) -> Self {
        self.env.retain(|(name, _)| name != NO_SCHEDULES);
        self.env.push((NO_SCHEDULES.into(), "1".into()));
        self.unscheduled = true;
        self
    }

    /// Whether a process started with this can do the work `wanted` is for:
    /// it is the same launch, but for a schedule it may not make where
    /// `wanted` could.
    pub fn covers(&self, wanted: &Self) -> bool {
        self == wanted || (self.unscheduled && *self == wanted.clone().without_schedules())
    }

    pub fn options(&self) -> crate::jsonrpc::SpawnOptions {
        crate::jsonrpc::SpawnOptions {
            env: self.env.clone(),
            remove_env: self.remove_env.clone(),
            jsonrpc2: true,
            ..Default::default()
        }
    }

    /// The same process as a plain command: `claude` itself with `args`
    /// (the adapter's `--cli`), for what Claude Code does without ACP.
    pub fn cli(&self, args: &[&str]) -> tokio::process::Command {
        let mut cmd = crate::process::command(&self.program);
        for name in &self.remove_env {
            cmd.env_remove(name);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd.arg("--cli").args(args);
        cmd
    }
}

/// The launch of instance `id`'s adapter on an explicit model backend.
pub fn launch_for(
    backend: &domovoi_model::typed::ModelBackendRef,
    id: &str,
    guarded: bool,
    artifacts: bool,
) -> Result<Launch, String> {
    let program = install::executable()?.to_string_lossy().into_owned();
    let environment = crate::providers::instance(id)
        .and_then(|c| c.environment)
        .unwrap_or_default();
    let direct_api = crate::model_services::claude::is_direct_api(backend);
    if !crate::model_services::claude::is_supported(backend) {
        return Err(format!(
            "This work uses the unsupported Claude Code model backend {} (definition {}).",
            backend.id, backend.definition_version
        ));
    }
    let mut launch = launch_with(
        program,
        &environment,
        |name| std::env::var(name).ok().filter(|v| !v.is_empty()),
        guarded && !direct_api,
        artifacts && !direct_api,
    )?;
    if crate::model_services::claude::apply_to_launch(
        backend,
        &mut launch.env,
        &mut launch.remove_env,
    )? {
        // A direct API bills its own key: the claude.ai subscription guard
        // does not apply and carrying its flag would misdescribe the launch.
        launch.args.clear();
        launch.token_withheld = false;
    } else if !guarded && self::guarded(false) && !account::known_to_pay(id) {
        // Only what a person sends may run on this account. (A guarded
        // launch refuses the subscription by itself.)
        launch = launch.without_schedules();
    }
    Ok(launch)
}

fn launch_with(
    program: String,
    environment: &[domovoi_model::typed::ProviderInstanceEnvironmentVariable],
    inherited: impl Fn(&str) -> Option<String>,
    guarded: bool,
    artifacts: bool,
) -> Result<Launch, String> {
    let mut env: Vec<(String, String)> = vec![("CLAUDE_AGENT_ACP_PROTOCOL".into(), "v1".into())];
    if artifacts {
        env.push(("CLAUDE_CODE_ARTIFACTS".into(), "1".into()));
    }
    for variable in environment {
        // A reference Domovoi cannot read yet would reach Claude as an empty
        // value: a key that looks set and signs nobody in.
        if variable.secret.is_some() {
            return Err(format!(
                "Claude's variable {} is a secret reference, which this server cannot read yet. Give it its value instead.",
                variable.name
            ));
        }
        if let Some(value) = &variable.value {
            env.retain(|(name, _)| *name != variable.name);
            let value = if variable.name == CONFIG_DIR {
                home_expanded(value.trim()).to_string_lossy().into_owned()
            } else {
                value.clone()
            };
            env.push((variable.name.clone(), value));
        }
    }
    let set =
        |env: &[(String, String)], name: &str| env.iter().any(|(n, v)| n == name && !v.is_empty());
    let mut remove_env: Vec<String> = REMOVED_ENV.iter().map(|n| (*n).to_owned()).collect();
    if CREDENTIALS.iter().any(|name| set(&env, name)) {
        remove_env.extend(
            CREDENTIALS
                .iter()
                .filter(|name| !set(&env, name))
                .map(|n| (*n).to_owned()),
        );
        if set(&env, SUBSCRIPTION_TOKEN) && !set(&env, "ANTHROPIC_BASE_URL") {
            remove_env.push("ANTHROPIC_BASE_URL".into());
        }
    }
    let mut token_withheld = false;
    if guarded {
        // The adapter takes a token named in its environment as given on
        // purpose and lets it past its guard; it is a subscription's all the same.
        token_withheld = set(&env, SUBSCRIPTION_TOKEN)
            || (!remove_env.iter().any(|n| n == SUBSCRIPTION_TOKEN)
                && inherited(SUBSCRIPTION_TOKEN).is_some());
        env.retain(|(name, _)| name != SUBSCRIPTION_TOKEN);
        if !remove_env.iter().any(|n| n == SUBSCRIPTION_TOKEN) {
            remove_env.push(SUBSCRIPTION_TOKEN.into());
        }
    }
    Ok(Launch {
        program,
        args: if guarded {
            vec!["--hide-claude-auth".into()]
        } else {
            vec![]
        },
        env,
        remove_env,
        token_withheld,
        unscheduled: false,
    })
}

/// `initialize`'s parameters: the ACP client's, with what the adapter is
/// offered. Sign-in methods run in a terminal (it lists them only to a client
/// that says so), an MCP server's sign-in is a page to open, Claude's
/// questions are forms, each message of the user's
/// has a cursor the session can be copied up to ([`CURSOR`]), a command's
/// output comes as it runs, with word of when one in the background ends, and
/// each subagent works in a session of its own, which can be stopped alone.
pub fn initialize_params() -> Value {
    let mut params = crate::adapters::acp::initialize_params();
    params["clientCapabilities"]["auth"] = json!({ "terminal": true });
    params["clientCapabilities"]["elicitation"] = json!({ "form": {}, "url": {} });
    params["clientCapabilities"]["session"] = json!({ "cursors": {}, "notices": {} });
    params["clientCapabilities"]["subagents"] = json!({});
    params["clientCapabilities"]["_meta"] =
        json!({ "terminal-auth": true, "terminal_output_delta": true });
    params
}

/// Why the adapter turned something away, as far as Domovoi acts on it.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The guard: a claude.ai subscription would have paid.
    Subscription,
    /// Nobody is signed in (or the sign-in no longer works).
    SignedOut,
    /// A usage limit, and when it resets.
    UsageLimit(Option<domovoi_model::typed::Timestamp>),
    /// The account cannot pay (no credit, a billing hold).
    Billing,
}

/// What an error answer of the adapter says, with the text to show for it.
pub fn classify(error: &crate::jsonrpc::RpcError) -> (Option<Refusal>, String) {
    let crate::jsonrpc::RpcError::Remote(e) = error else {
        return (None, error.to_string());
    };
    let data = &e["data"];
    let said = e["message"].as_str().unwrap_or_default().trim();
    // `Internal error: <what Claude Code said>`, or the bare words with the detail beside them.
    let detail = said
        .strip_prefix("Internal error")
        .map(|rest| rest.trim_start_matches(':').trim())
        .filter(|rest| !rest.is_empty())
        .or_else(|| {
            data["details"]
                .as_str()
                .map(str::trim)
                .filter(|d| !d.is_empty())
        });
    let text = detail
        .unwrap_or(said)
        .chars()
        .take(2000)
        .collect::<String>();
    if e["code"] == -32000 {
        return if data["reason"] == "claude_subscription_not_supported" {
            (
                Some(Refusal::Subscription),
                account::subscription_refusal(chosen_subscription_use().as_ref()).to_owned(),
            )
        } else {
            (Some(Refusal::SignedOut), account::signed_out_message(None))
        };
    }
    match data["errorKind"].as_str() {
        Some("rate_limit") => (
            Some(Refusal::UsageLimit(crate::usage_limits::claude_reset_at(
                &data["rateLimit"],
            ))),
            text,
        ),
        Some("billing_error" | "account_on_hold") => (Some(Refusal::Billing), text),
        Some("authentication_failed" | "oauth_org_not_allowed") => (
            Some(Refusal::SignedOut),
            account::signed_out_message(Some(&text)),
        ),
        _ => (
            None,
            if text.is_empty() {
                "Claude Code failed the turn.".to_owned()
            } else {
                text
            },
        ),
    }
}

/// Classification for a launch on a backend. A direct API (a model service,
/// DeepSeek) bills its own key, so its failures are not a Claude sign-in,
/// subscription or usage limit: those would offer a remedy that cannot work.
/// `service` is the direct API's name, `None` for Anthropic.
pub fn classify_for(
    service: Option<&str>,
    error: &crate::jsonrpc::RpcError,
) -> (Option<Refusal>, String) {
    let (kind, text) = classify(error);
    match service {
        None => (kind, text),
        Some(label) => (
            None,
            crate::model_services::failures::claude_message(label, kind, text),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::ProviderInstanceEnvironmentVariable;

    fn variable(name: &str, value: &str) -> ProviderInstanceEnvironmentVariable {
        serde_json::from_value(json!({ "name": name, "value": value })).unwrap()
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn a_claude_process_inherits_nothing_of_a_parent_session() {
        let mut cmd = tokio::process::Command::new("claude");
        cmd.env("CLAUDE_CODE_ARTIFACTS", "1");
        scrub(&mut cmd);
        let env: Vec<_> = cmd.as_std().get_envs().collect();
        for name in REMOVED_ENV {
            assert!(
                env.contains(&(std::ffi::OsStr::new(name), None)),
                "{name} is removed"
            );
        }
        assert!(
            env.contains(&(
                std::ffi::OsStr::new("CLAUDE_CODE_ARTIFACTS"),
                Some(std::ffi::OsStr::new("1"))
            )),
            "what Domovoi sets stays"
        );
        assert!(
            !REMOVED_ENV.iter().any(|n| n.starts_with("ANTHROPIC_")),
            "credentials are not this list's business"
        );
        let launch = launch_with("adapter".into(), &[], none, false, false).unwrap();
        for name in REMOVED_ENV {
            assert!(
                launch.remove_env.iter().any(|n| n == name),
                "{name} is removed from the adapter's too"
            );
        }
        assert!(
            !launch
                .env
                .iter()
                .any(|(n, _)| n == "CLAUDE_CODE_ENTRYPOINT"),
            "Claude Code names its own entrypoint"
        );
    }

    #[test]
    fn a_guarded_launch_refuses_subscriptions_and_carries_no_subscription_token() {
        let open = launch_with("adapter".into(), &[], none, false, true).unwrap();
        assert_eq!(open.args, Vec::<String>::new());
        assert!(
            open.env
                .contains(&("CLAUDE_AGENT_ACP_PROTOCOL".into(), "v1".into()))
                && open
                    .env
                    .contains(&("CLAUDE_CODE_ARTIFACTS".into(), "1".into()))
        );
        assert!(
            !open.remove_env.iter().any(|n| n == SUBSCRIPTION_TOKEN) && !open.token_withheld,
            "an allowed subscription keeps its token"
        );

        let guarded = launch_with(
            "adapter".into(),
            &[],
            |name| (name == SUBSCRIPTION_TOKEN).then(|| "inherited".to_owned()),
            true,
            false,
        )
        .unwrap();
        assert_eq!(guarded.args, ["--hide-claude-auth"]);
        assert!(
            guarded.remove_env.iter().any(|n| n == SUBSCRIPTION_TOKEN) && guarded.token_withheld,
            "an inherited token is withheld"
        );

        let set = launch_with(
            "adapter".into(),
            &[variable(SUBSCRIPTION_TOKEN, "tok")],
            none,
            true,
            false,
        )
        .unwrap();
        assert!(
            !set.env.iter().any(|(n, _)| n == SUBSCRIPTION_TOKEN) && set.token_withheld,
            "and one the instance sets"
        );
        assert!(
            set.remove_env.iter().any(|n| n == "ANTHROPIC_API_KEY"),
            "the instance chose its credential: no inherited other"
        );
        assert!(
            !launch_with("adapter".into(), &[], none, true, false)
                .unwrap()
                .token_withheld
        );
    }

    #[test]
    fn an_instance_s_credential_is_the_only_one_its_claude_sees() {
        let key = launch_with(
            "adapter".into(),
            &[variable("ANTHROPIC_API_KEY", "sk-ant")],
            none,
            false,
            false,
        )
        .unwrap();
        assert!(
            key.env
                .contains(&("ANTHROPIC_API_KEY".into(), "sk-ant".into()))
        );
        assert!(
            key.remove_env.iter().any(|n| n == SUBSCRIPTION_TOKEN)
                && key.remove_env.iter().any(|n| n == "ANTHROPIC_AUTH_TOKEN")
        );
        assert!(
            !key.remove_env
                .iter()
                .any(|n| n == "ANTHROPIC_API_KEY" || n == "ANTHROPIC_BASE_URL")
        );
        let token = launch_with(
            "adapter".into(),
            &[variable(SUBSCRIPTION_TOKEN, "tok")],
            none,
            false,
            false,
        )
        .unwrap();
        assert!(
            token.remove_env.iter().any(|n| n == "ANTHROPIC_API_KEY")
                && token.remove_env.iter().any(|n| n == "ANTHROPIC_BASE_URL"),
            "a subscription token goes to Anthropic, not to an inherited gateway"
        );
        let plain = launch_with(
            "adapter".into(),
            &[variable("HTTPS_PROXY", "http://proxy")],
            none,
            false,
            false,
        )
        .unwrap();
        assert!(
            !plain
                .remove_env
                .iter()
                .any(|n| CREDENTIALS.contains(&n.as_str())),
            "no credential set: the server's stay"
        );
        let secret: ProviderInstanceEnvironmentVariable = serde_json::from_value(json!({ "name": "ANTHROPIC_API_KEY", "value": "", "secret": { "provider": "op", "reference": "op://vault/item" } })).unwrap();
        let refused = launch_with("adapter".into(), &[secret], none, false, false).unwrap_err();
        assert!(
            refused.contains("ANTHROPIC_API_KEY") && refused.contains("secret reference"),
            "{refused}"
        );
    }

    #[test]
    fn the_adapter_s_refusals_are_told_apart() {
        let remote = |v: Value| crate::jsonrpc::RpcError::Remote(v);
        let (kind, text) = classify(&remote(
            json!({ "code": -32000, "message": "Authentication required: This integration does not support using claude.ai subscriptions.", "data": { "reason": "claude_subscription_not_supported" } }),
        ));
        assert_eq!(kind, Some(Refusal::Subscription));
        assert!(text.contains("subscription"), "{text}");
        assert_eq!(
            classify(&remote(
                json!({ "code": -32000, "message": "Authentication required" })
            ))
            .0,
            Some(Refusal::SignedOut)
        );
        let (kind, text) = classify(&remote(
            json!({ "code": -32603, "message": "Internal error: You've hit your session limit", "data": { "errorKind": "rate_limit", "rateLimit": { "status": "rejected", "resetsAt": 1_800_000_000 } } }),
        ));
        assert!(
            matches!(kind, Some(Refusal::UsageLimit(Some(_)))),
            "{kind:?}"
        );
        assert_eq!(text, "You've hit your session limit");
        assert_eq!(
            classify(&remote(
                json!({ "code": -32603, "message": "Internal error: Credit balance is too low", "data": { "errorKind": "billing_error" } })
            )),
            (
                Some(Refusal::Billing),
                "Credit balance is too low".to_owned()
            )
        );
        assert_eq!(
            classify(&remote(
                json!({ "code": -32603, "message": "Internal error", "data": { "details": "Overloaded" } })
            )),
            (None, "Overloaded".to_owned())
        );
        assert_eq!(classify(&remote(json!({ "code": -32603, "message": "Internal error: no", "data": { "errorKind": "authentication_failed" } }))).0, Some(Refusal::SignedOut));
    }

    #[test]
    fn the_adapter_is_offered_terminal_sign_ins_and_forms() {
        let params = initialize_params();
        assert_eq!(params["protocolVersion"], 1);
        assert_eq!(
            params["clientInfo"]["name"], "domovoi",
            "Domovoi says who it is"
        );
        assert_eq!(
            params["clientCapabilities"]["auth"],
            json!({ "terminal": true })
        );
        assert_eq!(
            params["clientCapabilities"]["elicitation"],
            json!({ "form": {}, "url": {} })
        );
        assert_eq!(
            params["clientCapabilities"]["session"],
            json!({ "cursors": {}, "notices": {} })
        );
        assert!(is_cursor("before:5b0d") && !is_cursor("5b0d") && !is_cursor("pending:5b0d"));
        assert_eq!(
            params["clientCapabilities"]["fs"],
            json!({ "readTextFile": false, "writeTextFile": false })
        );
    }

    #[test]
    fn deepseek_failures_do_not_offer_claude_recovery() {
        let remote = |v: Value| crate::jsonrpc::RpcError::Remote(v);
        let auth = remote(json!({
            "code": -32603,
            "message": "Internal error: 401",
            "data": { "errorKind": "authentication_failed" }
        }));
        assert!(matches!(classify(&auth).0, Some(Refusal::SignedOut)));
        let (kind, message) = classify_for(Some("DeepSeek"), &auth);
        assert!(kind.is_none());
        assert!(message.starts_with("DeepSeek rejected the API key"));
        let rate = remote(json!({
            "code": -32603,
            "message": "rate limited",
            "data": { "errorKind": "rate_limit" }
        }));
        let (kind, message) = classify_for(Some("DeepSeek"), &rate);
        assert!(kind.is_none());
        assert!(message.contains("DeepSeek"));
    }
}
