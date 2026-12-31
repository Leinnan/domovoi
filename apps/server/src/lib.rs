//! domovoi-server: Rust execution server, wire-compatible with t3code's `apps/server`.
//!
//! The executable (`main.rs`) only calls [`main`]. A library can be compiled
//! while its dependencies are still being code generated; a binary cannot.

// The unit tests are linked from here: see `main.rs` for what the Mac linker says.
#![cfg_attr(all(test, debug_assertions), allow(linker_messages))]

mod acp_cli;
mod acp_registry;
mod adapters;
mod agent_instructions;
mod agent_sessions;
mod agent_sync;
mod agent_tools;
mod antigravity;
mod artifacts;
mod attachments;
mod auth;
mod autostart;
mod bots;
mod checkpoint;
mod claude_acp;
mod cli;
mod codex_account;
#[cfg(test)]
mod command_differential;
mod config_failure;
mod connections;
mod control;
mod data_format;
mod defaults;
mod diagnostics;
mod doctor;
mod failover;
mod folder_access;
mod host_pressure;
mod http;
mod keep_awake;
mod keybindings;
mod lifecycle;
mod local;
mod logging;
mod machine_handoff;
mod managed;
mod mcp;
mod model_services;
mod oauth_callback;
mod orchestration;
mod peer_delegation;
mod peer_links;
#[cfg(test)]
mod perf_tests;
mod permissions;
mod pi_rpc;
mod policy;
mod pr_watcher;
mod preview;
mod project_icons;
mod project_scripts;
mod prompt_suggestions;
mod provider_switch;
mod provider_update;
mod providers;
mod push;
mod push_web;
#[cfg(test)]
mod record_dumps;
mod remote;
mod review;
mod rpc;
mod run_output;
mod scheduled_tasks;
mod secrets;
#[cfg(test)]
mod sent_tests;
mod service;
mod settings;
mod skills;
mod state;
mod store;
#[cfg(test)]
mod test_records;
mod text_gen;
mod thread_permissions;
mod tool_images;
mod trace_diagnostics;
mod trace_writer;
#[cfg(feature = "tray")]
mod tray;
mod usage;
mod usage_limits;
mod usage_pricing;
mod usage_recovery;
mod watcher;
mod webhooks;
mod wire;
mod workspace;
mod workspace_identity;
mod worktree_setup;

use crate::wire::environment::{
    DATABASE_MIGRATION, EnvironmentDescriptor, ORCHESTRATION_PROTOCOL_VERSION, Platform,
    SERVER_VERSION,
};
use clap::Parser;
use domovoi_indexer::indexer;
use domovoi_media::{blobs, diagrams, document_text, file_images};
#[cfg(windows)]
use domovoi_sys::win;
use domovoi_sys::{cron, db, jsonrpc, process, push_crypto, shell_env, time_fmt, untrusted, util};
use domovoi_terminal::terminal;
use domovoi_vcs::{folder_trust, gh, glab, lfs, vcs, vcs_ops};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Data directory (database, logs). Never point this at a live t3code home.
    #[arg(long, global = true, default_value_os_t = default_home())]
    home_dir: PathBuf,
    #[arg(long, global = true, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, global = true, default_value_t = 13773)]
    port: u16,
    /// Does nothing: it named the web client's origin, and there is no web
    /// client. Still read, so that a service installed with it starts.
    #[arg(long, global = true, hide = true)]
    web_url: Option<String>,
    /// Another name this server answers to over plain HTTP (repeatable): a
    /// reverse proxy's or a DNS name of your own. `.example.com` allows every
    /// name under it, `*` any name. Requests under other names get 403: a
    /// web page cannot reach the server through a name of its own.
    /// Addresses, `localhost`, this machine's names and `*.ts.net`,
    /// `*.lan`, `*.internal`, `*.home.arpa` need no flag.
    #[arg(long = "allowed-host", global = true, value_name = "HOST")]
    allowed_hosts: Vec<String>,
    /// Don't let apps on this machine sign in by themselves: no
    /// `<home>/local/server.json` is written, and they pair with a code.
    #[arg(long, global = true)]
    no_local_sign_in: bool,
    /// Serve remote clients over iroh (also on when enabled in `remote.json`).
    #[arg(long)]
    remote: bool,
    /// Show a status bar icon with remote access, pairing and Quit.
    #[cfg(feature = "tray")]
    #[arg(long)]
    tray: bool,
    /// Don't print a pairing URL at start (for a server started at login;
    /// mint codes with `domovoi-server pair` or the status bar icon instead).
    #[arg(long)]
    no_startup_code: bool,
    /// Don't add projects and sessions from Claude Code, Codex and Pi on
    /// their own, and don't follow new terminal work (the app's import still
    /// works). `DOMOVOI_NO_SESSION_IMPORT=1` does the same. For one provider,
    /// see `domovoi-server providers import`.
    #[arg(long)]
    no_session_import: bool,
    /// Turn a provider off for this run, whatever the settings say: its CLI
    /// is not looked at, no turn runs on it and its sessions are not
    /// imported. Takes an instance id (`codex`, `claudeAgent`, `opencode`,
    /// `pi`, `antigravity`, `grok`, `kiro`, `fx`, or one settings add);
    /// repeat it, or separate ids with commas.
    /// `DOMOVOI_DISABLED_PROVIDERS=pi,opencode` does the same.
    #[arg(long, value_name = "ID")]
    disable_provider: Vec<String>,
    /// APNs auth key (`AuthKey_XXXX.p8`) for push to the iPhone app; also
    /// `keyPath` in `<home>/push.json`.
    #[arg(long, global = true)]
    apns_key: Option<std::path::PathBuf>,
    /// The APNs key's id (10 characters).
    #[arg(long, global = true)]
    apns_key_id: Option<String>,
    /// Your Apple Developer team id.
    #[arg(long, global = true)]
    apns_team_id: Option<String>,
    /// The iPhone app's bundle id (default `com.crayen.domovoi`).
    #[arg(long, global = true)]
    apns_topic: Option<String>,
    /// Keep thread titles out of pushes: alerts carry this machine's name
    /// and what happened, nothing else (`privateAlerts` in `push.json`).
    #[arg(long, global = true)]
    apns_private_alerts: bool,
    /// When a Live Activity is started on an iPhone whose app is closed:
    /// `approval` (a turn starts waiting on you; the default), `always` (a
    /// turn starts) or `off` (`activityStart` in `push.json`).
    #[arg(long, global = true, value_name = "WHEN")]
    apns_activity_start: Option<String>,
    /// A self-hosted iroh relay (repeatable); without it n0's public relays are
    /// used. `disabled` keeps remote access on the local network; `relay-only`
    /// (for `connect`) sends everything through a relay.
    #[arg(long = "relay", global = true)]
    relays: Vec<String>,
    /// Also serve webhook task URLs (`/api/hooks/...`), and nothing else, on
    /// this address, such as `0.0.0.0:13780` behind a reverse proxy or tunnel.
    #[arg(long)]
    hooks_listen: Option<String>,
    /// The public origin webhook URLs are shown with, such as
    /// `https://hooks.example.com` (what the proxy in front of `--hooks-listen` answers on).
    #[arg(long)]
    hooks_url: Option<String>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(clap::Subcommand)]
