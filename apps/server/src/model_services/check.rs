//! Connection checks and model lookups against a service's endpoints.
//!
//! A check sends the smallest request each agent would make: one Messages
//! request per model Claude Code's roles use, one Responses request with
//! Codex's first model. It may cost the account a token or two. Answers are
//! read up to a size limit, redirects are not followed (a key is never sent
//! to an address the user did not enter), and no message ever contains the
//! key, even where the service echoes it.

use super::{CLAUDE, CODEX};
use domovoi_model::typed::{
    ModelServiceAuth, ModelServiceCheck, ModelServiceEndpoints, ModelServiceModel,
};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const DISCOVER_TIMEOUT: Duration = Duration::from_secs(20);
const CHECK_TIMEOUT_REMOTE: Duration = Duration::from_secs(20);
const CHECK_TIMEOUT_LOCAL: Duration = Duration::from_secs(90);
const MAX_BODY: usize = 256 * 1024;
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// What a check is run on.
pub struct Target {
    pub label: String,
    pub endpoints: ModelServiceEndpoints,
    pub models: Vec<ModelServiceModel>,
    pub credential: Option<String>,
    /// The preset it was made from, whose advice explains vendor errors.
    pub preset: Option<String>,
}

impl Target {
    fn models_for(&self, driver: &str) -> impl Iterator<Item = &ModelServiceModel> {
        let driver = driver.to_owned();
        self.models.iter().filter(move |m| m.offered_to(&driver))
    }

    /// The distinct models Claude Code would ask for: its roles, or its
    /// first model when it has none. A `[1m]` suffix is Claude Code's own
    /// mark for a million-token context, removed before it sends the
    /// request, so the check sends the model without it too.
    fn claude_models(&self) -> Vec<String> {
        let roles = self
            .endpoints
            .anthropic
            .as_ref()
            .and_then(|a| a.roles.clone());
        let mut models: Vec<String> = match roles {
            Some(r) => [Some(r.main), r.opus, r.sonnet, r.haiku, r.subagent]
                .into_iter()
                .flatten()
                .collect(),
            None => self
                .models_for(CLAUDE)
                .take(1)
                .map(|m| m.id.clone())
                .collect(),
        };
        for model in &mut models {
            if let Some(at) = model
                .to_ascii_lowercase()
                .strip_suffix("[1m]")
                .map(str::len)
            {
                model.truncate(at);
            }
        }
        let mut seen = std::collections::HashSet::new();
        models.retain(|m| seen.insert(m.clone()));
        models
    }
}

pub(super) fn client_with_timeout(timeout: Duration) -> Result<reqwest::Client, String> {
    // Installed once per process; a second install is refused harmlessly.
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("Could not prepare the check: {e}"))
}

fn check_timeout(url: &str) -> Duration {
    if reqwest::Url::parse(url)
        .ok()
        .is_some_and(|u| super::endpoint::is_local(&u))
    {
        CHECK_TIMEOUT_LOCAL
    } else {
        CHECK_TIMEOUT_REMOTE
    }
}

pub(super) fn authorize(
    request: reqwest::RequestBuilder,
    driver: &str,
    target: &Target,
) -> reqwest::RequestBuilder {
    let Some(key) = target.credential.as_deref().filter(|k| !k.is_empty()) else {
        return request;
    };
    let api_key = driver == CLAUDE
        && target
            .endpoints
            .anthropic
            .as_ref()
            .is_some_and(|a| a.auth == ModelServiceAuth::ApiKey);
    if api_key {
        request.header("x-api-key", key)
    } else {
        request.bearer_auth(key)
    }
}

/// A body, cut at the size limit.
pub(super) async fn body(response: reqwest::Response) -> String {
    let bytes = response.bytes().await.unwrap_or_default();
    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).into_owned()
}

