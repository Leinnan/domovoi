//! Signing a Claude instance in and out: `provider.auth.start`, `cancel`,
//! `logout` and `subscribe`.
//!
//! Claude Code signs itself in: its own `auth login` runs in a terminal of
//! the server's, which any client can open, answer and paste a code into. It
//! opens the browser, waits for it and keeps the credential; Domovoi waits for
//! the command to end and asks the adapter who is signed in then. A flow
//! belongs to the client session that started it.

#![expect(
    clippy::disallowed_macros,
    reason = "the adapter's ACP messages, written as it reads them"
)]

use super::account::{self, Verdict};
use crate::antigravity::auth::{AuthState, visible};
use crate::config_failure::Failure;
use crate::terminal::Program;
use domovoi_model::typed::{ProviderSignInMethod, SubscriptionUse, TerminalAttachEvent};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a sign-in may take: its page is open for about as long.
const LIMIT: Duration = Duration::from_secs(10 * 60);
const SIGN_OUT_LIMIT: Duration = Duration::from_secs(30);

const CONSOLE: &str = "console";
const SUBSCRIPTION: &str = "claudeai";

/// The ways to sign in: a claude.ai subscription unless settings say Domovoi
/// never uses one (not chosen yet, the clients ask once it is signed in).
pub fn methods() -> Vec<ProviderSignInMethod> {
    let mut methods = vec![ProviderSignInMethod {
        id: CONSOLE.into(),
        label: "Anthropic Console (API billing)".into(),
    }];
    if super::chosen_subscription_use() != Some(SubscriptionUse::Never) {
        methods.push(ProviderSignInMethod {
            id: SUBSCRIPTION.into(),
            label: "Claude subscription".into(),
        });
    }
    methods
}

/// What signing instance `id` out does beyond Domovoi.
pub fn signs_out(id: &str) -> String {
    format!(
        "This signs out every Claude Code on the server that uses {}, the `claude` command included.",
        super::config_dir(id).display()
    )
}

struct Flow {
    id: String,
    owner: String,
    terminal: String,
    task: Option<tokio::task::AbortHandle>,
}

/// One instance's sign-in.
struct Controller {
    flow: Mutex<Option<Flow>>,
    /// The latest state and the session it belongs to.
    shown: tokio::sync::watch::Sender<(Option<String>, AuthState)>,
}

static CONTROLLERS: Mutex<BTreeMap<String, Arc<Controller>>> = Mutex::new(BTreeMap::new());

fn controller(id: &str) -> Arc<Controller> {
    crate::util::locked(&CONTROLLERS)
        .entry(id.to_owned())
        .or_insert_with(|| {
            Arc::new(Controller {
                flow: Mutex::new(None),
                shown: tokio::sync::watch::Sender::new((None, AuthState::idle(id))),
            })
        })
        .clone()
}

impl Controller {
    /// Shows `phase`; one that `ended` in failure keeps its terminal, to be read.
    fn show(&self, phase: &'static str, message: String, ended: bool) -> AuthState {
        let mut state = AuthState::idle("");
        self.shown.send_modify(|(_, shown)| {
            shown.phase = phase;
            shown.message = Some(message);
            if ended {
                shown.flow_id = None;
                shown.expires_at = None;
            }
            state = shown.clone();
        });
        state
    }

    /// Ends the flow's terminal, which has nothing more to say.
    async fn close(&self, terminal: &str) {
        self.shown.send_modify(|(_, shown)| {
            shown.terminal_id.take_if(|id| id == terminal);
        });
        close(terminal).await;
    }

    /// Takes the flow `flow_id`, if it is still the one under way.
    fn take(&self, flow_id: &str) -> Option<Flow> {
        crate::util::locked(&self.flow).take_if(|flow| flow.id == flow_id)
    }
}

fn state() -> Result<&'static Arc<crate::state::AppState>, String> {
    crate::state::STATE
        .get()
        .ok_or_else(|| "The server is still starting.".to_owned())
}

/// Asks who is signed in again, and has every client told.
async fn look_again(id: &str) {
    if let Ok(state) = state() {
        state.providers.refresh(Some(id)).await;
        crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
    }
}