enum Cmd {
    /// Mint a one-time pairing code for a server using this home directory
    /// (works while the server is running).
    Pair {
        /// Minutes the code stays valid.
        #[arg(long, default_value_t = 5)]
        ttl_minutes: u64,
        /// Grant only these permissions (repeatable), e.g. `orchestration:read`.
        /// Without it the code grants t3code's default full access.
        #[arg(long = "permission")]
        permissions: Vec<String>,
        /// Print a `domovoi://connect` link and QR code for remote clients (iroh).
        #[arg(long)]
        remote: bool,
        /// Draw the QR code for a light terminal background (the default
        /// reads on a dark one).
        #[arg(long)]
        light: bool,
        /// Print the link, code and expiry as JSON, without a QR code.
        #[arg(long)]
        json: bool,
    },
    /// Remote access of the server using this home directory: status, on,
    /// off, devices, revoke.
    Remote {
        #[command(subcommand)]
        action: cli::RemoteCmd,
    },
    /// The providers (Codex, Claude, OpenCode, Pi and the others) of the
    /// server using this home directory: list, enable, disable, import,
    /// remove-imported. Goes through the running server; with none running,
    /// reads and writes the settings file.
    Providers {
        #[command(subcommand)]
        action: cli::ProvidersCmd,
    },
    /// The model services Codex and Claude Code can run on (DeepSeek, Z.ai,
    /// a self-hosted server…): list, presets, add, edit, test, models,
    /// default, remove. Goes through the running server; with none running,
    /// changes the home directory's files.
    Services {
        #[command(subcommand)]
        action: cli::ServicesCmd,
    },
    /// Stop the running server using this home directory.
    Stop,
    /// Check what a server using this home directory needs: the home
    /// folder, database, provider CLIs, git, gh, remote access, launch at
    /// login and the port. Exits nonzero when a check fails.
    Doctor {
        /// Print the checks as JSON.
        #[arg(long)]
        json: bool,
        /// Also read every stored thread, record and project, and say which
        /// this version cannot decode (a large database takes a while).
        #[arg(long)]
        records: bool,
        /// With `--records`: read the logged events as well.
        #[arg(long, requires = "records")]
        events: bool,
    },
    /// Domovoi's agent tools over stdio, for an ACP agent that starts MCP
    /// servers only as commands (started by the server, not by hand).
    #[command(hide = true)]
    AcpMcpBridge,
    /// Runs an MCP server of the user's for Antigravity, its tools' schemas
    /// repaired (started by the agent, not by hand: `mcp/schema_filter.rs`).
    #[command(hide = true)]
    McpSchemaFilter {
        #[arg(last = true, required = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// Writes a document's text to stdout, for an attachment (started by
    /// the server, in a child of its own: `document_text.rs`).
    #[command(hide = true, name = "__document-text")]
    DocumentText { path: PathBuf, extension: String },
    /// Fail-closed read-only tool guard invoked via Claude's `PreToolUse` hook
    /// during isolated AI code review runs (`review/tool_guard.rs`).
    #[command(hide = true, name = "review-tool-guard")]
    ReviewToolGuard {
        #[arg(long)]
        root: PathBuf,
    },
    /// `BROWSER` for Antigravity's agent: hands the Google sign-in link to
    /// the server instead of opening a browser (started by the agent).
    #[command(hide = true, name = "antigravity-browser-url")]
    AntigravityBrowserUrl {
        url: String,
        /// Append the link to this file instead of writing it to stderr
        /// (the CLI discards the stderr of what it opens links with).
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// Start the server with its status bar icon when you sign in: on, off
    /// or status. Uses this executable, home directory and port.
    Autostart {
        #[arg(value_parser = ["on", "off", "status"])]
        action: String,
    },
    /// The headless server as a systemd user service (Linux): install,
    /// uninstall or status. Uses this executable, home directory and port.
    Service {
        #[command(subcommand)]
        action: service::ServiceCmd,
    },
}

/// The flags of this run that a server started at login (the login item, the
/// systemd unit, the scheduled task) must be started with too, beside the
/// home, host, port and relays.
fn carried_flags(args: &Args) -> Vec<String> {
    let mut flags = Vec::new();
    for host in &args.allowed_hosts {
        flags.extend(["--allowed-host".to_owned(), host.clone()]);
    }
    if args.no_local_sign_in {
        flags.push("--no-local-sign-in".to_owned());
    }
    flags
}

fn default_home() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| ".".into())
        .join(".domovoi")
}

