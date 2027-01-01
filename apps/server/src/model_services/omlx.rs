//! oMLX local server detection and `/v1/models/status` metadata support.
//!
//! Detection runs strictly on demand (the **Detect oMLX** button in server
//! settings or `domovoi-server services detect`). It never runs at startup,
//! when opening Settings, on `LoadLimits`, or inside `picker_models`.
//!
//! When triggered, it probes:
//! 1. Local endpoints of any already-saved `omlx` services.
//! 2. Non-secret host/port settings from `~/.omlx/settings.json` (never
//!    reading `api_key`, `sub_keys`, `admin_key`, or any credential).
//! 3. Optional `DOMOVOI_OMLX_URL` (local-only) and `OMLX_PORT` overrides.
//! 4. Default port `8000` (`127.0.0.1`, falling back to `[::1]` on connect failure).
//!
//! No credentials are sent during detection, redirects are never followed,
//! and nothing is written to `model-services.json` until the user saves.

use super::endpoint::{self, Protocol};
use super::store::Stored;
use domovoi_model::typed::{
    DetectedModelService, DetectedModelServiceList, ModelServiceAnthropicEndpoint,
    ModelServiceAuth, ModelServiceEndpoints, ModelServiceModel, ModelServiceResponsesEndpoint,
};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

pub const PRESET_ID: &str = "omlx";
const DEFAULT_PORT: u16 = 8000;
const DETECT_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_BODY: usize = 256 * 1024;
const MAX_SETTINGS_BYTES: u64 = 256 * 1024;
const MAX_MODELS: usize = 500;

/// Allowlisted non-secret fields from `~/.omlx/settings.json`.
/// Secret keys (`auth.api_key`, `sub_keys`, `admin_key`, etc.) are
/// intentionally absent and discarded by serde during parsing.
#[derive(Default, Deserialize)]
struct OmlxSettingsFile {
    #[serde(default)]
    server: Option<OmlxServerSection>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    skip_api_key_verification: Option<bool>,
    #[serde(default)]
    auth: Option<OmlxAuthSection>,
    #[serde(default)]
    model: Option<OmlxModelSection>,
}

#[derive(Default, Deserialize)]
struct OmlxServerSection {
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
}

#[derive(Default, Deserialize)]
struct OmlxAuthSection {
    // Intentionally excludes api_key, sub_keys, and admin_key.
    #[serde(default)]
    allow_unauthenticated_inference: Option<bool>,
}

#[derive(Default, Deserialize)]
struct OmlxModelSection {
    #[serde(default)]
    default_model: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct OmlxLocalSettings {
    host: Option<String>,
    port: Option<u16>,
    default_model: Option<String>,
    unauthenticated_hint: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    bases: Vec<String>,
    source: &'static str,
}

#[derive(Deserialize)]
struct StatusList {
    #[serde(default)]
    object: Option<String>,
    data: Vec<StatusEntry>,
}

#[derive(Deserialize)]
struct StatusEntry {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    owned_by: Option<String>,
    #[serde(default)]
    model_type: Option<String>,
    #[serde(default)]
    loaded: Option<bool>,
    #[serde(default)]
    is_loading: Option<bool>,
    #[serde(default)]
    max_context_window: Option<u64>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    max_model_len: Option<u64>,
    #[serde(default)]
    status: Option<StatusDetail>,
}

#[derive(Deserialize)]
struct StatusDetail {
    #[serde(default)]
    model_type: Option<String>,
    #[serde(default)]
    loaded: Option<bool>,
    #[serde(default)]
    is_loading: Option<bool>,
    #[serde(default)]
    max_context_window: Option<u64>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    max_model_len: Option<u64>,
}

#[derive(Deserialize)]
struct PlainModelList {
    data: Vec<PlainModelEntry>,
}

#[derive(Deserialize)]
struct PlainModelEntry {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    owned_by: Option<String>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    max_model_len: Option<u64>,
}

#[derive(Deserialize)]
struct HealthBody {
    #[serde(default)]
    status: Option<String>,
}

#[derive(Deserialize)]
struct DetailErrorBody {
    #[expect(dead_code, reason = "only presence of the FastAPI detail field is checked")]
    detail: serde::de::IgnoredAny,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedModels {
    models: Vec<ModelServiceModel>,
    loaded_model_count: u32,
    default_model: Option<String>,
}

enum ProbeOutcome {
    Detected {
        base_url: String,
        auth_required: bool,
        parsed: ParsedModels,
    },
    NotDetected {
        connect_error: bool,
    },
}

fn clean_model_id(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
}

fn read_local_settings(path: &Path) -> Option<OmlxLocalSettings> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SETTINGS_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let parsed: OmlxSettingsFile = match serde_json::from_str(&text) {
        Ok(file) => file,
        Err(_) => {
            tracing::debug!("could not parse ~/.omlx/settings.json as JSON; ignoring it");
            return None;
        }
    };
    let (server_host, server_port) = parsed
        .server
        .map(|s| (s.host, s.port))
        .unwrap_or((None, None));
    let host = server_host
        .or(parsed.host)
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty());
    let port = server_port.or(parsed.port).filter(|p| *p > 0);
    let default_model = clean_model_id(parsed.model.and_then(|m| m.default_model));
    let unauthenticated_hint = parsed.skip_api_key_verification == Some(true)
        || parsed
            .auth
            .and_then(|a| a.allow_unauthenticated_inference)
            == Some(true);
    Some(OmlxLocalSettings {
        host,
        port,
        default_model,
        unauthenticated_hint,
    })
}

