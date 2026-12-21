#!/usr/bin/env bash
# The checkout's Git LFS files (images and icons), not pointer files in their
# place, and every file a `.gitattributes` rule puts in LFS is stored there.
# `check` and the packaging recipes run this first. A script rather than a
# shebang recipe so `just` runs it through Git for Windows' bash, not WSL's.
set -euo pipefail

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "lfs-check: not a git checkout; skipped"; exit 0
fi
if ! git lfs version >/dev/null 2>&1; then
  echo "lfs-check: Git LFS is not installed (https://git-lfs.com). Install it, then run: git lfs install && git lfs pull" >&2
  exit 1
fi
# `git lfs ls-files` marks a file whose working copy is still a pointer with `-`.
pointers=$(git lfs ls-files | awk '$2 == "-" { $1 = ""; $2 = ""; sub(/^  /, ""); print }')
if [ -n "$pointers" ]; then
  echo "lfs-check: these Git LFS files are pointer files, not their contents:" >&2
  sed 's/^/  /' <<<"$pointers" >&2
  echo "Run: git lfs pull" >&2
  exit 1
fi
# Files a rule puts in LFS but committed as plain blobs, and the reverse.
git lfs fsck --pointers >/dev/null || { git lfs fsck --pointers >&2; exit 1; }
echo "lfs-check: $(git lfs ls-files | wc -l | tr -d ' ') Git LFS files present"
