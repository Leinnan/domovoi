//! `domovoi-server remote …` and `domovoi-server stop`: manage a server from another
//! terminal. They reach the running server the way a client does (a
//! short-lived pairing code from the shared database, exchanged over
//! loopback), call the same routes the apps use, and sign out again. With no
//! server running they act on the home directory's files instead.

use crate::auth::{Grant, session_id};
use crate::control::{CLI_LABEL, Device};
use crate::util::sha256_hex;
use crate::{Base, Fallible};
use domovoi_model::typed::{
    AuthAccessTokenResult, RemoteAccessState, RemoteAccessStatus, RequestRejection,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::time::Duration;

mod services;
pub use services::{ServicesCmd, services};

#[derive(clap::Subcommand)]
pub enum RemoteCmd {
    /// Whether remote access is on, how it is reachable and who is paired.
    Status,
    /// Turn remote access on (kept across restarts).
    On,
    /// Turn remote access off.
    Off,
    /// List paired devices.
    Devices,
    /// Sign a device out; takes an id (or its first characters) from `devices`.
    Revoke { id: String },
}

#[derive(clap::Subcommand)]
pub enum ProvidersCmd {
    /// Every provider: whether it is on, whether the sessions of its
    /// terminal CLI are imported, its status, and what turned it off.
    List {
        /// Print the providers as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Turn a provider on (kept across restarts).
    Enable { id: String },
    /// Turn a provider off: its CLI is not run or looked at, no turn runs on
    /// it and its sessions are not imported (kept across restarts).
    Disable { id: String },
    /// Import the sessions made in a provider's terminal CLI (Claude Code,
    /// Codex, Pi), or stop importing them: `on` or `off`. The provider keeps
    /// running turns either way.
    Import {
        id: String,
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// Remove the sessions imported from a provider's terminal CLI. Says
    /// how many there are; `--yes` removes them. They do not come back when
    /// import runs again. Needs the server running.
    RemoveImported {
        id: String,
        /// Also remove the imported sessions that were continued in Domovoi.
        #[arg(long)]
        include_continued: bool,
        /// Remove them instead of only counting.
        #[arg(long)]
        yes: bool,
    },
}

/// A signed-in loopback connection to the running server.
struct Local<'a> {
    http: reqwest::Client,
    origin: String,
    token: String,
    base: &'a Base,
}

impl Drop for Local<'_> {
    fn drop(&mut self) {
        // Sign out: the session only existed for this command.
        let _ = self
            .base
            .auth
            .revoke(&session_id(&sha256_hex(self.token.as_bytes())), false);
    }
}

/// Connects to the server using this home directory on `host:port`; `None`
/// when nothing answers there.
async fn open<'a>(base: &'a Base, host: &str, port: u16) -> Fallible<Option<Local<'a>>> {
    let host = match host {
        "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        other => other,
    };
    let origin = format!("http://{host}:{port}");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let Ok(res) = crate::wire::environment::asked(&http, &origin).await else {
        return Ok(None);
    };
    // Anything but this server's own descriptor is another server's answer.
    let environment = res
        .json::<crate::wire::environment::EnvironmentDescriptor>()
        .await
        .ok();
    if environment.map(|found| found.environment_id)
        != Some(base.environment.environment_id.clone())
    {
        return Err(format!("the server on port {port} uses a different home directory; pass its --home-dir or --port").into());
    }
    let grant = Grant::limited(vec!["access:read".into(), "access:write".into()]);
    let code = base
        .auth
        .issue_pairing_code_with(Duration::from_secs(60), &grant)?;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(
            "grant_type",
            "urn:ietf:params:oauth:grant-type:token-exchange",
        )
        .append_pair("subject_token", &code)
        .append_pair(
            "subject_token_type",
            crate::wire::environment::TOKEN_TYPE_BOOTSTRAP,
        )
        .append_pair(
            "requested_token_type",
            "urn:ietf:params:oauth:token-type:access_token",
        )
        .append_pair("client_label", CLI_LABEL)
        .append_pair("client_device_type", "bot")
        .finish();
    let res = http
        .post(format!("{origin}/oauth/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await?;
    if !res.status().is_success() {
        return Err(format!(
            "the server refused the command-line sign-in ({})",
            res.status()
        )
        .into());
    }
    let token = res
        .json::<AuthAccessTokenResult>()
        .await
        .map_err(|_| "the server sent no access token")?
        .access_token;
    Ok(Some(Local {
        http,
        origin,
        token,
        base,
    }))
}

impl Local<'_> {
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Fallible<T> {
        answer(
            self.http
                .get(format!("{}{path}", self.origin))
                .bearer_auth(&self.token)
                .send()
                .await?,
        )
        .await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Fallible<T> {
        answer(
            self.http
                .post(format!("{}{path}", self.origin))
                .bearer_auth(&self.token)
                .json(body)
                .send()
                .await?,
        )
        .await
    }
}

/// The body of an answer, or why the server refused the request.
async fn answer<T: DeserializeOwned>(res: reqwest::Response) -> Fallible<T> {
    let status = res.status();
    if status.is_success() {
        return Ok(res.json().await?);
    }
    let rejection = res.json::<RequestRejection>().await.ok();
    let detail = rejection
        .as_ref()
        .and_then(|r| r.message().or(r.reason()))
        .unwrap_or("request failed");
    Err(format!("{detail} ({status})").into())
}

/// A request without a body of its own.
#[derive(Serialize)]
struct NoBody {}

pub async fn remote(base: &Base, host: &str, port: u16, cmd: &RemoteCmd) -> Fallible {
    let local = open(base, host, port).await?;
    match (cmd, &local) {
        (RemoteCmd::Status, Some(local)) => print_status(&local.get("/api/domovoi/remote").await?),
        (RemoteCmd::Status, None) => {
            let settings = base.remote.settings();
            println!("Server: not running");
            println!(
                "Remote access: {} at the next start",
                if settings.enabled { "on" } else { "off" }
            );
            println!("Endpoint: {}", base.remote.endpoint_id());
            print_devices(&crate::control::devices_in(&base.db, |_| (false, None)));
        }
        (RemoteCmd::On | RemoteCmd::Off, Some(local)) => {
            let enabled = matches!(cmd, RemoteCmd::On);
            print_status(
                &local
                    .post(
                        "/api/domovoi/remote/configure",
                        &crate::http::ConfigureRequest {
                            enabled,
                            relays: None,
                        },
                    )
                    .await?,
            );
        }
        (RemoteCmd::On | RemoteCmd::Off, None) => {
            let enabled = matches!(cmd, RemoteCmd::On);
            base.remote.save_enabled(enabled)?;
            println!(
                "Remote access: {} at the next start (no server is running)",
                if enabled { "on" } else { "off" }
            );
        }
        (RemoteCmd::Devices, Some(local)) => {
            let status: RemoteAccessStatus = local.get("/api/domovoi/remote").await?;
            print_devices(&status.devices);
        }
        (RemoteCmd::Devices, None) => {
            print_devices(&crate::control::devices_in(&base.db, |_| (false, None)))
        }
        (RemoteCmd::Revoke { id }, running) => {
            let devices = match running {
                Some(local) => {
                    local
                        .get::<RemoteAccessStatus>("/api/domovoi/remote")
                        .await?
                        .devices
                }
                None => crate::control::devices_in(&base.db, |_| (false, None)),
            };
            let matches: Vec<&Device> = devices
                .iter()
                .filter(|d| d.id.starts_with(id.as_str()))
                .collect();
            let device = match matches.as_slice() {
                [one] => *one,
                [] => return Err(format!("no device has an id starting with {id}").into()),
                _ => {
                    return Err(format!(
                        "{} devices have an id starting with {id}; give more of it",
                        matches.len()
                    )
                    .into());
                }
            };
            match running {
                Some(local) => {
                    local
                        .post::<serde::de::IgnoredAny>(
                            "/api/auth/clients/revoke",
                            &crate::http::RevokeRequest {
                                session_id: device.id.clone(),
                            },
                        )
                        .await?;
                }
                None => {
                    if let crate::auth::Revoke::Done(hash) = base.auth.revoke(&device.id, false)? {
                        let _ = crate::push::forget_sessions(&base.db, &[hash]);
                    }
                }
            }
            println!("Signed out {}", device.label);
        }
    }
    Ok(())
}

pub async fn stop(base: &Base, host: &str, port: u16) -> Fallible {
    match open(base, host, port).await? {
        Some(local) => {
            local
                .post::<serde::de::IgnoredAny>("/api/domovoi/server/stop", &NoBody {})
                .await?;
            println!("Stopping the server on port {port}");
        }
        None => println!("No server is running on port {port}"),
    }
    Ok(())
}

pub async fn providers(
    base: &Base,
    userdata: &std::path::Path,
    host: &str,
    port: u16,
    cmd: &ProvidersCmd,
) -> Fallible {
    use crate::provider_switch::{self, Row};
    let local = open(base, host, port).await?;
    // With no server running, the settings file is read and written here.
    let stored = || crate::settings::load(userdata);
    let (id, enabled, import_sessions) = match cmd {
        ProvidersCmd::List { json } => {
            let rows: Vec<Row> = match &local {
                Some(local) => local.get("/api/domovoi/providers").await?,
                None => provider_switch::rows(&stored(), None),
            };
            if *json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                if local.is_none() {
                    println!("No server is running on port {port}: these are the stored settings.");
                }
                print_providers(&rows);
            }
            return Ok(());
        }
        ProvidersCmd::RemoveImported {
            id,
            include_continued,
            yes,
        } => {
            let Some(local) = &local else {
                return Err(format!(
                    "no server is running on port {port}; start it to remove imported sessions"
                )
                .into());
            };
            let ask = |dry_run| crate::http::RemoveImportedRequest {
                instance_id: id.clone(),
                include_continued: *include_continued,
                dry_run,
            };
            let sessions = |n: u64| {
                if n == 1 {
                    "1 imported session".to_owned()
                } else {
                    format!("{n} imported sessions")
                }
            };
            let found: domovoi_model::typed::AgentSessionRemoveImportedResult = local
                .post("/api/domovoi/providers/remove-imported", &ask(!*yes))
                .await?;
            let kept = match found.kept_continued_count {
                0 => String::new(),
                n if *yes => format!(
                    " Kept {n} that you continued in Domovoi (--include-continued removes those too)."
                ),
                n => format!(
                    " {n} more that you continued in Domovoi would be kept (--include-continued removes those too)."
                ),
            };
            if *yes {
                println!("Removed {} of {id}.{kept}", sessions(found.removed_count));
            } else if found.removed_count == 0 {
                println!("{id} has no imported sessions to remove.{kept}");
            } else {
                println!(
                    "{id} has {} to remove.{kept} Run again with --yes to remove them; they cannot be brought back.",
                    sessions(found.removed_count)
                );
            }
            return Ok(());
        }
        ProvidersCmd::Enable { id } => (id, Some(true), None),
        ProvidersCmd::Disable { id } => (id, Some(false), None),
        ProvidersCmd::Import { id, state } => (id, None, Some(state == "on")),
    };
    if import_sessions.is_some() && !provider_switch::has_session_import(id) {
        return Err(format!("Choose claudeAgent, codex, opencode, or pi for terminal session import (received {id}).").into());
    }
    let row: Option<Row> = match &local {
        Some(local) => {
            local
                .post(
                    "/api/domovoi/providers/switch",
                    &crate::http::ProviderSwitchRequest {
                        instance_id: id.clone(),
                        enabled,
                        import_sessions,
                    },
                )
                .await?
        }
        None => {
            let before = stored();
            let known = provider_switch::known_ids(&before);
            if !known.contains(id) {
                return Err(provider_switch::unknown(id, &known).into());
            }
            let next = crate::settings::vetted(
                userdata,
                &before,
                before.with_provider_switch(id, enabled, import_sessions),
                &Default::default(),
            )?;
            crate::settings::save(userdata, &next)?;
            println!("No server is running on port {port}: saved for the next start.");
            provider_switch::rows(&next, None)
                .into_iter()
                .find(|row| &row.id == id)
        }
    };
    if let Some(row) = row {
        print_providers(&[row.clone()]);
        // What was asked is saved, yet something else still keeps the provider off.
        if enabled == Some(true) && !row.enabled {
            println!(
                "{}",
                row.message.unwrap_or_else(|| format!("{id} is still off."))
            );
        } else if import_sessions == Some(true) && row.import_sessions != Some(true) {
            println!("{id} is off, so its sessions are not imported until it is turned on.");
        }
    }
    Ok(())
}