/// Canonical `(scheme, host_or_loopback, port)` key for origin matching.
fn origin_key(raw: &str) -> Option<(String, String, u16)> {
    let url = url::Url::parse(raw.trim()).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let port = url.port_or_known_default()?;
    let host = match url.host()? {
        url::Host::Ipv4(ip) if ip.is_loopback() => "loopback".to_owned(),
        url::Host::Ipv6(ip) if ip.is_loopback() => "loopback".to_owned(),
        url::Host::Domain(name) => {
            let lower = name.trim_end_matches('.').to_ascii_lowercase();
            if lower == "localhost" {
                "loopback".to_owned()
            } else {
                lower
            }
        }
        url::Host::Ipv4(ip) => ip.to_string(),
        url::Host::Ipv6(ip) => ip.to_string(),
    };
    Some((scheme, host, port))
}

/// Whether two URLs refer to the same origin, normalizing `localhost`,
/// `127.0.0.1`, and `[::1]` to a single loopback identity.
pub fn same_origin(a: &str, b: &str) -> bool {
    origin_key(a).is_some() && origin_key(a) == origin_key(b)
}

/// Whether a saved endpoint URL matches a detected local root URL (strips a
/// single trailing `/v1` when comparing a Responses URL).
pub fn same_local_origin(detected_base: &str, saved_endpoint: &str) -> bool {
    let trimmed = saved_endpoint.trim().trim_end_matches('/');
    let root = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    same_origin(detected_base, root)
}

/// Builds a root URL from a host and port if the result is a valid local URL.
fn local_root_url(host: &str, port: u16) -> Option<String> {
    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let candidate = format!("http://{formatted_host}:{port}");
    let normalized = endpoint::validate(&candidate, Protocol::Anthropic).ok()?;
    let parsed = url::Url::parse(&normalized).ok()?;
    endpoint::is_local(&parsed).then_some(normalized)
}

fn loopback_pair(port: u16, ipv6_first: bool) -> Vec<String> {
    let v4 = format!("http://127.0.0.1:{port}");
    let v6 = format!("http://[::1]:{port}");
    if ipv6_first {
        vec![v6, v4]
    } else {
        vec![v4, v6]
    }
}

fn push_candidate(out: &mut Vec<Candidate>, seen: &mut HashSet<(String, String, u16)>, bases: Vec<String>, source: &'static str) {
    let mut kept = Vec::new();
    for base in bases {
        let Some(key) = origin_key(&base) else {
            continue;
        };
        if seen.insert(key) {
            kept.push(base);
        }
    }
    if !kept.is_empty() {
        out.push(Candidate {
            bases: kept,
            source,
        });
    }
}

fn saved_omlx_root(service: &Stored) -> Option<String> {
    if service.preset_id.as_deref() != Some(PRESET_ID) {
        return None;
    }
    let raw = service
        .endpoints
        .anthropic
        .as_ref()
        .map(|a| a.url.as_str())
        .or_else(|| {
            service
                .endpoints
                .responses
                .as_ref()
                .map(|r| r.url.trim_end_matches('/').strip_suffix("/v1").unwrap_or(r.url.trim_end_matches('/')))
        })?;
    let normalized = endpoint::validate(raw, Protocol::Anthropic).ok()?;
    let parsed = url::Url::parse(&normalized).ok()?;
    endpoint::is_local(&parsed).then_some(normalized)
}

