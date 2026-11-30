//! Who is signed in to Claude Code, as the adapter says: Domovoi reads no
//! credential itself. The adapter is started guarded (`--hide-claude-auth`),
//! asked `initialize` and `auth/status`, and closed; no session is opened, so
//! no model is called and nothing is saved.
//!
//! Its two answers together say what Domovoi needs:
//! - `auth/status` is the guard's verdict: `authenticated` for an account the
//!   guard lets pay (an API key, a Console sign-in, an Enterprise plan,
//!   Bedrock, Vertex, a gateway), `unauthenticated` for a claude.ai
//!   subscription and for nobody at all;
//! - the `_auth/status_update` notification names the account either way,
//!   which tells those two apart.
//!
//! A read is kept two minutes (for the same launch): text generation asks
//! before each run, and a sign-in changed since is seen within that time.

#![expect(clippy::disallowed_types, clippy::disallowed_macros, reason = "the adapter's `initialize` and `auth/status` answers, read as it sends them")]

use super::Launch;
use crate::jsonrpc::{Incoming, RpcClient};
use crate::providers::CLAUDE;
use domovoi_model::typed::{ServerProvider, ServerProviderAuthStatus, ServerProviderSetup, ServerProviderState};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long a read is kept.
const FRESH: Duration = Duration::from_secs(120);
/// The adapter's limit to start and answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);
/// How long the account's name is waited for once the verdict is in.
const SETTLE: Duration = Duration::from_secs(8);

/// What a turn or a generation refused for a subscription says.
pub const SUBSCRIPTION_REFUSED: &str = "Claude Code is signed in with a claude.ai subscription, which Domovoi does not use unless you allow it. Allow it under Settings (Claude subscription use), or use API billing: add an API key to the Claude provider's environment, or sign in with an Anthropic Console account.";
/// The same, for work nobody is there for.
pub const SUBSCRIPTION_UNATTENDED: &str = "Claude Code is signed in with a claude.ai subscription, which runs only the turns you send yourself. Scheduled and background work needs API billing (an API key or an Anthropic Console account), or Claude subscription use set to always.";

/// What work refused for a subscription says, under `claudeSubscriptionUse`
/// as `setting` has it: where the turns a person sends do run, the refused
/// work was not one of them.
pub fn subscription_refusal(setting: &domovoi_model::typed::SubscriptionUse) -> &'static str {
    if setting.allows(true) { SUBSCRIPTION_UNATTENDED } else { SUBSCRIPTION_REFUSED }
}

/// What the guard makes of the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Verdict {
    /// The adapter did not say.
    #[default]
    Unknown,
    SignedOut,
    /// An account the guard lets pay.
    Allowed,
    /// A claude.ai subscription, which pays only where settings allow it.
    Subscription,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Account {
    pub verdict: Verdict,
    /// The adapter's word for the account: `account`, `api_key`, `gateway`, `external`.
    pub kind: Option<String>,
    /// Its name as the adapter shows it ("Claude Max", "Anthropic API key").
    pub label: Option<String>,
    /// Where the credential comes from (`ANTHROPIC_API_KEY`, "OAuth token").
    pub detail: Option<String>,
    /// The adapter's version.
    pub version: Option<String>,
    /// A subscription token is set and was not passed on.
    pub token_withheld: bool,
}

impl Account {
    /// Whether work of this kind may run now, and what to say if not.
    pub fn allows(&self, attended: bool) -> Result<(), String> {
        self.allows_under(&super::subscription_use(), attended)
    }

    /// [`Account::allows`] under `claudeSubscriptionUse` as `setting` has it.
    fn allows_under(&self, setting: &domovoi_model::typed::SubscriptionUse, attended: bool) -> Result<(), String> {
        match self.verdict {
            Verdict::Allowed => Ok(()),
            Verdict::Subscription if setting.allows(attended) => Ok(()),
            Verdict::Subscription => Err(subscription_refusal(setting).to_owned()),
            Verdict::SignedOut => Err(signed_out_message(None)),
            Verdict::Unknown => Err("Domovoi could not tell which account Claude Code is signed in to, so it did not run. Refresh the provider's status and try again.".to_owned()),
        }
    }

    /// The account as the provider list names it.
    fn shown(&self) -> String {
        let label = self.label.clone().unwrap_or_else(|| "Claude".to_owned());
        match (self.kind.as_deref(), &self.detail) {
            (Some("account"), _) if label.to_lowercase().contains("subscription") => label,
            (Some("account"), _) => format!("{label} Subscription"),
            (_, Some(detail)) if !label.contains(detail.as_str()) => format!("{label} ({detail})"),
            _ => label,
        }
    }

