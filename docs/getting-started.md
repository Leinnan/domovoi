# Getting started

Domovoi runs coding agents on your own machine and lets you control them from native apps on macOS, Windows, Linux, iPhone, iPad, and Android — with zero accounts, zero cloud servers, and zero telemetry.

## How it fits together

- **Domovoi Server** (`domovoi-server`) runs on the computer where your Git repositories and coding agents live.
- **Domovoi Apps** are true native clients built with each platform's own UI framework (SwiftUI on Apple, pure-Rust WinUI 3 on Windows, Jetpack Compose on Android, and GPU-accelerated Rust Iced on Linux/desktop).
- **Private remote access over iroh** connects your devices end-to-end encrypted by cryptographic key — no account, no VPN, and no port forwarding required.

## Prerequisites

Install and sign in to at least one supported coding agent on the machine that will run Domovoi Server:

- **Claude Code**: sign in on that machine (`claude auth login`). Domovoi installs the runtime it runs Claude Code with, from **Settings → Providers** or at the first Claude turn (about 200 MB). A claude.ai subscription (Pro, Max, Team) is used only once you allow it under **Settings → Agents → Claude subscription use**; an API key or an Anthropic Console sign-in needs no setting. See [Claude Code in Domovoi](claude-code.md).
- **Codex** (`codex`): sign in on that machine (`codex login`). A ChatGPT plan pays for the turns you send; scheduled and background work needs an API key, or **Settings → Agents → Codex subscription use** set to allow it. See [Codex in Domovoi](codex.md).
- **OpenCode** (`opencode` 2.0.18+)
- **pi** (`pi`)
- **Google Antigravity** (`agy` 1.5+) or any **Agent Client Protocol (ACP)** agent — these can also be installed and signed in directly from **Settings → Providers** inside any Domovoi app.

## 1. Download and install

Download the latest release for your platform from [GitHub Releases](https://github.com/Leinnan/domovoi/releases/latest):

### macOS (15+, Apple Silicon)

1. Open `Domovoi-<version>-macos.dmg`.
2. Drag **Domovoi.app** (native SwiftUI client) and **Domovoi Server.app** (Dock-less menu bar server) into `/Applications`.
3. For terminal-only or SSH usage, download the standalone `domovoi-server` tarball instead.

### Windows (10 1809+, x64)

Run the per-user MSI installer — no administrator privileges and no Visual C++ redistributable are needed:

- `Domovoi-<version>-x64.msi`: installs `Domovoi.exe` (native WinUI 3 app), `domovoi-server.exe`, `domovoi-server-launcher.exe`, and optionally `domovoi-desktop.exe`.
- `Domovoi-Server-<version>-x64.msi`: installs the server only.

See the [Windows guide](windows.md) for feature flags, upgrades, and scheduled task details.

### Linux

Unpack the release tarballs for your architecture:

- `domovoi-server-<version>-linux-<arch>.tar.gz` for the server (tray app, CLI, or headless `systemd` user service).
- `domovoi-desktop-<version>-linux-<arch>.tar.gz` for `Domovoi Desktop` (native Iced client). Run `./install.sh` inside the unpacked folder to register the app icon, launcher entry, and `domovoi://` link handler.

### iPhone, iPad, and Android

- **iPhone & iPad (iOS/iPadOS 26+):** Install from a published TestFlight / release build, or build from source.
- **Android (10+ / API 29+):** Install from GitHub Releases or build from source. For background push notifications without Google Play Services, install any UnifiedPush distributor (such as ntfy or NextPush).

See [Platform guides](platforms.md) for OS-specific integrations, or [development.md](development.md) to build any component from source.

## 2. Start the server and connect locally

1. Launch **Domovoi Server** from your applications menu, or start it from a terminal:
   ```sh
   domovoi-server --tray
   ```
   On a headless machine, run `domovoi-server` without `--tray`.
2. Open the Domovoi desktop app on the same machine. It discovers the local server automatically and authenticates as your OS user with no pairing code needed.

> Already using Claude Code or Codex in your terminal? Domovoi automatically discovers recent folders from `~/.claude/projects` and `~/.codex/sessions` and syncs your sessions into the sidebar.

## 3. Connect from your phone or another computer

1. Enable **Remote Access** from the status bar icon, or start once with:
   ```sh
   domovoi-server --remote
   ```
   The preference is saved in `<home>/remote.json` so `--remote` is only needed once.
2. Generate a one-time pairing link and QR code from the status bar menu (**Show Pairing QR Code** / **Copy Pairing Link**) or from the terminal:
   ```sh
   domovoi-server pair --remote
   ```
3. Scan the QR code or open the `domovoi://` link in Domovoi on your phone, tablet, or secondary desktop.

Connections upgrade automatically to direct peer-to-peer QUIC over [iroh](https://iroh.computer) with an end-to-end encrypted relay fallback. For custom relays, LAN-only mode, push notifications, and webhooks, see [Remote access, pairing & push](remote-access.md).

## 4. Run in the background

- **Desktop (start at login):** Enable **Launch at Login** in the status bar menu, or run:
  ```sh
  domovoi-server autostart on
  ```
- **Headless server (Linux or Windows):** Install a `systemd` user unit on Linux or a Windows Scheduled Task:
  ```sh
  domovoi-server service install          # add --linger on Linux to start at boot
  ```

## 5. Verify your installation

Run the built-in diagnostic check at any time:

```sh
domovoi-server doctor
```

`doctor` verifies your home folder permissions, private key ACLs, SQLite database health, installed agent CLIs, Git tools, local sign-in descriptor, and remote access configuration.
