# Native apps and platform guides

Domovoi does **not** ship an Electron wrapper or a shared web view. Every operating system gets a genuine native client built with its own platform UI toolkit — all powered by a single shared Rust client core.

## Shared Rust core and enforced feature parity

Every Domovoi client shares **`domovoi_core`** (`crates/domovoi-core`), a deterministic Rust core built on [Crux](https://github.com/redbadger/crux) that owns connection management, the iroh QUIC bridge, RPC framing, thread transcripts, syntax highlighting, `vt100` terminal emulation, approvals, usage analytics, and Git/PR/issue workflows:

- **Apple (macOS, iOS, iPadOS)** and **Android** call `domovoi_core` through **BoltFFI** native Swift and Kotlin bindings.
- **Domovoi Raven (`domovoi-raven`)**, the Windows and Linux app, links `domovoi_core` directly in Rust and uses `crates/domovoi-desktop-host` for Tokio async effects, OS keychain storage, and `domovoi://` link hand-off.
- Automated CI parity checks (`just parity`) verify that every platform shell handles the core's events and view model fields so no OS lags behind.

| Platform | Native Client | UI Technology | Server Options |
| --- | --- | --- | --- |
| **macOS** (15+, Apple Silicon) | `Domovoi.app` *(plus `Domovoi Raven`)* | **SwiftUI + AppKit** (Liquid Glass on macOS 26) | `Domovoi Server.app` (menu bar Login Item) or CLI |
| **iPhone & iPad** (iOS/iPadOS 26+) | `Domovoi` | **SwiftUI** (Liquid Glass, WidgetKit, ActivityKit, Share Extension) | — |
| **Windows** (10 1809+, x64) | `Domovoi Raven` | **Rust + [Raven](https://github.com/oscar-soirey/Raven)** (GPU-drawn) | Tray app, CLI, or Windows Scheduled Task |
| **Android** (10+ / API 29+) | `Domovoi` | **Kotlin + Jetpack Compose** (Material 3 Adaptive, Glance) | — |
| **Linux** (x64) | `Domovoi Raven` | **Rust + Raven** (Vulkan) | Tray app (`AppIndicator`), CLI, or `systemd` user service |

---

## macOS

`Domovoi.app` is a native SwiftUI and AppKit application compiled for Apple Silicon (macOS 15+):

- **Native platform craft:** Uses macOS 26 Liquid Glass materials (`.glassEffect`, `.glassButton`) where available with crisp system materials on macOS 15, native sidebar and toolbar layouts, and native keyboard shortcuts (`⌘K` command palette, `⌘J` side panel).
- **OS integrations:** Stores credentials in the macOS Keychain, supports on-device Speech dictation directly in the composer, registers the `domovoi://` URL scheme, and automatically authenticates with a local `domovoi-server` with zero pairing.
- **Menu bar server (`Domovoi Server.app`):** Runs without a Dock icon, displays live connection status (`>_`), copies pairing links or shows QR codes, revokes paired devices, and registers as a native macOS Login Item (**System Settings → General → Login Items**).

## iPhone and iPad

The Apple mobile app is built in Swift 6 and SwiftUI for iOS and iPadOS 26+:

- **Adaptive layouts & Liquid Glass:** Designed for one-handed iPhone control (floating glass composer, swipe actions, touch-sized approval cards) and spacious iPad split views with external keyboard support.
- **Live Activities & Dynamic Island:** Tracks the active turn's current step, tool call, to-do progress, and pending approvals right on the Lock Screen and Dynamic Island, with interactive **App Intents** to decline, allow (once or for the session), pick one of a question's answers, or stop the turn without opening the app. Everything but Decline asks for the phone to be unlocked. With an APNs key the server can start the activity itself while the app is closed (see [Push notifications (iPhone)](remote-access.md#push-notifications-iphone)).
- **Home Screen Widgets & Share Extension:** Monitor active threads from WidgetKit widgets (small, medium, large, and three Lock Screen sizes), brought up to date in the background when a push arrives, and share text snippets, web URLs, or up to 4 images from Safari or any app directly into a Domovoi thread.
- **Camera QR pairing & privacy:** Pair in seconds by scanning the server's QR code, dictate prompts on-device, store keys in the iOS Keychain, and receive background alerts through your own APNs key (see [Push notifications (iPhone)](remote-access.md#push-notifications-iphone)). Its `PrivacyInfo.xcprivacy` declares zero tracking and zero collected data types.

## Windows

Windows runs **Domovoi Raven** (`domovoi-raven.exe`), the same desktop app as on Linux, with no Electron, no .NET runtime, and no Visual C++ redistributable required.

- Credentials are kept in Windows Credential Manager.
- Headless servers run as a Windows Scheduled Task.

Read the complete [Windows guide](windows.md) for MSI options, server launcher details, and known limits.

## Android

The Android client is built in native Kotlin using **Jetpack Compose** and **Material 3**:

- **Material 3 Adaptive layouts:** Uses Jetpack Compose Adaptive and Navigation 3 to adapt cleanly across phones, foldables, and tablets, with three panes on wide screens. Where you were is kept across rotation, a theme change and the system ending the app.
- **The iPhone app's features, action for action:** project groups that fold and rows that reveal Archive, Snooze, Settle, Pin and Unread; a full-screen image viewer with zoom; long-press menus on every transcript row; a composer with attachments, dictation and hardware-keyboard shortcuts; files, git, terminal, pull requests, issues, usage, artifacts and scheduled tasks. The terminal adds pinch-to-zoom and a scrollback thumb.
- **A notification per running turn:** up to two turns each keep an ongoing notification with the step under way, the to-do progress and what an approval or a question asks; it stays for 15 minutes after the turn ends with how it came out. Approvals are answered from the notification (after unlocking), and so is a question with one typed answer. These update while the app's process lives; there is no server-pushed live update as on the iPhone.
- **Share sheet, widget and shortcuts:** share text, links and images into a new thread with instructions and a project; a Glance home-screen widget in three sizes lists the threads that need you first.
- **CameraX pairing and Keystore storage:** built-in QR pairing, and credentials sealed with an Android Keystore key. The app is excluded from backup, so a restored phone never clones the device's identity.
- **Zero-Google-Services push (UnifiedPush):** Receive background "Needs your approval", "Finished", and "Failed" notifications — and approve or decline tool calls right from the notification shade — using any UnifiedPush distributor (such as ntfy or NextPush) over RFC 8291 end-to-end encrypted Web Push. Settings says whether push is set up and what to do when it is not. See [Push notifications (Android)](remote-access.md#push-notifications-android).
- **TalkBack and large text:** rows, headers and controls carry spoken labels and actions as VoiceOver has them on the iPhone, layouts reflow past 1.3 times the usual text size, and pulsing indicators stand still when animations are off.

Not on Android: lock-screen widgets, localisation (the iPhone app has none either), and a distributor that demands the server's VAPID key before it takes pushes. See [what was checked and how](verification.md#android-client-parity-with-the-iphone-app).

## Linux and cross-platform desktop (`Domovoi Raven`)

`Domovoi Raven` (`domovoi-raven`) is a Rust desktop app drawn on the GPU with the [Raven](https://github.com/oscar-soirey/Raven) UI library. It is the only app for Windows and Linux, and is held to the same parity check as the others.

- **The Mac app's features:** commit, push and open pull requests; review, comment on and merge them; issues, usage, scheduled tasks, terminals, files, artifacts, side chats and the command palette.
- **On Linux:** needs a Vulkan driver (`libvulkan1` / `vulkan-loader`), opens the desktop's own file dialogs, and comes with an `./install.sh` in the release tarball that registers the desktop entry, icon, and `domovoi://` handler.
- **Headless or tray server:** Run `domovoi-server` with an `AppIndicator` system tray icon on desktop Linux, or headless as a `systemd` user service (`domovoi-server service install --linger`) listening on `127.0.0.1` only while reachable over iroh. See [A Linux server](remote-access.md#a-linux-server).
- **Also runs on macOS**, drawn with Metal, beside the SwiftUI app.

The **System** appearance follows the system on every platform. On Linux it asks the desktop portal (`org.freedesktop.appearance`), and stays dark where there is none.

Not in Raven: the companion (the drawn character of the Apple and Android apps). `tools/parity-allowlist.toml` has the full list with reasons.