    /// The account's kind in the provider list's words.
    fn auth_type(&self) -> &str {
        match self.kind.as_deref() {
            Some("account") | None => "claude.ai",
            Some("api_key") => "apiKey",
            Some(other) => other,
        }
    }
}

/// How to sign in, for whoever reads the message at a terminal of the server's.
pub fn signed_out_message(detail: Option<&str>) -> String {
    let adapter = super::install::executable().ok().map(|exe| exe.to_string_lossy().into_owned());
    let command = match &adapter {
        Some(exe) if exe.contains(' ') => format!("\"{exe}\" --cli auth login --console"),
        Some(exe) => format!("{exe} --cli auth login --console"),
        None => "claude auth login --console".to_owned(),
    };
    let lead = match detail.map(str::trim).filter(|d| !d.is_empty()) {
        Some(detail) => format!("Claude Code's sign-in did not work ({detail})."),
        None => "Claude Code is not signed in.".to_owned(),
    };
    format!("{lead} On the server, run `{command}` in a terminal, or add an API key to the Claude provider's environment; then refresh.")
}

/// The account an `auth/status` answer and the adapter's own notification name.
fn account_from(init: &Value, status: &Value, named: Option<&Value>, token_withheld: bool) -> Account {
    let active = status["accounts"].as_array().and_then(|a| a.iter().find(|a| a["active"] == true).or_else(|| a.first()));
    let meta = active.map(|a| &a["_meta"]["claudeCode"]);
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let kind = text(meta.map(|m| &m["kind"])).or_else(|| text(named.map(|n| &n["kind"])));
    let verdict = match status["state"].as_str() {
        Some("authenticated") => Verdict::Allowed,
        Some("unauthenticated") if named.is_some_and(|n| n["kind"] == "account") => Verdict::Subscription,
        // Nobody is named: the guard refused nothing, there is no one.
        Some("unauthenticated") => Verdict::SignedOut,
        _ => Verdict::Unknown,
    };
    Account {
        verdict,
        kind: kind.filter(|k| k != "none"),
        label: text(active.map(|a| &a["label"])).or_else(|| text(named.map(|n| &n["label"]))).filter(|_| verdict != Verdict::SignedOut),
        detail: text(meta.map(|m| &m["detail"])).or_else(|| text(named.map(|n| &n["detail"]))),
        version: text(Some(&init["agentInfo"]["version"])),
        token_withheld,
    }
}