/// Ends the instance's agents, which hold the account they started with.
async fn stop_sessions(id: &str) {
    if let Some(host) = crate::adapters::HOST.get() {
        host.stop_instance(id).await;
    }
}

fn program(id: &str, method: &str) -> Result<Program, String> {
    let launch = super::launch_for(
        &crate::model_services::claude::anthropic_binding(),
        id,
        false,
        false,
    )?;
    let flag = if method == SUBSCRIPTION {
        "--claudeai"
    } else {
        "--console"
    };
    Ok(Program {
        path: launch.program,
        args: ["--cli", "auth", "login", flag].map(str::to_owned).into(),
        env: launch.env,
        remove_env: launch.remove_env,
    })
}

/// `provider.auth.start`: opens the terminal Claude Code signs in in, for
/// client session `owner` (the one it has open already, if it started it).
pub async fn start(id: &str, owner: &str, method: Option<&str>) -> Result<AuthState, Failure> {
    let refused = |detail: &str| Failure::setup(id, "start", detail);
    let method = method.filter(|m| !m.is_empty()).unwrap_or(CONSOLE);
    if !methods().iter().any(|m| m.id == method) {
        return Err(refused(if method == SUBSCRIPTION {
            account::subscription_refusal(Some(&SubscriptionUse::Never))
        } else {
            "Claude Code has no such way to sign in."
        }));
    }
    let program = program(id, method).map_err(|e| refused(&e))?;
    let state = state().map_err(|e| refused(&e))?;
    let c = controller(id);
    let (flow_id, terminal) = (crate::util::new_uuid(), crate::util::new_uuid());
    let mut events = {
        let mut flow = crate::util::locked(&c.flow);
        if let Some(flow) = flow.as_ref() {
            return if flow.owner == owner {
                Ok(c.shown.borrow().1.clone())
            } else {
                Err(refused("Sign-in is in progress in another client."))
            };
        }
        let label = format!("Sign in to {}", crate::provider_switch::label(id));
        let label: String = label.chars().take(40).collect();
        let (_, events) = state
            .terminals
            .run(None, &terminal, &label, None, &program)
            .map_err(|e| refused(&format!("Claude Code did not start: {}", e.0)))?;
        *flow = Some(Flow {
            id: flow_id.clone(),
            owner: owner.to_owned(),
            terminal: terminal.clone(),
            task: None,
        });
        events
    };
    // What the last attempt left to read.
    let last = c.shown.borrow().1.terminal_id.clone();
    if let Some(last) = last {
        let _ = state.terminals.host_remove(&last);
    }
    let shown = AuthState {
        phase: "waiting",
        flow_id: Some(flow_id.clone()),
        expires_at: Some(crate::time_fmt::iso_from_millis(
            crate::time_fmt::now_millis()
                .saturating_add(i64::try_from(LIMIT.as_millis()).unwrap_or(i64::MAX)),
        )),
        message: Some(
            "Claude Code is signing in in a terminal on the server. Finish there: it opens the browser, or takes the code the page gives you."
                .into(),
        ),
        terminal_id: Some(terminal.clone()),
        ..AuthState::idle(id)
    };
    c.shown
        .send_replace((Some(owner.to_owned()), shown.clone()));
    let task = tokio::spawn({
        let (c, id, flow_id) = (c.clone(), id.to_owned(), flow_id.clone());
        async move {
            let ended = tokio::time::timeout(LIMIT, ended(&mut events)).await;
            if crate::util::locked(&c.flow)
                .as_ref()
                .is_none_or(|flow| flow.id != flow_id)
            {
                return;
            }
            if ended.is_err() {
                c.take(&flow_id);
                c.close(&terminal).await;
                c.show("failed", "Sign-in expired. Start it again.".into(), true);
                return;
            }
            c.show("verifying", "Checking the account.".into(), false);
            account::forget(&id);
            let account = account::read(&id, true).await;
            if c.take(&flow_id).is_none() {
                return;
            }
            match account {
                Ok(account)
                    if matches!(account.verdict, Verdict::Allowed | Verdict::Subscription) =>
                {
                    c.close(&terminal).await;
                    stop_sessions(&id).await;
                    let message = format!("Signed in: {}.", account.shown());
                    c.show("succeeded", message, true);
                }
                // The terminal stays, with what Claude Code said.
                Ok(_) => {
                    c.show(
                        "failed",
                        "Claude Code is not signed in. Its terminal says why.".into(),
                        true,
                    );
                }
                Err(problem) => {
                    c.show("failed", problem, true);
                }
            }
            look_again(&id).await;
        }
    });
    if let Some(flow) = crate::util::locked(&c.flow)
        .as_mut()
        .filter(|flow| flow.id == flow_id)
    {
        flow.task = Some(task.abort_handle());
    }
    Ok(shown)
}

