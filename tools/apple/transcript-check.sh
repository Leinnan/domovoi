#!/usr/bin/env bash
# Replays a turn happening a step at a time into an app's transcript and fails
# if the reader is moved, a row has the wrong height or the list reloads
# (apps/domovoi-apple/Common/Transcript/TranscriptCheck.swift).
#
#   tools/apple/transcript-check.sh [app binary [app arguments...]]
#   tools/apple/transcript-check.sh --ios <booted simulator id>
#
# `-AppleShowScrollBars Always` as arguments checks the Mac with scrollers that
# take room.
#
# It runs the app as last built (`just mac-build`, `just ios-build`) unless
# given a Mac binary.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
DOMOVOI_FIXTURE_DIR="$out" cargo test -q -p domovoi_core --test view_digests transcript_replay >/dev/null
if [ "${1:-}" = --ios ]; then
  sim=${2:?a booted simulator id}
  app=apps/domovoi-apple/build/Build/Products/Debug-iphonesimulator/DomovoiIOS.app
  bundle=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$app/Info.plist")
  xcrun simctl install "$sim" "$app"
  # The app quits when done; its exit status doesn't come back, its words do.
  SIMCTL_CHILD_DOMOVOI_WALK=1 SIMCTL_CHILD_DOMOVOI_STORE=memory \
    SIMCTL_CHILD_DOMOVOI_GALLERY="$out/transcript-replay/000.bin" \
    SIMCTL_CHILD_DOMOVOI_TRANSCRIPT_CHECK="$out/transcript-replay" \
    SIMCTL_CHILD_DOMOVOI_TRANSCRIPT_CHECK_VERBOSE="${DOMOVOI_TRANSCRIPT_CHECK_VERBOSE:-}" \
    xcrun simctl launch --console-pty --terminate-running-process "$sim" "$bundle" 2>&1 | tee "$out/log" | grep 'transcript check' || true
  grep -q 'transcript check passed' "$out/log"
  exit
fi
app=${1:-apps/domovoi-apple/build/Build/Products/Debug/Domovoi.app/Contents/MacOS/Domovoi}
DOMOVOI_GALLERY="$out/transcript-replay/000.bin" DOMOVOI_TRANSCRIPT_CHECK="$out/transcript-replay" \
  DOMOVOI_SNAPSHOT_DIR="$out/shots" DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off "$app" "${@:2}"
