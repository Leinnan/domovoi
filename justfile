# domovoi: the Rust server, the Crux client core, the macOS, iPhone, Android
# and Windows apps. `just` lists the recipes. Apple packaging needs Xcode,
# xcodegen and boltffi (`cargo install boltffi_cli`); the Mac builds are Apple
# silicon only (Rust target aarch64-apple-darwin). Windows: docs/windows.md
# (`just windows-doctor` checks the tools).

set shell := ["bash", "-euo", "pipefail", "-c"]
# On Windows, `bash` in PATH is WSL's (C:\Windows\system32\bash.exe), which has
# none of the Windows toolchain, so point Windows at Git for Windows' bash.
set windows-shell := ["C:/Program Files/Git/bin/bash.exe", "-euo", "pipefail", "-c"]

# Python 3 is `python` on Windows (`python3` there is the Store's stand-in).
python := if os_family() == "windows" { "python" } else { "python3" }
version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1`
mac := "apps/domovoi-apple"
derived := mac / "build"
dist := "dist"
home := ".reference/domovoi-home"
port := "13774"
sim := "iPhone 17 Pro"
ios_bundle := "com.crayen.domovoi"
droid := "apps/domovoi-android"
android_sdk := env("ANDROID_HOME", env("HOME", "") / "Library/Android/sdk")
android_ndk := android_sdk / "ndk/29.0.13846066"
android_jdk := env("JAVA_HOME", "/Applications/Android Studio.app/Contents/jbr/Contents/Home")
# A boltffi overlay for `android-ffi`, relative to crates/domovoi-ffi
# (`boltffi.x86_64.toml` builds the emulator's ABI only, as CI does).
android_overlay := env("DOMOVOI_ANDROID_OVERLAY", "")
adb := android_sdk / "platform-tools/adb"
avd := "Pixel_5"
# The Linux machine `just linux-*` deploys to and manages (ssh destination).
linux_host := env("DOMOVOI_LINUX_HOST", "piotr@192.168.1.99")
android_id := "com.crayen.domovoi"
# Size budgets (MB) of the Mac apps' executables; `mac-package` fails above them.
client_budget := "40"
server_budget := "80"
lsregister := "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

# Signing team for the macOS release and iPhone apps.
export DEVELOPMENT_TEAM := env("DEVELOPMENT_TEAM", "LALG9U2L97")

default:
    @just --list --unsorted

# --- Rust ---

# Build everything (debug)
build:
    cargo build --workspace

# Every test
test:
    cargo test --workspace

# Every RPC method called for each answer and failure it can give, group by
# group (apps/server/tests/cases/groups); six to ten minutes. `just rpc-groups vcs-status,vcs-refs` runs some
rpc-groups groups="":
    {{ if groups == "" { "" } else { "DOMOVOI_GROUPS=" + groups } }} cargo test -p domovoi-server --test rpc_calls every_rpc_group_answers_as_recorded -- --ignored --nocapture

# Turns of the real agent CLIs (spends tokens): `just live claude`, `just live codex`,
# `just live claude native_fork`, `just live antigravity`, `just live pi`. Models: DOMOVOI_LIVE_CLAUDE_MODEL (default
# claude-haiku-5-5), DOMOVOI_LIVE_CODEX_MODEL (default gpt-6-luna), DOMOVOI_LIVE_PI_ACCOUNT_MODEL (default
# openai-codex/gpt-5.6-luna: one turn on pi's ChatGPT login, every other provider off). What the tests'
# calls sent and got is written to target/live-<provider>.ndjson (or DOMOVOI_WIRE_OUT).
# Claude runs through the claude-agent-acp that DOMOVOI_CLAUDE_ACP_BINARY names (else the one
# your own Domovoi installed). Signed in with a claude.ai subscription, its turns run only with
# DOMOVOI_LIVE_CLAUDE_SUBSCRIPTION=attended (`always` for scheduled_run): docs/claude-code.md.
# Codex signed in with a ChatGPT plan runs the turns the tests send; its scheduled_run needs
# DOMOVOI_LIVE_CODEX_SUBSCRIPTION=always: docs/codex.md.
live provider filter="":
    #!/usr/bin/env bash
    set -uo pipefail
    case "{{provider}}" in
      claude) export DOMOVOI_LIVE_CLAUDE_MODEL="${DOMOVOI_LIVE_CLAUDE_MODEL:-claude-haiku-5-5}" ;;
      codex) export DOMOVOI_LIVE_CODEX_MODEL="${DOMOVOI_LIVE_CODEX_MODEL:-gpt-6-luna}" ;;
      # Both: what goes from one to the other (a provider switch).
      both) export DOMOVOI_LIVE_CLAUDE_MODEL="${DOMOVOI_LIVE_CLAUDE_MODEL:-claude-haiku-5-5}" DOMOVOI_LIVE_CODEX_MODEL="${DOMOVOI_LIVE_CODEX_MODEL:-gpt-6-luna}" ;;
      # Signs a fresh profile in (finishes by itself only when Google asks for no browser).
      antigravity) export DOMOVOI_LIVE_ANTIGRAVITY_MODEL="${DOMOVOI_LIVE_ANTIGRAVITY_MODEL:-gemini-4-neon}" ;;
      pi) export DOMOVOI_LIVE_PI_ACCOUNT_MODEL="${DOMOVOI_LIVE_PI_ACCOUNT_MODEL:-openai-codex/gpt-5.6-luna}" ;;
      *) echo "live: claude, codex, both, antigravity or pi" >&2; exit 2 ;;
    esac
    out="${DOMOVOI_WIRE_OUT:-target/live-{{provider}}.ndjson}"
    rm -f "$out"
    DOMOVOI_WIRE_OUT="$PWD/$out" cargo test -p domovoi-server --test provider_turns "live::{{ if provider == "both" { "a_thread_switched" } else if provider == "antigravity" { "antigravity::" + filter } else { provider + "::" + filter } }}" -- --test-threads="${LIVE_THREADS:-{{ if provider == "antigravity" { "1" } else { "3" } }}}" --nocapture
    exit $?

# Build this checkout's measurements (benches, `perf_*` tests, the server) and keep them
# under .reference/perf/<label>, so they can be run again after the code has changed
# (`--commit <rev>` builds that commit instead of the checkout as it is)
perf-save label *args:
    {{python}} tools/perf.py save {{label}} {{args}}

# Run a kept build's measurements once (`--only bench|store|load|remote|real` runs one group)
perf-run label *args:
    {{python}} tools/perf.py run {{label}} {{args}}

# Keep this checkout's measurements under <label> and run them once
perf label: (perf-save label) (perf-run label)

# Run two kept builds in alternation (`-n 3` pairs by default), then compare them:
# the way to measure a change on a machine that is busy with other work
perf-pairs before after *args:
    {{python}} tools/perf.py pairs {{before}} {{after}} {{args}}
    {{python}} tools/perf.py compare {{before}} {{after}}

# The table of two kept builds' medians (`just perf-compare --self <label>`: one build
# against itself, which shows the noise; `--changed` leaves out what is the same)
perf-compare *args:
    {{python}} tools/perf.py compare {{args}}

# Every client uses every core event and view field, bar tools/parity-allowlist.toml (`--matrix` prints counts)
parity *args:
    {{python}} tools/parity.py {{args}}

# Build everything and fail on any compiler warning or lint-gate finding
check: lfs-check parity
    #!/usr/bin/env bash
    set -uo pipefail
    bash tools/apple/check-thread-reads.sh || exit 1
    for cmd in "cargo build --workspace" "cargo test --workspace --no-run"; do
      out=$($cmd 2>&1) || { echo "$out"; exit 1; }
      # A dependency's future-incompatibility notice is not a warning about this code.
      if grep -v 'will be rejected by a future version of Rust' <<<"$out" | grep -E -A6 '^(warning|error)'; then exit 1; fi
    done
    # The lint gate, outside tests: no `unwrap()` (an `expect` names its
    # invariant), no std lock held across an await, no oversized enum variant,
    # and nothing `clippy.toml` disallows (a child process started outside
    # `process.rs`, a queue with no limit that does not say what bounds it,
    # JSON held as JSON outside a module that says whose format it reads).
    cargo clippy -q --workspace --lib --bins -- -A clippy::all \
      -D clippy::unwrap_used -D clippy::await_holding_lock -D clippy::large_enum_variant \
      -D clippy::disallowed_methods -D clippy::disallowed_types -D clippy::disallowed_macros \
      -D unfulfilled_lint_expectations

# The checkout has its Git LFS files (images and icons), not pointer files
# in their place, and every file a `.gitattributes` rule puts in LFS is stored
# there. `check` and the packaging recipes run it first.
lfs-check:
    @bash tools/lfs-check.sh

# Run the server (debug) on `port` with state in `home`
server port=port home=home:
    cargo run -p domovoi-server -- --home-dir {{home}} --port {{port}}

# Print a pairing link for a running server
pair port=port home=home:
    cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair

# Run the server with its status bar icon
tray port=port home=home:
    cargo run -p domovoi-server -- --home-dir {{home}} --port {{port}} --tray

# Remote access of a running server: `just remote status|on|off|devices`, `just remote revoke <id>`
remote *args:
    cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} remote {{args}}

# Cross-build the server for Windows (compiles and links; cannot run it). Needs cargo-zigbuild and zig
check-windows:
    tools/cross/windows.sh

# Build and test the server on Linux in Docker (the repo is mounted read-only)
check-linux *args="test --no-fail-fast -p domovoi-server -p domovoi-sys -p domovoi-vcs -p domovoi-media -p domovoi-terminal -p domovoi-indexer -p domovoi-forge -p domovoi-remote -p domovoi-model -p domovoi-rpc":
    docker build -q -t domovoi-linux -f tools/cross/linux.Dockerfile tools/cross >/dev/null
    # No debug info: the build cache stays a few GB instead of filling Docker's disk.
    docker run --rm -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 -v "$PWD":/src:ro -v domovoi-linux-target:/target -v domovoi-linux-cargo:/usr/local/cargo/registry domovoi-linux cargo {{args}}

# --- Apple apps (macOS and iOS) ---

# Swift types for the core's events and view model
mac-typegen:
    cargo run -q -p domovoi_core --bin codegen --features codegen -- --output-dir {{mac}}/generated

# The core as a Swift package (xcframework: macOS arm64, iOS, simulator); `release=true` optimizes it
mac-ffi release="false":
    rm -rf {{mac}}/generated/Shared
    fp=$(cat {{mac}}/generated/schema-fingerprint.txt) && cd crates/domovoi-ffi && DOMOVOI_SCHEMA_FINGERPRINT="$fp" boltffi pack apple {{ if release == "true" { "--release" } else { "" } }}

# Generated sources and the Xcode project
mac-generate release="false": mac-typegen (mac-ffi release)
    cd {{mac}} && xcodegen -q

# Package only the macOS slice for the Mac release.
[private]
_mac-release-generate: mac-typegen
    rm -rf {{mac}}/generated/SharedMac
    fp=$(cat {{mac}}/generated/schema-fingerprint.txt) && cd crates/domovoi-ffi && DOMOVOI_SCHEMA_FINGERPRINT="$fp" boltffi pack apple --release --overlay boltffi-macos.toml
    cd {{mac}} && xcodegen -q --spec project-macos.yml

# Debug build of the app ("Domovoi Dev", com.crayen.domovoi.mac.debug), the smoke tool and "Domovoi Server.app" beside the app
mac-build: mac-generate
    for scheme in Domovoi DomovoiSmoke; do \
      xcodebuild -project {{mac}}/Domovoi.xcodeproj -scheme $scheme -configuration Debug -derivedDataPath {{derived}} \
        ONLY_ACTIVE_ARCH=YES CURRENT_PROJECT_VERSION=$(git rev-list --count HEAD) -skipPackagePluginValidation -quiet build; \
    done
    @"{{just_executable()}}" --justfile "{{justfile()}}" tray-app "{{derived}}/Build/Products/Debug" false
    @"{{just_executable()}}" --justfile "{{justfile()}}" _mac-register "{{derived}}/Build/Products/Debug/Domovoi.app"
    @echo "{{derived}}/Build/Products/Debug/Domovoi.app"

# Build and launch the debug app
mac-run: mac-build
    open {{derived}}/Build/Products/Debug/Domovoi.app

# Decode and apply the same transcript delta stream used by the Rust and Android tests.
mac-transcript-test: mac-typegen
    rm -rf {{mac}}/generated/SharedMac
    fp=$(cat {{mac}}/generated/schema-fingerprint.txt) && cd crates/domovoi-ffi && DOMOVOI_SCHEMA_FINGERPRINT="$fp" boltffi pack apple --overlay boltffi-macos.toml
    cd {{mac}} && xcodegen -q --spec project-macos.yml
    DOMOVOI_FIXTURE_DIR="{{justfile_directory()}}/{{derived}}/fixtures" cargo test -q -p domovoi_core --test view_digests conformance
    DOMOVOI_FIXTURE_DIR="{{justfile_directory()}}/{{derived}}/fixtures" cargo test -q -p domovoi_core --test view_digests transcript_replay
    xcodebuild -project {{mac}}/DomovoiMacRelease.xcodeproj -scheme DomovoiSmoke -configuration Debug -derivedDataPath {{derived}} -destination 'platform=macOS,arch=arm64' -skipPackagePluginValidation CODE_SIGNING_ALLOWED=NO -quiet build
    "{{derived}}/Build/Products/Debug/DomovoiSmoke" --transcript-deltas "{{derived}}/fixtures/transcript-deltas"
    "{{derived}}/Build/Products/Debug/DomovoiSmoke" --view-patches "{{derived}}/fixtures/view-patches"
    "{{derived}}/Build/Products/Debug/DomovoiSmoke" --transcript-model "{{derived}}/fixtures/transcript-replay"

# Headless check of the app's core against a running server (mints a pairing
# code). Fails if the main thread stalls longer than half a frame. The smoke
# and snapshot runs pair with that code and nothing else: the server on this
# machine is not looked for (`DOMOVOI_LOCAL_SERVER=off`).
mac-smoke url=("http://127.0.0.1:" + port) home=home:
    code=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair | grep -o 'token=[A-Z0-9-]*' | cut -d= -f2); \
    DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off DOMOVOI_SMOKE_MAX_STALL_MS="${DOMOVOI_SMOKE_MAX_STALL_MS:-8}" {{derived}}/Build/Products/Debug/DomovoiSmoke {{url}} "$code"

# The same check over iroh (needs the server started with --remote)
mac-smoke-remote home=home:
    link=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair --remote | sed -n 's/^link: //p'); \
    DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off {{derived}}/Build/Products/Debug/DomovoiSmoke "$link"

# Walk the app's screens against a running server and save window captures
mac-snapshots out=".reference/snapshots" url=("http://127.0.0.1:" + port) home=home:
    rm -rf {{out}}
    code=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair | grep -o 'token=[A-Z0-9-]*' | cut -d= -f2); \
    DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off DOMOVOI_SNAPSHOT_DIR="$PWD/{{out}}" DOMOVOI_PAIRING="$code" DOMOVOI_SERVER={{url}} \
      {{derived}}/Build/Products/Debug/Domovoi.app/Contents/MacOS/Domovoi >/dev/null 2>&1 || true
    @ls {{out}}

# iPhone app (debug) for the simulator `sim`
ios-build sim=sim: mac-generate
    xcodebuild -project {{mac}}/Domovoi.xcodeproj -scheme DomovoiIOS -configuration Debug -derivedDataPath {{derived}} \
      -destination 'platform=iOS Simulator,name={{sim}}' -skipPackagePluginValidation -quiet build
    @echo "{{derived}}/Build/Products/Debug-iphonesimulator/DomovoiIOS.app"

# Build, install and launch the iPhone app in the simulator
ios-run sim=sim: (ios-build sim)
    xcrun simctl boot "{{sim}}" 2>/dev/null || true
    open -a Simulator
    xcrun simctl install "{{sim}}" {{derived}}/Build/Products/Debug-iphonesimulator/DomovoiIOS.app
    xcrun simctl launch "{{sim}}" {{ios_bundle}}

# Pair the simulator with a running server over iroh (opens a fresh domovoi:// link)
ios-pair sim=sim home=home:
    link=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair --remote | sed -n 's/^link: //p'); \
    xcrun simctl openurl "{{sim}}" "$link"

# iPhone app (debug) for a physical device, signed with DEVELOPMENT_TEAM
ios-device: mac-generate
    xcodebuild -project {{mac}}/Domovoi.xcodeproj -scheme DomovoiIOS -configuration Debug -derivedDataPath {{derived}} \
      -destination 'generic/platform=iOS' -allowProvisioningUpdates -skipPackagePluginValidation -quiet build
    @echo "{{derived}}/Build/Products/Debug-iphoneos/DomovoiIOS.app"

# Build, install and launch on a connected iPhone (`xcrun devicectl list devices` names it)
ios-device-run device: ios-device
    xcrun devicectl device install app --device "{{device}}" {{derived}}/Build/Products/Debug-iphoneos/DomovoiIOS.app
    xcrun devicectl device process launch --device "{{device}}" {{ios_bundle}}

# Open the generated Xcode project
ios-open: mac-generate
    open {{mac}}/Domovoi.xcodeproj

# Device archive of the iPhone app, signed with DEVELOPMENT_TEAM
ios-archive: (mac-generate "true")
    xcodebuild -project {{mac}}/Domovoi.xcodeproj -scheme DomovoiIOS -configuration Release -destination 'generic/platform=iOS' \
      -archivePath {{dist}}/DomovoiIOS.xcarchive -allowProvisioningUpdates MARKETING_VERSION={{version}} \
      CURRENT_PROJECT_VERSION=$(git rev-list --count HEAD) -skipPackagePluginValidation -quiet archive
    @echo "{{dist}}/DomovoiIOS.xcarchive"

# Archive the iPhone app and upload it to TestFlight; `marketing` overrides the Cargo.toml version, BUILD=n the build number (docs/testflight.md)
testflight marketing="":
    JUST="{{just_executable()}}" DOMOVOI_VERSION={{version}} tools/ios/testflight.sh {{marketing}}

# Same archive and .ipa export as testflight, validated with App Store Connect but not uploaded
testflight-validate marketing="":
    JUST="{{just_executable()}}" DOMOVOI_VERSION={{version}} tools/ios/testflight.sh --validate-only {{marketing}}

# Print the Developer ID identity for the configured team, or fail before building.
[private]
_mac-client-identity:
    #!/usr/bin/env bash
    set -euo pipefail
    identities=$(security find-identity -v -p codesigning)
    identity=$(awk -v team="($DEVELOPMENT_TEAM)" \
      '/"Developer ID Application:/ && index($0, team "\"") && !found++ { print $2 }' <<<"$identities")
    if [[ -z "$identity" ]]; then
      echo "macOS client releases require a Developer ID Application signing identity for team $DEVELOPMENT_TEAM" >&2
      exit 1
    fi
    echo "$identity"

# Release build (arm64, stripped) of the apps, with a stable Keychain identity for the client
mac-release: _mac-client-identity _mac-release-generate
    xcodebuild -project {{mac}}/DomovoiMacRelease.xcodeproj -scheme Domovoi -configuration Release -derivedDataPath {{derived}} \
      MARKETING_VERSION={{version}} \
      CURRENT_PROJECT_VERSION=$(git rev-list --count HEAD) -skipPackagePluginValidation -quiet build
    identity=$("{{just_executable()}}" --justfile "{{justfile()}}" _mac-client-identity); \
      codesign --force --sign "$identity" {{derived}}/Build/Products/Release/Domovoi.app; \
      codesign --verify --deep --strict {{derived}}/Build/Products/Release/Domovoi.app
    @"{{just_executable()}}" --justfile "{{justfile()}}" _mac-register "{{derived}}/Build/Products/Release/Domovoi.app"
    @"{{just_executable()}}" --justfile "{{justfile()}}" tray-app "{{derived}}/Build/Products/Release" true aarch64-apple-darwin
    @lipo -archs {{derived}}/Build/Products/Release/Domovoi.app/Contents/MacOS/Domovoi
    @lipo -archs "{{derived}}/Build/Products/Release/Domovoi Server.app/Contents/MacOS/domovoi-server"

# The release apps as dist/Domovoi.app and dist/Domovoi Server.app, a .zip each and one drag-to-Applications .dmg
mac-package: lfs-check mac-release
    rm -rf {{dist}}/*.app {{dist}}/*-macos.zip {{dist}}/*-macos.dmg {{dist}}/dmg && mkdir -p {{dist}}/dmg
    ditto {{derived}}/Build/Products/Release/Domovoi.app {{dist}}/Domovoi.app
    ditto "{{derived}}/Build/Products/Release/Domovoi Server.app" "{{dist}}/Domovoi Server.app"
    @"{{just_executable()}}" --justfile "{{justfile()}}" _mac-register {{dist}}/Domovoi.app
    ditto -c -k --keepParent {{dist}}/Domovoi.app {{dist}}/Domovoi-{{version}}-macos.zip
    ditto -c -k --keepParent "{{dist}}/Domovoi Server.app" {{dist}}/Domovoi-Server-{{version}}-macos.zip
    ditto {{dist}}/Domovoi.app {{dist}}/dmg/Domovoi.app
    ditto "{{dist}}/Domovoi Server.app" "{{dist}}/dmg/Domovoi Server.app"
    ln -s /Applications {{dist}}/dmg/Applications
    hdiutil create -quiet -volname "Domovoi {{version}}" -srcfolder {{dist}}/dmg -ov -format UDZO {{dist}}/Domovoi-{{version}}-macos.dmg
    # The staging copies would stay registered with Launch Services after they're gone.
    {{lsregister}} -u {{dist}}/dmg/Domovoi.app "{{dist}}/dmg/Domovoi Server.app" 2>/dev/null || true
    rm -rf {{dist}}/dmg
    @ls -lh {{dist}}
    @"{{just_executable()}}" --justfile "{{justfile()}}" size-report

# The Mac apps' executables segment by segment, against their budgets (tools/size-report.py)
size-report:
    {{python}} tools/size-report.py "{{dist}}/Domovoi.app={{client_budget}}" "{{dist}}/Domovoi Server.app={{server_budget}}"

# The server's code by crate: a release build that keeps its symbols, in its own target folder
size-crates n="30":
    CARGO_PROFILE_RELEASE_STRIP=none cargo build -q --release -p domovoi-server --target aarch64-apple-darwin --target-dir target/size
    {{python}} tools/size-report.py --crates {{n}} target/size/aarch64-apple-darwin/release/domovoi-server

# Tell Launch Services about a freshly built app. xcodebuild rewrites what's
# inside the bundle but not the bundle folder's date, which is what the icon
# cache goes by, so without the touch the Dock keeps an older icon.
_mac-register app:
    touch "{{app}}"
    {{lsregister}} -f "{{app}}"

# Fix a Dock or Finder showing the wrong Domovoi icon: forget copies of the app that are gone, register the builds again, restart the Dock
mac-icon-reset:
    #!/usr/bin/env bash
    set -euo pipefail
    # Blocks of `lsregister -dump` are separated by dashed lines; keep the
    # paths of those whose identifier is one of the apps.
    {{lsregister}} -dump | awk '
      /^-+$/ { if ((id ~ /^dev\.domovoi\.(Domovoi|Domovoi\.debug|server)$/ || id == "com.crayen.domovoi.desktop") && path != "") print path; id = ""; path = ""; next }
      /^identifier:/ { id = $2 }
      /^path:/ { sub(/^path: +/, ""); sub(/ \(0x[0-9a-f]+\)$/, ""); path = $0 }
    ' | sort -u | while IFS= read -r app; do
      if [[ ! -e "$app" ]]; then
        echo "forgetting $app"
        {{lsregister}} -u "$app" 2>/dev/null || true
      fi
    done
    for app in "{{derived}}/Build/Products/Debug/Domovoi.app" "{{derived}}/Build/Products/Release/Domovoi.app" "{{dist}}/Domovoi.app" \
      "target/release/Domovoi Desktop.app" "{{dist}}/Domovoi Desktop.app"; do
      if [[ -d "$app" ]]; then touch "$app"; {{lsregister}} -f "$app"; echo "registered $app"; fi
    done
    killall Dock 2>/dev/null || true

# --- Android app ---
# Needs Android Studio (its JDK and SDK; `ANDROID_HOME` defaults to
# ~/Library/Android/sdk), the NDK below, boltffi and the Rust targets
# aarch64-linux-android and x86_64-linux-android.

# Kotlin types for the core's events, effects and view model
android-typegen:
    cargo run -q -p domovoi_core --bin codegen --features codegen -- --kotlin {{droid}}/shared-types
    rm -f {{droid}}/shared-types/build.gradle.kts

# The core as JNI libraries (arm64 and x86_64) with its Kotlin bindings
android-ffi release="false":
    rm -rf {{droid}}/shared/src/main/jniLibs
    cd crates/domovoi-ffi && ANDROID_NDK_HOME={{android_ndk}} boltffi pack android {{ if release == "true" { "--release" } else { "" } }} {{ if android_overlay != "" { "--overlay " + android_overlay } else { "" } }}

# Types and native libraries (run after changing the core)
android-generate release="false": android-typegen (android-ffi release)

# Android debug APK. Pass arm64-v8a or x86_64 for a smaller local install.
android-build abi="all": android-generate
    cd {{droid}} && JAVA_HOME="{{android_jdk}}" ./gradlew -q :app:assembleDebug -PdomovoiAbi="{{abi}}"
    @echo "{{droid}}/app/build/outputs/apk/debug/app-debug.apk"

# The core is built for release and R8 shrinks the app (app/proguard-rules.pro). Signed with the
# keystore DOMOVOI_KEYSTORE names (with DOMOVOI_KEYSTORE_PASSWORD, DOMOVOI_KEY_ALIAS and
# DOMOVOI_KEY_PASSWORD), or with the debug key when it is not set: fine to try on a device, not to
# publish. Leaves release libraries in place: `just android-generate` brings the debug ones back.
# Android release APK and store bundle. Pass arm64-v8a or x86_64 for one ABI.
android-release abi="all": (android-generate "true")
    cd {{droid}} && JAVA_HOME="{{android_jdk}}" ./gradlew -q :app:assembleRelease :app:bundleRelease -PdomovoiAbi="{{abi}}"
    @echo "{{droid}}/app/build/outputs/apk/release/app-release.apk"
    @echo "{{droid}}/app/build/outputs/bundle/release/app-release.aab"

# The core's view at each step of its test walks (bincode, one file per step): what the screenshot tests draw
android-fixtures:
    rm -rf {{droid}}/app/src/test/fixtures
    DOMOVOI_FIXTURE_DIR="{{justfile_directory()}}/{{droid}}/app/src/test/fixtures" cargo test -q -p domovoi_core --test view_digests -- views_for_the_shells conformance

# Kotlin unit tests for the shell (effects, store, the core's thread and render coalescing), and its
# screens drawn from the fixtures and compared with the recorded ones (app/src/test/screenshots)
android-test: android-generate android-fixtures
    cd {{droid}} && JAVA_HOME="{{android_jdk}}" ./gradlew -q :app:verifyRoborazziDebug

# Record the screens as they are drawn now (after a change that is meant to show)
android-screenshots: android-generate android-fixtures
    cd {{droid}} && JAVA_HOME="{{android_jdk}}" ./gradlew -q :app:recordRoborazziDebug

# Android lint (assembleDebug runs none: calls above minSdk, `NewApi`, only show up here)
android-lint: android-generate
    cd {{droid}} && JAVA_HOME="{{android_jdk}}" ./gradlew -q :app:lintDebug

# Build, install and launch on the emulator `avd` (booted when needed)
android-run avd=avd: android-build
    {{adb}} get-state >/dev/null 2>&1 || ({{android_sdk}}/emulator/emulator -avd {{avd}} -no-snapshot-save >/dev/null 2>&1 &)
    {{adb}} wait-for-device
    until [ "$({{adb}} shell getprop sys.boot_completed | tr -d '\r')" = "1" ]; do sleep 1; done
    {{adb}} install -r {{droid}}/app/build/outputs/apk/debug/app-debug.apk
    {{adb}} shell am start -n {{android_id}}/.MainActivity

# Build, install and launch on a USB device (`adb devices` lists serials)
android-device serial: android-build
    {{adb}} -s {{serial}} install -r {{droid}}/app/build/outputs/apk/debug/app-debug.apk
    {{adb}} -s {{serial}} shell am start -n {{android_id}}/.MainActivity

# Pair the emulator with a running server over iroh (opens a fresh domovoi:// link)
android-pair home=home:
    link=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair --remote | sed -n 's/^link: //p'); \
    {{adb}} shell am start -a android.intent.action.VIEW -d "'$link'" {{android_id}}

# --- server packaging ---

# Release build (arm64) of domovoi-server in dist/
server-package: lfs-check
    cargo build --release -p domovoi-server --target aarch64-apple-darwin
    mkdir -p {{dist}}
    cp target/aarch64-apple-darwin/release/domovoi-server {{dist}}/domovoi-server
    codesign --force --sign - {{dist}}/domovoi-server
    tar -C {{dist}} -czf {{dist}}/domovoi-server-{{version}}-macos.tar.gz domovoi-server
    @lipo -archs {{dist}}/domovoi-server

# Headless Linux release build of domovoi-server in dist/ (cross-built with zig, glibc 2.34+; `TARGET=aarch64-unknown-linux-gnu` for ARM)
server-package-linux: lfs-check
    #!/usr/bin/env bash
    set -euo pipefail
    bin=$(tools/cross/linux.sh)
    arch=$(sed 's/-.*//' <<<"${TARGET:-x86_64-unknown-linux-gnu}")
    mkdir -p {{dist}}/linux-$arch
    cp "$bin" {{dist}}/linux-$arch/domovoi-server
    tar -C {{dist}}/linux-$arch -czf {{dist}}/domovoi-server-{{version}}-linux-$arch.tar.gz domovoi-server
    ls -lh {{dist}}/domovoi-server-{{version}}-linux-$arch.tar.gz

# --- Linux server (over ssh; DOMOVOI_LINUX_HOST or `just linux_host=user@host …` picks the machine) ---

# Cross-build the headless server and install it on the Linux machine as a systemd user service, then wait until it is up
linux-deploy:
    tools/linux/deploy.sh {{linux_host}}

# A pairing link and QR code (drawn here) for the server on the Linux machine, valid `ttl` minutes; `--light` for a light terminal
linux-pair ttl="10" *args="":
    ssh {{linux_host}} '~/.local/bin/domovoi-server pair --remote --ttl-minutes {{ttl}} {{args}}'

# Any domovoi-server subcommand on the Linux machine: `just linux remote status`, `just linux service status`, `just linux stop`
linux *args:
    ssh {{linux_host}} '~/.local/bin/domovoi-server {{args}}'

# Follow the server's log on the Linux machine
linux-logs:
    ssh -t {{linux_host}} 'journalctl --user -u domovoi-server -f -n 100'

# "Domovoi Server.app" in `out`: the server with its status bar icon, as something to double-click (no Dock icon).
# `release=false` builds debug; `target` cross-builds (`aarch64-apple-darwin`). The Mac app recipes build it too
tray-app out=dist release="true" target="":
    #!/usr/bin/env bash
    set -euo pipefail
    profile=debug; flag=
    if [[ "{{release}}" == true ]]; then profile=release; flag=--release; fi
    app="{{out}}/Domovoi Server.app"
    rm -rf "$app" && mkdir -p "$app/Contents/MacOS"
    if [[ -n "{{target}}" ]]; then
      cargo build $flag -p domovoi-server --target {{target}}
      cp target/{{target}}/$profile/domovoi-server "$app/Contents/MacOS/domovoi-server"
    else
      cargo build $flag -p domovoi-server
      cp target/$profile/domovoi-server "$app/Contents/MacOS/domovoi-server"
    fi
    sed -e 's/@VERSION@/{{version}}/' tools/tray-Info.plist > "$app/Contents/Info.plist"
    # The icon (apps/server/icon/AppIcon.icon, from tools/icons.py) needs Xcode's actool.
    mkdir -p "$app/Contents/Resources"
    if xcrun --find actool >/dev/null 2>&1; then
      xcrun actool apps/server/icon/AppIcon.icon --compile "$app/Contents/Resources" --platform macosx \
        --minimum-deployment-target 13.0 --app-icon AppIcon --output-partial-info-plist /dev/null \
        --errors --output-format human-readable-text >/dev/null
    else
      echo "warning: no actool (Xcode), so Domovoi Server.app has no icon" >&2
    fi
    # macOS keeps folder permissions (Documents, Downloads) per signature. An
    # ad-hoc one changes with every build, so each rebuild asks again and
    # blocks the server on the prompt; a certificate keeps them.
    # `DOMOVOI_SIGN_IDENTITY=-` signs ad hoc.
    identity="${DOMOVOI_SIGN_IDENTITY:-}"
    if [[ -z "$identity" ]]; then
      ids=$(security find-identity -v -p codesigning 2>/dev/null || true)
      identity=$(grep -F "Developer ID Application:" <<<"$ids" | grep -F "($DEVELOPMENT_TEAM)" | head -1 | awk '{print $2}' || true)
      [[ -n "$identity" ]] || identity=$(grep -F "Apple Development:" <<<"$ids" | head -1 | awk '{print $2}' || true)
      [[ -n "$identity" ]] || identity=-
    fi
    codesign --force --deep --sign "$identity" "$app"
    echo "$app"

# App and server, ready to hand out
[macos]
package: mac-package server-package
    cd {{dist}} && shasum -a 256 *.zip *.dmg *.tar.gz > SHA256SUMS
    @cat {{dist}}/SHA256SUMS

# Stop the Mac apps, replace their /Applications copies with the dist builds, then start the server
[macos]
mac-install dest="/Applications":
    #!/usr/bin/env bash
    set -euo pipefail
    root="{{justfile_directory()}}"
    client_name="Domovoi.app"
    server_name="Domovoi Server.app"
    client_src="$root/{{dist}}/$client_name"
    server_src="$root/{{dist}}/$server_name"
    client_bin="$client_src/Contents/MacOS/Domovoi"
    server_bin="$server_src/Contents/MacOS/domovoi-server"
    if [[ ! -d "$client_src" || ! -x "$client_bin" ]]; then
      echo "mac-install: $client_src is missing or incomplete; run just mac-package" >&2
      exit 1
    fi
    if [[ ! -d "$server_src" || ! -x "$server_bin" ]]; then
      echo "mac-install: $server_src is missing or incomplete; run just mac-package" >&2
      exit 1
    fi
    dest="{{dest}}"
    client_tmp="$dest/.$client_name.install.$$"
    server_tmp="$dest/.$server_name.install.$$"
    trap 'rm -rf "$client_tmp" "$server_tmp"' EXIT
    pkill -TERM -x Domovoi 2>/dev/null || true
    pkill -TERM -x domovoi-server 2>/dev/null || true
    for _ in $(seq 1 50); do
      if ! pgrep -qx Domovoi && ! pgrep -qx domovoi-server; then
        break
      fi
      sleep .1
    done
    pkill -KILL -x Domovoi 2>/dev/null || true
    pkill -KILL -x domovoi-server 2>/dev/null || true
    rm -rf "$client_tmp" "$server_tmp"
    ditto "$client_src" "$client_tmp"
    ditto "$server_src" "$server_tmp"
    rm -rf "$dest/$client_name"
    mv "$client_tmp" "$dest/$client_name"
    rm -rf "$dest/$server_name"
    mv "$server_tmp" "$dest/$server_name"
    "{{just_executable()}}" --justfile "{{justfile()}}" _mac-register "$dest/$client_name"
    "{{just_executable()}}" --justfile "{{justfile()}}" _mac-register "$dest/$server_name"
    open -g "$dest/$server_name"

# Redraw the app icons (tools/icons.py); `export` also renders PNGs and the server's Windows .ico (needs Xcode 26 and Pillow),
# which are kept in Git LFS
icons *args:
    {{python}} tools/icons.py {{args}}
    @case " {{args}} " in *" export "*) "{{just_executable()}}" --justfile "{{justfile()}}" lfs-check ;; esac

# Remove build products (keeps the Rust cache)
clean:
    rm -rf {{dist}} {{derived}} {{mac}}/generated {{mac}}/Domovoi.xcodeproj {{mac}}/DomovoiMacRelease.xcodeproj {{droid}}/shared-types {{droid}}/shared/src/main/kotlin {{droid}}/shared/src/main/jniLibs {{droid}}/app/build {{droid}}/shared/build

# --- Desktop app (Raven: macOS, Windows, Linux) ---

# Run the Raven desktop app (release build)
desktop:
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    if [[ "{{os()}}" == macos ]]; then
      cargo build --release -p domovoi-raven --features raven-ui
      app="$(bash tools/raven/build.sh bundle "$sdk" target/release/domovoi-raven)"
      "{{lsregister}}" -f "$app" || true
      exec "$app/Contents/MacOS/domovoi-raven"
    fi
    exec cargo run -p domovoi-raven --features raven-ui --release

# Run the Raven desktop app (debug build, quicker compile while iterating). The
# server it finds on this machine is `just server`'s (state in `home`), not the
# one in ~/.domovoi; `DOMOVOI_LOCAL_SERVER` names another descriptor, or `off`.
desktop-dev home=home:
    #!/usr/bin/env bash
    set -euo pipefail
    export DOMOVOI_LOCAL_SERVER="${DOMOVOI_LOCAL_SERVER:-$PWD/{{home}}/local/server.json}"
    if [[ "{{os()}}" == macos ]]; then
      app="$("{{just_executable()}}" --justfile "{{justfile()}}" raven-build)"
      "{{lsregister}}" -f "$app" || true
      exec "$app/Contents/MacOS/domovoi-raven"
    fi
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    exec cargo run -p domovoi-raven --features raven-ui

# Unit tests and clippy for the Raven desktop client
desktop-test:
    bash tools/raven/build.sh test

# Build the Raven desktop app without launching it (macOS: signed .app bundle).
raven-build:
    bash tools/raven/build.sh

# Open the Raven desktop client. On macOS, runs from its local app bundle.
raven-dev:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$("{{just_executable()}}" --justfile "{{justfile()}}" raven-build)"
    if [[ "{{os()}}" == macos ]]; then
      "{{lsregister}}" -f "$out" || true
      exec "$out/Contents/MacOS/domovoi-raven"
    fi
    exec "$out"

# What an update costs Raven's UI thread, by the length of the open thread
raven-perf:
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib" RAVEN_STATIC=1
    export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    link=()
    if [[ "{{os()}}" == macos ]]; then
      # As the release build: libraven.a needs Clang's compiler runtime.
      link=(-- -C "link-arg=$(xcrun clang --print-resource-dir)/lib/darwin/libclang_rt.osx.a")
    fi
    cargo rustc -p domovoi-raven --features ui-perf --release --bin domovoi-raven "${link[@]}"
    target/release/domovoi-raven --ui-perf

# Headless shell tests, clippy, and a linked binary/bundle. No server required.
raven-test:
    bash tools/raven/build.sh test

# Package the Raven desktop app for this OS into dist/: .app/.zip (macOS), .tar.gz with .desktop (Linux), or .exe (Windows)
desktop-package: lfs-check
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    bin=target/release/domovoi-raven
    raven_dir=apps/domovoi-raven
    mkdir -p {{dist}}
    if [[ "{{os()}}" == macos ]]; then
      # libraven.a uses availability checks that need Clang's compiler runtime;
      # rustc links with -nodefaultlibs, so pass the archive to the final link.
      rt="$(xcrun clang --print-runtime-dir)/libclang_rt.osx.a"
      if [[ ! -f "$rt" ]]; then
        echo "domovoi-raven needs Xcode's compiler runtime ($rt)" >&2
        exit 1
      fi
      MACOSX_DEPLOYMENT_TARGET=15.0 cargo rustc --release -p domovoi-raven --features raven-ui --bin domovoi-raven -- -C "link-arg=$rt"
    else
      cargo build --release -p domovoi-raven --features raven-ui
    fi
    case "{{os()}}" in
      macos)
        app="$(bash tools/raven/build.sh bundle "$sdk" "$bin")"
        dest="{{dist}}/Domovoi Raven.app"
        rm -rf "$dest"
        cp -R "$app" "$dest"
        zip="{{dist}}/Domovoi-Raven-{{version}}-macos.zip"
        rm -f "$zip"
        ditto -c -k --keepParent "$dest" "$zip"
        echo "$dest ($(lipo -archs "$dest/Contents/MacOS/domovoi-raven"))"
        echo "$zip"
        ;;
      linux)
        name="domovoi-raven-{{version}}-linux-$(uname -m)"
        stage="{{dist}}/$name"
        rm -rf "$stage" && mkdir -p "$stage/bin" "$stage/share/applications" "$stage/share/icons/hicolor/256x256/apps"
        cp "$bin" "$stage/bin/"
        cp "$raven_dir/packaging/linux/domovoi.desktop" "$stage/share/applications/"
        cp "$raven_dir/assets/app-icon-256.png" "$stage/share/icons/hicolor/256x256/apps/domovoi.png"
        install -m 755 "$raven_dir/packaging/linux/install.sh" "$stage/install.sh"
        tar -C {{dist}} -czf "{{dist}}/$name.tar.gz" "$name"
        rm -rf "$stage"
        echo "{{dist}}/$name.tar.gz"
        ;;
      windows)
        cp "$bin.exe" "{{dist}}/domovoi-raven-{{version}}-windows.exe"
        echo "{{dist}}/domovoi-raven-{{version}}-windows.exe"
        ;;
    esac

# --- Windows (Raven app, server, installers; docs/windows.md) ---
# Native Windows only: MSVC, the Windows SDK, Git for Windows (this file's
# shell), pwsh 7 and the .NET SDK (WiX, pinned in .config/dotnet-tools.json).

# Git for Windows turns on line-ending conversion for every repository; tests
# that make repositories expect files written byte for byte.
windows_test_env := "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.autocrlf GIT_CONFIG_VALUE_0=false"

# Check the tools the Windows recipes need, and restore the pinned WiX
[windows]
windows-doctor:
    #!/usr/bin/env bash
    set -uo pipefail
    status=0
    have() { if command -v "$1" >/dev/null 2>&1; then echo "ok    $1 ($2)"; else echo "MISSING $1: $3"; status=1; fi; }
    have cargo "$(cargo --version 2>/dev/null)" "install Rust (https://rustup.rs) with the MSVC toolchain"
    have cygpath "Git for Windows' usr/bin" "put C:/Program Files/Git/usr/bin on PATH (just runs scripts through it)"
    have git-lfs "$(git lfs version 2>/dev/null | head -1)" "install Git LFS, then: git lfs install && git lfs pull"
    have {{python}} "$({{python}} --version 2>&1)" "install Python 3 (parity check, test fakes)"
    have pwsh "$(pwsh -v 2>/dev/null)" "install PowerShell 7 (winget install Microsoft.PowerShell)"
    have dotnet "$(dotnet --version 2>/dev/null)" "install the .NET SDK (winget install Microsoft.DotNet.SDK.9)"
    have cmake "$(cmake --version 2>/dev/null | head -1)" "install CMake (winget install Kitware.CMake): the installers build Raven's library with it"
    if rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-msvc; then echo "ok    target x86_64-pc-windows-msvc"; else echo "MISSING the x86_64-pc-windows-msvc target: rustup target add x86_64-pc-windows-msvc"; status=1; fi
    kits="$(printenv 'ProgramFiles(x86)' || echo 'C:/Program Files (x86)')/Windows Kits/10/bin"
    if ls "$kits"/*/x64/rc.exe >/dev/null 2>&1; then echo "ok    rc.exe (Windows SDK: the executables' icons)"; else echo "MISSING rc.exe: install the Windows SDK (Visual Studio Installer, Desktop development with C++)"; status=1; fi
    if dotnet tool restore >/dev/null 2>&1; then echo "ok    wix $(dotnet tool run wix -- --version 2>/dev/null) (pinned)"; else echo "MISSING the pinned WiX: dotnet tool restore failed"; status=1; fi
    exit $status

# Build the Raven desktop app on Windows (debug, or `release=true`)
[windows]
windows-build release="false":
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    cargo build -p domovoi-raven --features raven-ui {{ if release == "true" { "--release" } else { "" } }}
    echo "target/{{ if release == "true" { "release" } else { "debug" } }}/domovoi-raven.exe"

# Run the Raven desktop app on Windows (debug build); extra arguments go to it (a domovoi:// link)
[windows]
windows-run *args:
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    cargo run -p domovoi-raven --features raven-ui -- {{args}}

# Build the workspace and its tests on Windows with no warning, then the lint gate `check` runs
[windows]
windows-check:
    #!/usr/bin/env bash
    set -uo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    for cmd in "cargo build --workspace" "cargo build -p domovoi-raven --features raven-ui" "cargo test --workspace --no-run"; do
      out=$($cmd 2>&1) || { echo "$out"; exit 1; }
      if grep -E -A6 '^(warning|error)' <<<"$out"; then exit 1; fi
    done
    cargo clippy -q --workspace --lib --bins -- -A clippy::all       -D clippy::unwrap_used -D clippy::await_holding_lock -D clippy::large_enum_variant       -D clippy::disallowed_methods -D clippy::disallowed_types -D clippy::disallowed_macros       -D unfulfilled_lint_expectations

# Unit tests of the Raven app, the shared host, the launcher, and the server
[windows]
windows-test:
    #!/usr/bin/env bash
    set -euo pipefail
    sdk="$(bash tools/raven/sdk.sh target/raven)"
    export RAVEN_LIB_DIR="$sdk/lib"
    export RAVEN_STATIC=1
    {{windows_test_env}} cargo test -p domovoi-raven --features raven-ui
    {{windows_test_env}} cargo test -p domovoi-desktop-host -p domovoi-server-launcher
    {{windows_test_env}} cargo test -p domovoi-server -p domovoi-sys -p domovoi-vcs -p domovoi-media -p domovoi-terminal -p domovoi-indexer -p domovoi-forge --lib

# The server's integration tests on Windows (all but the live ones, which need real agent CLIs)
[windows]
windows-test-server:
    {{windows_test_env}} cargo test -p domovoi-server --test config_wire --test document_text --test managed_policy --test ops --test pairing_permissions --test peer_links --test preview --test provider_turns --test push --test remote_access --test rpc_calls --test webpush

# Start the Raven app against a running server with a fresh pairing code; fails unless it connects
[windows]
windows-smoke url=("http://127.0.0.1:" + port) home=home: (windows-build "false")
    code=$(cargo run -q -p domovoi-server -- --home-dir {{home}} --port {{port}} pair | grep -o 'token=[A-Z0-9-]*' | cut -d= -f2); \
    DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off DOMOVOI_SMOKE=1 DOMOVOI_SERVER={{url}} DOMOVOI_PAIRING="$code" timeout 60 target/debug/domovoi-raven.exe

# The server and its launcher (release) as a zip in dist/, for a machine that takes no installer
[windows]
windows-server-package: lfs-check
    RUSTFLAGS="-C target-feature=+crt-static" cargo build --release -p domovoi-server -p domovoi-server-launcher --target-dir target/windows-package
    mkdir -p {{dist}}/windows
    rm -f "{{dist}}/windows/domovoi-server-{{version}}-windows-x64.zip"
    cd target/windows-package/release && pwsh -NoProfile -Command "Compress-Archive -Force -Path domovoi-server.exe, domovoi-server-launcher.exe -DestinationPath '../../../{{dist}}/windows/domovoi-server-{{version}}-windows-x64.zip'"
    @echo "{{dist}}/windows/domovoi-server-{{version}}-windows-x64.zip"

# The full MSI (Raven app, server) in dist/windows (packaging/windows/package.ps1; `-NoSmoke` skips starting what it built)
[windows]
windows-package *args: lfs-check
    pwsh -NoProfile -File packaging/windows/package.ps1 -Flavor full {{args}}

# The server-only MSI in dist/windows
[windows]
windows-package-server *args: lfs-check
    pwsh -NoProfile -File packaging/windows/package.ps1 -Flavor server {{args}}

# Both MSIs and their SHA256SUMS in dist/windows; DOMOVOI_SIGN_CERT_THUMBPRINT signs them
[windows]
windows-installers *args: lfs-check
    pwsh -NoProfile -File packaging/windows/package.ps1 -Flavor both {{args}}

# Install the built full MSI for this user (`flavor=server` for the server's), with a log in target/
[windows]
windows-install flavor="full":
    pwsh -NoProfile -File packaging/windows/install.ps1 -Action install -Flavor {{flavor}}

# Uninstall what windows-install installed
[windows]
windows-uninstall flavor="full":
    pwsh -NoProfile -File packaging/windows/install.ps1 -Action uninstall -Flavor {{flavor}}

# Install, upgrade, downgrade, repair and remove the MSIs for this user, checking each step (refuses while Domovoi is installed)
[windows]
windows-installer-cycle *args: lfs-check
    pwsh -NoProfile -File packaging/windows/cycle.ps1 {{args}}

# Installers, ready to hand out
[windows]
package: windows-installers

# Install dependencies for the GitHub Pages website & docs (site/)
site-install:
    npm --prefix site ci

# Run the Astro website & docs dev server locally
site-dev:
    npm --prefix site run dev

# Build the static website & offline Pagefind search index
site-build:
    npm --prefix site run build

# Build and run the zero-telemetry privacy & link audit
site-check:
    npm --prefix site run build && npm --prefix site run audit