fn candidate_targets(
    saved_services: &[Stored],
    settings: Option<&OmlxLocalSettings>,
    env_url: Option<&str>,
    env_port: Option<&str>,
    include_default_port: bool,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for service in saved_services {
        if let Some(root) = saved_omlx_root(service) {
            push_candidate(&mut out, &mut seen, vec![root], "saved service");
        }
    }

    if let Some(settings) = settings {
        let port = settings.port.unwrap_or(DEFAULT_PORT);
        let bases = match settings.host.as_deref() {
            None | Some("") | Some("0.0.0.0") => loopback_pair(port, false),
            Some("::") => loopback_pair(port, true),
            Some(host) => local_root_url(host, port).into_iter().collect(),
        };
        push_candidate(&mut out, &mut seen, bases, "~/.omlx/settings.json");
    }

    if let Some(raw) = env_url.map(str::trim).filter(|s| !s.is_empty()) {
        match endpoint::validate(raw, Protocol::Anthropic)
            .ok()
            .and_then(|norm| {
                let parsed = url::Url::parse(&norm).ok()?;
                endpoint::is_local(&parsed).then_some(norm)
            }) {
            Some(valid) => push_candidate(&mut out, &mut seen, vec![valid], "DOMOVOI_OMLX_URL"),
            None => tracing::warn!("ignoring non-local or invalid DOMOVOI_OMLX_URL"),
        }
    }

    if let Some(port) = env_port
        .map(str::trim)
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|p| *p > 0)
    {
        push_candidate(
            &mut out,
            &mut seen,
            loopback_pair(port, false),
            "OMLX_PORT",
        );
    }

    if include_default_port {
        push_candidate(
            &mut out,
            &mut seen,
            loopback_pair(DEFAULT_PORT, false),
            "default port 8000",
        );
    }

    out
}

fn is_chat_model(model_type: Option<&str>) -> bool {
    match model_type {
        None => true,
        Some(kind) => matches!(kind.trim().to_ascii_lowercase().as_str(), "" | "llm" | "vlm"),
    }
}

fn parse_status_models(
    list: StatusList,
    default_model: Option<&str>,
    agents: Option<Vec<String>>,
) -> Option<ParsedModels> {
    let has_omlx_fingerprint = list.data.iter().any(|entry| {
        let nested = entry.status.as_ref();
        entry
            .owned_by
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("omlx"))
            || entry.model_type.is_some()
            || entry.max_context_window.is_some()
            || entry.loaded.is_some()
            || entry.is_loading.is_some()
            || nested.is_some_and(|s| {
                s.model_type.is_some()
                    || s.max_context_window.is_some()
                    || s.loaded.is_some()
                    || s.is_loading.is_some()
            })
    });
    if !has_omlx_fingerprint {
        return None;
    }

    let mut rows: Vec<(bool, bool, ModelServiceModel)> = Vec::new();
    let mut loaded_model_count: u32 = 0;
    for entry in list.data {
        let id = entry.id.trim();
        if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
            continue;
        }
        let nested = entry.status.as_ref();
        let model_type = nested
            .and_then(|s| s.model_type.as_deref())
            .or(entry.model_type.as_deref());
        if !is_chat_model(model_type) {
            continue;
        }
        let loaded = nested
            .and_then(|s| s.loaded)
            .or(entry.loaded)
            .unwrap_or(false);
        if loaded {
            loaded_model_count = loaded_model_count.saturating_add(1);
        }
        let context_window = nested
            .and_then(|s| s.max_context_window)
            .or(entry.max_context_window)
            .or_else(|| nested.and_then(|s| s.context_window))
            .or(entry.context_window)
            .or_else(|| nested.and_then(|s| s.context_length))
            .or(entry.context_length)
            .or_else(|| nested.and_then(|s| s.max_model_len))
            .or(entry.max_model_len)
            .filter(|w| *w > 0);
        let is_default = default_model.is_some_and(|d| d == id);
        rows.push((
            loaded,
            is_default,
            ModelServiceModel {
                id: id.to_owned(),
                label: entry
                    .display_name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| id.to_owned()),
                description: None,
                context_window,
                reasoning_efforts: None,
                agents: agents.clone(),
            },
        ));
    }
    // Loaded models first, then `~/.omlx/settings.json`'s default_model, then id.
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for (_, _, model) in rows {
        if seen.insert(model.id.clone()) {
            models.push(model);
        }
    }
    models.truncate(MAX_MODELS);
    let matched_default = default_model
        .filter(|d| models.iter().any(|m| m.id == *d))
        .map(str::to_owned);
    Some(ParsedModels {
        models,
        loaded_model_count,
        default_model: matched_default,
    })
}

