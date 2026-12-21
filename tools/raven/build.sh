#!/usr/bin/env bash
set -euo pipefail
os="$(uname -s)"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
build_root="$root/target/raven"
app="$build_root/Domovoi Raven.app"

if [[ "${1:-}" == bundle ]]; then
    sdk="$2"
    binary="$3"
    stage="$(mktemp -d "$build_root/.bundle.XXXXXX")"
    trap 'rm -rf "$stage"' EXIT
    staged_app="$stage/Domovoi Raven.app"
    mkdir -p "$staged_app/Contents/MacOS" "$staged_app/Contents/Resources/Raven"
    cp "$binary" "$staged_app/Contents/MacOS/domovoi-raven"
    cp "$sdk/LICENSE" "$sdk/NOTICE" "$sdk/share/raven/THIRD_PARTY.md" "$staged_app/Contents/Resources/Raven"
    cp -R "$sdk/share/raven/licenses" "$staged_app/Contents/Resources/Raven/"
    cp apps/domovoi-raven/assets/icons/LUCIDE-LICENSE.txt "$staged_app/Contents/Resources/"
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
    sed -e "s/@VERSION@/$version/" -e "s/@BUILD@/$(git rev-list --count HEAD)/" \
        apps/domovoi-raven/packaging/macos/Info.plist > "$staged_app/Contents/Info.plist"
    # Assets.car (Liquid Glass, `CFBundleIconName`) compiled from the shared icon
    # source, as the Domovoi Desktop bundle does. A bundle runs without the PNG
    # Dock icon an unbundled build sets, so no icon is an error.
    if ! xcrun --find actool >/dev/null 2>&1; then
        echo "Domovoi Raven.app needs Xcode's actool for its icon (xcode-select -s /Applications/Xcode.app)" >&2
        exit 1
    fi
    # actool's daemon outlives a build and resolves relative paths in the folder of
    # whoever started it.
    xcrun actool "$root/apps/domovoi-apple/Common/AppIcon.icon" \
        --compile "$staged_app/Contents/Resources" --platform macosx \
        --minimum-deployment-target 15.0 --app-icon AppIcon \
        --output-partial-info-plist /dev/null --errors \
        --output-format human-readable-text >/dev/null
    plutil -lint "$staged_app/Contents/Info.plist" >&2
    codesign --force --sign "${DOMOVOI_RAVEN_SIGN_IDENTITY:--}" "$staged_app"
    codesign --verify --strict "$staged_app"
    if [[ -d "$app" ]]; then mv "$app" "$stage/previous.app"; fi
    if ! mv "$staged_app" "$app"; then
        if [[ -d "$stage/previous.app" ]]; then mv "$stage/previous.app" "$app"; fi
        exit 1
    fi
    printf '%s\n' "$app"
    exit 0
fi

sdk="$(bash tools/raven/sdk.sh "$build_root")"
export RAVEN_LIB_DIR="$sdk/lib"
export RAVEN_STATIC=1
cargo_target="${CARGO_TARGET_DIR:-target}"
args=(--locked --target-dir "$cargo_target" -p domovoi-raven --features raven-ui)

if [[ "${1:-}" == test ]]; then
    cargo test "${args[@]}"
    cargo clippy "${args[@]}" --lib --bins -- -A clippy::all \
        -D clippy::unwrap_used -D clippy::await_holding_lock -D clippy::large_enum_variant \
        -D clippy::disallowed_methods -D clippy::disallowed_types -D clippy::disallowed_macros \
        -D unfulfilled_lint_expectations
fi

cargo build "${args[@]}"
if [[ "$os" == Darwin ]]; then
    # Serialize publication so the test and launch recipes can run together.
    exec /usr/bin/lockf -k -t 30 "$build_root/bundle.lock" bash tools/raven/build.sh bundle "$sdk" "$cargo_target/debug/domovoi-raven"
fi
if [[ "$os" == MINGW* || "$os" == MSYS* || "$os" == CYGWIN* || "$os" == Windows_NT ]]; then
    printf '%s\n' "$cargo_target/debug/domovoi-raven.exe"
else
    printf '%s\n' "$cargo_target/debug/domovoi-raven"
fi
