#!/usr/bin/env bash
# Pictures of the chat gallery (crates/domovoi-core/tests/common/gallery.rs) in
# the clients built on this Mac, to compare them side by side:
#
#   tools/chat-gallery.sh [output folder] [simulator id]
#
# It draws the apps as they were last built: `tools/raven/build.sh` and
# `just mac-build`, and `just ios-build` when a booted simulator is named.
# Android's are recorded by `just android-screenshots` (thread.gallery*.png).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-.reference/chat-gallery}
mkdir -p "$out/views"
out=$(cd "$out" && pwd)
DOMOVOI_FIXTURE_DIR="$out/views" cargo test -q -p domovoi_core --test view_digests the_chat_gallery >/dev/null
built=apps/domovoi-apple/build/Build/Products
raven="target/raven/Domovoi Raven.app/Contents/MacOS/domovoi-raven"
mac=$built/Debug/Domovoi.app/Contents/MacOS/Domovoi
phone=$built/Debug-iphonesimulator/DomovoiIOS.app
jobs=()
for state in finished working bot; do
  view="$out/views/thread-gallery.$state.bin"
  if [ -x "$raven" ]; then
    "$raven" --ui-chat-gallery "$view" "$out/$state" & jobs+=($!)
  fi
  if [ -x "$mac" ]; then
    DOMOVOI_GALLERY="$view" DOMOVOI_STORE=memory DOMOVOI_LOCAL_SERVER=off DOMOVOI_SNAPSHOT_DIR="$out/$state" "$mac" >/dev/null 2>&1 & jobs+=($!)
  fi
done
if [ -n "${2:-}" ]; then
  bundle=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$phone/Info.plist")
  xcrun simctl install "$2" "$phone"
  mkdir -p "$out/finished"
  for picture in "light large" "dark large" "light accessibility-extra-extra-extra-large"; do
    read -r look size <<<"$picture"
    xcrun simctl ui "$2" appearance "$look"
    xcrun simctl ui "$2" content_size "$size"
    SIMCTL_CHILD_DOMOVOI_WALK=1 SIMCTL_CHILD_DOMOVOI_GALLERY="$out/views/thread-gallery.finished.bin" \
      xcrun simctl launch --terminate-running-process "$2" "$bundle" >/dev/null
    sleep 5
    xcrun simctl io "$2" screenshot "$out/finished/iphone-$look-$size.png" >/dev/null 2>&1
  done
  xcrun simctl terminate "$2" "$bundle"
  xcrun simctl ui "$2" appearance light
  xcrun simctl ui "$2" content_size large
fi
for job in "${jobs[@]}"; do wait "$job"; done
find "$out" -name '*.png'