fn machine_label() -> String {
    let run = |cmd: &str, args: &[&str]| {
        crate::process::output_blocking(
            crate::process::blocking_command(cmd).args(args),
            crate::process::QUICK,
        )
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
    };
    let computer_name = if cfg!(target_os = "macos") {
        run("scutil", &["--get", "ComputerName"])
    } else {
        None
    };
    computer_name
        .or_else(|| {
            sysinfo::System::host_name()
                .ok()
                .as_deref()
                .and_then(short_host_name)
        })
        .unwrap_or_else(|| "This machine".into())
}

/// A host name without its domain (`fedora-4.home` → `fedora-4`).
fn short_host_name(name: &str) -> Option<String> {
    let short = name.trim().split('.').next().unwrap_or_default();
    (!short.is_empty()).then(|| short.to_owned())
}

type Fallible<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

/// How long tasks still running after the server stopped get before the
/// process exits without them.
pub const RUNTIME_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs `serve` to its end, then gives what is still running (a reader
/// blocked on an agent's pipe, a turn mid-way) a moment and drops it. A
/// runtime simply dropped would wait for its blocking tasks forever, and the
/// process would never exit. Dropping the tasks ends their child processes.
pub fn finish(
    runtime: tokio::runtime::Runtime,
    serve: impl std::future::Future<Output = Fallible>,
) -> Fallible {
    let result = runtime.block_on(serve);
    runtime.shutdown_timeout(RUNTIME_GRACE);
    result
}

/// What `pair` and the server share: the home directory's database, keys and
/// identity.
struct Base {
    remote: Arc<remote::Remote>,
    db: db::Db,
    environment: EnvironmentDescriptor,
    auth: auth::Auth,
    /// This server as a pairing link names it: the link is pasted into an
    /// app on this machine.
    web: String,
}

fn base(args: &Args, paths: &state::Paths) -> Fallible<Base> {
    let remote = Arc::new(remote::Remote::open(&paths.home, args.relays.clone())?);
    let _ = managed::HOME.set(paths.home.clone());
    // Asked once and kept: answered off the startup path, before the first launch needs it.
    std::thread::spawn(|| drop(managed::scratch_root()));
    let _ = vcs_ops::WORKTREES_DIR.set(paths.home.join("worktrees"));
    let db = db::Db::open(&paths.userdata.join("domovoi.sqlite"))?;
    data_format::refuse_newer(&db)?;
    let environment_id = match db.meta_get("environment_id")? {
        Some(id) => id,
        None => {
            let id = util::new_uuid();
            db.meta_set("environment_id", &id)?;
            id
        }
    };
    let environment = EnvironmentDescriptor {
        environment_id,
        label: machine_label(),
        platform: Platform::current(),
        server_version: SERVER_VERSION.into(),
        orchestration_protocol_version: ORCHESTRATION_PROTOCOL_VERSION,
        database_migration: DATABASE_MIGRATION,
        capabilities: crate::defaults::capabilities(),
    };
    let auth = auth::Auth::new(db.clone());
    let web = format!("http://localhost:{}", args.port);
    Ok(Base {
        remote,
        db,
        environment,
        auth,
        web,
    })
}

/// The whole program: what the arguments ask for.
pub fn main() -> std::process::ExitCode {
    process::configure_descriptor_limit();
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // `doctor` has printed what failed.
        Err(e) if e.is::<doctor::Failed>() => std::process::ExitCode::FAILURE,
        // A policy this build cannot enforce: t3code's exit code, so a supervisor can tell.
        Err(e) if e.is::<policy::PolicyFileError>() => {
            eprintln!("error: {e}");
            std::process::ExitCode::from(policy::EXIT_CODE)
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Fallible {
    #[allow(unused_mut)]
    let mut args = Args::parse();
    #[cfg(all(feature = "tray", target_os = "macos"))]
    if args.command.is_none()
        && std::env::current_exe().is_ok_and(|exe| autostart::is_app_executable(&exe))
    {
        args.tray = true;
        args.no_startup_code = true;
    }
    // iroh brings reqwest's rustls backend without a crypto provider.
    let _ = rustls::crypto::ring::default_provider().install_default();
    provider_switch::set_start_up(provider_switch::start_up_ids(
        &args.disable_provider,
        std::env::var("DOMOVOI_DISABLED_PROVIDERS").ok().as_deref(),
    ));
    if matches!(args.command, Some(Cmd::AcpMcpBridge)) {
        return runtime()?.block_on(mcp::bridge::run()).map_err(Into::into);
    }
    if let Some(Cmd::McpSchemaFilter { command }) = &args.command {
        let runtime = runtime()?;
        let ended = runtime.block_on(mcp::schema_filter::run(command));
        // A read of stdin still under way must not hold the exit up.
        runtime.shutdown_background();
        return match ended {
            Ok(code) if code == std::process::ExitCode::SUCCESS => Ok(()),
            Ok(_) => Err("the MCP server ended".into()),
            Err(e) => Err(e.into()),
        };
    }
    if let Some(Cmd::DocumentText { path, extension }) = &args.command {
        std::process::exit(document_text::worker_main(path, extension));
    }
    if let Some(Cmd::ReviewToolGuard { root }) = &args.command {
        std::process::exit(review::tool_guard::run_cli_guard(root));
    }
    if let Some(Cmd::AntigravityBrowserUrl { url, to }) = &args.command {
        use std::io::Write;
        let line = antigravity::browser_url_line(url);
        match to {
            Some(file) => std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)?
                .write_all(line.as_bytes())?,
            // A closed pipe (the sign-in was cancelled) is no reason to fall back to a browser.
            None => drop(std::io::stderr().write_all(line.as_bytes())),
        }
        return Ok(());
    }
    // Before the home directory is touched: doctor changes nothing.
    if let Some(Cmd::Doctor {
        json,
        records,
        events,
    }) = &args.command
    {
        let _log = logging::init(None);
        shell_env::hydrate();
        let records = records.then_some(doctor::Records { events: *events });
        return runtime()?.block_on(doctor::run(
            &args.home_dir,
            &args.host,
            args.port,
            &args.relays,
            *json,
            records,
        ));
    }
    let paths = state::Paths::new(args.home_dir.clone())?;
    match &args.command {
        Some(Cmd::Pair {
            ttl_minutes,
            permissions,
            remote,
            light,
            json,
        }) => {
            let _log = logging::init(None);
            let policy = policy::install_from_system()?;
            if *remote && !policy.allows_remote_clients() {
                return Err(policy
                    .refuse_remote_clients(Some("so no link for another device is made".into()))
                    .into());
            }
            let base = base(&args, &paths)?;
            let output = if *json {
                PairOutput::Json
            } else if *remote {
                PairOutput::Remote { light: *light }
            } else {
                PairOutput::Local
            };
            runtime()?.block_on(pair(&base, *ttl_minutes, permissions, output))
        }
        Some(Cmd::Remote { action }) => {
            let _log = logging::init(None);
            policy::install_from_system()?;
            let base = base(&args, &paths)?;
            runtime()?.block_on(cli::remote(&base, &args.host, args.port, action))
        }
        // Run before the home directory is touched (above).
        Some(
            Cmd::AcpMcpBridge
            | Cmd::McpSchemaFilter { .. }
            | Cmd::AntigravityBrowserUrl { .. }
            | Cmd::Doctor { .. }
            | Cmd::DocumentText { .. }
            | Cmd::ReviewToolGuard { .. },
        ) => Ok(()),
        Some(Cmd::Providers { action }) => {
            let _log = logging::init(None);
            policy::install_from_system()?;
            let base = base(&args, &paths)?;
            runtime()?.block_on(cli::providers(
                &base,
                &paths.userdata,
                &args.host,
                args.port,
                action,
            ))
        }
        Some(Cmd::Services { action }) => {
            let _log = logging::init(None);
            policy::install_from_system()?;
            let base = base(&args, &paths)?;
            runtime()?.block_on(cli::services(
                &base,
                &paths.userdata,
                &args.host,
                args.port,
                action,
            ))
        }
        Some(Cmd::Stop) => {
            let _log = logging::init(None);
            let base = base(&args, &paths)?;
            runtime()?.block_on(cli::stop(&base, &args.host, args.port))
        }
        Some(Cmd::Service { action }) => {
            let _log = logging::init(None);
            let base = base(&args, &paths)?;
            let exec = service::Exec::current(
                &paths.home,
                &args.host,
                args.port,
                &args.relays,
                &carried_flags(&args),
            )?;
            service::service(&base, &exec, action)
        }
        Some(Cmd::Autostart { action }) => {
            let _log = logging::init(None);
            let entry = autostart::Entry::current(
                &paths.home,
                &args.host,
                args.port,
                &args.relays,
                &carried_flags(&args),
            )?;
            let note = match action.as_str() {
                "on" => autostart::enable(&entry)?,
                "off" => {
                    autostart::disable()?;
                    None
                }
                _ => None,
            };
            println!(
                "Launch at login: {}",
                if autostart::is_enabled() { "on" } else { "off" }
            );
            if let Some(note) = note {
                println!("Next: {note}");
            }
            Ok(())
        }
        None => {
            // Before logging and the runtime start threads (it sets PATH).
            let shell = shell_env::hydrate();
            let _log = logging::init(Some(&paths.logs));
            tracing::info!(limits = ?process::descriptor_limits(), "file descriptor limits");
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                commit = env!("DOMOVOI_BUILD_COMMIT"),
                "domovoi-server starting"
            );
            shell.log();
            // Before the database opens: a home an older server made is closed to other accounts.
            for warning in paths.make_private() {
                tracing::warn!("{warning}");
            }
            // Before anything listens: a refused configuration never serves, not even briefly.
            let policy = policy::install_from_system()?;
            policy.check_reachability(&args.host, args.remote)?;
            let base = base(&args, &paths)?;
            if !policy.allows_remote_clients() {
                // Devices paired before the policy came are signed out (`revokePairedClientsThePolicyDisallows`).
                let revoked = base.auth.revoke_remote()?;
                if revoked > 0 {
                    tracing::info!(
                        revoked,
                        "signed out remote devices the managed policy does not allow"
                    );
                }
            }
            let shutdown = tokio_util::sync::CancellationToken::new();
            #[cfg(feature = "tray")]
            if args.tray {
                // The icon needs the main thread; the server gets its own.
                let stop = shutdown.clone();
                return tray::run(runtime()?, shutdown, move |on_ready| async move {
                    serve(&args, paths, base, stop, on_ready).await
                });
            }
            finish(runtime()?, serve(&args, paths, base, shutdown, None))
        }
    }
}

/// Called once the server is serving, with the handle that drives it.
type OnReady = Box<dyn FnOnce(control::Control) + Send>;

/// What `pair` prints.
#[derive(Clone, Copy)]
enum PairOutput {
    /// The pairing URL for a client on this machine (the web app).
    Local,
    /// A `domovoi://connect` link and its QR code, for a phone.
    Remote { light: bool },
    /// Everything as JSON (scripts).
    Json,
}

/// `pair --json`.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PairReport {
    #[serde(flatten)]
    link: domovoi_model::typed::RemotePairingLink,
    pairing_url: String,
    permissions: Vec<String>,
    remote_enabled: bool,
}