fn parse_plain_omlx_models(
    list: PlainModelList,
    default_model: Option<&str>,
    agents: Option<Vec<String>>,
) -> Option<ParsedModels> {
    if !list
        .data
        .iter()
        .any(|m| m.owned_by.as_deref().is_some_and(|o| o.eq_ignore_ascii_case("omlx")))
    {
        return None;
    }
    let mut models: Vec<ModelServiceModel> = list
        .data
        .into_iter()
        .filter(|m| {
            let id = m.id.trim();
            !id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control)
        })
        .map(|m| ModelServiceModel {
            id: m.id.clone(),
            label: m
                .display_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| m.id.clone()),
            description: None,
            context_window: m
                .context_window
                .or(m.context_length)
                .or(m.max_model_len)
                .filter(|w| *w > 0),
            reasoning_efforts: None,
            agents: agents.clone(),
        })
        .collect();
    models.sort_by(|a, b| {
        let a_def = default_model.is_some_and(|d| d == a.id);
        let b_def = default_model.is_some_and(|d| d == b.id);
        b_def.cmp(&a_def).then_with(|| a.id.cmp(&b.id))
    });
    models.dedup_by(|a, b| a.id == b.id);
    models.truncate(MAX_MODELS);
    let matched_default = default_model
        .filter(|d| models.iter().any(|m| m.id == *d))
        .map(str::to_owned);
    Some(ParsedModels {
        models,
        loaded_model_count: 0,
        default_model: matched_default,
    })
}

async fn bounded_body(response: reqwest::Response) -> String {
    let bytes = response.bytes().await.unwrap_or_default();
    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).into_owned()
}

async fn health_ok(client: &reqwest::Client, base: &str) -> bool {
    let Ok(response) = client.get(format!("{base}/health")).send().await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let text = bounded_body(response).await;
    serde_json::from_str::<HealthBody>(&text)
        .ok()
        .and_then(|b| b.status)
        .is_some_and(|s| s.eq_ignore_ascii_case("ok"))
}

async fn probe_base(
    client: &reqwest::Client,
    base: &str,
    default_model: Option<&str>,
) -> ProbeOutcome {
    let status_url = format!("{base}/v1/models/status");
    let response = match client.get(&status_url).send().await {
        Ok(r) => r,
        Err(e) => {
            return ProbeOutcome::NotDetected {
                connect_error: e.is_connect(),
            };
        }
    };
    let status = response.status();
    let text = bounded_body(response).await;
    if status.is_success() {
        if let Ok(list) = serde_json::from_str::<StatusList>(&text) {
            if let Some(parsed) = parse_status_models(list, default_model, None) {
                return ProbeOutcome::Detected {
                    base_url: base.to_owned(),
                    auth_required: false,
                    parsed,
                };
            }
            if list_is_empty_object_list(&text) && health_ok(client, base).await {
                return ProbeOutcome::Detected {
                    base_url: base.to_owned(),
                    auth_required: false,
                    parsed: ParsedModels {
                        models: Vec::new(),
                        loaded_model_count: 0,
                        default_model: None,
                    },
                };
            }
        }
        return ProbeOutcome::NotDetected {
            connect_error: false,
        };
    }
    if matches!(status.as_u16(), 401 | 403) {
        if serde_json::from_str::<DetailErrorBody>(&text).is_ok() && health_ok(client, base).await {
            return ProbeOutcome::Detected {
                base_url: base.to_owned(),
                auth_required: true,
                parsed: ParsedModels {
                    models: Vec::new(),
                    loaded_model_count: 0,
                    default_model: None,
                },
            };
        }
        return ProbeOutcome::NotDetected {
            connect_error: false,
        };
    }
    if !matches!(status.as_u16(), 404 | 405) {
        return ProbeOutcome::NotDetected {
            connect_error: false,
        };
    }

    // Fallback for older oMLX releases without `/v1/models/status`.
    let models_url = format!("{base}/v1/models");
    let response = match client.get(&models_url).send().await {
        Ok(r) => r,
        Err(e) => {
            return ProbeOutcome::NotDetected {
                connect_error: e.is_connect(),
            };
        }
    };
    if !response.status().is_success() {
        return ProbeOutcome::NotDetected {
            connect_error: false,
        };
    }
    let text = bounded_body(response).await;
    let Ok(list) = serde_json::from_str::<PlainModelList>(&text) else {
        return ProbeOutcome::NotDetected {
            connect_error: false,
        };
    };
    match parse_plain_omlx_models(list, default_model, None) {
        Some(parsed) => ProbeOutcome::Detected {
            base_url: base.to_owned(),
            auth_required: false,
            parsed,
        },
        None => ProbeOutcome::NotDetected {
            connect_error: false,
        },
    }
}

