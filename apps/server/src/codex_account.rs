//! Who is signed in to Codex, as Codex says, and whether that account may
//! pay for a piece of work. Domovoi reads no credential itself: an app-server
//! it runs anyway is asked `account/read` (the turns' one, or the one a
//! provider check starts for the model list), and where none answered yet,
//! what `codex login status` printed stands in.
//!
//! OpenAI lets a ChatGPT plan pay for Codex in an app run on one's own
//! machine, and asks for an API key where programs do the asking. So a plan
//! pays for the turns a person sends, and work the server starts by itself
//! (a scheduled task, a webhook, a pull request watcher, a continuation after
//! a usage limit, a handoff) runs on billing by use, unless
//! `codexSubscriptionUse` says otherwise.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "Codex's `account/read` request and its answer, read as it sends it"
)]

use crate::jsonrpc::RpcClient;
use domovoi_model::typed::{ServerSettings, SubscriptionUse};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// What a turn or a generation refused for a ChatGPT plan says.
pub const PLAN_REFUSED: &str = "Codex is signed in with a ChatGPT plan, which Domovoi does not use unless you allow it. Allow it under Settings (Codex subscription use), or use API billing: sign in with `codex login --with-api-key`.";
/// The same, for work nobody is there for.
pub const PLAN_UNATTENDED: &str = "Codex is signed in with a ChatGPT plan, which runs only the turns you send yourself. Scheduled and background work needs API billing (`codex login --with-api-key`), or Codex subscription use set to always.";
/// For work a plan may not pay for, when Codex did not say who is signed in.
pub const NOT_KNOWN: &str = "Codex did not say which account is signed in, and a ChatGPT plan may not pay for this work. Check Codex under Settings > Providers, or set Codex subscription use to always.";
/// For the same work with nobody signed in.
pub const SIGNED_OUT: &str = "Codex is not signed in. Run `codex login` and try again.";

/// The account as far as paying goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// Codex did not say (or names a kind this build does not know).
    #[default]
    Unknown,
    SignedOut,
    /// Billed by use: an API key, Amazon Bedrock, Google Cloud.
    ByUse,
    /// A ChatGPT plan, which pays only where settings allow it.
    Plan,
}

struct Kept {
    kind: Kind,
    /// Codex itself said so (`account/read`), not the text of `codex login status`.
    asked: bool,
    at: Instant,
}

/// How long what was last heard of the sign-in is taken as it stands for
/// work no app-server stands behind: Codex may have been signed in
/// differently since, in a terminal.
const FRESH: Duration = Duration::from_secs(120);

static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);
static SUBSCRIPTION_USE: std::sync::RwLock<Option<SubscriptionUse>> = std::sync::RwLock::new(None);

/// Remembers `codexSubscriptionUse` of settings as loaded or saved.
pub fn remember_settings(settings: &ServerSettings) {
    *SUBSCRIPTION_USE.write().unwrap_or_else(|e| e.into_inner()) =
        settings.codex_subscription_use.clone();
}

/// `codexSubscriptionUse`: `attended` unless settings say otherwise.
pub fn subscription_use() -> SubscriptionUse {
    SUBSCRIPTION_USE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or(SubscriptionUse::Attended)
}

/// The kind of account an `account/read` answer names.
fn kind_of(answer: &Value) -> Kind {
    match answer.get("account") {
        None => Kind::Unknown,
        Some(Value::Null) => Kind::SignedOut,
        Some(account) => match account["type"].as_str() {
            Some("chatgpt") => Kind::Plan,
            Some("apiKey" | "amazonBedrock" | "gcp") => Kind::ByUse,
            _ => Kind::Unknown,
        },
    }
}

/// Asks the app-server behind `rpc` who is signed in, and keeps the answer.
/// Nothing is renewed for it (`refreshToken` is left out).
pub async fn read(rpc: &RpcClient) -> Kind {
    let kind = match rpc.request("account/read", json!({})).await {
        Ok(answer) => kind_of(&answer),
        Err(_) => Kind::Unknown,
    };
    if kind != Kind::Unknown {
        *crate::util::locked(&KEPT) = Some(Kept {
            kind,
            asked: true,
            at: Instant::now(),
        });
    }
    kind
}

/// What `codex login status` printed (`chatgpt`, `apiKey`, or signed out).
/// An account of another kind than the one kept replaces it; of the same
/// kind, what Codex itself said of it stands.
pub fn remember_status(auth_type: Option<&str>) {
    let kind = match auth_type {
        Some("chatgpt") => Kind::Plan,
        Some("apiKey") => Kind::ByUse,
        Some(_) => Kind::Unknown,
        None => Kind::SignedOut,
    };
    let mut kept = crate::util::locked(&KEPT);
    let asked = kept.as_ref().is_some_and(|k| k.asked && k.kind == kind);
    *kept = Some(Kept {
        kind,
        asked,
        at: Instant::now(),
    });
}