/// One guarded adapter, asked who is signed in, then closed.
async fn ask(launch: &Launch) -> Result<Account, String> {
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
    let (rpc, mut events) = RpcClient::spawn_opts(&launch.program, &args, Some(&cwd), launch.options(), |_, _| {}).map_err(|e| format!("Claude's runtime did not start: {e}"))?;
    let asked = tokio::time::timeout(ANSWER_LIMIT, async {
        let init = rpc.request("initialize", super::initialize_params()).await.map_err(|e| format!("Claude's runtime did not initialize: {e}"))?;
        let mut status = rpc.request("auth/status", json!({})).await.unwrap_or(Value::Null);
        // The adapter reads the sign-in in the background: an early question
        // is answered `unknown`, and its notifications say the rest.
        let mut named: Option<Value> = None;
        let settled = Instant::now() + SETTLE;
        loop {
            while let Ok(event) = events.try_recv() {
                if let Incoming::Notification { method, params } = event {
                    match method.as_str() {
                        "_auth/status_update" => named = Some(params["authStatus"].clone()),
                        "auth/status_update" => status = params,
                        _ => {}
                    }
                }
            }
            let decided = matches!(status["state"].as_str(), Some("authenticated" | "unauthenticated"));
            let needs_name = status["state"] == "unauthenticated" && named.is_none();
            if (decided && !needs_name) || Instant::now() >= settled {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok::<_, String>(account_from(&init, &status, named.as_ref(), launch.token_withheld))
    })
    .await
    .unwrap_or_else(|_| Err("Claude's runtime did not answer in time.".into()));
    rpc.close(super::CLOSE_GRACE).await;
    asked
}

type Kept = Option<(Instant, Launch, Result<Account, String>)>;
static KEPT: std::sync::Mutex<Kept> = std::sync::Mutex::new(None);
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn kept(launch: &Launch) -> Option<Result<Account, String>> {
    crate::util::locked(&KEPT).as_ref().filter(|(at, was, _)| at.elapsed() < FRESH && was == launch).map(|(_, _, account)| account.clone())
}

/// Who is signed in; `force` asks again within the two minutes. `Err` when
/// the runtime is not installed or did not answer.
pub async fn read(force: bool) -> Result<Account, String> {
    let launch = super::launch(CLAUDE, true, false)?;
    if !force && let Some(account) = kept(&launch) {
        return account;
    }
    let _one = ASKING.lock().await;
    // Another caller asked while this one waited.
    if !force && let Some(account) = kept(&launch) {
        return account;
    }
    let mut account = ask(&launch).await;
    // The adapter gives its own look at the sign-in five seconds, which a
    // busy machine can take: asked once more, and a look that failed is not
    // kept as the answer.
    if account.as_ref().is_ok_and(|account| account.verdict == Verdict::Unknown) {
        account = ask(&launch).await;
    }
    if account.as_ref().is_ok_and(|account| account.verdict != Verdict::Unknown) {
        *crate::util::locked(&KEPT) = Some((Instant::now(), launch, account.clone()));
    }
    account
}

/// The last read is no longer trusted (a sign-in failed, settings changed,
/// the runtime was installed or removed); the provider list is sent again.
pub fn forget() {
    let had = crate::util::locked(&KEPT).take().is_some();
    if had {
        crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
    }
}

/// Whether work of this kind may run on Claude now (text generation asks
/// before each run: the adapter's guard does not cover a plain `claude -p`).
pub async fn allows(attended: bool) -> Result<(), String> {
    read(false).await?.allows(attended)
}

/// Claude's provider entry: the runtime, and who is signed in to it.
pub async fn provider_entry(force: bool) -> ServerProvider {
    let mut v = crate::providers::base_entry(CLAUDE);
    let custom = std::env::var(super::install::BINARY_ENV).is_ok_and(|p| !p.trim().is_empty());
    v.setup = Some(ServerProviderSetup { can_authenticate: false, can_install: !custom, documentation_url: None });
    v.installed = super::install::executable().is_ok();
    let account = match read(force).await {
        Ok(account) => account,
        Err(message) => {
            v.status = ServerProviderState::Error;
            v.message = Some(message);
            return v;
        }
    };
    v.version = account.version.clone();
    let shown = account.shown();
    let allowed = match account.verdict {
        Verdict::Allowed => true,
        Verdict::Subscription => super::subscription_use().allows(true),
        Verdict::SignedOut | Verdict::Unknown => false,
    };
    v.auth = match account.verdict {
        Verdict::Allowed | Verdict::Subscription if allowed => crate::providers::auth(ServerProviderAuthStatus::Authenticated, Some(account.auth_type()), Some(&shown)),
        // Signed in, to an account Domovoi does not use: named, and not ready.
        Verdict::Subscription => crate::providers::auth(ServerProviderAuthStatus::Unauthenticated, Some(account.auth_type()), Some(&shown)),
        Verdict::SignedOut => crate::providers::auth(ServerProviderAuthStatus::Unauthenticated, None, None),
        _ => crate::providers::auth(ServerProviderAuthStatus::Unknown, None, None),
    };
    (v.status, v.message) = match account.verdict {
        Verdict::Allowed | Verdict::Subscription if allowed => (ServerProviderState::Ready, None),
        Verdict::Subscription => (ServerProviderState::Error, Some(SUBSCRIPTION_REFUSED.to_owned())),
        Verdict::SignedOut if account.token_withheld => (
            ServerProviderState::Error,
            Some(format!("CLAUDE_CODE_OAUTH_TOKEN is a claude.ai subscription's token, which Domovoi does not use unless you allow it (Settings, Claude subscription use). {}", signed_out_message(None))),
        ),
        Verdict::SignedOut => (ServerProviderState::Error, Some(signed_out_message(None))),
        _ => (ServerProviderState::Warning, Some("Claude's runtime did not say who is signed in. Refresh to ask again.".to_owned())),
    };
    // Limits are a subscription's: another account has none to show.
    if account.verdict != Verdict::Unknown && account.kind.as_deref() != Some("account") {
        crate::usage_limits::clear(CLAUDE);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init() -> Value {
        json!({ "agentInfo": { "name": "@agentclientprotocol/claude-agent-acp", "version": "0.113.0" } })
    }

    #[test]
    fn the_guard_s_verdict_and_the_account_s_name_are_read_together() {
        // What a guarded adapter says of each kind of sign-in (recorded from 0.113.0).
        let key = json!({ "state": "authenticated", "accounts": [{ "label": "Anthropic API key", "description": "ANTHROPIC_API_KEY", "active": true, "_meta": { "claudeCode": { "kind": "api_key", "detail": "ANTHROPIC_API_KEY" } } }] });
        let a = account_from(&init(), &key, None, false);
        assert_eq!((a.verdict, a.shown().as_str(), a.auth_type(), a.version.as_deref()), (Verdict::Allowed, "Anthropic API key (ANTHROPIC_API_KEY)", "apiKey", Some("0.113.0")));

        let refused = json!({ "state": "unauthenticated" });
        let named = json!({ "kind": "account", "label": "Claude Ultra", "account": { "plan": "max" } });
        let a = account_from(&init(), &refused, Some(&named), false);
        assert_eq!((a.verdict, a.shown().as_str(), a.auth_type()), (Verdict::Subscription, "Claude Ultra Subscription", "claude.ai"));

        let nobody = json!({ "kind": "none", "label": "Not logged in" });
        let a = account_from(&init(), &refused, Some(&nobody), false);
        assert_eq!((a.verdict, a.kind, a.label), (Verdict::SignedOut, None, None));
        assert_eq!(account_from(&init(), &refused, None, false).verdict, Verdict::SignedOut);
        assert_eq!(account_from(&init(), &json!({ "state": "unknown" }), Some(&named), false).verdict, Verdict::Unknown, "no verdict yet is no leave");
        assert_eq!(account_from(&init(), &Value::Null, None, false).verdict, Verdict::Unknown);

        // An Enterprise plan is a subscription the guard lets pay.
        let enterprise = json!({ "state": "authenticated", "accounts": [{ "label": "Claude Enterprise", "active": true, "_meta": { "claudeCode": { "kind": "account", "plan": "enterprise" } } }] });
        let a = account_from(&init(), &enterprise, None, false);
        assert_eq!((a.verdict, a.shown().as_str()), (Verdict::Allowed, "Claude Enterprise Subscription"));
        let token = json!({ "kind": "account", "label": "Claude subscription", "detail": "OAuth token" });
        assert_eq!(account_from(&init(), &refused, Some(&token), false).shown(), "Claude subscription");
    }

    /// `DOMOVOI_CLAUDE_ACP_BINARY=/path/to/claude-agent-acp cargo test -p domovoi-server the_real_adapter -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks a real adapter (DOMOVOI_CLAUDE_ACP_BINARY) who is signed in; no session is opened and no model called"]
    async fn the_real_adapter_says_who_is_signed_in() {
        let started = Instant::now();
        let account = read(true).await.expect("the adapter answers");
        println!("{:?} kind={:?} shown={:?} version={:?} withheld={} in {:?}", account.verdict, account.kind, account.shown(), account.version, account.token_withheld, started.elapsed());
        assert!(account.version.is_some());
        assert_ne!(account.verdict, Verdict::Unknown, "the adapter says who is signed in, or that no one is");
        assert_eq!(read(false).await.as_ref(), Ok(&account), "a read is kept");
    }

    #[test]
    fn an_account_runs_only_what_settings_let_it_pay_for() {
        use domovoi_model::typed::SubscriptionUse::{Always, Attended, Never};
        let of = |verdict| Account { verdict, ..Account::default() };
        for setting in [Never, Attended, Always] {
            assert_eq!(of(Verdict::Allowed).allows_under(&setting, false), Ok(()), "API billing is never held back");
            assert!(of(Verdict::SignedOut).allows_under(&setting, true).unwrap_err().contains("auth login --console"));
            assert!(of(Verdict::Unknown).allows_under(&setting, true).is_err(), "an account nobody could name runs nothing");
        }
        let subscription = of(Verdict::Subscription);
        assert_eq!(subscription.allows_under(&Never, true), Err(SUBSCRIPTION_REFUSED.to_owned()));
        assert_eq!(subscription.allows_under(&Never, false), Err(SUBSCRIPTION_REFUSED.to_owned()), "nothing runs on it, attended or not");
        assert_eq!(subscription.allows_under(&Attended, true), Ok(()), "a turn someone sent");
        assert_eq!(subscription.allows_under(&Attended, false), Err(SUBSCRIPTION_UNATTENDED.to_owned()), "not what nobody is there for");
        assert_eq!(subscription.allows_under(&Always, false), Ok(()));
    }
}
