# Security, privacy, and the iroh protocol

Domovoi is built on a single premise: **your source code, prompts, terminal output, and credentials belong exclusively on your hardware.** There is no Domovoi cloud, no account system, and no telemetry pipeline.

## Zero data collection — not even optional

Domovoi collects **zero** analytics, **zero** crash reports, **zero** usage metrics, and **zero** diagnostic pings. There is no opt-in or opt-out telemetry toggle because no collection code exists anywhere in the server or the apps.

| Component | What leaves your machine | Verification |
| --- | --- | --- |
| **Domovoi Server** (`domovoi-server`) | Nothing to Domovoi. Agent CLIs talk directly to the AI providers you configure and sign in to. Their credentials stay theirs: for Claude Code and Codex, Domovoi reads no credential file or keychain entry and makes no request to Anthropic or OpenAI of its own ([Claude Code in Domovoi](claude-code.md), [Codex in Domovoi](codex.md)). | Open-source Rust in `apps/server`; zero analytics dependencies or phone-home endpoints. |
| **Native Apps** (macOS, iOS, Windows, Linux, Android) | Only traffic to Domovoi servers you explicitly pair with. Zero third-party analytics or crash SDKs. | Apple iOS manifest (`apps/domovoi-apple/iOS/PrivacyInfo.xcprivacy`) declares `NSPrivacyTracking: false` and `NSPrivacyCollectedDataTypes: []`. |
| **iPhone Push Notifications** | Optional; uses **your own** Apple APNs key. `--apns-private-alerts` keeps thread titles, commands, files, questions, and answers away from Apple. | Configured locally in `<home>/push.json` (`apps/server/src/push.rs`). |
| **Android Push Notifications** | Optional; uses **UnifiedPush** (ntfy, NextPush, etc.) with RFC 8291 end-to-end encrypted Web Push signed with your server's own VAPID key. Zero Google Play Services required. | `apps/server/src/push_web.rs` and `unifiedpush-connector` in `apps/domovoi-android`. |
| **Domovoi Website & Docs** | Zero cookies, zero analytics, zero external font/script CDNs, and offline static search (`Pagefind`). | Strict `Content-Security-Policy: default-src 'self'` verified in CI. |

## End-to-end encrypted remote access via iroh

Remote access (`crates/domovoi-remote`) is built on **[iroh](https://iroh.computer)** — dial-by-key QUIC with NAT hole punching and an end-to-end encrypted relay fallback.

### How iroh protects every connection

1. **Cryptographic identity (Ed25519 `EndpointId`):** When remote access starts, `domovoi-server` generates a persistent secret key at `<home>/remote/secret.key` (mode `0600` on Unix, owner-only ACL on Windows). Clients dial the server by its public `EndpointId`, and iroh's **mutually authenticated TLS 1.3 over QUIC** handshake proves both endpoints hold their keys.
2. **Direct peer-to-peer first:** iroh negotiates direct UDP hole-punched paths between your phone/laptop and your server (`ALPN: domovoi/http/1` for HTTP/WebSocket and `domovoi/rpc/1` for packed Rust RPC frames) with no inbound port forwarding and no VPN.
3. **End-to-end encrypted relay fallback:** When a strict corporate firewall or symmetric NAT blocks direct UDP, packets travel through a relay. Because TLS 1.3 terminates inside the endpoints, the relay only sees opaque encrypted QUIC frames — never your prompts, source code, diffs, terminal output, or bearer tokens.
4. **Full network control:** Choose the exact trust boundary you want:
   ```sh
   domovoi-server --remote                                    # default: direct P2P + n0 encrypted relays
   domovoi-server --remote --relay https://relay.example.com  # self-hosted iroh-relay
   domovoi-server --remote --relay disabled                   # LAN-only direct QUIC, zero external relays
   ```

## Authentication and pairing

### Device-bound sessions

Pairing a remote device requires a **one-time 60-bit random code** (QR code or `domovoi://connect` link, defaulting to a 10-minute TTL). Completing pairing issues a session token **cryptographically bound to the client's iroh `EndpointId`**.

- A token copied to another device is rejected because the TLS handshake presents a different peer key.
- A token bound to an iroh device is rejected over plain TCP.
- Unused remote sessions expire after 30 days and can be revoked immediately from **Settings → Access**, the status bar menu, or `domovoi-server remote revoke <id>`.
- Failed pairing attempts are rate-limited (per device key over iroh, and 10/min per IP over plain TCP). Pairing codes are never written to log files.

### External links always ask first

A `domovoi://connect` link clicked outside the app (from a browser, email, or chat) never connects automatically. The app displays the start of the server's unfakeable cryptographic key, preserves your saved server name if known, and waits for an explicit **Connect** or **Cancel** confirmation.

### Zero-pairing same-machine authentication

A desktop app running on the same computer as `domovoi-server` signs in without a pairing code using a mutual-proof local handshake (`crates/domovoi-local`):

1. The server writes a non-secret descriptor to `<home>/local/server.json`.
2. The desktop client writes a one-time random secret into `<home>/local/requests/<id>` and posts `<id>` to `POST /api/domovoi/local/session`.
3. The server reads and immediately deletes the file, returning the session along with the secret it read.

This proves both sides run as your OS user (a rogue process occupying the port cannot read your private home directory and cannot echo the secret). The route refuses any iroh peer and any request carrying a browser `Origin` header. Use `--no-local-sign-in` to disable automatic local sign-in.

## Host, browser, and secret hardening

### Private home directory and OS permissions

At every startup, `domovoi-server` locks down `<home>/userdata`, `<home>/remote`, and `<home>/local`:

- **macOS & Linux:** directories are enforced to mode `0700`; database files (`domovoi.sqlite`, `-wal`, `-shm`), secret keys, `remote.json`, and signing keys are enforced to mode `0600`.
- **Windows:** secret files are created with an owner-only security descriptor from creation (`CreateFileW`), and private directories receive an owner-only ACL.
- Run `domovoi-server doctor` to audit every private directory and secret file.

### DNS rebinding and CSRF protection

Even on loopback (`127.0.0.1`), `domovoi-server` defends against malicious web pages attempting DNS rebinding or cross-site requests:

- **`Host` allowlist:** Plain-TCP requests must target an IP literal, `localhost` / `*.localhost`, this machine's hostname / `.local`, or `.ts.net` / `.lan` / `.internal` / `.home.arpa` (plus any explicit `--allowed-host`). Everything else receives `403`.
- **`Origin` enforcement & no cookies:** Mutating requests with a foreign `Origin` header receive `403`. Sessions use bearer tokens only — never cookies.

### Secrets outside transcripts (`request_secret`)

When a coding agent needs a login token, API key, pairing code, or `sudo` password, Domovoi's built-in `request_secret` tool presents a dedicated single-line password card in your app. The value is delivered via an owner-only temporary file or one-use reference — it is never written into the conversation transcript or model context.

### Administrator policy (`policy.json`)

Teams and security-conscious users can deploy a read-only administrator policy file (`policy.json`) to lock server settings or disable remote access, webhooks, specific providers, or the preview tunnel. When a policy disables remote access (`limits.clients` omitting `remote`), iroh does not start and existing remote device sessions are signed out on startup.

## Further reading

- [Remote access, pairing, push notifications & webhooks](remote-access.md)
- [Windows security & per-user installation details](windows.md)