/// What the service said went wrong, without the key, and the preset's
/// advice for its error code where it has some.
fn detail(body: &str, key: Option<&str>, preset: Option<&str>) -> String {
    let Some(said) = super::failures::vendor_error(body) else {
        return String::new();
    };
    let hint = said
        .code
        .as_deref()
        .and_then(|code| preset.and_then(|p| super::presets::hint(p, code)));
    let text = match hint {
        Some(hint) => format!("{} {hint}", said.text()),
        None => said.text(),
    };
    match key.filter(|k| k.len() >= 4) {
        Some(key) => text.replace(key, "…"),
        None => text,
    }
}

/// The message for a refused request. Where the service says what went
/// wrong its words lead: vendors reuse statuses loosely (Z.ai answers an
/// empty balance with 429), so the status only speaks when they do not.
pub fn refused(
    label: &str,
    model: &str,
    status: u16,
    body: &str,
    key: Option<&str>,
    preset: Option<&str>,
) -> String {
    let said = detail(body, key, preset);
    match status {
        401 | 403 => format!("{label} rejected the API key."),
        404 => format!("{label} does not know {model}, or the address is not its API. Check both."),
        _ if !said.is_empty() => format!("{label} refused the request: {said}"),
        402 => format!("The {label} account has insufficient balance."),
        429 => format!("{label} rate-limited the request. Try again later."),
        500..=599 => format!("{label} is temporarily unavailable (HTTP {status})."),
        _ => format!("{label} refused the request (HTTP {status})."),
    }
}

pub(super) fn unreachable(label: &str, error: &reqwest::Error) -> String {
    if error.is_timeout() {
        format!("{label} did not answer in time.")
    } else if error.is_redirect() || error.status().is_some_and(|s| s.is_redirection()) {
        format!("{label} answered with a redirect: check the address.")
    } else {
        format!("Could not reach {label} from the server.")
    }
}

#[derive(Serialize)]
struct MessagesProbe<'a> {
    model: &'a str,
    max_tokens: u32,
    messages: [ProbeMessage<'a>; 1],
}

#[derive(Serialize)]
struct ProbeMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ResponsesProbe<'a> {
    model: &'a str,
    input: &'a str,
    max_output_tokens: u32,
}

const PROBE: &str = "Reply with OK.";

