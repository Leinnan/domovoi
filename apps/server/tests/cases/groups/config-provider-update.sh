# A Codex installed with npm under npm/ (bin/codex links into the package),
# and an npm there that "updates" it, or fails once state/npm-fail exists.
mkdir -p state npm/bin npm/lib/node_modules/@openai/codex
echo "codex-cli 0.170.0" > state/codex-version
cat > npm/lib/node_modules/@openai/codex/codex.js <<E
#!/bin/sh
case "\$*" in
  *--version*) cat "$DIR/state/codex-version";;
  *"login status"*) echo "Logged in using ChatGPT";;
  *) exit 1;;
esac
E
cat > npm/bin/npm <<E
#!/bin/sh
echo "\$@" > "$DIR/state/npm-args"
if [ -f "$DIR/state/npm-fail" ]; then echo "npm error code E404" >&2; echo "npm error 404 Not Found" >&2; exit 1; fi
echo "downloading 50%" >&2
echo "codex-cli 0.171.0" > "$DIR/state/codex-version"
echo "changed 1 package in 1s"
E
chmod +x npm/lib/node_modules/@openai/codex/codex.js npm/bin/npm
ln -s "$DIR/npm/lib/node_modules/@openai/codex/codex.js" bin/codex
