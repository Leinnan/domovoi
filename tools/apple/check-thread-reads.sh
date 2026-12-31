#!/usr/bin/env bash
# No screen of the Mac and iPhone apps reads the whole open thread: it is a new
# value for every streamed token, and a body that reads it is drawn again for
# each. `view.page` has all of it but the rows; `view.lines` has the rows.
# A read that is not in a body can say so on its line: `// not observed: why`.
set -euo pipefail
cd "$(dirname "$0")/../../apps/domovoi-apple"
found=$(grep -rnE 'core\.view\.thread([^A-Za-z]|$)' iOS macOS Common --include='*.swift' | grep -v '// not observed:' || true)
if [ -n "$found" ]; then
  echo "Read core.view.page (the thread without its rows) or core.view.lines instead of core.view.thread:"
  echo "$found"
  exit 1
fi