fn print_providers(rows: &[crate::provider_switch::Row]) {
    let yes_no = |on: bool| if on { "yes" } else { "no" };
    let width = |of: fn(&crate::provider_switch::Row) -> &str, title: &str| {
        rows.iter()
            .map(|row| of(row).len())
            .chain([title.len()])
            .max()
            .unwrap_or(0)
    };
    let (ids, drivers) = (
        width(|row| &row.id, "ID"),
        width(|row| &row.driver, "DRIVER"),
    );
    println!(
        "{:<ids$}  {:<drivers$}  {:<7}  {:<6}  {:<8}  OFF BY",
        "ID", "DRIVER", "ENABLED", "IMPORT", "STATUS"
    );
    for row in rows {
        let line = format!(
            "{:<ids$}  {:<drivers$}  {:<7}  {:<6}  {:<8}  {}",
            row.id,
            row.driver,
            yes_no(row.enabled),
            row.import_sessions.map_or("-", yes_no),
            row.status.as_deref().unwrap_or("-"),
            row.off_by.as_deref().unwrap_or(""),
        );
        println!("{}", line.trim_end());
    }
}

fn print_status(status: &RemoteAccessStatus) {
    let state = match &status.state {
        RemoteAccessState::Online => match &status.home_relay {
            Some(relay) => format!("on (relay {relay})"),
            None => "on (no relay reached yet)".into(),
        },
        RemoteAccessState::LanOnly => "on (local network only)".into(),
        RemoteAccessState::Starting => "starting".into(),
        RemoteAccessState::Error => format!(
            "failed to start: {}",
            status.error.as_deref().unwrap_or("see the server log")
        ),
        _ => "off".into(),
    };
    println!("Server: running");
    println!("Remote access: {state}");
    println!("Endpoint: {}", status.endpoint_id);
    if !status.direct_addresses.is_empty() {
        println!("Addresses: {}", status.direct_addresses.join(", "));
    }
    println!(
        "Push: {}",
        if status.push.configured {
            format!("on, {} device(s) registered", status.push.devices)
        } else {
            "off (no APNs key)".into()
        }
    );
    print_devices(&status.devices);
}

fn print_devices(devices: &[Device]) {
    if devices.is_empty() {
        println!("Devices: none paired");
        return;
    }
    println!("Devices:");
    for d in devices {
        println!(
            "  {}  {:<24} {:<8} {:<7} {}",
            &d.id[..d.id.len().min(12)],
            d.label,
            d.kind.as_str(),
            if d.remote { "remote" } else { "local" },
            if d.connected {
                "connected".to_owned()
            } else {
                d.last_seen
                    .as_ref()
                    .map(|t| format!("last seen {t}"))
                    .unwrap_or_else(|| "not connected".into())
            },
        );
    }
}