/// The last answer is no longer trusted (Codex said the account changed).
pub fn forget() {
    *crate::util::locked(&KEPT) = None;
}

/// The account as last heard of.
pub fn kept() -> Kind {
    crate::util::locked(&KEPT)
        .as_ref()
        .map(|k| k.kind)
        .unwrap_or_default()
}

/// Whether Codex itself has said who is signed in since the last change.
pub fn asked() -> bool {
    crate::util::locked(&KEPT).as_ref().is_some_and(|k| k.asked)
}

/// Whether work of this kind (`attended`: a person sent it) may run on the
/// account last heard of, and what to say if not.
pub fn allows(attended: bool) -> Result<(), String> {
    allows_under(kept(), &subscription_use(), attended)
}

/// [`allows`] for work no app-server stands behind (a `codex exec`, a
/// handoff being considered): where a ChatGPT plan may not pay for it and the
/// sign-in was last looked at a while ago, `codex login status` is run first.
pub async fn allows_now(attended: bool) -> Result<(), String> {
    if subscription_use().allows(attended) {
        return Ok(());
    }
    let fresh = crate::util::locked(&KEPT)
        .as_ref()
        .is_some_and(|k| k.at.elapsed() < FRESH);
    if !fresh {
        crate::providers::codex_sign_in_now().await;
    }
    allows(attended)
}

/// [`allows`] for an account of `kind` under `codexSubscriptionUse` as `setting` has it.
pub fn allows_under(kind: Kind, setting: &SubscriptionUse, attended: bool) -> Result<(), String> {
    // A plan may pay for this: whose account it is changes nothing.
    if setting.allows(attended) {
        return Ok(());
    }
    match kind {
        Kind::ByUse => Ok(()),
        // Where the turns a person sends do run, the refused work was not one of them.
        Kind::Plan => Err(if setting.allows(true) {
            PLAN_UNATTENDED
        } else {
            PLAN_REFUSED
        }
        .to_owned()),
        Kind::SignedOut => Err(SIGNED_OUT.to_owned()),
        Kind::Unknown => Err(NOT_KNOWN.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::SubscriptionUse::{Always, Attended, Never};

    #[test]
    fn a_plan_pays_only_for_what_the_setting_names() {
        let runs = |kind, setting: &SubscriptionUse| {
            (
                allows_under(kind, setting, true).is_ok(),
                allows_under(kind, setting, false).is_ok(),
            )
        };
        assert_eq!(
            runs(Kind::Plan, &Attended),
            (true, false),
            "a person's turn, not what the server starts"
        );
        assert_eq!(runs(Kind::Plan, &Never), (false, false));
        assert_eq!(runs(Kind::Plan, &Always), (true, true));
        for setting in [Never, Attended, Always] {
            assert_eq!(
                runs(Kind::ByUse, &setting),
                (true, true),
                "billing by use is never held back"
            );
        }
        assert_eq!(
            runs(Kind::Unknown, &Attended),
            (true, false),
            "an account nobody named is taken for a plan"
        );
        assert_eq!(runs(Kind::SignedOut, &Never), (false, false));
        assert_eq!(
            allows_under(Kind::Plan, &Attended, false).unwrap_err(),
            PLAN_UNATTENDED
        );
        assert_eq!(
            allows_under(Kind::Plan, &Never, true).unwrap_err(),
            PLAN_REFUSED
        );
        assert_eq!(
            allows_under(Kind::Plan, &SubscriptionUse::from("sometimes"), true).unwrap_err(),
            PLAN_REFUSED,
            "a value this build does not know allows nothing"
        );
    }

    #[test]
    fn the_account_is_read_from_what_codex_answers() {
        assert_eq!(
            kind_of(
                &json!({ "account": { "type": "chatgpt", "planType": "plus" }, "requiresOpenaiAuth": true })
            ),
            Kind::Plan
        );
        assert_eq!(
            kind_of(&json!({ "account": { "type": "apiKey" } })),
            Kind::ByUse
        );
        assert_eq!(
            kind_of(&json!({ "account": { "type": "amazonBedrock" } })),
            Kind::ByUse
        );
        assert_eq!(
            kind_of(&json!({ "account": null, "requiresOpenaiAuth": true })),
            Kind::SignedOut
        );
        assert_eq!(
            kind_of(&json!({ "account": { "type": "somethingNew" } })),
            Kind::Unknown
        );
        assert_eq!(
            kind_of(&json!({})),
            Kind::Unknown,
            "no answer about the account is not a signed-out one"
        );
    }
}