fn list_is_empty_object_list(text: &str) -> bool {
    serde_json::from_str::<StatusList>(text)
        .is_ok_and(|l| l.data.is_empty() && l.object.as_deref() == Some("list"))
}

/// Authenticated `/v1/models/status` lookup for `check::discover()`.
/// Returns `Ok(None)` when the endpoint returns 404/405 or an unrecognized
/// shape so the caller can fall back to `GET …/models`.
pub async fn fetch_status_models(
    client: &reqwest::Client,
    base_url: &str,
    driver: &str,
    target: &super::check::Target,
    agents: Option<Vec<String>>,
) -> Result<Option<Vec<ModelServiceModel>>, String> {
    let url = format!("{}/v1/models/status", base_url.trim_end_matches('/'));
    let request = super::check::authorize(client.get(url), driver, target);
    let response = request
        .send()
        .await
        .map_err(|e| super::check::unreachable(&target.label, &e))?;
    let status = response.status();
    let text = super::check::body(response).await;
    if matches!(status.as_u16(), 404 | 405) {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(super::check::refused(
            &target.label,
            "the model list",
            status.as_u16(),
            &text,
            target.credential.as_deref(),
            target.preset.as_deref(),
        ));
    }
    let Ok(list) = serde_json::from_str::<StatusList>(&text) else {
        return Ok(None);
    };
    Ok(parse_status_models(list, None, agents).map(|p| p.models))
}

fn matching_service<'a>(base_url: &str, saved: &'a [Stored]) -> Option<&'a Stored> {
    saved.iter().find(|s| {
        s.endpoints
            .anthropic
            .as_ref()
            .is_some_and(|a| same_local_origin(base_url, &a.url))
            || s.endpoints
                .responses
                .as_ref()
                .is_some_and(|r| same_local_origin(base_url, &r.url))
    })
}

fn no_match_message(settings_present: bool, settings_port: Option<u16>, env_url: Option<&str>) -> String {
    let mut checked = vec!["port 8000".to_owned()];
    if settings_present {
        match settings_port.filter(|p| *p != DEFAULT_PORT) {
            Some(port) => checked.push(format!("~/.omlx/settings.json (port {port})")),
            None => checked.push("~/.omlx/settings.json".to_owned()),
        }
    }
    if env_url.is_some_and(|s| !s.trim().is_empty()) {
        checked.push("DOMOVOI_OMLX_URL".to_owned());
    }
    format!(
        "No running oMLX server found (checked {}). Start oMLX and try again, or add the oMLX preset manually.",
        checked.join(" and ")
    )
}