#[derive(Deserialize)]
struct MessageShape {
    #[serde(rename = "type")]
    kind: String,
    #[expect(dead_code, reason = "only its presence as a list is checked")]
    content: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct ResponseShape {
    #[serde(default)]
    object: Option<String>,
    #[serde(default)]
    output: Option<Vec<IgnoredAny>>,
}

/// Whether a successful answer is the protocol's, not a proxy's page.
pub fn shaped(driver: &str, body: &str) -> bool {
    match driver {
        CLAUDE => serde_json::from_str::<MessageShape>(body).is_ok_and(|m| m.kind == "message"),
        _ => serde_json::from_str::<ResponseShape>(body)
            .is_ok_and(|r| r.object.as_deref() == Some("response") || r.output.is_some()),
    }
}

fn outcome(ok: bool, message: String) -> ModelServiceCheck {
    ModelServiceCheck {
        ok,
        at: crate::time_fmt::iso_now(),
        message,
    }
}

/// Checks the endpoint `driver` uses.
pub async fn check(target: &Target, driver: &str) -> ModelServiceCheck {
    let label = &target.label;
    let key = target.credential.as_deref();
    let timeout = match driver {
        CLAUDE => target
            .endpoints
            .anthropic
            .as_ref()
            .map(|e| check_timeout(&e.url))
            .unwrap_or(CHECK_TIMEOUT_REMOTE),
        CODEX => target
            .endpoints
            .responses
            .as_ref()
            .map(|e| check_timeout(&e.url))
            .unwrap_or(CHECK_TIMEOUT_REMOTE),
        _ => CHECK_TIMEOUT_REMOTE,
    };
    let client = match client_with_timeout(timeout) {
        Ok(client) => client,
        Err(message) => return outcome(false, message),
    };
    let requests: Vec<(String, reqwest::RequestBuilder)> = match driver {
        CLAUDE => {
            let Some(endpoint) = &target.endpoints.anthropic else {
                return outcome(false, format!("{label} has no address for Claude Code."));
            };
            let models = target.claude_models();
            if models.is_empty() {
                return outcome(
                    false,
                    "Add a model for Claude Code to check its address.".into(),
                );
            }
            models
                .into_iter()
                .map(|model| {
                    let request = client
                        .post(format!("{}/v1/messages", endpoint.url))
                        .header("anthropic-version", ANTHROPIC_VERSION)
                        .json(&MessagesProbe {
                            model: &model,
                            max_tokens: 1,
                            messages: [ProbeMessage {
                                role: "user",
                                content: PROBE,
                            }],
                        });
                    (model, authorize(request, driver, target))
                })
                .collect()
        }
        CODEX => {
            let Some(endpoint) = &target.endpoints.responses else {
                return outcome(false, format!("{label} has no address for Codex."));
            };
            let Some(model) = target.models_for(CODEX).next() else {
                return outcome(false, "Add a model for Codex to check its address.".into());
            };
            let request =
                client
                    .post(format!("{}/responses", endpoint.url))
                    .json(&ResponsesProbe {
                        model: &model.id,
                        input: PROBE,
                        max_output_tokens: 16,
                    });
            vec![(model.id.clone(), authorize(request, driver, target))]
        }
        _ => return outcome(false, "Unknown agent.".into()),
    };
    let count = requests.len();
    for (model, request) in requests {
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => return outcome(false, unreachable(label, &error)),
        };
        let status = response.status();
        if status.is_redirection() {
            return outcome(
                false,
                format!("{label} answered with a redirect: check the address."),
            );
        }
        let text = body(response).await;
        if !status.is_success() {
            let mut message = refused(
                label,
                &model,
                status.as_u16(),
                &text,
                key,
                target.preset.as_deref(),
            );
            if driver == CODEX
                && status.as_u16() == 404
                && target.preset.as_deref() == Some(super::omlx::PRESET_ID)
            {
                message.push_str(" This oMLX server did not answer /v1/responses; update oMLX to a version with Responses API support, or disable Codex for this service.");
            }
            return outcome(false, message);
        }
        if !shaped(driver, &text) {
            // Some vendors answer an error with a success status.
            let said = detail(&text, key, target.preset.as_deref());
            if !said.is_empty() {
                return outcome(false, format!("{label} refused the request: {said}"));
            }
            return outcome(
                false,
                format!(
                    "{label} answered, but not with a valid API response. Check the address or any proxy in front of it."
                ),
            );
        }
    }
    let what = if count == 1 {
        "the model"
    } else {
        "every model Claude Code uses"
    };
    outcome(true, format!("{label} accepted the key and {what}."))
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    max_model_len: Option<u64>,
}

fn shared_omlx_origin(target: &Target) -> bool {
    target.preset.as_deref() == Some(super::omlx::PRESET_ID)
        && target
            .endpoints
            .anthropic
            .as_ref()
            .zip(target.endpoints.responses.as_ref())
            .is_some_and(|(a, r)| {
                let trimmed = r.url.trim_end_matches('/');
                let root = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
                super::omlx::same_origin(&a.url, root)
            })
}

