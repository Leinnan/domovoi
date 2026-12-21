#!/usr/bin/env bash
# The native library must match the revision of the bindings in Cargo.toml.
set -euo pipefail
version=0.3.0
os="$(uname -s)"
case "$os" in
    Darwin)
        asset=raven-macos-universal-static
        ext=tar.gz
        lib_file=lib/libraven.a
        checksum=9dfc84d17c6e0035e1552637b0b5df682df1205a691c16901e0952cd0bf25896
        ;;
    Linux)
        asset=raven-linux-x64-static
        ext=tar.gz
        lib_file=lib/libraven.a
        checksum=a0c54687272285a80032ec32260a5f3148507cc9b17c36ffdf649892d3d7b6e8
        ;;
    MINGW*|MSYS*|CYGWIN*|Windows_NT)
        asset=raven-windows-msvc-x64-static
        ext=zip
        lib_file=lib/raven.lib
        checksum=1a6a6da3cba9b00ffbba468a99d20111fe92f019f6be5daadef1526a5dac9318
        ;;
    *)
        echo "Unsupported OS for Raven SDK: $os" >&2
        exit 1
        ;;
esac

cache="${1:?pass the Raven cache directory}"
mkdir -p "$cache"
cache="$(cd "$cache" && pwd)"
sdk="$cache/$asset-$version"
if [[ ! -f "$sdk/$lib_file" ]]; then
    temp="$(mktemp -d "$cache/.download.XXXXXX")"
    trap 'rm -rf "$temp"' EXIT
    archive="$asset.$ext"
    curl --fail --location --silent --show-error --retry 3 \
        "https://github.com/oscar-soirey/Raven/releases/download/v$version/$archive" \
        -o "$temp/$archive"
    # macOS 26 ships a sha256sum that requires an explicit file or `-` with -c;
    # prefer `shasum -a 256 -c` on Darwin and fall back to `sha256sum -c -`.
    if [[ "$(uname -s)" != Darwin ]] && command -v sha256sum >/dev/null 2>&1; then
        (cd "$temp" && printf '%s  %s\n' "$checksum" "$archive" | sha256sum -c - >&2)
    else
        (cd "$temp" && printf '%s  %s\n' "$checksum" "$archive" | shasum -a 256 -c >&2)
    fi
    if [[ "$ext" == zip ]]; then
        if command -v unzip >/dev/null 2>&1; then
            unzip -q "$temp/$archive" -d "$temp"
        else
            pwsh -NoProfile -Command "Expand-Archive -Path '$temp/$archive' -DestinationPath '$temp' -Force"
        fi
    else
        tar -xzf "$temp/$archive" -C "$temp"
    fi
    test -f "$temp/$asset/$lib_file"
    # Concurrent launches may have populated the cache while we downloaded.
    mv "$temp/$asset" "$temp/${sdk##*/}"
    mv -n "$temp/${sdk##*/}" "$cache/" || true
    test -f "$sdk/$lib_file"
fi
printf '%s\n' "$sdk"