fn plural(n: u32, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

/// Explicitly probes this machine for running oMLX servers.
pub async fn detect_local(userdata: &Path) -> DetectedModelServiceList {
    let settings_path = crate::util::home_dir().join(".omlx").join("settings.json");
    let env_url = std::env::var("DOMOVOI_OMLX_URL").ok();
    let env_port = std::env::var("OMLX_PORT").ok();
    detect_local_with(
        userdata,
        &settings_path,
        env_url.as_deref(),
        env_port.as_deref(),
        true,
    )
    .await
}

async fn detect_local_with(
    userdata: &Path,
    settings_path: &Path,
    env_url: Option<&str>,
    env_port: Option<&str>,
    include_default_port: bool,
) -> DetectedModelServiceList {
    let settings = read_local_settings(settings_path);
    let saved = super::at(userdata)
        .snapshot()
        .map(|s| s.file.services.clone())
        .unwrap_or_default();
    let candidates = candidate_targets(
        &saved,
        settings.as_ref(),
        env_url,
        env_port,
        include_default_port,
    );
    let client = match super::check::client_with_timeout(DETECT_TIMEOUT) {
        Ok(c) => c,
        Err(message) => {
            return DetectedModelServiceList {
                detected: Vec::new(),
                message: Some(message),
            };
        }
    };
    let default_model = settings.as_ref().and_then(|s| s.default_model.as_deref());
    let mut detected = Vec::new();
    let mut seen_detected = HashSet::new();

    for candidate in candidates {
        for base in &candidate.bases {
            match probe_base(&client, base, default_model).await {
                ProbeOutcome::Detected {
                    base_url,
                    auth_required,
                    parsed,
                } => {
                    if let Some(key) = origin_key(&base_url)
                        && !seen_detected.insert(key)
                    {
                        break;
                    }
                    let matched = matching_service(&base_url, &saved);
                    let new_models_count = matched
                        .map(|s| {
                            parsed
                                .models
                                .iter()
                                .filter(|m| !s.models.iter().any(|existing| existing.id == m.id))
                                .count() as u32
                        })
                        .unwrap_or(0);
                    let note = if auth_required {
                        let msg = if settings.as_ref().is_some_and(|s| s.unauthenticated_hint) {
                            "API key required by oMLX to list its models (check auth settings in ~/.omlx/settings.json)."
                        } else {
                            "API key required by oMLX to list its models."
                        };
                        Some(msg.to_owned())
                    } else if matched.is_some() && new_models_count > 0 {
                        Some(format!(
                            "{} available.",
                            plural(new_models_count, "new model", "new models")
                        ))
                    } else {
                        None
                    };
                    detected.push(DetectedModelService {
                        id: format!("{PRESET_ID}:{base_url}"),
                        preset_id: PRESET_ID.to_owned(),
                        label: "oMLX".to_owned(),
                        endpoints: ModelServiceEndpoints {
                            anthropic: Some(ModelServiceAnthropicEndpoint {
                                url: base_url.clone(),
                                auth: ModelServiceAuth::Bearer,
                                ..Default::default()
                            }),
                            responses: Some(ModelServiceResponsesEndpoint {
                                url: format!("{base_url}/v1"),
                            }),
                        },
                        base_url,
                        source: Some(candidate.source.to_owned()),
                        auth_required,
                        models: parsed.models,
                        loaded_model_count: parsed.loaded_model_count,
                        default_model: parsed.default_model,
                        configured_service_id: matched.map(|s| s.id.clone()),
                        new_models_count,
                        note,
                    });
                    break;
                }
                ProbeOutcome::NotDetected { connect_error } => {
                    if !connect_error {
                        break;
                    }
                }
            }
        }
    }

    let message = if detected.is_empty() {
        Some(no_match_message(
            settings.is_some(),
            settings.as_ref().and_then(|s| s.port),
            env_url,
        ))
    } else {
        None
    };
    DetectedModelServiceList { detected, message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::get,
    };
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-omlx-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn serve(app: Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://127.0.0.1:{}", addr.port()), task)
    }

    #[test]
    fn reads_only_non_secret_fields_from_omlx_settings() {
        let dir = temp_dir();
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            r#"{
                "server": { "host": "0.0.0.0", "port": 8123 },
                "auth": {
                    "api_key": "sk-never-read",
                    "sub_keys": ["sk-sub-secret"],
                    "allow_unauthenticated_inference": true
                },
                "model": { "default_model": "qwen3-coder" },
                "skip_api_key_verification": false
            }"#,
        )
        .unwrap();
        let settings = read_local_settings(&file).unwrap();
        assert_eq!(settings.host.as_deref(), Some("0.0.0.0"));
        assert_eq!(settings.port, Some(8123));
        assert_eq!(settings.default_model.as_deref(), Some("qwen3-coder"));
        assert!(settings.unauthenticated_hint);
        assert!(!format!("{settings:?}").contains("sk-never-read"));
        assert!(!format!("{settings:?}").contains("sk-sub-secret"));

        // Oversized and malformed files are ignored cleanly.
        std::fs::write(&file, "{ not json").unwrap();
        assert!(read_local_settings(&file).is_none());
        std::fs::write(&file, vec![b' '; (MAX_SETTINGS_BYTES + 1) as usize]).unwrap();
        assert!(read_local_settings(&file).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn candidate_targets_deduplicate_and_reject_non_local_hosts() {
        let settings = OmlxLocalSettings {
            host: Some("0.0.0.0".into()),
            port: Some(8000),
            default_model: None,
            unauthenticated_hint: false,
        };
        let targets = candidate_targets(&[], Some(&settings), Some("http://8.8.8.8:8000"), None, true);
        // Port 8000 is listed once, from settings.json; non-local env URL is dropped.
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].source, "~/.omlx/settings.json");

        // Saved omlx service on a custom port is kept even when settings.json is absent.
        let saved = vec![Stored {
            id: "svc-omlx".into(),
            label: "oMLX".into(),
            preset_id: Some(PRESET_ID.into()),
            preset_version: Some(1),
            revision: 1,
            endpoints: ModelServiceEndpoints {
                anthropic: Some(ModelServiceAnthropicEndpoint {
                    url: "http://localhost:9001".into(),
                    ..Default::default()
                }),
                responses: Some(ModelServiceResponsesEndpoint {
                    url: "http://localhost:9001/v1".into(),
                }),
            },
            models: vec![],
            credential_policy: domovoi_model::typed::ModelServiceCredentialPolicy::Optional,
            checks: Default::default(),
            claude_state_dir: None,
        }];
        let with_saved = candidate_targets(&saved, None, None, None, true);
        assert_eq!(with_saved.len(), 2);
        assert_eq!(with_saved[0].source, "saved service");
        assert_eq!(with_saved[0].bases, vec!["http://localhost:9001"]);
        assert_eq!(with_saved[1].source, "default port 8000");

        // Loopback origin matching normalizes localhost, 127.0.0.1, and [::1].
        assert!(same_local_origin("http://127.0.0.1:8000", "http://localhost:8000/v1"));
        assert!(same_local_origin("http://[::1]:8000", "http://127.0.0.1:8000"));
        assert!(!same_local_origin("http://127.0.0.1:8000", "http://127.0.0.1:8001"));
    }

    #[tokio::test]
    async fn detects_status_endpoint_filters_chat_models_and_orders_loaded_then_default() {
        let saw_auth = Arc::new(AtomicBool::new(false));
        let saw_auth_cb = saw_auth.clone();
        let app = Router::new().route(
            "/v1/models/status",
            get(move |headers: HeaderMap| {
                let saw_auth_cb = saw_auth_cb.clone();
                async move {
                    if headers.contains_key("authorization") || headers.contains_key("x-api-key") {
                        saw_auth_cb.store(true, Ordering::SeqCst);
                    }
                    Json(json!({
                        "object": "list",
                        "data": [
                            { "id": "b-llm", "owned_by": "omlx", "model_type": "llm", "loaded": false, "max_context_window": 32768 },
                            { "id": "embed-model", "owned_by": "omlx", "model_type": "embeddings", "loaded": true },
                            { "id": "rerank-model", "owned_by": "omlx", "status": { "model_type": "rerank", "loaded": true } },
                            { "id": "a-default", "owned_by": "omlx", "status": { "model_type": "vlm", "loaded": false, "max_context_window": 131072 } },
                            { "id": "z-loaded", "owned_by": "omlx", "status": { "model_type": "llm", "loaded": true, "max_context_window": 65536 } }
                        ]
                    }))
                }
            }),
        );
        let (base, task) = serve(app).await;
        let port = url::Url::parse(&base).unwrap().port().unwrap();
        let dir = temp_dir();
        let settings_path = dir.join("settings.json");
        std::fs::write(
            &settings_path,
            format!(
                r#"{{"server":{{"host":"127.0.0.1","port":{port}}},"auth":{{"api_key":"sk-secret"}},"model":{{"default_model":"a-default"}}}}"#
            ),
        )
        .unwrap();

        let result = detect_local_with(&dir, &settings_path, None, None, false).await;
        assert!(!saw_auth.load(Ordering::SeqCst), "detection must send no credentials");
        assert_eq!(result.detected.len(), 1);
        let d = &result.detected[0];
        assert_eq!(d.source.as_deref(), Some("~/.omlx/settings.json"));
        assert_eq!(d.loaded_model_count, 1);
        assert_eq!(d.default_model.as_deref(), Some("a-default"));
        assert!(!d.auth_required);
        let ids: Vec<&str> = d.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["z-loaded", "a-default", "b-llm"]);
        assert_eq!(d.models[0].context_window, Some(65536));
        assert_eq!(d.models[1].context_window, Some(131072));
        assert!(d.models.iter().all(|m| m.agents.is_none()));
        assert!(!serde_json::to_string(&result).unwrap().contains("sk-secret"));

        // Reconciles against a saved service on localhost (same loopback origin).
        let saved = super::super::save(
            &dir,
            domovoi_model::typed::ModelServiceSaveInput {
                label: "oMLX".into(),
                preset_id: Some(PRESET_ID.into()),
                preset_version: Some(1),
                endpoints: ModelServiceEndpoints {
                    anthropic: Some(ModelServiceAnthropicEndpoint {
                        url: format!("http://localhost:{port}"),
                        ..Default::default()
                    }),
                    responses: Some(ModelServiceResponsesEndpoint {
                        url: format!("http://localhost:{port}/v1"),
                    }),
                },
                models: vec![ModelServiceModel {
                    id: "z-loaded".into(),
                    label: "z-loaded".into(),
                    ..Default::default()
                }],
                credential_policy: domovoi_model::typed::ModelServiceCredentialPolicy::Optional,
                ..Default::default()
            },
        )
        .unwrap();
        let after = detect_local_with(&dir, &settings_path, None, None, false).await;
        assert_eq!(
            after.detected[0].configured_service_id.as_deref(),
            Some(saved.id.as_str())
        );
        assert_eq!(after.detected[0].new_models_count, 2);

        task.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn falls_back_to_models_endpoint_and_rejects_non_omlx_servers() {
        let omlx_old = Router::new().route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "object": "list",
                    "data": [{ "id": "qwen3-old", "owned_by": "omlx", "max_model_len": 49152 }]
                }))
            }),
        );
        let (omlx_base, omlx_task) = serve(omlx_old).await;
        let dir = temp_dir();
        let missing = dir.join("missing.json");
        let found = detect_local_with(&dir, &missing, Some(&omlx_base), None, false).await;
        assert_eq!(found.detected.len(), 1);
        assert_eq!(found.detected[0].models[0].id, "qwen3-old");
        assert_eq!(found.detected[0].models[0].context_window, Some(49152));
        omlx_task.abort();

        let non_omlx = Router::new()
            .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
            .route(
                "/v1/models",
                get(|| async {
                    Json(json!({
                        "object": "list",
                        "data": [{ "id": "llama-3", "owned_by": "vllm" }]
                    }))
                }),
            );
        let (other_base, other_task) = serve(non_omlx).await;
        let ignored = detect_local_with(&dir, &missing, Some(&other_base), None, false).await;
        assert!(ignored.detected.is_empty());
        assert!(ignored.message.is_some());
        other_task.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn detects_auth_required_only_when_status_and_health_corroborate() {
        let authed = Router::new()
            .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
            .route(
                "/v1/models/status",
                get(|| async {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(json!({ "detail": "API key required" })),
                    )
                }),
            );
        let (authed_base, authed_task) = serve(authed).await;
        let dir = temp_dir();
        let missing = dir.join("missing.json");
        let found = detect_local_with(&dir, &missing, Some(&authed_base), None, false).await;
        assert_eq!(found.detected.len(), 1);
        assert!(found.detected[0].auth_required);
        assert!(found.detected[0].models.is_empty());
        authed_task.abort();

        // 404 on /v1/models/status + 401 on /v1/models must NOT false-positive.
        let generic_401 = Router::new()
            .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
            .route(
                "/v1/models",
                get(|| async {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(json!({ "detail": "Unauthorized" })),
                    )
                }),
            );
        let (generic_base, generic_task) = serve(generic_401).await;
        let ignored = detect_local_with(&dir, &missing, Some(&generic_base), None, false).await;
        assert!(ignored.detected.is_empty());
        generic_task.abort();
        let _ = std::fs::remove_dir_all(dir);
    }
}