fn parse_listed_models(text: &str, agents: Option<Vec<String>>, label: &str) -> Result<Vec<ModelServiceModel>, String> {
    let list: ModelList = serde_json::from_str(text)
        .map_err(|_| format!("{label} does not list its models in a form this server reads."))?;
    let mut models: Vec<ModelServiceModel> = list
        .data
        .into_iter()
        .filter(|m| !m.id.trim().is_empty() && m.id.len() <= 200)
        .map(|m| ModelServiceModel {
            label: m
                .display_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| m.id.clone()),
            context_window: m
                .context_window
                .or(m.context_length)
                .or(m.max_model_len)
                .filter(|w| *w > 0),
            agents: agents.clone(),
            id: m.id,
            ..Default::default()
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    models.truncate(500);
    Ok(models)
}

/// The models `driver`'s endpoint lists (`GET …/models`, preferring
/// `/v1/models/status` for oMLX).
pub async fn discover(target: &Target, driver: &str) -> Result<Vec<ModelServiceModel>, String> {
    let label = &target.label;
    let url = match driver {
        CLAUDE => target
            .endpoints
            .anthropic
            .as_ref()
            .map(|a| format!("{}/v1/models", a.url)),
        CODEX => target
            .endpoints
            .responses
            .as_ref()
            .map(|r| format!("{}/models", r.url)),
        _ => None,
    }
    .ok_or_else(|| format!("{label} has no address for that agent."))?;
    let client = client_with_timeout(DISCOVER_TIMEOUT)?;
    let agents = if shared_omlx_origin(target) {
        None
    } else {
        Some(vec![driver.to_owned()])
    };
    if target.preset.as_deref() == Some(super::omlx::PRESET_ID) {
        let base_url = match driver {
            CLAUDE => target.endpoints.anthropic.as_ref().map(|a| a.url.as_str()),
            CODEX => target.endpoints.responses.as_ref().map(|r| {
                let trimmed = r.url.trim_end_matches('/');
                trimmed.strip_suffix("/v1").unwrap_or(trimmed)
            }),
            _ => None,
        };
        if let Some(base_url) = base_url
            && let Some(models) =
                super::omlx::fetch_status_models(&client, base_url, driver, target, agents.clone())
                    .await?
        {
            return Ok(models);
        }
    }
    let mut request = client.get(url);
    if driver == CLAUDE {
        request = request.header("anthropic-version", ANTHROPIC_VERSION);
    }
    let response = authorize(request, driver, target)
        .send()
        .await
        .map_err(|e| unreachable(label, &e))?;
    let status = response.status();
    let text = body(response).await;
    if !status.is_success() {
        return Err(refused(
            label,
            "the model list",
            status.as_u16(),
            &text,
            target.credential.as_deref(),
            target.preset.as_deref(),
        ));
    }
    parse_listed_models(&text, agents, label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_status_with_the_wrong_body_is_not_a_valid_check() {
        assert!(!shaped(CLAUDE, "<html>proxy page</html>"));
        assert!(shaped(CLAUDE, r#"{"type":"message","content":[]}"#));
        assert!(!shaped(CLAUDE, r#"{"type":"error","content":[]}"#));
        assert!(shaped(CODEX, r#"{"object":"response","output":[]}"#));
        assert!(shaped(CODEX, r#"{"id":"r","output":[]}"#));
        assert!(!shaped(CODEX, r#"{"choices":[]}"#));
    }

    #[test]
    fn refusals_are_actionable_and_never_echo_a_key() {
        assert_eq!(
            refused(
                "DeepSeek",
                "m",
                401,
                r#"{"error":{"message":"bad sk-secret"}}"#,
                Some("sk-secret"),
                None
            ),
            "DeepSeek rejected the API key."
        );
        assert!(refused("Z.ai", "glm-5.4", 404, "{}", None, None).contains("glm-5.4"));
        let echoed = refused(
            "X",
            "m",
            400,
            r#"{"error":{"message":"key sk-secret-1234 is malformed"}}"#,
            Some("sk-secret-1234"),
            None,
        );
        assert!(!echoed.contains("sk-secret-1234"), "{echoed}");
        assert!(echoed.contains("malformed"));
        let text_error = refused("X", "m", 400, r#"{"error":"plain text"}"#, None, None);
        assert!(text_error.ends_with("plain text"));
        assert_eq!(
            refused("X", "m", 429, "", None, None),
            "X rate-limited the request. Try again later."
        );
    }

    #[test]
    fn a_429_that_is_not_a_rate_limit_says_what_the_service_said() {
        let body = r#"{"type":"error","error":{"type":"rate_limit_error","code":"1113","message":"[1113][Insufficient balance or no resource package. Please recharge.][2026]"}}"#;
        let message = refused("Z.ai (GLM)", "glm-5.4", 429, body, None, Some("zai"));
        assert!(
            message.starts_with("Z.ai (GLM) refused the request: Insufficient balance or no resource package. Please recharge. (code 1113) "),
            "{message}"
        );
        assert!(message.contains("Coding Plan"), "{message}");
        assert!(!message.contains("rate-limited"), "{message}");
        // No advice from another preset, or none.
        assert!(refused("X", "m", 429, body, None, Some("deepseek")).ends_with("(code 1113)"));
        assert!(refused("X", "m", 429, body, None, None).ends_with("(code 1113)"));
    }

    #[test]
    fn claude_checks_each_distinct_role_model_once() {
        let target = Target {
            label: "X".into(),
            endpoints: ModelServiceEndpoints {
                anthropic: Some(domovoi_model::typed::ModelServiceAnthropicEndpoint {
                    url: "https://x.test".into(),
                    roles: Some(domovoi_model::typed::ModelServiceClaudeRoles {
                        main: "big[1m]".into(),
                        opus: Some("big".into()),
                        haiku: Some("small".into()),
                        subagent: Some("small".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                responses: None,
            },
            models: vec![],
            credential: None,
            preset: None,
        };
        // Sent as Claude Code sends it: without its 1M-context mark.
        assert_eq!(target.claude_models(), vec!["big", "small"]);
    }

    #[test]
    fn parses_max_model_len_and_uses_longer_timeout_for_local_endpoints() {
        let models = parse_listed_models(
            r#"{"data":[{"id":"qwen","max_model_len":65536},{"id":"other","context_length":32768,"max_model_len":16384}]}"#,
            None,
            "oMLX",
        )
        .unwrap();
        assert_eq!(models[0].id, "other");
        assert_eq!(models[0].context_window, Some(32768));
        assert_eq!(models[1].id, "qwen");
        assert_eq!(models[1].context_window, Some(65536));
        assert!(models.iter().all(|m| m.agents.is_none()));

        assert_eq!(check_timeout("http://127.0.0.1:8000"), CHECK_TIMEOUT_LOCAL);
        assert_eq!(check_timeout("http://localhost:8000/v1"), CHECK_TIMEOUT_LOCAL);
        assert_eq!(
            check_timeout("https://api.deepseek.com/anthropic"),
            CHECK_TIMEOUT_REMOTE
        );
    }

    #[test]
    fn shared_omlx_origin_matches_same_host_dual_endpoint_only() {
        let omlx = Target {
            label: "oMLX".into(),
            endpoints: ModelServiceEndpoints {
                anthropic: Some(domovoi_model::typed::ModelServiceAnthropicEndpoint {
                    url: "http://localhost:8000".into(),
                    ..Default::default()
                }),
                responses: Some(domovoi_model::typed::ModelServiceResponsesEndpoint {
                    url: "http://127.0.0.1:8000/v1".into(),
                }),
            },
            models: vec![],
            credential: None,
            preset: Some("omlx".into()),
        };
        assert!(shared_omlx_origin(&omlx));

        let other_preset = Target {
            preset: Some("custom".into()),
            ..omlx
        };
        assert!(!shared_omlx_origin(&other_preset));
    }

    #[tokio::test]
    async fn codex_404_on_omlx_explains_responses_api_requirement() {
        use axum::{Router, http::StatusCode, routing::post};
        let app = Router::new().route(
            "/v1/responses",
            post(|| async { (StatusCode::NOT_FOUND, "{}") }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let target = Target {
            label: "oMLX".into(),
            endpoints: ModelServiceEndpoints {
                anthropic: None,
                responses: Some(domovoi_model::typed::ModelServiceResponsesEndpoint {
                    url: format!("http://127.0.0.1:{}/v1", addr.port()),
                }),
            },
            models: vec![ModelServiceModel {
                id: "qwen".into(),
                label: "Qwen".into(),
                ..Default::default()
            }],
            credential: None,
            preset: Some("omlx".into()),
        };
        let result = check(&target, CODEX).await;
        assert!(!result.ok);
        assert!(result.message.contains("/v1/responses"), "{}", result.message);
        task.abort();
    }
}