/// `domovoi-server pair`: a one-time code for a server using this home
/// directory (running or not: the code is in its database).
async fn pair(
    base: &Base,
    ttl_minutes: u64,
    permissions: &[String],
    output: PairOutput,
) -> Fallible {
    let ttl_minutes = ttl_minutes.clamp(1, auth::MAX_PAIRING_TTL.as_secs() / 60);
    let grant = if permissions.is_empty() {
        auth::Grant::full()
    } else {
        auth::Grant::limited(permissions.to_vec())
    };
    let code = base
        .auth
        .issue_pairing_code_with(std::time::Duration::from_secs(ttl_minutes * 60), &grant)?;
    let expires_at = crate::time_fmt::iso_from_millis(
        crate::time_fmt::now_millis() + (ttl_minutes * 60_000) as i64,
    );
    let pairing_url = format!("{}/pair#token={code}", base.web.trim_end_matches('/'));
    let remote_enabled = base.remote.settings().enabled;
    match output {
        PairOutput::Json => {
            let ticket = base.remote.ticket().await;
            let report = PairReport {
                link: domovoi_model::typed::RemotePairingLink {
                    link: remote::pairing_link(&ticket, &code, &base.environment.label),
                    code,
                    ticket,
                    endpoint_id: base.remote.endpoint_id().to_string(),
                    expires_at: expires_at.into(),
                },
                pairing_url,
                permissions: grant.permissions,
                remote_enabled,
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        PairOutput::Remote { light } => {
            let link =
                remote::pairing_link(&base.remote.ticket().await, &code, &base.environment.label);
            if let Some(qr) = remote::terminal_qr(&link, !light) {
                println!("{qr}");
            }
            println!("link: {link}");
            if !remote_enabled {
                println!(
                    "note: remote access is off; start the server with --remote or turn it on in the app"
                );
            }
        }
        PairOutput::Local => {
            println!("pairingUrl: {pairing_url}");
            if remote_enabled {
                println!("note: add --remote for a phone's link and QR code");
            }
        }
    }
    println!(
        "code: {code} (valid {ttl_minutes} min, grants: {})",
        grant.permissions.join(", ")
    );
    println!("expires: {expires_at}");
    Ok(())
}

/// Runs the server until `shutdown` is cancelled (a signal, the status bar
/// icon's Quit or `domovoi-server stop`), then cleans up.
async fn serve(
    args: &Args,
    paths: state::Paths,
    base: Base,
    shutdown: tokio_util::sync::CancellationToken,
    on_ready: Option<OnReady>,
) -> Fallible {
    let Base {
        remote,
        db,
        environment,
        auth,
        web,
    } = base;
    let initial_settings = settings::load(&paths.userdata);
    provider_switch::warn_of_unknown_start_up(&initial_settings);
    // The code printed at start lives a day, so it only works from this machine.
    let pairing = if args.no_startup_code {
        None
    } else {
        Some(auth.issue_local_pairing_code(auth::STARTUP_PAIRING_TTL)?)
    };
    let push_config = push::PushConfig::load(
        &paths.home,
        push::PushConfig {
            key_path: args.apns_key.clone(),
            key_id: args.apns_key_id.clone(),
            team_id: args.apns_team_id.clone(),
            topic: args.apns_topic.clone(),
            private_alerts: args.apns_private_alerts.then_some(true),
            activity_start: args.apns_activity_start.clone(),
        },
    );
    let apns = push::Apns::new(&push_config)?;
    let (provider_updates, _) = tokio::sync::broadcast::channel(16);
    // Before anything reads a record: they are brought to this build's format.
    if let Some(upgraded) =
        data_format::upgrade(&db, &paths.userdata.join("backups"), &paths.userdata)?
    {
        tracing::info!("{upgraded}");
    }
    let store = store::Store::new(db).with_blobs(&paths.userdata);
    review::publish::log_dangling_locks(store.db());
    let (orchestrator, effects) = orchestration::commands::Orchestrator::new(store.clone());
    let orchestrator = Arc::new(orchestrator);
    providers::init_claude_commands(&paths.userdata);
    claude_acp::models::init(&paths.userdata);
    usage_limits::init(&paths.userdata);
    skills::init(&paths.userdata);
    let host = adapters::Host::new(
        orchestrator.clone(),
        paths.userdata.clone(),
        paths.logs.join("provider"),
    );
    let _ = adapters::HOST.set(host.clone());
    host_pressure::set_folders(vec![paths.userdata.clone(), paths.home.join("worktrees")]);
    orchestration::effects::spawn(orchestrator.clone(), host, effects);
    // Before anything listens: runs a stopped server left open are settled,
    // and effects it left undone are queued again.
    let continuation = orchestration::recovery::take_restart_continuation(&store);
    orchestration::recovery::recover(orchestrator.clone());
    bots::workspace::settle_in(&store, &orchestrator).await;
    claude_acp::terminal::recover(&orchestrator, &paths.userdata).await;
    let replayed = orchestrator.replay_outbox();
    if replayed > 0 {
        tracing::info!(replayed, "queued effects a stopped server left undone");
    }
    let terminals = terminal::Terminals::load(
        store.db().clone(),
        initial_settings.save_terminal_screens.unwrap_or(false),
    )?;
    #[cfg(unix)]
    {
        let activity = terminals.clone();
        let stopped = shutdown.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    () = stopped.cancelled() => break,
                    _ = interval.tick() => activity.sample_activity().await,
                }
            }
        });
    }
    let terminal_screens = terminals.clone();
    let shutdown_terminals = shutdown.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        interval.tick().await;
        loop {
            tokio::select! {
                () = shutdown_terminals.cancelled() => break,
                _ = interval.tick() => {
                    let terminals = terminal_screens.clone();
                    let _ = tokio::task::spawn_blocking(move || terminals.capture_screens()).await;
                }
            }
        }
    });
    let pulse = Arc::new(tokio::sync::Notify::new());
    let hosts = {
        let machine = http::machine_names();
        let names = [Some(args.host.as_str()), args.hooks_url.as_deref()]
            .into_iter()
            .flatten()
            .chain(machine.iter().map(String::as_str));
        http::HostRules::new(names, &args.allowed_hosts)
    };
    let home = paths.home.clone();
    let state = Arc::new(state::AppState {
        paths,
        environment,
        auth,
        store,
        providers: orchestrator.providers().clone(),
        prompt_suggestions: prompt_suggestions::Service::new(),
        settings: tokio::sync::RwLock::new(initial_settings),
        cwd: std::env::current_dir()?.to_string_lossy().into_owned(),
        server_epoch: util::new_uuid(),
        provider_updates,
        terminals,
        orchestrator,
        connections: connections::Connections::new(pulse.clone()),
        remote: remote.clone(),
        hosts,
        local: local::Local::new(&home),
        push_configured: apns.is_some(),
        shutdown: shutdown.clone(),
        pulse,
        status: tokio::sync::watch::Sender::new(control::ServerStatus::default()),
        diagnostics: Arc::new(diagnostics::Diagnostics::default()),
        watcher: watcher::WorkspaceWatcher::new(),
    });
    let _ = state::STATE.set(state.clone());
    folder_trust::set_database(state.store.db().clone());
    machine_handoff::spawn(state.clone());
    peer_delegation::spawn(state.clone());
    if state
        .settings
        .read()
        .await
        .continue_threads_after_server_update
        != Some(false)
    {
        orchestration::recovery::continue_after_restart(state.orchestrator.clone(), continuation);
    }
    {
        let state = state.clone();
        tokio::spawn(async move {
            let projects = state.store.list_projects().unwrap_or_default();
            let settings = state.settings.read().await.clone();
            vcs_ops::auto_pull(crate::wire::shell::auto_pull_roots(&projects, &settings)).await;
        });
    }
    {
        // Background agents an older server recorded with their launch receipt as the result,
        // Antigravity plan artifacts an older server recorded only as file changes, and
        // plans it left waiting after they were implemented.
        let store = state.store.clone();
        let logs = state.paths.logs.join("provider");
        let userdata = state.paths.userdata.clone();
        tokio::task::spawn_blocking(move || {
            let fixed = adapters::repair::background_receipts(&store, &logs);
            if fixed > 0 {
                tracing::info!("repaired {fixed} background agent result(s)");
            }
            let plans = adapters::repair::antigravity_plans(&store, &userdata);
            if plans > 0 {
                tracing::info!("repaired {plans} Antigravity plan(s)");
            }
            let subagents = adapters::repair::antigravity_subagents(&store, &userdata);
            if subagents > 0 {
                tracing::info!("repaired {subagents} Antigravity subagent(s)");
            }
            let accepted = adapters::repair::implemented_plans(&store);
            if accepted > 0 {
                tracing::info!("marked {accepted} implemented plan(s) accepted");
            }
            let foreign = adapters::repair::foreign_native_threads(&store);
            if foreign > 0 {
                tracing::info!(
                    "cleared {foreign} provider thread session reference(s) of another agent"
                );
            }
        });
    }
    folder_access::spawn(state.clone(), shutdown.clone());
    control::spawn_status(state.clone());
    control::spawn_maintenance(state.clone());
    keep_awake::spawn(state.clone());
    if !args.no_session_import
        && std::env::var_os("DOMOVOI_NO_SESSION_IMPORT").is_none_or(|v| v.is_empty())
    {
        agent_sync::spawn(state.clone());
    }
    if let Some(apns) = apns {
        tracing::info!("Push notifications on (APNs)");
        push::spawn(state.clone(), apns);
    }
    // Web Push to UnifiedPush endpoints needs no setup: its VAPID key is made on first use.
    push_web::spawn(state.clone());
    // A bot's memory is checked when its chat stops.
    bots::watcher::spawn(state.clone());
    if args.remote || remote.settings().enabled {
        let state = state.clone();
        tokio::spawn(async move {
            // A failure is logged by `start` and shown in the status.
            let _ = state
                .remote
                .start(http::router(state.clone()), http::remote_rpc(state.clone()))
                .await;
        });
    }
    {
        let state = state.clone();
        tokio::spawn(async move { state.providers.refresh(None).await });
    }
    {
        // Snoozed threads wake when their time comes.
        let orchestrator = state.orchestrator.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(20));
            loop {
                tick.tick().await;
                let o = orchestrator.clone();
                let _ = tokio::task::spawn_blocking(move || o.wake_snoozed()).await;
            }
        });
    }
    {
        // A Claude session listed other commands: clients get them now.
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                providers::CLAUDE_COMMANDS_CHANGED.notified().await;
                let all = state.providers.snapshot().await;
                let _ = state.provider_updates.send(all);
            }
        });
    }
    {
        // Accounts' usage limits stay fresh while a client watches them.
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The first tick is now: the boot-time probe reads them then.
            tick.tick().await;
            loop {
                tick.tick().await;
                if state.provider_updates.receiver_count() == 0 {
                    continue;
                }
                let all = state.providers.snapshot().await;
                providers::refresh_stale_limits(&all).await;
            }
        });
    }
    {
        // Spans go to `observability.otlpTracesUrl` too, from the moment it is saved.
        let otlp = |s: &settings::Settings| {
            s.observability
                .as_ref()
                .and_then(|o| o.otlp_traces_url.clone())
        };
        trace_writer::set_otlp_traces_url(otlp(&*state.settings.read().await));
        let mut saved = settings::subscribe();
        tokio::spawn(async move {
            loop {
                match saved.recv().await {
                    Ok(s) => trace_writer::set_otlp_traces_url(otlp(&s)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    {
        // Usage reads gigabytes of provider logs; index the last month in the background.
        let state = state.clone();
        tokio::spawn(async move {
            let settings = state.settings.read().await.clone();
            let base = state.paths.home.clone();
            let _ = tokio::task::spawn_blocking(move || {
                usage::warm(&agent_sessions::ScanEnv::new(&settings, &base))
            })
            .await;
        });
    }
    // Recovers interrupted scheduled runs and starts their timer.
    if let Some(origin) = &args.hooks_url {
        webhooks::set_public_origin(origin);
    }
    scheduled_tasks::service(&state);
    // Threads a usage limit stopped resume (or wake) when it resets.
    usage_recovery::start(state.clone());
    pr_watcher::start(state.clone());
    let hooks_task = if let Some(addr) = &args.hooks_listen {
        use axum::serve::ListenerExt as _;
        let hooks = tokio::net::TcpListener::bind(addr.as_str()).await?;
        let hooks_addr = hooks.local_addr()?;
        let _ = preview::tunnel::HOOKS_PORT.set(hooks_addr.port());
        tracing::info!("Serving webhook URLs on http://{hooks_addr}");
        let hooks = hooks.tap_io(|stream| {
            let _ = stream.set_nodelay(true);
        });
        let (router, stop) = (http::hooks_router(state.clone()), shutdown.clone());
        Some(tokio::spawn(async move {
            if let Err(e) = axum::serve(hooks, router)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await
            {
                tracing::warn!(error = %e, "the webhook listener stopped");
            }
        }))
    } else {
        None
    };

    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port)).await?;
    let local = listener.local_addr()?;
    tracing::info!("Listening on http://{local}");
    // Agents reach the MCP tools on this machine's loopback, keeping IPv4/IPv6
    // family and bracketing IPv6 literals.
    let mcp_host = if local.ip().is_unspecified() || local.ip().is_loopback() {
        if local.ip().is_ipv6() {
            "[::1]".to_owned()
        } else {
            "127.0.0.1".to_owned()
        }
    } else if local.ip().is_ipv6() {
        format!("[{}]", local.ip())
    } else {
        local.ip().to_string()
    };
    let _ = mcp::ENDPOINT.set(format!("http://{mcp_host}:{}/mcp", local.port()));
    if !local.ip().is_loopback() {
        // Plain TCP sessions count as the local owner: no rate limit, no device binding.
        tracing::warn!(
            "--host {} exposes the server beyond this machine without TLS; prefer --remote (iroh) for other devices",
            args.host
        );
    }
    // Now that the port is this server's: apps on this machine can find it and sign in by themselves.
    if args.no_local_sign_in {
        tracing::info!("Apps on this machine pair with a code (--no-local-sign-in)");
    } else if !policy::current().allows_desktop_client() {
        tracing::info!(
            "Apps on this machine pair with a code: the managed policy leaves out the desktop client"
        );
    } else {
        match state.local.publish(
            local,
            &state.environment.environment_id,
            &state.environment.label,
        ) {
            Ok(true) => tracing::info!(
                "Apps on this machine sign in without a code ({})",
                domovoi_local::descriptor_path(&state.paths.home).display()
            ),
            Ok(false) => tracing::info!(
                "Apps on this machine pair with a code: the server listens beyond this machine"
            ),
            Err(e) => tracing::warn!(
                "Apps on this machine pair with a code: {} could not be written: {e}",
                domovoi_local::descriptor_path(&state.paths.home).display()
            ),
        }
    }
    if let Some(pairing) = &pairing {
        tracing::info!("Authentication required. Open Domovoi using the pairing URL.");
        // Use the actual bound port so `--port 0` prints a usable URL.
        let pairing_base = if args.port == 0 {
            format!("http://localhost:{}", local.port())
        } else {
            web.trim_end_matches('/').to_owned()
        };
        // stdout, not the log: the code grants full access for a day.
        println!("pairingUrl: {pairing_base}/pair#token={pairing}");
    }
    lifecycle::watch_signals(shutdown.clone());
    // An entry left by an older copy of this executable is brought up to date.
    let login_entry = autostart::Entry::current(
        &state.paths.home,
        &args.host,
        args.port,
        &args.relays,
        &carried_flags(args),
    )
    .ok();
    if let Some(entry) = &login_entry {
        autostart::ensure(entry);
    }
    if let Some(on_ready) = on_ready {
        on_ready(control::Control::new(state.clone(), login_entry));
    }
    let served = {
        let router = http::router(state.clone());
        let serving = serve_tcp_auto(listener, router, shutdown.clone());
        let state = state.clone();
        let stop = shutdown.clone();
        let remote_accept = remote.clone();
        tokio::select! {
            r = serving => r,
            // Retract discovery and stop accepting new local/iroh connections
            // immediately, close all sockets, and cut anything past SHUTDOWN_GRACE.
            () = async move {
                stop.cancelled().await;
                state.local.retract();
                remote_accept.stop_accepting();
                state.connections.close_everything();
                tokio::time::sleep(SHUTDOWN_GRACE).await;
            } => Ok(()),
        }
    };
    state.local.retract();
    remote.stop_accepting();
    if let Some(hooks_task) = hooks_task {
        let _ = tokio::time::timeout(SHUTDOWN_GRACE, hooks_task).await;
    }
    peer_links::shutdown_all().await;
    // Turns this stop cuts off continue when the server is back.
    if let Some(host) = adapters::HOST.get() {
        orchestration::recovery::record_restart_continuation(&state.store, &host.live_runs());
        host.shutdown().await;
    }
    // Don't leave login shells running after the server exits.
    state.terminals.shutdown();
    remote.stop().await;
    state.store.db().checkpoint_truncate();
    tracing::info!("Stopped");
    Ok(served?)
}

/// Serves direct TCP connections with HTTP/1.1 (including WebSocket upgrades)
/// and HTTP/2 (h2c prior knowledge) auto-detection, `TCP_NODELAY`, header-read
/// timeout, and HTTP/2 keepalives.
async fn serve_tcp_auto(
    listener: tokio::net::TcpListener,
    router: axum::Router,
    shutdown: tokio_util::sync::CancellationToken,
) -> std::io::Result<()> {
    let tasks = tokio_util::task::TaskTracker::new();
    let mut builder =
        hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
    builder
        .http1()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(std::time::Duration::from_secs(20));
    builder
        .http2()
        .timer(hyper_util::rt::TokioTimer::new())
        .keep_alive_interval(Some(std::time::Duration::from_secs(20)))
        .keep_alive_timeout(std::time::Duration::from_secs(20));
    let builder = Arc::new(builder);
    loop {
        let (stream, addr) = tokio::select! {
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok(pair) => pair,
                Err(e) => {
                    tracing::debug!("tcp accept failed: {e}");
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    continue;
                }
            },
        };
        let _ = stream.set_nodelay(true);
        let svc = router
            .clone()
            .layer(axum::Extension(axum::extract::ConnectInfo(addr)));
        let svc = hyper_util::service::TowerToHyperService::new(svc);
        let builder = builder.clone();
        let conn_stop = shutdown.clone();
        tasks.spawn(async move {
            let io = hyper_util::rt::TokioIo::new(stream);
            let conn = builder.serve_connection_with_upgrades(io, svc);
            tokio::pin!(conn);
            tokio::select! {
                res = &mut conn => {
                    if let Err(e) = res {
                        tracing::debug!("tcp connection ended: {e}");
                    }
                }
                () = conn_stop.cancelled() => {
                    conn.as_mut().graceful_shutdown();
                    let _ = tokio::time::timeout(SHUTDOWN_GRACE, &mut conn).await;
                }
            }
        });
    }
    tasks.close();
    let _ = tokio::time::timeout(SHUTDOWN_GRACE, tasks.wait()).await;
    Ok(())
}

/// How long open connections get to finish once shutdown starts.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// `domovoi-server connect`: a loopback bridge to a remote server.
#[cfg(test)]
mod tests {
    #[test]
    fn the_machine_label_drops_the_domain() {
        assert_eq!(
            super::short_host_name("fedora-4.home").as_deref(),
            Some("fedora-4")
        );
        assert_eq!(super::short_host_name("box").as_deref(), Some("box"));
        assert_eq!(super::short_host_name(" "), None);
    }

    #[test]
    fn providers_are_named_on_the_command_line() {
        use super::{Args, Cmd, cli::ProvidersCmd, provider_switch};
        use clap::Parser;
        let parsed = |args: &[&str]| {
            Args::try_parse_from(["domovoi-server"].iter().chain(args)).map_err(|e| e.to_string())
        };
        // The flag repeats, and each use takes one id or a list.
        let args = parsed(&[
            "--disable-provider",
            "pi",
            "--disable-provider",
            "opencode,codex",
        ])
        .unwrap();
        assert_eq!(
            provider_switch::start_up_ids(&args.disable_provider, Some("grok"))
                .into_iter()
                .collect::<Vec<_>>(),
            ["codex", "grok", "opencode", "pi"]
        );
        assert!(parsed(&[]).unwrap().disable_provider.is_empty());

        let command = |args: &[&str]| match parsed(args).unwrap().command {
            Some(Cmd::Providers { action }) => action,
            _ => panic!("{args:?} is a providers command"),
        };
        assert!(matches!(
            command(&["providers", "list"]),
            ProvidersCmd::List { json: false }
        ));
        assert!(matches!(
            command(&["providers", "list", "--json"]),
            ProvidersCmd::List { json: true }
        ));
        assert!(
            matches!(command(&["providers", "enable", "pi"]), ProvidersCmd::Enable { id } if id == "pi")
        );
        assert!(
            matches!(command(&["providers", "disable", "claudeAgent"]), ProvidersCmd::Disable { id } if id == "claudeAgent")
        );
        assert!(
            matches!(command(&["providers", "import", "codex", "off"]), ProvidersCmd::Import { id, state } if id == "codex" && state == "off")
        );
        assert!(
            matches!(command(&["providers", "remove-imported", "codex"]), ProvidersCmd::RemoveImported { id, include_continued: false, yes: false } if id == "codex")
        );
        assert!(matches!(
            command(&[
                "providers",
                "remove-imported",
                "codex",
                "--include-continued",
                "--yes"
            ]),
            ProvidersCmd::RemoveImported {
                include_continued: true,
                yes: true,
                ..
            }
        ));
        // Import is on or off, and a switch names its provider.
        assert!(parsed(&["providers", "import", "codex", "maybe"]).is_err());
        assert!(parsed(&["providers", "disable"]).is_err());
    }

    #[tokio::test]
    async fn serve_tcp_auto_serves_http1_and_http2() {
        use axum::{Router, routing::get};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let app = Router::new().route("/health", get(|| async { "ok" }));
        let server = tokio::spawn(super::serve_tcp_auto(listener, app, stop.clone()));

        let h1 = reqwest::Client::builder()
            .http1_only()
            .build()
            .unwrap()
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(h1.version(), reqwest::Version::HTTP_11);
        assert_eq!(h1.text().await.unwrap(), "ok");

        let h2 = reqwest::Client::builder()
            .http2_prior_knowledge()
            .build()
            .unwrap()
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(h2.version(), reqwest::Version::HTTP_2);
        assert_eq!(h2.text().await.unwrap(), "ok");

        stop.cancel();
        server.await.unwrap().unwrap();
    }
}
