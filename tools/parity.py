#!/usr/bin/env python3
"""Feature parity across the native clients.

Every user-facing `Event` the core takes (`crates/domovoi-core/src/app.rs`, the
variants before the first `#[serde(skip)]`) and every field of the view model
(`crates/domovoi-core/src/view.rs`) should be used by each client: macOS, iOS,
Android, and the Raven desktop app. A name a client
never mentions is a feature it lacks. Differences that are on purpose are listed, with the reason, in
`tools/parity-allowlist.toml`. The check fails on any other gap, and on an
allowlist entry that no longer holds, so the list stays true.

    tools/parity.py            # fails (exit 1) on an unlisted gap
    tools/parity.py --matrix   # every event and field, with counts per client

The match is by name (`.selectThread` in Swift, `Event.SelectThread` in
Kotlin, `Event::SelectThread` in Rust; `.fieldName` or `.field_name`), so it
finds what a client never references, not whether it uses it well.
Generated bindings, builds, tests and snapshot fixtures are left out.

It also holds each client's chat measures to the table in `docs/chat-design.md`.
"""

import argparse
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
APPS = ROOT / "apps"
CORE = APPS.parent / "crates" / "domovoi-core" / "src"

APPLE = APPS / "domovoi-apple"
CLIENTS = {
    "macos": ("swift", [APPLE / "Common", APPLE / "macOS"]),
    "ios": ("swift", [APPLE / "Common", APPLE / "iOS", APPLE / "Activity", APPLE / "Widgets", APPLE / "ShareExtension"]),
    "android": ("kotlin", [APPS / "domovoi-android" / "app" / "src" / "main"]),
    # Its host sends some events itself: the network, sleep, notification taps.
    "desktop": ("rust", [APPS / "domovoi-raven" / "src", ROOT / "crates" / "domovoi-desktop-host" / "src"]),
}
# Clients still being built: in `--matrix` and counted, but their gaps don't
# fail the check yet. Drop one from here once it reaches the others, and the
# check holds it to them. None is being built now.
WIP_CLIENTS = set()
EXTENSIONS = {"swift": ".swift", "kotlin": ".kt", "rust": ".rs"}
# Fixtures: they build views and send events to draw a screen, not as a feature.
SKIP_FILES = {"Snapshots.swift", "IOSSnapshots.swift", "fixture.rs"}
SKIP_DIRS = {"generated", "build", "test", "tests"}


def camel(name):
    parts = name.split("_")
    return parts[0] + "".join(p[:1].upper() + p[1:] for p in parts[1:])


def lower_first(name):
    return name[:1].lower() + name[1:]


def core_events():
    text = (CORE / "app.rs").read_text()
    body = text[text.index("pub enum Event {"):]
    body = body[: body.index("#[serde(skip)]")]
    return sorted(set(re.findall(r"^    ([A-Z]\w*)\b", body, re.M)))


def core_fields():
    fields, owner = [], None
    for line in (CORE / "view.rs").read_text().splitlines():
        m = re.match(r"pub (?:struct|enum) (\w+)", line)
        if m:
            owner = m.group(1)
            continue
        m = re.match(r"    pub (\w+):", line)
        if m and owner:
            fields.append((owner, m.group(1)))
    return fields


def client_source(lang, dirs):
    texts = []
    for d in dirs:
        for p in sorted(d.rglob("*" + EXTENSIONS[lang])):
            if p.name in SKIP_FILES or SKIP_DIRS & set(p.relative_to(d).parts):
                continue
            texts.append(p.read_text(errors="ignore"))
    text = "\n".join(texts)
    if lang == "swift":
        # Arms that map the generated enum: not a use of the event.
        text = re.sub(r"\b(case|return) \.[a-z]\w*", "", text)
        # Swift's own `Task.detached`, which is no use of a `detached` field.
        text = re.sub(r"\bTask\.detached\b", "", text)
    return text


def event_pattern(lang, event):
    if lang == "swift":
        return r"\." + lower_first(event) + r"\b"
    if lang == "kotlin":
        return r"\bEvent\." + event + r"\b"
    return r"\bEvent::" + event + r"\b"


def field_pattern(lang, field):
    return r"\." + (field if lang == "rust" else camel(field)) + r"\b"


# The chat's measures: the table, and the file each of its columns is drawn from.
CHAT_TABLE = ROOT / "docs" / "chat-design.md"
CHAT_METRICS = {
    "Mac": APPLE / "Common" / "ChatMetrics.swift",
    "iOS": APPLE / "Common" / "ChatMetrics.swift",
    "Raven": APPS / "domovoi-raven" / "src" / "desktop" / "chat_metrics.rs",
    "Android": APPS / "domovoi-android" / "app" / "src" / "main" / "java" / "com" / "crayen" / "domovoi" / "ui" / "theme" / "ChatMetrics.kt",
}