/// Waits for the terminal's program to end.
pub async fn ended(events: &mut tokio::sync::broadcast::Receiver<TerminalAttachEvent>) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match events.recv().await {
            Ok(TerminalAttachEvent::Exited { .. } | TerminalAttachEvent::Closed { .. })
            | Err(RecvError::Closed) => return,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
        }
    }
}

/// Ends a sign-in's terminal and drops its record.
async fn close(terminal: &str) {
    let Ok(state) = state() else { return };
    let _ = state.terminals.host_stop(terminal);
    // Its process takes a moment to go, and a running one is not removed.
    for _ in 0..20 {
        if state.terminals.host_remove(terminal).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `provider.auth.cancel`.
pub async fn cancel(id: &str, owner: &str, flow_id: &str) -> Result<AuthState, Failure> {
    let c = controller(id);
    let flow = crate::util::locked(&c.flow)
        .take_if(|flow| flow.id == flow_id && flow.owner == owner)
        .ok_or_else(|| {
            Failure::setup(
                id,
                "cancel",
                "This sign-in is no longer active in this client.",
            )
        })?;
    if let Some(task) = &flow.task {
        task.abort();
    }
    c.close(&flow.terminal).await;
    let shown = c.show("cancelled", "Sign-in was cancelled.".into(), true);
    // It may have ended just before.
    account::forget(id);
    Ok(shown)
}

/// `provider.auth.complete`: nothing to deliver here, the code goes into the terminal.
pub fn complete(id: &str) -> Failure {
    Failure::setup(
        id,
        "complete",
        "Finish signing in in Claude Code's terminal: paste the code there.",
    )
}

/// `provider.auth.logout`: Claude Code forgets the sign-in it keeps for the
/// instance's folder, asked through the adapter.
pub async fn logout(id: &str) -> Result<AuthState, Failure> {
    let refused = |detail: String| Failure::setup(id, "logout", &detail);
    let c = controller(id);
    if crate::util::locked(&c.flow).is_some() {
        return Err(refused("A sign-in is under way. Cancel it first.".into()));
    }
    let launch = super::launch_for(
        &crate::model_services::claude::anthropic_binding(),
        id,
        true,
        false,
    )
    .map_err(refused)?;
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
    let (rpc, _events) = crate::jsonrpc::RpcClient::spawn_opts(
        &launch.program,
        &args,
        Some(&cwd),
        launch.options(),
        |_, _| {},
    )
    .map_err(|e| refused(format!("Claude's runtime did not start: {e}")))?;
    let out = tokio::time::timeout(SIGN_OUT_LIMIT, async {
        rpc.request("initialize", super::initialize_params())
            .await?;
        rpc.request("logout", json!({})).await
    })
    .await;
    rpc.close(super::CLOSE_GRACE).await;
    match out {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return Err(refused(format!("Claude Code did not sign out: {e}"))),
        Err(_) => return Err(refused("Claude Code did not sign out in time.".into())),
    }
    crate::usage_limits::clear(id);
    account::forget(id);
    stop_sessions(id).await;
    c.shown.send_replace((None, AuthState::idle(id)));
    look_again(id).await;
    Ok(AuthState::idle(id))
}

/// `provider.auth.subscribe`: the state as client session `viewer` sees it,
/// now and at each change.
pub fn subscribe(
    id: &str,
    viewer: String,
) -> impl futures::Stream<Item = AuthState> + Send + 'static {
    let mut rx = controller(id).shown.subscribe();
    async_stream::stream! {
        loop {
            let (owner, state) = rx.borrow_and_update().clone();
            let mut s = visible(owner.as_deref(), &state, &viewer);
            s.credential_owner = Some("provider");
            yield s;
            if rx.changed().await.is_err() {
                break;
            }
        }
    }
}