def client_metrics(client, text):
    """The measures a client's file defines, by the name it gives them."""
    if client == "Raven":
        return {n.lower(): float(v) for n, v in re.findall(r"pub const (\w+): f32 = ([\d.]+);", text)}
    if client == "Android":
        return {n: float(v) for n, v in re.findall(r"val (\w+) = ([\d.]+)(?:f|\.dp|\.sp)?\n", text)}
    out = {}
    mac_only = False
    for line in text.splitlines():
        if line.startswith("    #if os(macOS)"):
            mac_only = True
        elif line.startswith("    #endif"):
            mac_only = False
        if mac_only and client == "iOS":
            continue
        if m := re.match(r"    static let (\w+): CGFloat = (?:by\(mac: ([\d.]+), iOS: ([\d.]+)\)|([\d.]+))$", line):
            name, mac, ios, both = m.groups()
            out[name] = float(both or (mac if client == "Mac" else ios))
    return out


def chat_problems():
    rows = [[cell.strip() for cell in line.strip().strip("|").split("|")] for line in CHAT_TABLE.read_text().splitlines() if line.startswith("|")]
    head = rows[0]
    tokens = {row[0].strip("`"): row for row in rows if row[0].startswith("`")}
    if not tokens:
        return ["chat: docs/chat-design.md has no table of measures"], 0
    problems = []
    for client, path in CHAT_METRICS.items():
        found = client_metrics(client, path.read_text())
        column = head.index(client)
        name = str if client == "Raven" else camel
        for token, row in tokens.items():
            want, has = row[column], found.pop(name(token), None)
            if want == "–":
                if has is not None:
                    problems.append(f"chat {token}: {client} has {has:g}, the table has none for it")
            elif has is None:
                problems.append(f"chat {token}: missing in {client} ({path.relative_to(ROOT)}), the table says {want}")
            elif has != float(want):
                problems.append(f"chat {token}: {client} has {has:g}, the table says {want}")
        problems += [f"chat {extra}: {client} has it, the table doesn't" for extra in found if extra not in ("bubbleFill",)]
    return problems, len(tokens)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--matrix", action="store_true", help="print every event and field with counts per client")
    args = ap.parse_args()

    allow = tomllib.loads((ROOT / "tools" / "parity-allowlist.toml").read_text())
    sources = {name: (lang, client_source(lang, dirs)) for name, (lang, dirs) in CLIENTS.items()}
    names = list(CLIENTS)

    rows = [("event", e, {c: len(re.findall(event_pattern(lang, e), src)) for c, (lang, src) in sources.items()}) for e in core_events()]
    rows += [("field", f"{o}.{f}", {c: len(re.findall(field_pattern(lang, f), src)) for c, (lang, src) in sources.items()}) for o, f in core_fields()]

    if args.matrix:
        print(f"{'':6} {'name':48}" + "".join(f"{c:>9}" for c in names))
        for kind, name, counts in rows:
            print(f"{kind:6} {name:48}" + "".join(f"{counts[c]:>9}" for c in names))

    problems = []
    seen = set()
    for kind, name, counts in rows:
        table = allow.get("events" if kind == "event" else "fields", {})
        entry = table.get(name)
        if entry is not None:
            seen.add((kind, name))
        allowed = set(entry.get("missing", [])) if entry else set()
        if "*" in allowed:
            allowed = set(names)
        for c in names:
            if c in WIP_CLIENTS:
                continue
            if counts[c] == 0 and c not in allowed:
                problems.append(f"{kind} {name}: missing in {c}")
            elif counts[c] > 0 and c in allowed and "*" not in (entry or {}).get("missing", []):
                problems.append(f"{kind} {name}: allowlisted as missing in {c}, but {c} uses it now (remove it from the allowlist)")

    known = {("event", n) for n in allow.get("events", {})} | {("field", n) for n in allow.get("fields", {})}
    for kind, name in sorted(known - seen):
        problems.append(f"{kind} {name}: in the allowlist but not in the core any more")

    chat, measures = chat_problems()
    problems += chat

    for p in problems:
        print(p)
    for c in sorted(WIP_CLIENTS):
        used = sum(1 for _, _, counts in rows if counts[c] > 0)
        print(f"parity: {c} is in progress: {used} of {len(rows)} events and fields so far")
    total = len(rows)
    if problems:
        print(f"parity: {len(problems)} gap(s) across {total} events and fields and {measures} chat measures (tools/parity-allowlist.toml lists the intended ones)")
        return 1
    print(f"parity: {total} events and fields, {measures} chat measures, every client up to date")
    return 0


if __name__ == "__main__":
    sys.exit(main())
