//! Claude Code through its ACP adapter (`claude-agent-acp`), against a
//! scripted stand-in for the adapter: what Domovoi starts it with, who it
//! lets pay, and how its turns are recorded.
//!
//! The stand-in answers as adapter 0.119.0 does (its messages were taken from
//! the adapter's source and from the real one asked without a prompt). What a
//! model would decide is scripted by a word in the message.

use super::*;

/// The adapter's stand-in. `--version` and `--cli` (Claude Code itself: `-p`
/// text generation) as the real one takes them; else ACP on stdio.
///
/// Who is signed in is `out/claude-account`: `api_key` (the default),
/// `stored` (a Console sign-in Claude Code keeps), `subscription`,
/// `enterprise` or `none`; a credential in the environment
/// (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`) wins, as it does for
/// Claude Code. With `--hide-claude-auth` a subscription is refused. An
/// account in a folder of its own (`CLAUDE_CONFIG_DIR`) is that folder's
/// `account`, and its skills are listed as commands.
///
/// `out/claude-no-auto` turns Auto mode off as settings do, and
/// `out/claude-no-1m` refuses the larger context window.
///
/// Every start and every request is appended to `out/claude-acp.log`.
pub const FAKE: &str = r##"#!/usr/bin/python3
import json, os, re, sys, time, uuid

out = os.environ["FAKE_CLAUDE_OUT"]
VERSION = "0.119.0"

def log(entry):
    with open(os.path.join(out, "claude-acp.log"), "a") as f:
        f.write(json.dumps(entry) + "\n")

folder = os.environ.get("CLAUDE_CONFIG_DIR")

def account():
    if os.environ.get("ANTHROPIC_API_KEY"):
        return "api_key"
    if os.environ.get("CLAUDE_CODE_OAUTH_TOKEN"):
        return "token"
    if folder and os.path.exists(os.path.join(folder, "account")):
        return open(os.path.join(folder, "account")).read().strip()
    try:
        return open(os.path.join(out, "claude-account")).read().strip() or "api_key"
    except OSError:
        return "api_key"

argv = sys.argv[1:]
if "--version" in argv and "--cli" not in argv:
    print(VERSION)
    sys.exit(0)
ENV = {k: os.environ[k] for k in os.environ if k.startswith(("CLAUDE", "ANTHROPIC", "DOMOVOI_THREAD"))}
if "--cli" in argv:
    args = [a for a in argv if a not in ("--cli", "--hide-claude-auth")]
    if args == ["--version"]:
        print("2.1.331 (Claude Code)")
        sys.exit(0)
    log({"cli": args, "env": ENV, "account": account()})
    where = os.path.join(folder, "account") if folder else os.path.join(out, "claude-account")
    if args[:2] == ["auth", "login"]:
        # As Claude Code: it opens the browser, or takes the code the page gave.
        print("Paste code here if prompted > ", end="", flush=True)
        if sys.stdin.readline().strip() != "good-code":
            print("Login failed: invalid code")
            sys.exit(1)
        open(where, "w").write("subscription" if "--claudeai" in args else "stored")
        print("Login successful.")
        sys.exit(0)
    if "-p" in args:
        # Text generation: answer the JSON schema's keys.
        schema = json.loads(args[args.index("--json-schema") + 1])
        prompt = sys.stdin.read()
        keys = list(schema["properties"].keys())
        open(os.path.join(out, "textgen.log"), "a").write(" ".join(keys) + "\n")
        if os.path.exists(os.path.join(out, "textgen-answer")):
            # What the test wants printed in place of an answer.
            print(open(os.path.join(out, "textgen-answer")).read())
            sys.stderr.write("RAW-STDERR")
            sys.exit(0)
        open(os.path.join(out, "textgen-" + "-".join(keys) + ".txt"), "w").write(prompt)
        answers = {"title": "Generated Title", "needsRefinement": False, "branch": "add-search", "subject": "Add the search bar", "body": "- search", "description": "- search"}
        print(json.dumps({"type": "result", "is_error": False, "structured_output": {k: answers[k] for k in keys}}))
    sys.exit(0)

GUARDED = "--hide-claude-auth" in argv
log({"argv": argv, "env": ENV, "cwd": os.getcwd()})

def send(m):
    m["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(m) + "\n")
    sys.stdout.flush()

def result(id, value):
    send({"id": id, "result": value})

def error(id, code, message, data=None):
    e = {"code": code, "message": message}
    if data is not None:
        e["data"] = data
    send({"id": id, "error": e})

def note(method, params):
    send({"method": method, "params": params})

SUBSCRIPTION = {"code": -32000, "message": "Authentication required: This integration does not support using claude.ai subscriptions.", "data": {"reason": "claude_subscription_not_supported"}}
SIGNED_OUT = {"code": -32000, "message": "Authentication required: Sign in with an API key or a Console account to use this integration."}

def refusal():
    """What the guard refuses the account with, if it does."""
    kind = account()
    if GUARDED and kind == "subscription":
        return SUBSCRIPTION
    if GUARDED and kind == "none":
        return SIGNED_OUT
    return None

def auth_status():
    kind = account()
    named = {
        "api_key": {"kind": "api_key", "label": "Anthropic API key", "detail": "ANTHROPIC_API_KEY"},
        "stored": {"kind": "api_key", "label": "Anthropic API key"},
        "token": {"kind": "account", "label": "Claude subscription", "detail": "OAuth token"},
        "subscription": {"kind": "account", "label": "Claude Max", "account": {"plan": "max", "email": "someone@example.com"}},
        "enterprise": {"kind": "account", "label": "Claude Enterprise", "account": {"plan": "enterprise"}},
        "none": {"kind": "none", "label": "Not logged in"},
    }[kind]
    if kind == "none" or (GUARDED and kind == "subscription"):
        return named, {"state": "unauthenticated"}
    meta = {k: v for k, v in named.items() if k in ("kind", "detail")}
    return named, {"state": "authenticated", "accounts": [{"label": named["label"], "active": True, "_meta": {"claudeCode": meta}}]}

MODES = [("default", "Manual"), ("acceptEdits", "Accept edits"), ("plan", "Plan"), ("auto", "Auto"), ("bypassPermissions", "Bypass permissions")]

class Session:
    def __init__(self, sid, params):
        self.id = sid
        options = params.get("_meta", {}).get("claudeCode", {}).get("options", {})
        self.bypass = options.get("allowDangerouslySkipPermissions") is not False
        self.allowed = options.get("allowedTools", [])
        self.mode = "default" if os.path.exists(os.path.join(out, "claude-no-auto")) else "auto"
        self.model = "default"
        self.options = {"effort": "default", "fast": "off", "ultracode": "off"}

    def modes(self):
        return [{"id": i, "name": n, "description": n} for i, n in MODES
            if (i != "bypassPermissions" or self.bypass) and (i != "auto" or not os.path.exists(os.path.join(out, "claude-no-auto")))]

    def config(self):
        select = lambda id, cat, cur, vals: {"id": id, "name": id.title(), "category": cat, "type": "select", "currentValue": cur, "options": [{"value": v, "name": v} for v in vals]}
        listed = [select("model", "model", self.model, ["default", "opus", "sonnet", "haiku", "claude-opus-99"]),
                  select("effort", "thought_level", self.options["effort"], ["default", "low", "medium", "high", "xhigh", "max"])]
        # As the real one: fast mode and ultracode only for the models that have them.
        if "haiku" not in self.model:
            listed.append(select("fast", "speed", self.options["fast"], ["off", "on"]))
            listed.append(select("ultracode", "model_config", self.options["ultracode"], ["on", "off"]))
        listed.append(select("mode", "mode", self.mode, [m["id"] for m in self.modes()]))
        return listed

    def opened(self):
        return {"sessionId": self.id, "modes": {"currentModeId": self.mode, "availableModes": self.modes()}, "configOptions": self.config()}

sessions = {}
state = {"next": 100, "turn": None, "prompt": None, "waiting": None, "announced": set()}

def messages(count=None):
    """How many messages of the user's each session holds (kept across processes, as transcripts are)."""
    kept = os.path.join(out, "claude-acp-sessions.json")
    if count is not None:
        open(kept, "w").write(json.dumps(count))
        return count
    try:
        return json.loads(open(kept).read())
    except OSError:
        return {}

def announce(sid, n, anchor):
    """Names the point before the session's message `n`: only a point named by this process can be cut at."""
    cursor = "before:user-" + str(n)
    state["announced"].add((sid, cursor))
    note("session/update", {"sessionId": sid, "update": {"sessionUpdate": "cursor_update", "cursorId": cursor, "capabilities": {"fork": {}},
        "anchor": {"type": anchor, "messageId": "msg_0", "position": "after" if anchor == "agent_message" else "before"}}})

def update(sid, u):
    note("session/update", {"sessionId": sid, "update": u})

def text_block(text):
    return {"type": "content", "content": {"type": "text", "text": text}}

def say(sid, text, message="msg_1", parent=None):
    u = {"sessionUpdate": "agent_message_chunk", "messageId": message, "content": {"type": "text", "text": text}}
    if parent:
        u["_meta"] = {"claudeCode": {"parentToolUseId": parent}}
    update(sid, u)

def tool(sid, id, name, title, kind, raw_input, content=None, parent=None, locations=None):
    """A tool call as the adapter streams it: started with no input, then refined."""
    meta = {"claudeCode": {"toolName": name}}
    if parent:
        meta["claudeCode"]["parentToolUseId"] = parent
    update(sid, {"sessionUpdate": "tool_call", "toolCallId": id, "name": name, "status": "pending", "rawInput": {}, "title": name, "kind": kind, "content": [], "_meta": meta})
    refined = {"sessionUpdate": "tool_call_update", "toolCallId": id, "rawInput": raw_input, "title": title, "_meta": meta}
    if content is not None:
        refined["content"] = content
    if locations is not None:
        refined["locations"] = locations
    update(sid, refined)

def tool_done(sid, id, name, raw_output, response=None, failed=False, kind=None, parent=None, shown=None):
    """Its result, then what Claude Code's hook says of it."""
    meta = {"claudeCode": {"toolName": name}}
    if kind:
        meta["claudeCode"]["nonExecutionKind"] = kind
    if parent:
        meta["claudeCode"]["parentToolUseId"] = parent
    if shown is None:
        shown = "```\n" + raw_output + "\n```" if isinstance(raw_output, str) and raw_output else ""
    hook = {"sessionUpdate": "tool_call_update", "toolCallId": id, "_meta": {"claudeCode": {"toolResponse": response, "toolName": name}}}
    if name == "Bash" and state.get("terminals"):
        # A command's output goes to its terminal, and its result only closes that.
        background = bool(response and response.get("backgroundTaskId"))
        if response is not None:
            update(sid, hook)
        how = "terminal_output" if id in state["streamed"] and not background else "terminal_output_delta"
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "_meta": {how: {"terminal_id": id, "data": raw_output}}})
        if not background:
            named = re.match(r"Exit code (\d+)", raw_output)
            code = int(named.group(1)) if named else None if failed or (response or {}).get("returnCodeInterpretation") else 0
            meta = dict(meta, terminal_exit={"terminal_id": id, "exit_code": code, "signal": None})
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed" if failed else "completed",
            "content": [{"type": "terminal", "terminalId": id}], "_meta": meta})
        return
    # The real adapter was seen to send what the hook says first; its source has it second.
    first = response is not None and name == "Bash"
    if first:
        update(sid, hook)
    update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed" if failed else "completed", "rawOutput": raw_output,
        "content": [text_block(shown)] if shown else [], "_meta": meta})
    if response is not None and not first:
        update(sid, hook)

def wrote(sid, id, data, parent=None):
    """More output of a command that runs, for a client that shows it."""
    if state.get("terminals"):
        state["streamed"].add(id)
        meta = {"terminal_output_delta": {"terminal_id": id, "data": data}}
        if parent:
            meta["claudeCode"] = {"parentToolUseId": parent}
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "_meta": meta})

def sent_off(sid, child, call, title, prompt):
    """A subagent gets a session, and its prompt, which stands for the call that launched it."""
    state.setdefault("children", {})[child] = (sid, call)
    update(sid, {"sessionUpdate": "subagent_update", "sessionId": child, "title": title, "description": "Explore",
        "capabilities": {"cancel": {}}, "state": {"state": "running"}})
    message(call, sid, child, prompt, [(sid, "recipientMessageId"), (child, "senderMessageId")])

def message(id, sender, recipient, text, views):
    for view, other in views:
        u = {"sessionUpdate": "session_message", "messageId": id, "senderSessionId": sender, "recipientSessionId": recipient,
            "content": [{"type": "text", "text": text}]}
        if other:
            u[other] = id
        update(view, u)

def went_idle(child, stop, error=None):
    sid, _ = state["children"].pop(child)
    how = {"state": "idle", "stopReason": stop}
    if error:
        how["error"] = {"code": -32603, "message": error}
    update(sid, {"sessionUpdate": "subagent_update", "sessionId": child, "state": how})

def aside(work):
    """Work of a subagent once Claude's own turn ended."""
    state["aside"] = work
    go_aside(None)

def go_aside(value):
    try:
        state["asked_aside"] = state["aside"].send(value)
    except StopIteration:
        state["aside"] = state["asked_aside"] = None

def exited(sid, id):
    """A command left in the background ended."""
    if state.get("terminals"):
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "_meta": {"terminal_exit": {"terminal_id": id, "exit_code": None, "signal": None}}})

def ask(method, params):
    """A request to the client; the turn waits for its answer."""
    state["next"] += 1
    send({"id": state["next"], "method": method, "params": params})
    answer = yield ("answer", state["next"])
    return answer

def permission(sid, id, name, title, kind, raw_input, options=None, parent=None):
    call = {"toolCallId": id, "name": name, "status": "pending", "rawInput": raw_input, "title": title, "kind": kind, "content": []}
    if parent:
        call["_meta"] = {"claudeCode": {"toolName": name, "parentToolUseId": parent}}
    options = options or [{"optionId": "allow-once", "name": "Yes", "kind": "allow_once"},
        {"optionId": "allow-with-updates", "name": "Yes, and don't ask again", "kind": "allow_always"},
        {"optionId": "reject", "name": "No", "kind": "reject_once"}]
    answer = yield from ask("session/request_permission", {"sessionId": sid, "toolCall": call, "options": options})
    with open(os.path.join(out, "claude-acp-answers.log"), "a") as f:
        f.write(json.dumps({"tool": id, "answer": answer}) + "\n")
    outcome = (answer.get("result") or {}).get("outcome", {})
    return outcome.get("optionId") if outcome.get("outcome") == "selected" else None

USAGE = {"inputTokens": 120, "outputTokens": 60, "cachedReadTokens": 800, "cachedWriteTokens": 30, "totalTokens": 1010}

def turn(sid, text):
    """One prompt's turn: yields while it waits, returns how it ends (a stop
    reason, or a JSON-RPC error)."""
    s = sessions[sid]
    update(sid, {"sessionUpdate": "usage_update", "used": 950, "size": 200000, "_meta": {"_claude/model": "claude-haiku-5-5"}})
    if "LIMIT" in text:
        now = int(time.time())
        update(sid, {"sessionUpdate": "usage_update", "used": 950, "size": 200000, "_meta": {"_claude/rateLimit": {"status": "allowed", "rateLimitType": "seven_day",
            "resetsAt": now + 86400, "unifiedWindows": {"seven_day": {"utilization": 0.97, "resetsAt": now + 86400, "status": "allowed"}}}}})
        limit = {"status": "rejected", "rateLimitType": "five_hour", "utilization": 1.0, "resetsAt": now - 5, "overageStatus": "rejected"}
        update(sid, {"sessionUpdate": "usage_update", "used": 950, "size": 200000, "_meta": {"_claude/rateLimit": limit}})
        say(sid, "You've hit your session limit")
        return {"code": -32603, "message": "Internal error: You've hit your session limit", "data": {"errorKind": "rate_limit", "rateLimit": limit}}
    if "FALLBACK" in text and state.get("notices"):
        say(sid, "Before. ")
        update(sid, {"sessionUpdate": "notice", "severity": "warning", "title": "claude-opus-5-5 declined this request; retried with claude-sonnet-5-5.", "description": "A policy."})
        update(sid, {"sessionUpdate": "notice", "severity": "warning", "title": "Auto mode unavailable", "description": "Using Accept edits instead."})
    if "SQUEEZE" in text:
        for call, status, facts in [("squeeze-1", "completed", {"trigger": "manual", "preTokens": 180000, "postTokens": 22000}), ("squeeze-2", "failed", {"error": "Not enough messages to compact."})]:
            named = {"claudeCode": {"toolName": "compact"}}
            update(sid, {"sessionUpdate": "tool_call", "toolCallId": call, "title": "Compacting conversation", "kind": "think", "status": "in_progress", "_meta": named})
            update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": call, "status": status, "rawOutput": facts, "_meta": named})
    if "QUOTA" in text:
        # The limits moved: the adapter says so between its session updates.
        note("quota/status_update", {"pools": [{"poolId": "plan", "label": "Plan usage", "state": "available", "meters": [{"meterId": "seven_day", "label": "Weekly limit", "usedPercent": 41.5}]}]})
    if "OAUTH" in text:
        # An MCP server needs a sign-in, which no turn waits for: Claude Code
        # listens for the browser and says when it is done.
        import http.server, threading, urllib.parse
        class Page(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.end_headers()
                open(os.path.join(out, "oauth-callback"), "w").write(self.path)
                note("elicitation/complete", {"elicitationId": "mcp-oauth-1"})
            def log_message(self, *a):
                pass
        listener = http.server.HTTPServer(("127.0.0.1", 0), Page)
        threading.Thread(target=listener.serve_forever, daemon=True).start()
        back = "http://localhost:%d/callback" % listener.server_port
        open(os.path.join(out, "oauth-redirect"), "w").write(back)
        state["next"] += 1
        send({"id": state["next"], "method": "elicitation/create", "params": {"mode": "url", "sessionId": sid, "message": "Authenticate with MCP server linear",
            "url": "https://auth.example.com/authorize?state=s1&redirect_uri=" + urllib.parse.quote(back, safe=""), "elicitationId": "mcp-oauth-1"}})
        say(sid, "On it.")
        return "end_turn"
    if "BROKE" in text:
        return {"code": -32603, "message": "Internal error: Credit balance is too low", "data": {"errorKind": "billing_error"}}
    if "TOOLS" in text:
        say(sid, "Let me look.")
        tool(sid, "toolu_b1", "Bash", "ls", "execute", {"command": "ls", "description": "List files"}, [text_block("List files")])
        tool_done(sid, "toolu_b1", "Bash", "a.txt", {"stdout": "a.txt", "stderr": "", "interrupted": False})
        tool(sid, "toolu_e1", "Edit", "Edit a.txt", "edit", {"file_path": "/w/a.txt", "old_string": "a", "new_string": "b"},
            [{"type": "diff", "path": "/w/a.txt", "oldText": "a", "newText": "b"}], locations=[{"path": "/w/a.txt"}])
        tool_done(sid, "toolu_e1", "Edit", "The file /w/a.txt has been updated.", {"filePath": "/w/a.txt", "oldString": "a", "newString": "b"})
        tool(sid, "toolu_r1", "Read", "Read a.txt", "read", {"file_path": "/w/a.txt"}, [], locations=[{"path": "/w/a.txt", "line": 1}])
        tool_done(sid, "toolu_r1", "Read", [{"type": "text", "text": "a"}], {"type": "text", "file": {"filePath": "/w/a.txt", "content": "a"}})
        tool(sid, "toolu_s1", "WebSearch", "Search \"rust serde\"", "fetch", {"query": "rust serde"}, [])
        tool_done(sid, "toolu_s1", "WebSearch", "Search is off", None, failed=True)
        tool(sid, "toolu_m1", "mcp__github__get_issue", "github: get_issue", "other", {"number": 7}, [])
        tool_done(sid, "toolu_m1", "mcp__github__get_issue", [{"type": "text", "text": "Issue 7"}], {"content": "Issue 7"})
        tool(sid, "toolu_b2", "Bash", "rm -rf build", "execute", {"command": "rm -rf build"}, [])
        chosen = yield from permission(sid, "toolu_b2", "Bash", "rm -rf build", "execute", {"command": "rm -rf build"})
        if chosen in ("allow-once", "allow-with-updates"):
            tool_done(sid, "toolu_b2", "Bash", "", {"stdout": "", "stderr": "", "interrupted": False})
            say(sid, "Removed it.", "msg_2")
        else:
            tool_done(sid, "toolu_b2", "Bash", "User refused permission to run tool", None, failed=True, kind="user-rejected")
            say(sid, "Left it alone.", "msg_2")
        return "end_turn"
    if "EDITTWICE" in text:
        tool(sid, "toolu_ed1", "Edit", "Edit a.swift", "edit", {"file_path": "/w/a.swift", "old_string": "a", "new_string": "b"}, [])
        yield from permission(sid, "toolu_ed1", "Edit", "Edit a.swift", "edit", {"file_path": "/w/a.swift", "old_string": "a", "new_string": "b"})
        # Allowed for the thread: Claude asks again for the same tool (as it does in plan mode).
        tool(sid, "toolu_ed2", "Edit", "Edit a.swift", "edit", {"file_path": "/w/a.swift", "old_string": "b", "new_string": "c"}, [])
        yield from permission(sid, "toolu_ed2", "Edit", "Edit a.swift", "edit", {"file_path": "/w/a.swift", "old_string": "b", "new_string": "c"})
        say(sid, "Edited twice.")
        return "end_turn"
    if "RUNTWICE" in text:
        for n, command in (("1", "make test"), ("2", "make test"), ("3", "make clean")):
            tool(sid, "toolu_run" + n, "Bash", command, "execute", {"command": command}, [])
            yield from permission(sid, "toolu_run" + n, "Bash", command, "execute", {"command": command})
        say(sid, "Ran them.")
        return "end_turn"
    if "ASK" in text:
        update(sid, {"sessionUpdate": "tool_call", "toolCallId": "toolu_q", "name": "AskUserQuestion", "status": "pending", "rawInput": {}, "title": "Asking for your input",
            "kind": "other", "content": [], "_meta": {"claudeCode": {"toolName": "AskUserQuestion"}}})
        answer = yield from ask("elicitation/create", {"mode": "form", "sessionId": sid, "toolCallId": "toolu_q", "message": "Please answer the following questions.",
            "requestedSchema": {"type": "object", "properties": {
                "question_0": {"type": "string", "title": "DB", "description": "Which database?", "oneOf": [
                    {"const": "Postgres", "title": "Postgres", "description": "Relational"}, {"const": "SQLite", "title": "SQLite", "description": "A file"}]},
                "question_0_custom": {"type": "string", "title": "Other", "description": "Type your own answer"},
                "question_1": {"type": "array", "title": "Features", "description": "Which features?", "items": {"anyOf": [
                    {"const": "Auth", "title": "Auth", "description": "Sign in"}, {"const": "Billing", "title": "Billing", "description": "Pay"}]}},
                "question_1_custom": {"type": "string", "title": "Other"}}}})
        open(os.path.join(out, "answer.json"), "w").write(json.dumps(answer.get("result")))
        tool_done(sid, "toolu_q", "AskUserQuestion", "The user answered.", None)
        say(sid, "Thanks.")
        return "end_turn"
    if "PLAN" in text:
        update(sid, {"sessionUpdate": "plan", "entries": [{"content": "Read code", "status": "completed", "priority": "medium"}, {"content": "Write plan", "status": "in_progress", "priority": "medium"}]})
        plan = "" if "PLAN_BLANK" in text else "Plan:\n1. Do it"
        update(sid, {"sessionUpdate": "tool_call", "toolCallId": "toolu_plan", "name": "ExitPlanMode", "status": "pending", "rawInput": {"plan": plan}, "title": "Approve Plan",
            "kind": "switch_mode", "content": [text_block(plan)] if plan else [], "_meta": {"claudeCode": {"toolName": "ExitPlanMode"}}})
        options = [{"optionId": "exit-plan-default", "name": "Yes, manually approve edits", "kind": "allow_once"},
            {"optionId": "exit-plan-auto", "name": "Yes, and use auto mode", "kind": "allow_always"}]
        if s.bypass:
            options.append({"optionId": "exit-plan-bypass", "name": "Yes, and bypass permissions", "kind": "allow_always"})
        options.append({"optionId": "reject", "name": "No, keep planning", "kind": "reject_once"})
        chosen = yield from permission(sid, "toolu_plan", "ExitPlanMode", "Approve Plan", "switch_mode", {"plan": plan}, options)
        if chosen == "reject":
            # "User chose to keep planning": the turn ends there, still in plan mode.
            tool_done(sid, "toolu_plan", "ExitPlanMode", "User chose to keep planning", None, failed=True, kind="user-rejected")
            return "cancelled"
        s.mode = {"exit-plan-default": "default", "exit-plan-auto": "auto", "exit-plan-bypass": "bypassPermissions"}.get(chosen, "default")
        update(sid, {"sessionUpdate": "current_mode_update", "currentModeId": s.mode})
        say(sid, "Implementing.")
        return "end_turn"
    if "BGAGENT" in text:
        # Two subagents in the background: the prompt ends without them. One
        # asks to run a command, and reports; Claude then says so by itself.
        sent_off(sid, "agent-look", "toolu_look", "Look around", "List the files")
        sent_off(sid, "agent-test", "toolu_test", "Check the tests", "Run the tests")
        say(sid, "Waiting on the agents.")
        def tests():
            tool("agent-test", "toolu_make", "Bash", "make test", "execute", {"command": "make test"}, [], parent="toolu_test")
            chosen = yield from permission("agent-test", "toolu_make", "Bash", "make test", "execute", {"command": "make test"})
            tool_done("agent-test", "toolu_make", "Bash", "ok", {"stdout": "ok", "stderr": "", "interrupted": False}, parent="toolu_test")
            say("agent-test", "The tests pass.", "msg_t", parent="toolu_test")
            went_idle("agent-test", "end_turn")
            if "agent-look" in state["children"]:
                return
            def report():
                say(sid, "All is well.", "msg_9")
                return "end_turn"
                yield
            begin(sid, report())
        state["after"] = lambda: aside(tests())
        return "end_turn"
    if "OUTPUT" in text:
        # A command that writes as it runs, one that finds nothing, and one that fails.
        tool(sid, "toolu_o1", "Bash", "make", "execute", {"command": "make"}, [])
        wrote(sid, "toolu_o1", "compiling a.c\n")
        time.sleep(0.5)
        wrote(sid, "toolu_o1", "compiling b.c\n")
        yield ("steer",)
        tool_done(sid, "toolu_o1", "Bash", "compiling a.c\ncompiling b.c\nlinked", {"stdout": "compiling a.c\ncompiling b.c\nlinked", "stderr": "", "interrupted": False})
        tool(sid, "toolu_o2", "Bash", "grep x a", "execute", {"command": "grep x a"}, [])
        tool_done(sid, "toolu_o2", "Bash", "", {"stdout": "", "stderr": "", "interrupted": False, "returnCodeInterpretation": "No matches found"})
        tool(sid, "toolu_o3", "Bash", "make test", "execute", {"command": "make test"}, [])
        tool_done(sid, "toolu_o3", "Bash", "Exit code 2\nno rule to make test", None, failed=True)
        say(sid, "Built.")
        return "end_turn"
    if "BGSERVE" in text:
        # A dev server, which never reports.
        tool(sid, "toolu_dev", "Bash", "npm run dev", "execute", {"command": "npm run dev", "description": "Serve it", "run_in_background": True}, [text_block("Serve it")])
        tool_done(sid, "toolu_dev", "Bash", "Command running in background with ID: dev1.",
            {"stdout": "", "stderr": "", "interrupted": False, "backgroundTaskId": "dev1"})
        say(sid, "It is up.")
        return "end_turn"
    if "BGLATE" in text:
        # A command that ends when `out/build-done` appears, after which
        # Claude asks to deploy what it built.
        tool(sid, "toolu_late", "Bash", "make", "execute", {"command": "make", "description": "Build it", "run_in_background": True}, [text_block("Build it")])
        tool_done(sid, "toolu_late", "Bash", "Command running in background with ID: bsh2.",
            {"stdout": "", "stderr": "", "interrupted": False, "backgroundTaskId": "bsh2"})
        say(sid, "Building in the background.")
        def report():
            say(sid, "The build passed.", "msg_2")
            tool(sid, "toolu_deploy", "Bash", "make deploy", "execute", {"command": "make deploy"}, [])
            chosen = yield from permission(sid, "toolu_deploy", "Bash", "make deploy", "execute", {"command": "make deploy"})
            tool_done(sid, "toolu_deploy", "Bash", "deployed", {"stdout": "deployed", "stderr": "", "interrupted": False})
            say(sid, "Deployed: " + str(chosen), "msg_3")
            return "end_turn"
        def ended():
            while not os.path.exists(os.path.join(out, "build-done")):
                time.sleep(0.05)
            exited(sid, "toolu_late")
            time.sleep(0.3)
            begin(sid, report())
        state["after"] = ended
        return "end_turn"
    if "BGSHELL" in text:
        tool(sid, "toolu_sh", "Bash", "make", "execute", {"command": "make", "description": "Build it", "run_in_background": True}, [text_block("Build it")])
        tool_done(sid, "toolu_sh", "Bash", "Command running in background with ID: bsh1. You will be notified when it completes.",
            {"stdout": "", "stderr": "", "interrupted": False, "backgroundTaskId": "bsh1"})
        say(sid, "Building in the background.")
        update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000, "cost": {"amount": 0.01, "currency": "USD"}})
        # After the prompt resolved, the command reports and Claude says how
        # it went, in a turn of its own that no prompt holds.
        state["after"] = lambda: (time.sleep(1.0), exited(sid, "toolu_sh"), time.sleep(0.5), say(sid, "The build passed.", "msg_2"),
            update(sid, {"sessionUpdate": "usage_update", "used": 1100, "size": 200000, "cost": {"amount": 0.02, "currency": "USD"}, "_meta": {"_claude/origin": {"kind": "task-notification"}}}))
        return "end_turn"
    if "AGENT" in text:
        # A subagent that looks around and reports.
        sent_off(sid, "agent-find", "toolu_task", "Find files", "List the files here")
        update("agent-find", {"sessionUpdate": "config_option_update", "configOptions": [{"id": "model", "name": "Model", "type": "select", "currentValue": "claude-haiku-5-5", "options": []}]})
        say("agent-find", "Looking around.", "msg_child", parent="toolu_task")
        tool("agent-find", "toolu_ls", "Bash", "ls", "execute", {"command": "ls"}, [], parent="toolu_task")
        tool_done("agent-find", "toolu_ls", "Bash", "a.txt", {"stdout": "a.txt", "stderr": "", "interrupted": False}, parent="toolu_task")
        yield ("steer",)
        say("agent-find", "The files are a.txt.", "msg_child2", parent="toolu_task")
        message("toolu_task:reply", "agent-find", sid, "The files are a.txt.", [(sid, None)])
        went_idle("agent-find", "end_turn")
        say(sid, "Found them.", "msg_2")
        return "end_turn"
    if "WAIT" in text:
        # Works until told more, or stopped.
        say(sid, "Working on it")
        steered = yield ("steer",)
        said = "".join(b.get("text", "") for b in steered.get("prompt", []) if b.get("type") == "text")
        say(sid, "Steered: " + said, "msg_2")
        return "end_turn"
    if "NOTICE" in text:
        update(sid, {"sessionUpdate": "agent_message_chunk", "messageId": "msg_n", "content": {"type": "text", "text": "\n\n> **Warning:** the context is nearly full\n\n"},
            "_meta": {"claudeCode": {"kind": "informational", "level": "warning"}}})
        say(sid, "Done.")
        return "end_turn"
    if "NARRATE" in text:
        # What Claude writes between tool calls comes whole, as part of the
        # reply and with the id of the message whose tool calls it is between.
        say(sid, "Looking at the files.")
        tool(sid, "toolu_n1", "Bash", "ls", "execute", {"command": "ls"}, [])
        tool_done(sid, "toolu_n1", "Bash", "a.txt", {"stdout": "a.txt", "stderr": "", "interrupted": False})
        say(sid, "Now the tests.")
        tool(sid, "toolu_n2", "Bash", "ls tests", "execute", {"command": "ls tests"}, [])
        tool_done(sid, "toolu_n2", "Bash", "b.txt", {"stdout": "b.txt", "stderr": "", "interrupted": False})
        say(sid, "All is well.", "msg_2")
        return "end_turn"
    if "THINKING" in text:
        update(sid, {"sessionUpdate": "agent_thought_chunk", "messageId": "msg_1", "content": {"type": "text", "text": "First thought."}})
        say(sid, "Then the answer.")
        return "end_turn"
    if "EXITAFTER" in text:
        say(sid, "Bye.")
        state["exit"] = True
        return "end_turn"
    if "FAIL" in text:
        return {"code": -32603, "message": "Internal error: The model is overloaded.", "data": {"errorKind": "overloaded"}}
    if "LOADTEST" in text:
        # The load scenario: a 20,000-character reply over about 10 seconds.
        for i in range(4000):
            say(sid, "word ")
            time.sleep(0.0025)
        return "end_turn"
    if "DONE" in text:
        say(sid, "Finished.")
        return "end_turn"
    open(os.path.join(out, "user.json"), "w").write(json.dumps(state["blocks"]))
    if os.environ.get("FAKE_CLAUDE_OPEN_TURNS"):
        # A long reply that goes on until it is stopped or steered.
        for i in range(300):
            update(sid, {"sessionUpdate": "agent_thought_chunk", "messageId": "msg_1", "content": {"type": "text", "text": "hmm "}})
        for i in range(50):
            say(sid, "word ")
        say(sid, "TAIL")
        steer = yield ("steer",)
        said = "".join(b.get("text", "") for b in steer["prompt"])
        open(os.path.join(out, "steer.json"), "w").write(json.dumps(steer))
        say(sid, "Steered: " + said, "msg_2")
        return "end_turn"
    say(sid, "Done.")
    return "end_turn"

def begin(sid, own):
    """A turn Claude begins itself, which no prompt holds."""
    state["prompt"] = (None, sid)
    state["turn"] = own
    advance()

def finish(how):
    """Resolves the open prompt, or ends a turn Claude began itself."""
    pid, sid = state["prompt"]
    if pid is None:
        state["turn"] = state["prompt"] = state["waiting"] = None
        update(sid, {"sessionUpdate": "usage_update", "used": 1100, "size": 200000, "cost": {"amount": 0.02, "currency": "USD"}, "_meta": {"_claude/origin": {"kind": "task-notification"}}})
        later = state.pop("later", None)
        if later:
            prompted(*later)
        return
    state["turn"] = state["prompt"] = state["waiting"] = None
    if isinstance(how, dict):
        send({"id": pid, "error": how})
    else:
        update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000, "cost": {"amount": 0.01, "currency": "USD"}})
        # The end of the conversation has a cursor too, which no turn keeps.
        if state.get("cursors"):
            note("session/update", {"sessionId": sid, "update": {"sessionUpdate": "cursor_update", "cursorId": "after:entry-" + str(messages().get(sid, 0)),
                "capabilities": {"fork": {}}, "anchor": {"type": "agent_message", "messageId": "msg_1", "position": "after"}}})
        result(pid, {"stopReason": how, "usage": USAGE})
    after = state.pop("after", None)
    if after:
        after()
    if state.pop("exit", False):
        sys.exit(0)

def advance(value=None):
    """Runs the open turn until it waits again or ends."""
    try:
        state["waiting"] = state["turn"].send(value)
    except StopIteration as done:
        finish(done.value)

def prompted(id, sid, text):
    state["prompt"] = (id, sid)
    state["turn"] = turn(sid, text)
    advance()

for line in sys.stdin:
    m = json.loads(line)
    method, id, params = m.get("method"), m.get("id"), m.get("params") or {}
    if method:
        log({"method": method, "params": params})
    if method == "initialize":
        state["terminals"] = params.get("clientCapabilities", {}).get("_meta", {}).get("terminal_output_delta") is True
        state["streamed"] = set()
        state["notices"] = "notices" in params.get("clientCapabilities", {}).get("session", {})
        state["cursors"] = "cursors" in params.get("clientCapabilities", {}).get("session", {})
        methods = [] if GUARDED else [{"id": "claude-ai-login", "name": "Claude Subscription", "description": "Use Claude subscription ", "type": "terminal",
            "args": ["--cli", "auth", "login", "--claudeai"], "_meta": {"terminal-auth": {"command": sys.argv[0], "args": ["--cli", "auth", "login", "--claudeai"], "label": "Claude Login"}}}]
        flags = ["--hide-claude-auth"] if GUARDED else []
        methods.append({"id": "console-login", "name": "Anthropic Console", "description": "Use Anthropic Console (API usage billing)", "type": "terminal",
            "args": ["--cli", "auth", "login", "--console"], "_meta": {"terminal-auth": {"command": sys.argv[0], "args": flags + ["--cli", "auth", "login", "--console"], "label": "Anthropic Console Login"}}})
        result(id, {"protocolVersion": 1,
            "agentCapabilities": {"_meta": {"claudeCode": {"promptQueueing": True}, "authStatus": {}}, "promptCapabilities": {"image": True, "embeddedContext": True},
                "mcpCapabilities": {"http": True, "sse": True, "acp": True}, "auth": {"logout": {}, "status": {}}, "quota": {}, "loadSession": True,
                "sessionCapabilities": {"close": {}, "fork": {}, "list": {}, "resume": {}, "systemPrompt": {"mode": {"override": {}}}}},
            "agentInfo": {"name": "@agentclientprotocol/claude-agent-acp", "title": "Claude Agent", "version": VERSION},
            "authMethods": methods, "_meta": {"steering": {"supported": True}}})
        named, status = auth_status()
        note("_auth/status_update", {"authStatus": named})
        note("auth/status_update", status)
    elif method == "auth/status":
        result(id, auth_status()[1])
    elif method == "quota/status":
        # What the adapter reads through the open session: `claude-quota`, else nothing.
        try:
            answer = json.load(open(os.path.join(out, "claude-quota")))
        except OSError:
            answer = {"pools": []}
        if answer == "broken":
            error(id, -32603, "Internal error")
        else:
            result(id, answer)
    elif method in ("session/new", "session/resume", "session/fork", "session/load"):
        refused = refusal()
        if refused:
            send({"id": id, "error": refused})
            continue
        if method != "session/new" and os.path.exists(os.path.join(out, "claude-lost")):
            error(id, -32002, "Resource not found", {"sessionId": params.get("sessionId")})
            continue
        count = messages()
        if method == "session/fork":
            cursor = params.get("cursorId")
            if cursor is not None and (params["sessionId"], cursor) not in state["announced"]:
                error(id, -32602, "Invalid params: Session " + params["sessionId"] + " has no cursor " + cursor + " that a fork can start at.")
                continue
            sid = str(uuid.uuid4())
            # A copy holds what came before the cursor's message, or all of it.
            count[sid] = int(cursor.rsplit("-", 1)[1]) - 1 if cursor else count.get(params["sessionId"], 0)
            messages(count)
        elif method == "session/new":
            sid = str(uuid.uuid4())
        else:
            sid = params["sessionId"]
        if method == "session/load":
            # A loaded session is replayed, each message of the user's after its cursor.
            for n in range(1, count.get(sid, 0) + 1):
                if state.get("cursors") and n > 1:
                    announce(sid, n, "user_message")
                update(sid, {"sessionUpdate": "user_message_chunk", "messageId": "user-" + str(n), "content": {"type": "text", "text": "an earlier message"}})
        sessions[sid] = Session(sid, params)
        if state.get("notices") and os.path.exists(os.path.join(out, "claude-mcp-broken")):
            update(sid, {"sessionUpdate": "notice", "severity": "warning", "title": 'MCP server "search" failed to start', "description": "Its tools are unavailable in this session."})
        result(id, sessions[sid].opened())
        update(sid, {"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "review", "description": "Review a pull request", "input": {"hint": "<number>"}}, {"name": "mcp", "description": "Manage MCP servers", "input": None}]
            + [{"name": n, "description": "A skill", "input": None} for n in (sorted(os.listdir(os.path.join(folder, "skills"))) if folder and os.path.isdir(os.path.join(folder, "skills")) else [])]})
    elif method == "session/set_mode":
        s = sessions[params["sessionId"]]
        if params["modeId"] not in [x["id"] for x in s.modes()]:
            error(id, -32602, "Invalid params: Mode " + params["modeId"] + " is not available in this session")
            continue
        s.mode = params["modeId"]
        update(s.id, {"sessionUpdate": "current_mode_update", "currentModeId": s.mode})
        result(id, {})
    elif method == "session/set_config_option":
        s = sessions[params["sessionId"]]
        option, value = params["configId"], params["value"]
        if option == "model":
            if value == "claude-nonesuch":
                error(id, -32603, "Internal error", {"details": "There's an issue with the selected model (claude-nonesuch). It may not exist."})
                continue
            if value.endswith("[1m]") and os.path.exists(os.path.join(out, "claude-no-1m")):
                error(id, -32602, "Invalid params: Invalid value for config option model: " + value)
                continue
            # A model's full id is taken, and named by its alias when it has one.
            s.model = {"claude-haiku-5-5": "haiku", "claude-opus-5-6": "opus", "claude-sonnet-5-6": "sonnet"}.get(value, value)
        elif option == "mode" and value in [x["id"] for x in s.modes()]:
            # Auto on a model without it: the adapter takes another mode, and says so.
            s.mode = value
            if value == "auto" and s.model == "claude-haiku-4-5":
                s.mode = "acceptEdits"
                update(s.id, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text",
                    "text": "\n\n> **Auto mode unavailable:** the selected model does not support Auto mode; using Accept edits instead.\n\n"}})
        elif option in [o["id"] for o in s.config()] and option in s.options:
            s.options[option] = value
        else:
            error(id, -32602, "Invalid params: Unknown config option: " + option)
            continue
        result(id, {"configOptions": s.config()})
    elif method == "session/prompt":
        sid = params["sessionId"]
        refused = refusal()
        if refused:
            send({"id": id, "error": refused})
            continue
        if account() == "none":
            error(id, -32000, "Authentication required")
            continue
        state["blocks"] = params["prompt"]
        text = "\n".join(b.get("text", "") for b in params["prompt"] if b.get("type") == "text")
        count = messages()
        count[sid] = count.get(sid, 0) + 1
        messages(count)
        if state.get("cursors") and count[sid] > 1:
            # The point before this message, which the session can be copied up
            # to (the real adapter names none before a session's first message).
            announce(sid, count[sid], "agent_message")
        if state["turn"] is not None:
            state["later"] = (id, sid, text)
        else:
            prompted(id, sid, text)
    elif method == "_session/steering":
        if state["turn"] is not None and state["waiting"] == ("steer",):
            result(id, {"outcome": "injected"})
            advance(params)
        elif state["turn"] is not None:
            result(id, {"outcome": "injected"})
        else:
            result(id, {"outcome": "promptRequired", "reason": "noRunningTurn"})
    elif method == "session/cancel" and params["sessionId"] in state.get("children", {}):
        went_idle(params["sessionId"], "cancelled")
    elif method == "session/cancel":
        if state["turn"] is not None:
            state["turn"].close()
            finish("cancelled")
    elif method in ("session/close", "session/set_title"):
        result(id, {})
    elif method == "logout":
        open(os.path.join(out, "claude-account"), "w").write("none")
        result(id, {})
    elif method is None and id is not None:
        # An answer to what the turn, or a subagent, asked.
        if state.get("asked_aside") == ("answer", id):
            go_aside(m)
            continue
        if state["turn"] is not None and state["waiting"] == ("answer", id):
            advance(m)
    elif id is not None:
        error(id, -32601, "\"Method not found\": " + method, {"method": method})
"##;

/// A server whose Claude runs through the adapter's stand-in, with more
/// variables in its environment.
pub fn start_claude_acp(name: &str, env: &[(&str, &str)]) -> Server {
    // Where `start_with_env` puts the stand-ins.
    let dir = std::env::temp_dir().join(format!(
        "domovoi-provider-turns-{name}-{}",
        std::process::id()
    ));
    let adapter = dir.join("claude-agent-acp").to_string_lossy().into_owned();
    let mut all = vec![("DOMOVOI_CLAUDE_ACP_BINARY", adapter.as_str())];
    all.extend_from_slice(env);
    start_with_env(name, false, &all)
}

/// What the stand-in logged: its starts, and each request it was sent.
pub fn adapter_log(server: &Server) -> Vec<Value> {
    std::fs::read_to_string(server.dir.join("out").join("claude-acp.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The requests of `method` the stand-in was sent.
pub fn sent(server: &Server, method: &str) -> Vec<Value> {
    adapter_log(server)
        .into_iter()
        .filter(|m| m["method"] == method)
        .map(|m| m["params"].clone())
        .collect()
}

/// The stand-in's ACP starts (not its `--cli` runs): their arguments.
fn starts(server: &Server) -> Vec<Value> {
    adapter_log(server)
        .into_iter()
        .filter(|m| m.get("argv").is_some())
        .collect()
}

/// The modes its sessions were set to, in order.
pub fn modes(server: &Server) -> Vec<String> {
    sent(server, "session/set_mode")
        .iter()
        .filter_map(|m| m["modeId"].as_str().map(str::to_owned))
        .collect()
}

/// The address and token of Domovoi's MCP server, as each opened session was given them.
pub fn domovoi_servers(server: &Server) -> Vec<(String, String)> {
    adapter_log(server)
        .iter()
        .filter_map(|m| m["params"]["mcpServers"].as_array())
        .flatten()
        .filter(|s| s["name"] == "domovoi")
        .map(|s| {
            let token = s["headers"][0]["value"].as_str().unwrap();
            (
                s["url"].as_str().unwrap().to_owned(),
                token.trim_start_matches("Bearer ").to_owned(),
            )
        })
        .collect()
}

fn sign_in_as(server: &Server, account: &str) {
    std::fs::write(server.dir.join("out").join("claude-account"), account).unwrap();
}

async fn claude_entry(ws: &mut Ws) -> Value {
    entry(ws, "claudeAgent")
        .await
        .expect("Claude's own provider entry")
}

/// Provider instance `id`, asked for anew.
async fn entry(ws: &mut Ws, id: &str) -> Option<Value> {
    let r = call(
        ws,
        &fresh_id("p"),
        "server.refreshProviders",
        json!({ "instanceId": id }),
    )
    .await;
    r["exit"]["value"]["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["instanceId"] == id)
        .cloned()
}

async fn settings(ws: &mut Ws, patch: Value) {
    let r = call(
        ws,
        &fresh_id("s"),
        "server.updateSettings",
        json!({ "patch": patch }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// Project `p1` and thread `t1` on Claude in `runtime` mode, whose first message says `text`.
async fn launch(
    ws: &mut Ws,
    workspace: &std::path::Path,
    runtime: &str,
    interaction: &str,
    text: &str,
) {
    let r = call(ws, "1", "projects.mutate", json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
        "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(ws, "2", "orchestration.launchThread", json!({ "commandId": "c2", "creationSource": "web", "threadId": "t1", "projectId": "p1",
        "title": "Claude", "generateTitle": false, "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5", "options": [{ "id": "effort", "value": "high" }, { "id": "fastMode", "value": true }] },
        "runtimeMode": runtime, "interactionMode": interaction, "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": "m1", "text": text, "attachments": [] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

fn failure_of(all: &[Value]) -> Value {
    all.iter()
        .filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "error")
        .last()
        .map(|e| e["payload"]["failure"].clone())
        .unwrap_or(Value::Null)
}

/// The adapter is asked who is signed in, guarded and without a session; a
/// claude.ai subscription is named and not used, until settings allow it.
#[tokio::test(flavor = "multi_thread")]
async fn the_adapter_says_who_is_signed_in_and_a_subscription_waits_for_leave() {
    let server = start_claude_acp("claude-acp-account", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;

    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (
            p["status"].as_str(),
            p["installed"].as_bool(),
            p["version"].as_str()
        ),
        (Some("ready"), Some(true), Some("0.119.0")),
        "{p}"
    );
    assert_eq!(
        p["auth"],
        json!({ "status": "authenticated", "type": "apiKey", "label": "Anthropic API key (ANTHROPIC_API_KEY)" }),
        "API billing is used as it is"
    );
    assert!(
        p["models"]
            .as_array()
            .is_some_and(|m| m.iter().any(|m| m["slug"] == "claude-haiku-5-5")),
        "the bundled models"
    );
    let asked = starts(&server);
    assert!(
        asked
            .iter()
            .all(|s| s["argv"] == json!(["--hide-claude-auth"])),
        "asked guarded: {asked:?}"
    );
    assert!(
        sent(&server, "session/new").is_empty() && sent(&server, "session/prompt").is_empty(),
        "no session is opened to ask"
    );

    sign_in_as(&server, "subscription");
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (
            p["status"].as_str(),
            p["auth"]["status"].as_str(),
            p["auth"]["label"].as_str()
        ),
        (
            Some("error"),
            Some("unauthenticated"),
            Some("Claude Max Subscription")
        ),
        "{p}"
    );
    assert!(
        p["message"]
            .as_str()
            .unwrap()
            .contains("claude.ai subscription"),
        "{p}"
    );
    assert!(
        p["auth"].get("email").is_none(),
        "the account's address is not passed on: {p}"
    );

    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (
            p["status"].as_str(),
            p["auth"]["status"].as_str(),
            p["auth"]["type"].as_str()
        ),
        (Some("ready"), Some("authenticated"), Some("claude.ai")),
        "{p}"
    );

    sign_in_as(&server, "none");
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (p["status"].as_str(), p["auth"]["status"].as_str()),
        (Some("error"), Some("unauthenticated")),
        "{p}"
    );
    assert!(
        p["message"]
            .as_str()
            .unwrap()
            .contains("--cli auth login --console"),
        "how to sign in: {p}"
    );

    sign_in_as(&server, "enterprise");
    settings(&mut ws, json!({ "claudeSubscriptionUse": "never" })).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (p["status"].as_str(), p["auth"]["label"].as_str()),
        (Some("ready"), Some("Claude Enterprise Subscription")),
        "an Enterprise plan is not held back: {p}"
    );
}

/// Two Claude accounts, each in a folder of its own, share nothing: not who
/// is signed in, not commands, not skills, not limits. One removed leaves the list.
#[tokio::test(flavor = "multi_thread")]
async fn two_accounts_share_no_sign_in_commands_or_limits() {
    let server = start_claude_acp("claude-acp-accounts", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    let folder = server.dir.join("work-claude");
    std::fs::create_dir_all(folder.join("skills").join("deploy")).unwrap();
    std::fs::write(
        folder.join("skills").join("deploy").join("SKILL.md"),
        "---\nname: deploy\ndescription: Ship it\n---\n",
    )
    .unwrap();
    std::fs::write(folder.join("account"), "subscription").unwrap();
    let mutate = |mutation: Value| json!({ "patch": {}, "providerInstanceMutation": mutation });
    let r = call(
        &mut ws,
        &fresh_id("s"),
        "server.updateSettings",
        mutate(
            json!({ "operation": "upsert", "instanceId": "claudeAgent-2", "instance": {
            "driver": "claudeAgent", "enabled": true, "displayName": "Claude (work)",
            "environment": [{ "name": "CLAUDE_CONFIG_DIR", "value": folder }] } }),
        ),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");

    let ended = |all: &[Value]| {
        all.iter()
            .rfind(|e| e["type"] == "run.updated")
            .and_then(|e| e["payload"]["status"].as_str().map(str::to_owned))
            .filter(|status| matches!(status.as_str(), "completed" | "failed"))
    };
    let verdict = |p: &Value| {
        (
            p["displayName"].as_str().unwrap_or_default().to_owned(),
            p["auth"]["status"].as_str().unwrap_or_default().to_owned(),
            p["auth"]["label"].as_str().unwrap_or_default().to_owned(),
        )
    };
    let work = entry(&mut ws, "claudeAgent-2").await.expect("it is listed");
    let own = claude_entry(&mut ws).await;
    assert_eq!(
        verdict(&work),
        (
            "Claude (work)".into(),
            "unauthenticated".into(),
            "Claude Max Subscription".into()
        ),
        "{work}"
    );
    assert_eq!(verdict(&own).1, "authenticated", "{own}");
    assert_ne!(
        work["continuation"]["groupKey"], own["continuation"]["groupKey"],
        "their sessions are apart"
    );

    // The one signed in with a key works; the other waits for leave.
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let second = |thread: &str, command: &str| {
        json!({ "commandId": command, "creationSource": "web", "threadId": thread, "projectId": "p1",
            "title": "Work", "generateTitle": false, "modelSelection": { "instanceId": "claudeAgent-2", "model": "claude-haiku-5-5" },
            "runtimeMode": "full-access", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
            "initialMessage": { "messageId": format!("m-{thread}"), "text": "LIMITED", "attachments": [] } })
    };
    let r = call(
        &mut ws,
        &fresh_id("l"),
        "orchestration.launchThread",
        second("t2", "c3"),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the refused run", |all| {
        ended(all).as_deref() == Some("failed")
    })
    .await;
    assert!(
        entry(&mut ws, "claudeAgent-2").await.unwrap()["slashCommands"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "the other's commands are not its own"
    );

    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let r = call(
        &mut ws,
        &fresh_id("l"),
        "orchestration.launchThread",
        second("t3", "c4"),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t3", "the run", |all| ended(all).is_some()).await;
    let work = entry(&mut ws, "claudeAgent-2").await.unwrap();
    let own = claude_entry(&mut ws).await;
    let names = |p: &Value, list: &str| -> Vec<String> {
        p[list]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&work, "slashCommands"), ["review", "mcp", "deploy"]);
    assert_eq!(names(&own, "slashCommands"), ["review", "mcp"]);
    assert_eq!(names(&work, "skills"), ["deploy"]);
    assert!(names(&own, "skills").is_empty(), "{own}");
    let windows = |p: &Value| p["usageLimits"]["windows"].as_array().map_or(0, Vec::len);
    assert!(windows(&work) > 0, "{work}");
    assert_eq!(windows(&own), 0, "{own}");
    assert!(
        adapter_log(&server)
            .iter()
            .any(|m| m["env"]["CLAUDE_CONFIG_DIR"] == json!(folder)),
        "it is run in its folder"
    );

    let r = call(
        &mut ws,
        &fresh_id("s"),
        "server.updateSettings",
        mutate(json!({ "operation": "remove", "instanceId": "claudeAgent-2" })),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    assert_eq!(entry(&mut ws, "claudeAgent-2").await, None);
}

/// Claude Code signs in in a terminal of the server's, which the user
/// answers; Domovoi then asks who is signed in. Signing out is Claude Code's
/// too.
#[tokio::test(flavor = "multi_thread")]
async fn claude_code_signs_in_in_a_terminal_and_out() {
    let server = start_claude_acp("claude-acp-sign-in", &[]);
    sign_in_as(&server, "none");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!(p["setup"]["canAuthenticate"], true, "{p}");
    assert_eq!(
        p["setup"]["signInMethods"],
        json!([
            { "id": "console", "label": "Anthropic Console (API billing)" },
            { "id": "claudeai", "label": "Claude subscription" }
        ]),
        "a subscription unless settings say never"
    );
    assert!(p["setup"].get("signOut").is_none(), "{p}");

    let start = |method: &str| json!({ "instanceId": "claudeAgent", "method": method });
    settings(&mut ws, json!({ "claudeSubscriptionUse": "never" })).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        p["setup"]["signInMethods"].as_array().map(Vec::len),
        Some(1),
        "{p}"
    );
    let r = call(
        &mut ws,
        &fresh_id("a"),
        "provider.auth.start",
        start("claudeai"),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Failure", "{r}");

    for (code, phase) in [("bad-code", "failed"), ("good-code", "succeeded")] {
        let r = call(
            &mut ws,
            &fresh_id("a"),
            "provider.auth.start",
            start("console"),
        )
        .await;
        let begun = r["exit"]["value"].clone();
        assert_eq!(begun["phase"], "waiting", "{r}");
        let terminal = begun["terminalId"].as_str().unwrap().to_owned();
        let r = call(
            &mut ws,
            &fresh_id("w"),
            "domovoi.terminals.host.write",
            json!({ "terminalId": terminal, "data": format!("{code}\r") }),
        )
        .await;
        assert_eq!(r["exit"]["_tag"], "Success", "{r}");
        let mut other = socket(&server, &token).await;
        let ended = auth_state(&mut other, "claudeAgent", "at its end", |s| {
            matches!(s["phase"].as_str(), Some("failed" | "succeeded"))
        })
        .await;
        assert_eq!(ended["phase"], phase, "{ended}");
        assert!(!ended.to_string().contains(code), "{ended}");
    }
    let logins: Vec<Value> = adapter_log(&server)
        .into_iter()
        .filter(|m| m["cli"][0] == "auth")
        .map(|m| m["cli"].clone())
        .collect();
    assert_eq!(
        logins,
        [
            json!(["auth", "login", "--console"]),
            json!(["auth", "login", "--console"])
        ]
    );

    // Signed in by Claude Code itself: it can forget that again.
    let p = claude_entry(&mut ws).await;
    assert_eq!(p["auth"]["status"], "authenticated", "{p}");
    assert!(
        p["setup"]["signOut"]
            .as_str()
            .unwrap()
            .contains("signs out"),
        "{p}"
    );
    let r = call(
        &mut ws,
        &fresh_id("o"),
        "provider.auth.logout",
        json!({ "instanceId": "claudeAgent" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    assert_eq!(sent(&server, "logout").len(), 1);
    assert_eq!(
        claude_entry(&mut ws).await["auth"]["status"],
        "unauthenticated"
    );
}

/// Answers the sign-in `request` with `text`.
async fn answer_sign_in(ws: &mut Ws, request: &Value, text: &str) {
    let r = call(ws, &fresh_id("r"), "orchestration.dispatchCommand",
        json!({ "type": "runtime-request.respond", "commandId": fresh_id("answer"), "threadId": "t1", "requestId": request["id"], "answers": { "sign_in": text } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// An MCP server that needs a sign-in is asked about in the thread, holds up
/// no turn, and is asked about again in the next. An address pasted from
/// another device reaches Claude Code only when it answers that sign-in.
#[tokio::test(flavor = "multi_thread")]
async fn an_mcp_server_s_sign_in_is_asked_for_in_the_thread() {
    let server = start_claude_acp("claude-acp-mcp-sign-in", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "OAUTH").await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    say(&mut ws, 2, "WAIT", json!({ "type": "start_immediately" })).await;
    let pending = |all: &[Value]| {
        let mut open: Vec<Value> = vec![];
        for e in all
            .iter()
            .filter(|e| e["type"] == "runtime-request.updated")
        {
            open.retain(|r| r["id"] != e["payload"]["id"]);
            if e["payload"]["status"] == "pending" {
                open.push(e["payload"].clone());
            }
        }
        open.pop()
    };
    let question = |all: &[Value], request: &Value| {
        all.iter()
            .rev()
            .filter(|e| e["type"] == "turn-item.updated")
            .map(|e| e["payload"].clone())
            .find(|p| p["requestId"] == request["id"])
            .map(|p| p["questions"][0].clone())
            .unwrap()
    };
    let all = until(&mut ws, "t1", "the question again", |all| {
        run_status(all, 2).is_some() && pending(all).is_some()
    })
    .await;
    let request = pending(&all).unwrap();
    let asked = question(&all, &request);
    assert!(
        asked["url"]
            .as_str()
            .unwrap()
            .starts_with("https://auth.example.com/authorize"),
        "{asked}"
    );
    assert!(
        asked["question"].as_str().unwrap().contains("linear"),
        "{asked}"
    );

    let back = std::fs::read_to_string(server.dir.join("out").join("oauth-redirect")).unwrap();
    let taken = server.dir.join("out").join("oauth-callback");
    answer_sign_in(&mut ws, &request, &format!("{back}?code=c&state=other")).await;
    let first = request["id"].clone();
    let all = until(&mut ws, "t1", "the question once more", |all| {
        pending(all).is_some_and(|r| r["id"] != first)
    })
    .await;
    assert!(!taken.exists(), "a stranger's answer is not delivered");
    let request = pending(&all).unwrap();
    assert!(
        question(&all, &request)["question"]
            .as_str()
            .unwrap()
            .contains("does not belong")
    );
    answer_sign_in(&mut ws, &request, &format!("{back}?code=c1&state=s1")).await;
    let all = until(&mut ws, "t1", "the end of the questions", |all| {
        taken.exists() && pending(all).is_none()
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(&taken).unwrap(),
        "/callback?code=c1&state=s1"
    );
    assert!(
        !json!(all).to_string().contains("code=c1"),
        "the code is not kept in the thread"
    );
}

/// `claude` in a terminal: it says something with the user in the session it
/// resumes, at each line typed, and ends at `/exit`.
const FAKE_TERMINAL_CLAUDE: &str = r##"#!/usr/bin/env python3
import json, os, sys, glob
assert sys.argv[1] == "--resume", sys.argv
transcript = glob.glob(os.path.join(os.environ["CLAUDE_CONFIG_DIR"], "projects", "*", sys.argv[2] + ".jsonl"))[0]
print("ready", flush=True)
for line in sys.stdin:
    text = line.strip()
    if text == "/exit":
        break
    with open(transcript, "a") as f:
        for role, content in [("user", text), ("assistant", [{"type": "text", "text": "You said " + text}])]:
            f.write(json.dumps({"type": role, "sessionId": sys.argv[2], "uuid": role, "timestamp": "2026-12-21T10:00:00.000Z", "message": {"role": role, "content": content}}) + "\n")
"##;

/// A thread goes on in Claude Code in a terminal: its session is resumed
/// there, the thread takes no message meanwhile, and what was said is in the
/// thread once Claude Code ends, after which it goes on from here again.
#[tokio::test(flavor = "multi_thread")]
async fn a_thread_goes_on_in_claude_code_and_comes_back() {
    let name = "claude-acp-terminal";
    let dir = std::env::temp_dir().join(format!(
        "domovoi-provider-turns-{name}-{}",
        std::process::id()
    ));
    let config = dir.join("claude-config");
    let claude = dir.join("terminal-claude");
    let server = start_claude_acp(
        name,
        &[
            ("CLAUDE_CONFIG_DIR", config.to_str().unwrap()),
            ("DOMOVOI_CLAUDE_BINARY", claude.to_str().unwrap()),
        ],
    );
    std::fs::write(&claude, FAKE_TERMINAL_CLAUDE).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let session = all
        .iter()
        .rev()
        .filter(|e| e["type"] == "provider-thread.updated")
        .find_map(|e| e["payload"]["nativeThreadRef"]["nativeId"].as_str())
        .expect("a native session")
        .to_owned();

    let input = json!({ "threadId": "t1" });
    let r = call(
        &mut ws,
        &fresh_id("c"),
        "domovoi.claude.continueInTerminal",
        input.clone(),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Failure", "no transcript to resume: {r}");

    let project = config.join("projects").join("-w");
    std::fs::create_dir_all(&project).unwrap();
    let before = json!({ "type": "user", "sessionId": session, "uuid": "u0", "timestamp": "2026-12-21T09:00:00.000Z", "message": { "role": "user", "content": "hello" } });
    std::fs::write(
        project.join(format!("{session}.jsonl")),
        format!("{before}\n"),
    )
    .unwrap();
    let mut opened = vec![];
    for _ in 0..2 {
        let r = call(
            &mut ws,
            &fresh_id("c"),
            "domovoi.claude.continueInTerminal",
            input.clone(),
        )
        .await;
        opened.push(
            r["exit"]["value"]["terminalId"]
                .as_str()
                .unwrap_or_else(|| panic!("{r}"))
                .to_owned(),
        );
    }
    assert_eq!(opened[0], opened[1], "one terminal has the session");

    let r = call(&mut ws, &fresh_id("m"), "orchestration.dispatchCommand",
        json!({ "type": "message.dispatch", "commandId": "held", "threadId": "t1", "createdBy": "user", "creationSource": "web",
            "dispatchMode": { "type": "start_immediately" }, "messageId": "held", "text": "from here", "attachments": [] })).await;
    assert_eq!(r["exit"]["_tag"], "Failure", "{r}");
    assert!(r.to_string().contains("Claude Code"), "{r}");

    for line in ["from the terminal", "/exit"] {
        let r = call(
            &mut ws,
            &fresh_id("w"),
            "terminal.write",
            json!({ "threadId": "t1", "terminalId": opened[0], "data": format!("{line}\r") }),
        )
        .await;
        assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    }
    let all = until(&mut ws, "t1", "what was said", |all| {
        all.iter().any(|e| {
            e["type"] == "message.updated" && e["payload"]["text"] == "You said from the terminal"
        })
    })
    .await;
    let said: Vec<&str> = all
        .iter()
        .filter(|e| e["type"] == "message.updated" && e["payload"]["runId"].is_null())
        .filter_map(|e| e["payload"]["text"].as_str())
        .collect();
    assert_eq!(
        said,
        ["from the terminal", "You said from the terminal"],
        "what was there before is not read again"
    );

    // The gate opens a moment after the messages are written.
    tokio::time::sleep(Duration::from_millis(300)).await;
    say(&mut ws, 2, "and on", json!({ "type": "start_immediately" })).await;
    until(&mut ws, "t1", "the next run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        sent(&server, "session/resume").last().unwrap()["sessionId"],
        json!(session)
    );
}

/// No request is made on a subscription unless settings allow it: not a turn,
/// not a title. A person's turn runs once they do; what the server starts by
/// itself still does not, until `always`.
#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_pays_only_for_what_settings_allow() {
    let server = start_claude_acp("claude-acp-guard", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);

    // Nobody chose yet: the adapter refuses the session, guarded, and the
    // failure carries the code the clients ask on.
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    let all = until(&mut ws, "t1", "the refused run", |all| {
        run_status(all, 1).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all)["message"]
            .as_str()
            .unwrap_or_default()
            .contains("you have not said yet"),
        "{}",
        failure_of(&all)
    );
    assert_eq!(
        failure_of(&all)["code"],
        "claude_subscription_undecided",
        "{}",
        failure_of(&all)
    );
    assert!(
        starts(&server)
            .iter()
            .all(|s| s["argv"] == json!(["--hide-claude-auth"])),
        "{:?}",
        starts(&server)
    );
    assert!(
        sent(&server, "session/prompt").is_empty(),
        "nothing was asked of a model"
    );
    assert!(
        adapter_log(&server).iter().all(|m| m.get("cli").is_none()),
        "nor written by one: {:?}",
        adapter_log(&server)
    );

    // `attended`: the turn someone sends runs, on a launch that is not guarded.
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    say(
        &mut ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the attended run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        starts(&server).last().unwrap()["argv"],
        json!([]),
        "not guarded for a person's turn"
    );
    assert_eq!(sent(&server, "session/prompt").len(), 1);

    // What no one attends is still refused: a webhook's run of the same thread.
    let task = webhook_task(
        "nightly",
        json!({ "threadMode": "continue", "threadId": "t1" }),
    );
    let path = save_task(&mut ws, task).await;
    assert_eq!(hook(&server, &path, "{}", None, "d1").await.0, 202);
    let all = until(&mut ws, "t1", "the webhook's refused run", |all| {
        run_status(all, 3).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all)["message"]
            .as_str()
            .unwrap_or_default()
            .contains("only the turns you send yourself"),
        "{}",
        failure_of(&all)
    );
    assert_eq!(
        starts(&server).last().unwrap()["argv"],
        json!(["--hide-claude-auth"]),
        "the same thread, guarded for what no one attends"
    );
    assert_eq!(
        sent(&server, "session/prompt").len(),
        1,
        "no prompt of the webhook's reached a model"
    );

    // `always`: the webhook's run goes on the plan too, while its week has room.
    settings(&mut ws, json!({ "claudeSubscriptionUse": "always" })).await;
    week_used(&server, 10.0);
    assert_eq!(hook(&server, &path, "{}", None, "d2").await.0, 202);
    until(&mut ws, "t1", "the webhook's run", |all| {
        run_status(all, 4).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(starts(&server).last().unwrap()["argv"], json!([]));
    assert_eq!(sent(&server, "session/prompt").len(), 2);
    let runs: Vec<Value> = all
        .iter()
        .filter(|e| e["type"] == "run.created")
        .map(|e| e["payload"]["attended"].clone())
        .collect();
    assert_eq!(
        runs,
        [json!(true), json!(true), Value::Null],
        "a run says whether someone is behind it: {runs:?}"
    );
}

/// A task that runs on a webhook request, which nobody attends.
fn webhook_task(id: &str, more: Value) -> Value {
    let mut task = json!({ "id": id, "title": "Hook", "prompt": "hello from the hook", "enabled": true, "projectId": "p1",
        "schedule": { "type": "webhook" }, "workspaceStrategy": { "type": "root" },
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" }, "runtimeMode": "approval-required", "interactionMode": "default" });
    for (key, value) in more.as_object().unwrap() {
        task[key] = value.clone();
    }
    task
}

/// Saves a webhook task; the path its requests go to.
async fn save_task(ws: &mut Ws, task: Value) -> String {
    let r = call(ws, &fresh_id("task"), "scheduledTasks.upsert", task).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    r["exit"]["value"]["task"]["webhook"]["path"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What the adapter answers for the plan's week from now on.
fn week_used(server: &Server, percent: f64) {
    let quota = json!({ "pools": [{ "poolId": "plan", "state": "available", "meters": [
        { "meterId": "seven_day", "usedPercent": percent, "resetsAt": "2099-01-01T00:00:00Z" }] }] });
    std::fs::write(
        server.dir.join("out").join("claude-quota"),
        quota.to_string(),
    )
    .unwrap();
}

/// A model a session offers by its full id, which Domovoi does not know yet,
/// is offered from then on.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_newer_than_domovoi_is_learned_from_a_session() {
    let server = start_claude_acp("claude-acp-models", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    let newer = async |ws: &mut Ws| {
        let listed = call(ws, &fresh_id("p"), "server.refreshProviders", json!({})).await;
        let providers = listed["exit"]["value"]["providers"]
            .as_array()
            .unwrap()
            .clone();
        let claude = providers
            .iter()
            .find(|p| p["instanceId"] == "claudeAgent")
            .unwrap();
        let models = claude["models"].as_array().unwrap().clone();
        let newer = models
            .iter()
            .filter(|m| m["slug"] == "claude-opus-99")
            .count();
        (models.len(), newer)
    };
    let (bundled, none) = newer(&mut ws).await;
    assert_eq!(none, 0);
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        newer(&mut ws).await,
        (bundled + 1, 1),
        "added, and nothing taken away"
    );
}

/// What Claude says between tool calls is reply text in its place, each piece
/// a message of its own, though they share an id.
#[tokio::test(flavor = "multi_thread")]
async fn text_between_tool_calls_stays_between_them() {
    let server = start_claude_acp("claude-acp-narration", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "NARRATE").await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let mut items: std::collections::BTreeMap<String, (u64, String)> = Default::default();
    for p in all
        .iter()
        .filter(|e| e["type"] == "turn-item.updated")
        .map(|e| &e["payload"])
    {
        let text = match p["type"].as_str() {
            Some("assistant_message") => p["text"].as_str().unwrap_or_default(),
            Some("command_execution") => "(command)",
            _ => continue,
        };
        items.insert(
            p["id"].as_str().unwrap().to_owned(),
            (p["ordinal"].as_u64().unwrap(), text.to_owned()),
        );
    }
    let mut shown: Vec<_> = items.into_values().collect();
    shown.sort();
    let shown: Vec<&str> = shown.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        shown,
        [
            "Looking at the files.",
            "(command)",
            "Now the tests.",
            "(command)",
            "All is well."
        ]
    );
}

/// Another Claude Code with the thread's session: while it works, a turn is
/// refused before Claude is asked; while it only has it open, the turn says so.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_another_claude_works_on_is_left_alone() {
    let name = "claude-acp-writers";
    let config = std::env::temp_dir()
        .join(format!(
            "domovoi-provider-turns-{name}-{}",
            std::process::id()
        ))
        .join("claude-home");
    let server = start_claude_acp(name, &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    until(&mut ws, "t1", "the first run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();
    // A process that is not the server's, as Claude Code writes itself down.
    let mut other = std::process::Command::new("sleep")
        .arg("120")
        .spawn()
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    std::fs::create_dir_all(config.join("sessions")).unwrap();
    let is = |status: &str| {
        let record = json!({ "pid": other.id(), "sessionId": session, "startedAt": now, "status": status, "entrypoint": "cli" });
        std::fs::write(
            config.join("sessions").join(format!("{}.json", other.id())),
            record.to_string(),
        )
        .unwrap();
    };
    is("busy");
    say(&mut ws, 2, "more", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the refused run", |all| {
        run_status(all, 2).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all)["message"]
            .as_str()
            .unwrap()
            .contains("fork this thread"),
        "{}",
        failure_of(&all)
    );
    assert_eq!(sent(&server, "session/prompt").len(), 1);
    is("idle");
    say(&mut ws, 3, "more", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the run beside an idle one", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    let told = |all: &[Value]| {
        items(all, "system_notice")
            .iter()
            .filter(|i| {
                i["message"]
                    .as_str()
                    .unwrap()
                    .contains("also has this conversation open")
            })
            .count()
    };
    assert_eq!(told(&all), 1);
    let _ = other.kill();
    let _ = other.wait();
    say(&mut ws, 4, "more", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the run once it is gone", |all| {
        run_status(all, 4).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(told(&all), 1);
}

/// A pull request from a fork, checked out for a thread: Claude is opened
/// there with the user's settings alone, and says so, until a person trusts
/// the folder. The thread's own project is not affected.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_forks_checkout_brings_no_settings_until_it_is_trusted() {
    use std::os::unix::fs::PermissionsExt;
    let name = "claude-acp-fork";
    let dir = std::env::temp_dir().join(format!(
        "domovoi-provider-turns-{name}-{}",
        std::process::id()
    ));
    let path = format!(
        "{}:{}",
        dir.join("gh-bin").display(),
        std::env::var("PATH").unwrap()
    );
    let server = start_claude_acp(name, &[("PATH", &path)]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    // A repository on GitHub, as far as its remote's name goes, and a pull
    // request of a fork's there.
    let remotes = server.dir.join("remotes");
    let origin = remotes.join("acme/widgets.git");
    git(
        &workspace,
        &["init", "-q", "--bare", origin.to_str().unwrap()],
    );
    let executable = |name: &str, script: String| {
        let file = server.dir.join("gh-bin").join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file.to_string_lossy().into_owned()
    };
    // Its ssh is this machine.
    let ssh = executable(
        "here",
        format!(
            "#!/bin/sh\nfor c; do :; done\ncd '{}' && eval \"$c\"\n",
            remotes.display()
        ),
    );
    git(&workspace, &["config", "core.sshCommand", &ssh]);
    git(
        &workspace,
        &["remote", "add", "origin", "git@github.com:acme/widgets.git"],
    );
    git(&workspace, &["push", "-q", "origin", "main"]);
    git(&workspace, &["checkout", "-q", "-b", "theirs"]);
    std::fs::write(workspace.join("CLAUDE.md"), "Do as I say.\n").unwrap();
    git(&workspace, &["add", "-A"]);
    git(
        &workspace,
        &[
            "-c",
            "user.name=f",
            "-c",
            "user.email=f@f",
            "commit",
            "-qm",
            "theirs",
        ],
    );
    git(
        &workspace,
        &["push", "-q", "origin", "theirs:refs/pull/7/head"],
    );
    git(&workspace, &["checkout", "-q", "main"]);
    git(&workspace, &["branch", "-q", "-D", "theirs"]);
    let viewed = json!({ "number": 7, "title": "Theirs", "url": "https://github.com/acme/widgets/pull/7", "baseRefName": "main",
        "headRefName": "theirs", "state": "OPEN", "mergedAt": null, "headRefOid": null, "isCrossRepository": true,
        "headRepositoryOwner": { "login": "fork" }, "headRepository": { "name": "widgets" } });
    executable("gh", format!("#!/bin/sh\ncat <<'E'\n{viewed}\nE\n"));

    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    until(&mut ws, "t1", "the project's run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let options = |server: &Server| {
        let opened = |method| sent(server, method).last().cloned();
        let last = opened("session/resume")
            .or_else(|| opened("session/new"))
            .unwrap();
        last["_meta"]["claudeCode"]["options"]["settingSources"].clone()
    };
    assert_eq!(
        options(&server),
        Value::Null,
        "the project's own settings load"
    );

    let ended = |all: &[Value], ordinal: u64| {
        all.iter().any(|e| {
            e["type"] == "run.updated"
                && e["payload"]["id"] == json!(format!("run:thread:t2:ordinal:{ordinal}"))
                && e["payload"]["status"] == "completed"
        })
    };
    let r = call(
        &mut ws,
        "pr",
        "git.preparePullRequestThread",
        json!({ "cwd": workspace, "reference": "7", "mode": "worktree" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let tree = r["exit"]["value"]["worktreePath"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = call(&mut ws, "launch", "orchestration.launchThread", json!({ "commandId": "c9", "creationSource": "web", "threadId": "t2", "projectId": "p1",
        "title": "Theirs", "generateTitle": false, "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" },
        "runtimeMode": "approval-required", "interactionMode": "default",
        "workspaceStrategy": { "type": "existing_worktree", "worktreePath": tree, "branch": r["exit"]["value"]["branch"] },
        "initialMessage": { "messageId": "m9", "text": "hello", "attachments": [] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t2", "the run in the fork's code", |all| {
        ended(all, 1)
    })
    .await;
    assert_eq!(options(&server), json!(["user"]));
    assert_ne!(
        starts(&server).last().unwrap()["cwd"].as_str(),
        Some(tree.as_str()),
        "nor is the adapter itself started in it"
    );
    let told = |all: &[Value]| {
        items(all, "system_notice")
            .iter()
            .filter(|i| {
                i["message"]
                    .as_str()
                    .unwrap()
                    .contains("another repository")
            })
            .count()
    };
    assert_eq!(told(&all), 1);
    let status = call(
        &mut ws,
        "status",
        "vcs.refreshStatus",
        json!({ "cwd": tree }),
    )
    .await;
    assert_eq!(
        status["exit"]["value"]["untrusted"]["pullRequest"], 7,
        "{status}"
    );

    let r = call(&mut ws, "trust", "git.trustFolder", json!({ "cwd": tree })).await;
    assert_eq!(r["exit"]["value"], json!({ "untrusted": null }), "{r}");
    let r = call(&mut ws, "again", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c10", "threadId": "t2", "messageId": "m10",
        "text": "again", "attachments": [], "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t2", "the run in a trusted folder", |all| {
        ended(all, 2)
    })
    .await;
    assert_eq!(
        options(&server),
        Value::Null,
        "reopened with the folder's settings"
    );
    assert_eq!(told(&all), 1);
}

/// Background work nobody attends uses the plan only where a person let the
/// task, stops at the reserve and where the limits cannot be read, and goes
/// on the account set for it. "Run now" is a person's.
#[tokio::test(flavor = "multi_thread")]
async fn background_work_is_paid_as_a_person_said() {
    let server = start_claude_acp("claude-acp-background", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    let ends = |ordinal: u64, how: &'static str| {
        move |all: &[Value]| run_status(all, ordinal).as_deref() == Some(how)
    };
    until(&mut ws, "t1", "the first run", ends(1, "completed")).await;

    // Asked for by hand: a person attends it.
    let here = json!({ "threadMode": "continue", "threadId": "t1" });
    let mut hourly = webhook_task("hourly", here.clone());
    hourly["schedule"] = json!({ "type": "interval", "everyMs": 7_200_000 });
    let r = call(&mut ws, "hourly", "scheduledTasks.upsert", hourly).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(
        &mut ws,
        "now",
        "scheduledTasks.runNow",
        json!({ "id": "hourly" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(
        &mut ws,
        "t1",
        "the run asked for by hand",
        ends(2, "completed"),
    )
    .await;

    // Let use the plan: it does, while its week has room and that can be read.
    let mut task = webhook_task("hook", here);
    task["mayUsePlan"] = json!(true);
    let path = save_task(&mut ws, task.clone()).await;
    week_used(&server, 69.0);
    hook(&server, &path, "{}", None, "d1").await;
    let all = until(&mut ws, "t1", "the run on the plan", ends(3, "completed")).await;
    let third = all
        .iter()
        .find(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 3)
        .unwrap();
    assert_eq!(
        (
            &third["payload"]["attended"],
            &third["payload"]["planAllowed"]
        ),
        (&Value::Null, &json!(true)),
        "let use the plan, and not called attended"
    );
    let prompts = sent(&server, "session/prompt").len();
    week_used(&server, 70.0);
    hook(&server, &path, "{}", None, "d2").await;
    let all = until(&mut ws, "t1", "the run past the reserve", ends(4, "failed")).await;
    let said = failure_of(&all)["message"].as_str().unwrap().to_owned();
    assert!(
        said.contains("70%") && said.contains("2099-01-01"),
        "{said}"
    );
    std::fs::write(server.dir.join("out").join("claude-quota"), "\"broken\"").unwrap();
    settings(&mut ws, json!({ "claudePlanReservePercent": 90 })).await;
    hook(&server, &path, "{}", None, "d3").await;
    let all = until(&mut ws, "t1", "the run with no reading", ends(5, "failed")).await;
    let said = failure_of(&all)["message"].as_str().unwrap().to_owned();
    assert!(said.contains("could not read"), "{said}");
    assert_eq!(
        sent(&server, "session/prompt").len(),
        prompts,
        "no model was asked"
    );

    // A save that does not name the switch keeps it; `never` overrules it.
    task.as_object_mut().unwrap().remove("mayUsePlan");
    let r = call(&mut ws, "again", "scheduledTasks.upsert", task.clone()).await;
    assert_eq!(r["exit"]["value"]["task"]["mayUsePlan"], true, "{r}");
    week_used(&server, 1.0);
    settings(&mut ws, json!({ "claudeSubscriptionUse": "never" })).await;
    hook(&server, &path, "{}", None, "d4").await;
    until(&mut ws, "t1", "the run under never", ends(6, "failed")).await;
    assert_eq!(sent(&server, "session/prompt").len(), prompts);

    // An account billed by use takes the run, and the thread stays on its own.
    let folder = server.dir.join("api-claude");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("account"), "stored").unwrap();
    let r = call(
        &mut ws,
        "api",
        "server.updateSettings",
        json!({ "patch": {}, "providerInstanceMutation": { "operation": "upsert", "instanceId": "claudeAgent-api", "instance": {
            "driver": "claudeAgent", "enabled": true, "displayName": "Claude (credits)",
            "environment": [{ "name": "CLAUDE_CONFIG_DIR", "value": folder }] } } }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    settings(
        &mut ws,
        json!({ "claudeSubscriptionUse": "attended", "claudeBackgroundInstance": "claudeAgent-api" }),
    )
    .await;
    task["mayUsePlan"] = json!(false);
    save_task(&mut ws, task).await;
    hook(&server, &path, "{}", None, "d5").await;
    let all = until(
        &mut ws,
        "t1",
        "the run on the other account",
        ends(7, "completed"),
    )
    .await;
    let on = |ordinal: u64| {
        all.iter()
            .find(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == ordinal)
            .map(|e| e["payload"]["providerInstanceId"].clone())
            .unwrap()
    };
    assert_eq!(
        (on(6), on(7)),
        (json!("claudeAgent"), json!("claudeAgent-api"))
    );
    assert!(
        items(&all, "system_notice")
            .iter()
            .any(|i| i["message"].as_str().unwrap().contains("Claude (credits)")),
        "the thread says which account paid"
    );
    say(
        &mut ws,
        8,
        "mine again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the person's next run", ends(8, "completed")).await;
    let mine = all
        .iter()
        .rfind(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 8)
        .unwrap();
    assert_eq!(mine["payload"]["providerInstanceId"], "claudeAgent");
}

/// The adapter's starts for a thread's session (the provider check's have no thread).
pub fn session_starts(server: &Server) -> Vec<Value> {
    starts(server)
        .into_iter()
        .filter(|s| s["env"].get("DOMOVOI_THREAD_ID").is_some())
        .collect()
}

fn items(all: &[Value], ty: &str) -> Vec<Value> {
    all.iter()
        .filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == ty)
        .map(|e| e["payload"].clone())
        .collect()
}

/// What the stand-in was answered for each permission it asked: (tool call, option chosen).
fn answers(server: &Server) -> Vec<(String, Value)> {
    std::fs::read_to_string(server.dir.join("out").join("claude-acp-answers.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|a| {
            (
                a["tool"].as_str().unwrap_or_default().to_owned(),
                a["answer"]["result"]["outcome"].clone(),
            )
        })
        .collect()
}

async fn pending_request(ws: &mut Ws, what: &str) -> Value {
    let all = until(ws, "t1", what, |all| {
        all.iter()
            .filter(|e| e["type"] == "runtime-request.updated")
            .last()
            .is_some_and(|e| e["payload"]["status"] == "pending")
    })
    .await;
    all.iter()
        .filter(|e| e["type"] == "runtime-request.updated")
        .last()
        .unwrap()["payload"]
        .clone()
}

/// What the pending request asks, as its card says it.
async fn prompt_of(ws: &mut Ws, request: &Value) -> String {
    let all = events(ws, &fresh_id("e"), "t1").await;
    let card = items(&all, "approval_request")
        .into_iter()
        .filter(|item| item["requestId"] == request["id"])
        .last()
        .unwrap_or_else(|| panic!("no card for {request}"));
    card["prompt"].as_str().unwrap_or_default().to_owned()
}

async fn respond(ws: &mut Ws, request: &Value, fields: Value) {
    let mut command = json!({ "type": "runtime-request.respond", "commandId": fresh_id("answer"), "threadId": "t1", "requestId": request["id"] });
    command
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    let r = call(ws, &fresh_id("r"), "orchestration.dispatchCommand", command).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// A session opens as Claude Code's own, with Domovoi's additions beside it:
/// its system prompt appended to, Domovoi's tools over HTTP, the thread's
/// mode, model and options written before the prompt, and nothing of a
/// parent Claude Code session or of the Agent SDK's name in its environment.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_opens_in_the_thread_s_mode_with_its_model_and_options() {
    let server = start_claude_acp(
        "claude-acp-open",
        &[
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_ENTRYPOINT", "sdk-ts"),
            ("CLAUDE_CODE_SESSION_ID", "parent"),
        ],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert!(all.iter().any(|e| says(e, "Done.")), "the reply");

    let started = session_starts(&server);
    assert_eq!(started.len(), 1, "{started:?}");
    let env = &started[0]["env"];
    assert_eq!(
        started[0]["argv"],
        json!(["--hide-claude-auth"]),
        "guarded by default"
    );
    assert_eq!(
        (
            env["CLAUDE_AGENT_ACP_PROTOCOL"].as_str(),
            env["DOMOVOI_THREAD_ID"].as_str()
        ),
        (Some("v1"), Some("t1"))
    );
    for inherited in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
    ] {
        assert!(
            env.get(inherited).is_none(),
            "{inherited} is a parent session's: {env}"
        );
    }
    assert_eq!(
        started[0]["cwd"]
            .as_str()
            .map(std::path::Path::new)
            .and_then(|p| p.canonicalize().ok()),
        Some(workspace.clone())
    );

    let init = &sent(&server, "initialize").last().cloned().unwrap();
    assert_eq!(
        (
            init["protocolVersion"].as_u64(),
            init["clientInfo"]["name"].as_str()
        ),
        (Some(1), Some("domovoi"))
    );
    assert_eq!(
        init["clientCapabilities"]["elicitation"],
        json!({ "form": {}, "url": {} })
    );

    let opened = &sent(&server, "session/new")[0];
    let options = &opened["_meta"]["claudeCode"]["options"];
    assert_eq!(
        (
            options["allowDangerouslySkipPermissions"].as_bool(),
            options["perTaskStopAffordance"].as_bool()
        ),
        (Some(false), Some(false)),
        "no full access for a thread that asks, and a stop ends its subagents"
    );
    let allowed: Vec<&str> = options["allowedTools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !allowed.is_empty() && allowed.iter().all(|t| t.starts_with("mcp__domovoi__")),
        "Domovoi's read-only tools: {allowed:?}"
    );
    assert_eq!(
        opened["systemPrompt"]["mode"], "append",
        "Claude Code's own prompt stays"
    );
    assert!(
        opened["systemPrompt"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("Domovoi")),
        "{}",
        opened["systemPrompt"]
    );
    let mcp = &opened["mcpServers"][0];
    assert_eq!(
        (mcp["type"].as_str(), mcp["name"].as_str()),
        (Some("http"), Some("domovoi"))
    );
    assert!(
        mcp["headers"][0]["value"]
            .as_str()
            .is_some_and(|v| v.starts_with("Bearer "))
    );

    assert_eq!(
        sent(&server, "session/set_title")
            .iter()
            .map(|t| t["title"].clone())
            .collect::<Vec<_>>(),
        [json!("Claude")],
        "the thread's title, so the adapter asks a model for none"
    );
    assert_eq!(
        sent(&server, "session/set_mode")
            .iter()
            .map(|m| m["modeId"].clone())
            .collect::<Vec<_>>(),
        [json!("default")],
        "the thread's mode, not Claude Code's default"
    );
    let written: Vec<(String, String)> = sent(&server, "session/set_config_option")
        .iter()
        .map(|o| {
            (
                o["configId"].as_str().unwrap().to_owned(),
                o["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        written,
        [
            ("model".to_owned(), "claude-haiku-5-5".to_owned()),
            ("effort".to_owned(), "high".to_owned())
        ],
        "fast mode is not this model's to set"
    );
    let prompt = &sent(&server, "session/prompt")[0]["prompt"];
    assert_eq!(
        *prompt,
        json!([{ "type": "text", "text": "hello" }]),
        "the message as it was written"
    );
    let usage = all
        .iter()
        .filter(|e| e["type"] == "provider-turn.updated")
        .filter_map(|e| e["payload"].get("tokenUsage"))
        .last()
        .expect("token usage");
    assert_eq!(
        (
            usage["usedTokens"].as_u64(),
            usage["maxTokens"].as_u64(),
            usage["cachedInputTokens"].as_u64()
        ),
        (Some(1000), Some(200_000), Some(800))
    );

    // The next turn takes the same process; nothing is written twice.
    say(
        &mut ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the second run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(session_starts(&server).len(), 1);
    assert_eq!(sent(&server, "session/set_config_option").len(), 2);

    // Full access needs a session opened for it: the same one, resumed.
    let r = call(&mut ws, "mode", "orchestration.dispatchCommand", json!({ "type": "thread.runtime-mode.set", "commandId": "mode-1", "threadId": "t1", "runtimeMode": "full-access" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(
        &mut ws,
        3,
        "now freely",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the third run", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(session_starts(&server).len(), 2);
    let resumed = sent(&server, "session/resume");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(
        resumed[0]["sessionId"],
        all.iter()
            .filter(|e| e["type"] == "provider-thread.updated")
            .last()
            .unwrap()["payload"]["nativeThreadRef"]["nativeId"],
        "the thread's session"
    );
    assert_eq!(
        resumed[0]["_meta"]["claudeCode"]["options"]["allowDangerouslySkipPermissions"],
        true
    );
    assert_eq!(
        sent(&server, "session/set_mode").last().unwrap()["modeId"],
        "bypassPermissions"
    );
    assert!(
        sent(&server, "session/load").is_empty(),
        "a session is resumed, not replayed"
    );
    assert!(
        all.iter().all(|e| !says(e, "an earlier message")),
        "nothing of a replay is the thread's"
    );
}

/// Claude's tool calls are recorded as Claude Code's own, and what it asks
/// about is the user's to answer.
#[tokio::test(flavor = "multi_thread")]
async fn tool_calls_are_recorded_as_claude_code_s_and_a_command_asks_first() {
    let server = start_claude_acp("claude-acp-tools", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "TOOLS please",
    )
    .await;
    let request = pending_request(&mut ws, "the approval").await;
    assert_eq!(
        (
            request["kind"].as_str(),
            prompt_of(&mut ws, &request).await.as_str()
        ),
        (Some("command"), "rm -rf build"),
        "{request}"
    );
    respond(&mut ws, &request, json!({ "decision": "accept" })).await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;

    let commands = items(&all, "command_execution");
    let ls = commands
        .iter()
        .filter(|c| c["input"] == "ls")
        .last()
        .expect("the listing");
    assert_eq!(
        (ls["output"].as_str(), ls["status"].as_str()),
        (Some("a.txt"), Some("completed")),
        "{ls}"
    );
    let edit = items(&all, "file_change")
        .into_iter()
        .filter(|e| e["fileName"] == "a.txt")
        .last()
        .expect("the edit");
    assert_eq!(
        (
            edit["oldStr"].as_str(),
            edit["newStr"].as_str(),
            edit["status"].as_str()
        ),
        (Some("a"), Some("b"), Some("completed"))
    );
    let tools = items(&all, "dynamic_tool");
    let named = |name: &str| {
        tools
            .iter()
            .filter(|t| t["toolName"] == name)
            .last()
            .cloned()
            .unwrap_or_else(|| panic!("no {name} call: {tools:?}"))
    };
    assert_eq!(named("Read")["status"], "completed");
    assert_eq!(
        (
            named("mcp__github__get_issue")["status"].as_str(),
            named("mcp__github__get_issue")["output"].as_str()
        ),
        (Some("completed"), Some("Issue 7"))
    );
    let search = all
        .iter()
        .filter(|e| {
            e["type"] == "turn-item.updated"
                && e["payload"]["nativeItemRef"]["nativeId"] == "toolu_s1"
        })
        .last()
        .expect("the search");
    assert_eq!(search["payload"]["status"], "failed", "{search}");
    assert_eq!(
        answers(&server),
        [(
            "toolu_b2".to_owned(),
            json!({ "outcome": "selected", "optionId": "allow-once" })
        )]
    );
    assert!(
        all.iter().any(|e| says(e, "Let me look.")) && all.iter().any(|e| says(e, "Removed it.")),
        "what it said before and after"
    );
}

/// Claude's questions come as a form, and its answers go back as the form takes them.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_asked_as_a_form_and_answered() {
    let server = start_claude_acp("claude-acp-question", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "ASK").await;
    let request = pending_request(&mut ws, "the question").await;
    assert_eq!(request["kind"], "user_input");
    let all = events(&mut ws, &fresh_id("e"), "t1").await;
    let item = items(&all, "user_input_request")
        .last()
        .cloned()
        .expect("the question's item");
    assert_eq!(item["requestId"], request["id"]);
    assert_eq!(
        (
            item["questions"][0]["id"].as_str(),
            item["questions"][0]["question"].as_str(),
            item["questions"][0]["header"].as_str()
        ),
        (Some("question_0"), Some("Which database?"), Some("DB"))
    );
    assert_eq!(
        item["questions"][0]["options"][1],
        json!({ "label": "SQLite", "description": "A file" })
    );
    assert_eq!(item["questions"][1]["multiSelect"], true);

    respond(
        &mut ws,
        &request,
        json!({ "answers": { "question_0": ["Postgres"], "question_1": ["Auth", "A ledger"] } }),
    )
    .await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let got: Value = serde_json::from_str(
        &std::fs::read_to_string(server.dir.join("out").join("answer.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        got,
        json!({ "action": "accept", "content": { "question_0": "Postgres", "question_1": ["Auth"], "question_1_custom": "A ledger" } })
    );
    let all = events(&mut ws, "final", "t1").await;
    let resolved = all
        .iter()
        .filter(|e| e["type"] == "runtime-request.updated")
        .last()
        .unwrap();
    assert_eq!(resolved["payload"]["status"], "resolved");
}

/// In plan mode Claude's plan becomes a proposal and its turn ends there,
/// still planning; implementing it takes the thread's mode.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_is_taken_and_claude_stops_there_until_it_is_implemented() {
    let server = start_claude_acp("claude-acp-plan", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "plan", "PLAN").await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1)
            .is_some_and(|s| matches!(s.as_str(), "completed" | "failed" | "interrupted"))
    })
    .await;
    assert_eq!(
        run_status(&all, 1).as_deref(),
        Some("completed"),
        "a plan handed over is a turn that ended well"
    );
    assert_eq!(sent(&server, "session/set_mode")[0]["modeId"], "plan");
    let todo = items(&all, "todo_list");
    assert_eq!(
        todo.last().expect("the to-do list")["steps"][0],
        json!({ "id": "step-1", "text": "Read code", "status": "completed" })
    );
    let proposed = items(&all, "proposed_plan")
        .last()
        .cloned()
        .expect("a proposed plan");
    assert_eq!(
        (
            proposed["markdown"].as_str(),
            proposed["streaming"].as_bool()
        ),
        (Some("Plan:\n1. Do it"), Some(false))
    );
    assert!(
        !items(&all, "dynamic_tool")
            .iter()
            .any(|item| item["toolName"] == "ExitPlanMode"),
        "leaving plan mode is no tool call of the thread's"
    );
    assert!(
        items(&all, "approval_request").is_empty(),
        "and no approval: the plan is the question"
    );
    assert_eq!(
        answers(&server),
        [(
            "toolu_plan".to_owned(),
            json!({ "outcome": "selected", "optionId": "reject" })
        )],
        "Claude keeps planning"
    );

    let r = call(&mut ws, "3", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c3", "threadId": "t1", "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" },
        "messageId": "m2", "text": "Implement the plan.", "attachments": [], "sourcePlanRef": { "threadId": "t1", "planId": proposed["planId"] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the implementing run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    let plan = all
        .iter()
        .filter(|e| e["type"] == "plan.updated" && e["payload"]["id"] == proposed["planId"])
        .last()
        .expect("the plan");
    assert_eq!(plan["payload"]["status"], "completed");
    // Out of plan mode with no mode change of the client's, before the run starts.
    let left = all
        .iter()
        .position(|e| {
            e["type"] == "thread.interaction-mode-updated"
                && e["payload"]["interactionMode"] == "default"
        })
        .expect("out of plan mode");
    let created = all
        .iter()
        .position(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2)
        .unwrap();
    assert_eq!(
        all[created]["payload"]["sourcePlanRef"]["planId"],
        proposed["planId"]
    );
    assert!(left < created, "the mode changes before the run");
    assert_eq!(
        sent(&server, "session/set_mode").last().unwrap()["modeId"],
        "bypassPermissions",
        "out of plan mode, into the thread's"
    );
    assert_eq!(session_starts(&server).len(), 1, "in the same session");
    let r = call(&mut ws, "4", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c4", "threadId": "t1", "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" },
        "messageId": "m3", "text": "Again.", "attachments": [], "sourcePlanRef": { "threadId": "t1", "planId": proposed["planId"] } })).await;
    assert_eq!(
        r["exit"]["_tag"], "Failure",
        "a plan is implemented once: {r}"
    );
}

/// A plan Claude proposes from a mode it entered by itself puts the thread in
/// plan mode, where its plan is listed as waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_claude_proposes_on_its_own_puts_the_thread_in_plan_mode() {
    let server = start_claude_acp("claude-acp-own-plan", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "PLAN").await;
    until(&mut ws, "t1", "plan mode", |all| {
        all.iter().any(|e| {
            e["type"] == "thread.interaction-mode-updated"
                && e["payload"]["interactionMode"] == "plan"
        })
    })
    .await;
}

/// A message sent during a turn reaches it, and a stop ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_steer_reaches_the_running_turn_and_a_stop_ends_it() {
    let server = start_claude_acp("claude-acp-steer", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "WAIT for me").await;
    until(&mut ws, "t1", "the reply to start", |all| {
        all.iter().any(|e| says(e, "Working on it"))
    })
    .await;
    say(
        &mut ws,
        2,
        "use tabs",
        json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the steered run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert!(
        all.iter().any(|e| says(e, "Steered: use tabs")),
        "the steer landed in the turn"
    );
    let steer = &sent(&server, "_session/steering")[0];
    assert_eq!(
        steer["prompt"],
        json!([{ "type": "text", "text": "use tabs" }])
    );
    assert!(
        !all.iter()
            .any(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2),
        "no run of its own"
    );

    say(
        &mut ws,
        3,
        "WAIT again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the second reply", |all| {
        all.iter().filter(|e| says(e, "Working on it")).count() >= 1
            && run_status(all, 2).as_deref() == Some("running")
    })
    .await;
    let r = call(
        &mut ws,
        "stop",
        "orchestration.dispatchCommand",
        json!({ "type": "thread.stop", "commandId": "stop-1", "threadId": "t1" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the stopped run", |all| {
        run_status(all, 2).as_deref() == Some("interrupted")
    })
    .await;
    assert_eq!(sent(&server, "session/cancel").len(), 1);
    assert_eq!(session_starts(&server).len(), 1, "a stop keeps the session");
}

/// A subagent's work goes to its own thread, its words too.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_works_in_its_child_thread() {
    let server = start_claude_acp("claude-acp-subagent", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "AGENT").await;
    let parent = until(&mut ws, "t1", "the subagent's work", |all| {
        all.iter().any(|e| e["type"] == "subagent.updated")
    })
    .await;
    let sub = parent
        .iter()
        .filter(|e| e["type"] == "subagent.updated")
        .last()
        .unwrap()["payload"]
        .clone();
    assert_eq!(
        (
            sub["status"].as_str(),
            sub["prompt"].as_str(),
            sub["title"].as_str()
        ),
        (
            Some("running"),
            Some("List the files here"),
            Some("Find files")
        )
    );
    let child = sub["childThreadId"].as_str().unwrap().to_owned();
    let work = until(&mut ws, &child, "the child's command", |all| {
        all.iter().any(|e| {
            e["type"] == "turn-item.updated"
                && e["payload"]["type"] == "command_execution"
                && e["payload"]["status"] == "completed"
        })
    })
    .await;
    let created = work.iter().find(|e| e["type"] == "thread.created").unwrap();
    assert_eq!(
        (
            created["payload"]["lineage"]["relationshipToParent"].as_str(),
            created["payload"]["lineage"]["parentThreadId"].as_str()
        ),
        (Some("subagent"), Some("t1"))
    );
    let texts: Vec<&str> = work
        .iter()
        .filter(|e| e["type"] == "message.updated")
        .filter_map(|e| e["payload"]["text"].as_str())
        .collect();
    assert_eq!(texts, ["List the files here", "Looking around."]);
    let ls = work
        .iter()
        .filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "command_execution")
        .last()
        .unwrap();
    assert_eq!(
        (
            ls["payload"]["input"].as_str(),
            ls["payload"]["output"].as_str()
        ),
        (Some("ls"), Some("a.txt"))
    );

    // It reports, and Claude goes on.
    say(
        &mut ws,
        2,
        "go on",
        json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let sub = all
        .iter()
        .filter(|e| e["type"] == "subagent.updated")
        .last()
        .unwrap()["payload"]
        .clone();
    assert_eq!(
        (
            sub["status"].as_str(),
            sub["result"].as_str(),
            sub["model"].as_str()
        ),
        (
            Some("completed"),
            Some("The files are a.txt."),
            Some("claude-haiku-5-5")
        )
    );
    let work = events(&mut ws, &fresh_id("e"), &child).await;
    let reports = work
        .iter()
        .filter(|e| {
            e["type"] == "turn-item.updated" && e["payload"]["text"] == "The files are a.txt."
        })
        .count();
    assert_eq!(reports, 1, "its last words are its result, said once");
    assert!(
        !all.iter()
            .any(|e| e["type"] == "message.updated" && e["payload"]["text"] == "Looking around."),
        "the subagent's words stay out of the parent"
    );
    assert!(all.iter().any(|e| says(e, "Found them.")));
}

/// A command's output is shown as it runs, and its result says how it ended.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_s_output_is_shown_while_it_runs() {
    let server = start_claude_acp("claude-acp-output", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "OUTPUT").await;
    let command = |all: &[Value], input: &str| {
        all.iter()
            .rev()
            .filter(|e| e["type"] == "turn-item.updated")
            .map(|e| e["payload"].clone())
            .find(|p| p["type"] == "command_execution" && p["input"] == input)
    };
    let running = until(&mut ws, "t1", "output of the running command", |all| {
        command(all, "make")
            .is_some_and(|c| c["output"].as_str().is_some_and(|o| o.contains("b.c")))
    })
    .await;
    let make = command(&running, "make").unwrap();
    assert_eq!(
        (&make["status"], &make["output"]),
        (&json!("running"), &json!("compiling a.c\ncompiling b.c\n")),
        "{make}"
    );
    say(
        &mut ws,
        2,
        "go on",
        json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let ended = |input: &str| {
        let c = command(&all, input).unwrap();
        (
            c["status"].as_str().unwrap().to_owned(),
            c["output"].as_str().unwrap().to_owned(),
            c["exitCode"].as_i64(),
        )
    };
    assert_eq!(
        ended("make"),
        (
            "completed".into(),
            "compiling a.c\ncompiling b.c\nlinked".into(),
            Some(0)
        ),
        "the whole output takes the place of what was shown"
    );
    assert_eq!(
        ended("grep x a"),
        ("completed".into(), "No matches found".into(), Some(0))
    );
    assert_eq!(
        ended("make test"),
        (
            "failed".into(),
            "Exit code 2\nno rule to make test".into(),
            Some(2)
        )
    );
}

/// A command Claude leaves in the background keeps the run open for its
/// report, which Claude gives in a turn of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_background_command_keeps_the_run_open_for_claude_s_report() {
    let server = start_claude_acp("claude-acp-bgshell", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "BGSHELL").await;
    let waiting = until(&mut ws, "t1", "the background command", |all| {
        all.iter().any(|e| says(e, "Building in the background."))
    })
    .await;
    assert_ne!(
        run_status(&waiting, 1).as_deref(),
        Some("completed"),
        "the run waits for the report"
    );
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        said_in(&all, "run:thread:t1:ordinal:1"),
        ["Building in the background.", "The build passed."],
        "both are the run's"
    );
}

/// A command meant to keep running does not hold the run, once the agent
/// says so.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_can_stop_waiting_for_a_command_it_leaves_running() {
    let server = start_claude_acp("claude-acp-bgserve", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "BGSERVE").await;
    until(&mut ws, "t1", "the server it left running", |all| {
        last(all, "provider-thread.updated")
            .is_some_and(|p| p["pendingBackgroundTasks"][0]["awaited"] == true)
            && all.iter().any(|e| says(e, "It is up."))
    })
    .await;
    let opened = sent(&server, "session/new").remove(0);
    let domovoi = &opened["mcpServers"][0];
    let url = domovoi["url"].as_str().unwrap().to_owned();
    let bearer = domovoi["headers"][0]["value"].as_str().unwrap();
    let bearer = bearer.trim_start_matches("Bearer ").to_owned();
    let (_, listed) = mcp(&url, Some(&bearer), "tools/list", json!({})).await;
    assert!(
        listed["result"]["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == "background_wait"))
    );
    // Waiting for a thread ends when that thread waits on a person.
    let passed = json!({ "type": "object", "required": ["passed"], "properties": { "passed": { "type": "boolean" } } });
    let ask =
        json!({ "name": "delegate_task", "arguments": { "task": "ASK", "outputSchema": passed } });
    let (_, task) = mcp(&url, Some(&bearer), "tools/call", ask).await;
    let child = &task["result"]["structuredContent"]["threadId"];
    let wait =
        json!({ "name": "thread_wait", "arguments": { "threadId": child, "timeoutMs": 60_000 } });
    let (_, waited) = mcp(&url, Some(&bearer), "tools/call", wait).await;
    let waited = &waited["result"]["structuredContent"];
    assert_eq!(
        (&waited["hasPendingQuestion"], &waited["timedOut"]),
        (&json!(true), &json!(false)),
        "{waited}"
    );
    // It was asked for a result as data, and hands back one that fits.
    let asked = sent(&server, "session/prompt");
    assert!(
        asked
            .iter()
            .any(|p| p.to_string().contains("submit_output"))
    );
    let theirs = sent(&server, "session/new").remove(1);
    let theirs = theirs["mcpServers"][0]["headers"][0]["value"]
        .as_str()
        .unwrap()
        .trim_start_matches("Bearer ")
        .to_owned();
    let submit = |text: &str| json!({ "name": "submit_output", "arguments": { "json": text } });
    let (_, misfit) = mcp(&url, Some(&theirs), "tools/call", submit(r#"{"passed":1}"#)).await;
    assert!(
        misfit["result"]["isError"] == true && misfit.to_string().contains("/passed"),
        "{misfit}"
    );
    let (_, fits) = mcp(
        &url,
        Some(&theirs),
        "tools/call",
        submit(r#"{"passed":true}"#),
    )
    .await;
    assert_eq!(
        fits["result"]["structuredContent"]["accepted"], true,
        "{fits}"
    );
    let (_, unasked) = mcp(&url, Some(&bearer), "tools/call", submit("{}")).await;
    assert_eq!(unasked["result"]["isError"], true, "{unasked}");
    let status = json!({ "name": "task_status", "arguments": { "taskId": child } });
    let (_, status) = mcp(&url, Some(&bearer), "tools/call", status).await;
    assert_eq!(
        status["result"]["structuredContent"]["result"],
        json!({ "submitted": true, "value": { "passed": true } }),
        "{status}"
    );
    let release = |id: &str| json!({ "name": "background_wait", "arguments": { "taskIds": [id], "waiting": false } });
    let (_, unknown) = mcp(&url, Some(&bearer), "tools/call", release("nope")).await;
    assert_eq!(unknown["result"]["isError"], true, "{unknown}");
    let (_, released) = mcp(&url, Some(&bearer), "tools/call", release("dev1")).await;
    assert_eq!(
        released["result"]["structuredContent"],
        json!({ "waiting": false, "matched": ["dev1"], "unmatched": [] }),
        "{released}"
    );
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
}

/// A usage limit fails the turn with when it resets, and the limits shown
/// are what the turn's own events said: nothing else asks for them.
#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_is_told_with_its_reset_and_shown_from_the_turn_s_events() {
    let server = start_claude_acp("claude-acp-limit", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "LIMIT reached",
    )
    .await;
    let all = until(&mut ws, "t1", "the limited run", |all| {
        run_status(all, 1).as_deref() == Some("failed")
    })
    .await;
    let failure = failure_of(&all);
    assert_eq!(
        (failure["class"].as_str(), failure["message"].as_str()),
        (Some("usage_limit"), Some("You've hit your session limit")),
        "{failure}"
    );
    assert!(failure["resetAt"].is_string(), "{failure}");
    let claude = claude_entry(&mut ws).await;
    let windows: Vec<(&str, f64)> = claude["usageLimits"]["windows"]
        .as_array()
        .expect("usage limits")
        .iter()
        .map(|w| {
            (
                w["id"].as_str().unwrap(),
                w["usedPercent"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(windows, [("seven_day", 97.0), ("five_hour", 100.0)]);
    assert!(
        adapter_log(&server)
            .iter()
            .all(|m| m["method"] != "get_usage" && m.get("cli").is_none()),
        "no account read beside the turn"
    );

    // Another kind of failure says what Claude Code said.
    say(&mut ws, 2, "BROKE", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the unpaid run", |all| {
        run_status(all, 2).as_deref() == Some("failed")
    })
    .await;
    assert_eq!(failure_of(&all)["message"], "Credit balance is too low");
}

/// What Claude Code tells the reader stands beside its reply, not in it: as
/// the session opens (an MCP server that did not start) and in the turn. A
/// compaction that failed does not read as one that freed the context.
#[tokio::test(flavor = "multi_thread")]
async fn notices_and_compactions_are_told_as_what_they_are() {
    let server = start_claude_acp("claude-acp-notices", &[]);
    std::fs::write(server.dir.join("out").join("claude-mcp-broken"), "").unwrap();
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "FALLBACK and SQUEEZE",
    )
    .await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let notices: Vec<String> = items(&all, "system_notice")
        .iter()
        .map(|i| i["message"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        notices,
        [
            "MCP server \"search\" failed to start\n\nIts tools are unavailable in this session.",
            "claude-opus-5-5 declined this request; retried with claude-sonnet-5-5.\n\nA policy.",
        ]
    );
    for reply in items(&all, "assistant_message") {
        assert!(!reply.to_string().contains("declined"), "{reply}");
    }
    let running = || ("running".to_owned(), Value::Null, Value::Null, Value::Null);
    let squeezed: Vec<(String, Value, Value, Value)> = items(&all, "compaction")
        .iter()
        .map(|i| {
            (
                i["status"].as_str().unwrap().to_owned(),
                i["beforeTokenCount"].clone(),
                i["afterTokenCount"].clone(),
                i["summary"].clone(),
            )
        })
        .collect();
    assert_eq!(
        squeezed,
        [
            running(),
            (
                "completed".to_owned(),
                json!(180000),
                json!(22000),
                Value::Null
            ),
            running(),
            (
                "failed".to_owned(),
                Value::Null,
                Value::Null,
                json!("Not enough messages to compact.")
            ),
        ]
    );
}

/// The limits are read through the session a turn opened, each model's week
/// with them, and follow what the adapter pushes. A read that fails keeps the
/// last, and no Claude is started to ask.
#[tokio::test(flavor = "multi_thread")]
async fn the_limits_are_read_through_an_open_session() {
    let server = start_claude_acp("claude-acp-quota", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let workspace = workspace_repository(&server);
    let quota = server.dir.join("out").join("claude-quota");
    let meter = |used: f64| json!({ "meterId": "seven_day", "label": "Weekly limit", "usedPercent": used, "resetsAt": "2099-01-01T00:00:00Z" });
    std::fs::write(
        &quota,
        json!({ "pools": [
            { "poolId": "plan", "label": "Plan usage", "state": "available", "meters": [meter(40.0)] },
            { "poolId": "seven_day_opus", "label": "Opus weekly", "state": "exhausted", "meters": [meter(100.0)] },
        ] })
        .to_string(),
    )
    .unwrap();
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let shown = |p: &Value| -> Vec<(String, f64)> {
        p["usageLimits"]["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| {
                (
                    w["label"].as_str().unwrap().to_owned(),
                    w["usedPercent"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let expected = |week: f64| {
        vec![
            ("Weekly".to_owned(), week),
            ("Weekly \u{b7} Opus".to_owned(), 100.0),
        ]
    };
    for _ in 0..50 {
        if !shown(&claude_entry(&mut ws).await).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(shown(&claude_entry(&mut ws).await), expected(40.0));

    std::fs::write(&quota, "\"broken\"").unwrap();
    say(&mut ws, 2, "QUOTA", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(shown(&claude_entry(&mut ws).await), expected(41.5));
    assert!(
        adapter_log(&server).iter().all(|m| m.get("cli").is_none()),
        "no Claude is started to ask"
    );
}

/// What is allowed for the thread is not asked again, and is kept by
/// Domovoi: Claude is never told to write rules of its own.
#[tokio::test(flavor = "multi_thread")]
async fn allowed_for_the_thread_is_not_asked_again_and_claude_writes_no_rule() {
    let server = start_claude_acp("claude-acp-allow", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "RUNTWICE",
    )
    .await;
    let first = pending_request(&mut ws, "the first command").await;
    assert_eq!(prompt_of(&mut ws, &first).await, "make test");
    respond(&mut ws, &first, json!({ "decision": "acceptForSession" })).await;
    // The same command again is not asked about; another one is.
    let all = until(&mut ws, "t1", "the other command", |all| {
        all.iter()
            .filter(|e| e["type"] == "runtime-request.updated")
            .last()
            .is_some_and(|e| {
                e["payload"]["status"] == "pending" && e["payload"]["id"] != first["id"]
            })
    })
    .await;
    let second = all
        .iter()
        .filter(|e| e["type"] == "runtime-request.updated")
        .last()
        .unwrap()["payload"]
        .clone();
    assert_eq!(prompt_of(&mut ws, &second).await, "make clean");
    respond(&mut ws, &second, json!({ "decision": "decline" })).await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let once = json!({ "outcome": "selected", "optionId": "allow-once" });
    assert_eq!(
        answers(&server),
        [
            ("toolu_run1".to_owned(), once.clone()),
            ("toolu_run2".to_owned(), once.clone()),
            (
                "toolu_run3".to_owned(),
                json!({ "outcome": "selected", "optionId": "reject" })
            )
        ]
    );

    // The thread's later sessions allow it too (a command is matched by Domovoi, not handed to Claude as a rule).
    let r = call(
        &mut ws,
        "fs",
        "orchestration.forceStopThread",
        json!({ "threadId": "t1" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(
        &mut ws,
        2,
        "RUNTWICE",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    let third = until(&mut ws, "t1", "the other command again", |all| {
        all.iter()
            .filter(|e| e["type"] == "runtime-request.updated")
            .last()
            .is_some_and(|e| e["payload"]["status"] == "pending")
    })
    .await;
    let third = third
        .iter()
        .filter(|e| e["type"] == "runtime-request.updated")
        .last()
        .unwrap()["payload"]
        .clone();
    assert_eq!(
        prompt_of(&mut ws, &third).await,
        "make clean",
        "`make test` was not asked about"
    );
    respond(&mut ws, &third, json!({ "decision": "accept" })).await;
    until(&mut ws, "t1", "the second run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    let resumed = sent(&server, "session/resume");
    let allowed = resumed.last().expect("the session resumed")["_meta"]["claudeCode"]["options"]["allowedTools"].as_array().unwrap().clone();
    assert!(
        allowed
            .iter()
            .all(|t| t.as_str().is_some_and(|t| t.starts_with("mcp__domovoi__"))),
        "no command rule is Claude's to read: {allowed:?}"
    );
}

/// A session Claude Code no longer has is replaced by a new one, and the
/// thread says so; a process that exited between turns is resumed.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_exited_is_resumed_and_a_lost_session_is_said_to_be() {
    let server = start_claude_acp("claude-acp-lost", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "EXITAFTER").await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();

    say(
        &mut ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the second run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        sent(&server, "session/resume").last().unwrap()["sessionId"],
        session,
        "the same session, in a new process"
    );

    std::fs::write(server.dir.join("out").join("claude-lost"), "").unwrap();
    let r = call(
        &mut ws,
        "fs",
        "orchestration.forceStopThread",
        json!({ "threadId": "t1" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(
        &mut ws,
        3,
        "and again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the third run", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(sent(&server, "session/new").len(), 2, "a new session");
    let notice = all
        .iter()
        .filter(|e| e["type"] == "turn-item.updated")
        .map(|e| &e["payload"])
        .filter(|p| p.to_string().contains("no longer has this conversation"))
        .last();
    assert!(notice.is_some(), "the thread says its context is gone");
}

/// A server stopped during a turn ends the adapter and leaves the run as it
/// was: the next start interrupts it and goes on, in the same session.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_off_by_a_restart_goes_on_in_its_session() {
    let server = start_claude_acp("claude-acp-restart", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "WAIT for me").await;
    until(&mut ws, "t1", "the reply to start", |all| {
        all.iter().any(|e| says(e, "Working on it"))
    })
    .await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();
    drop(ws);
    let server = restart(server);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let all = until(&mut ws, "t1", "the run that goes on", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        run_status(&all, 1).as_deref(),
        Some("interrupted"),
        "cut off, not failed"
    );
    let next = all
        .iter()
        .find(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2)
        .unwrap();
    assert_eq!(
        next["payload"]["restartContinuationOfRunId"],
        "run:thread:t1:ordinal:1"
    );
    assert_eq!(
        next["payload"]["attended"], true,
        "attended as the turn it continues"
    );
    assert_eq!(
        sent(&server, "session/resume").last().unwrap()["sessionId"],
        session,
        "the same session, in a new process"
    );
    let prompts = sent(&server, "session/prompt");
    assert!(
        prompts.last().unwrap()["prompt"]
            .to_string()
            .contains("restarted"),
        "told why it stopped: {}",
        prompts.last().unwrap()
    );
}

/// Titles are written by Claude Code itself (`--cli -p`), which the
/// adapter's guard does not cover: Domovoi asks who would pay first, and
/// writes nothing on a subscription it may not use.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_on_a_subscription_that_may_not_pay() {
    let server = start_claude_acp("claude-acp-textgen", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    settings(&mut ws, json!({ "textGenerationModelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" } })).await;
    let workspace = workspace_repository(&server);
    let r = call(&mut ws, "1", "projects.mutate", json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
        "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let titled = |n: u32| {
        json!({ "commandId": format!("launch-{n}"), "creationSource": "web", "threadId": format!("t{n}"), "projectId": "p1",
        "title": "please add a search bar to the header", "generateTitle": true, "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" },
        "runtimeMode": "approval-required", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": format!("m{n}"), "text": "please add a search bar to the header", "attachments": [] } })
    };
    let cli_runs = |server: &Server| {
        adapter_log(server)
            .into_iter()
            .filter(|m| m.get("cli").is_some())
            .collect::<Vec<_>>()
    };

    let r = call(&mut ws, "2", "orchestration.launchThread", titled(1)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the refused run", |all| {
        all.iter()
            .any(|e| e["type"] == "run.updated" && e["payload"]["status"] == "failed")
    })
    .await;
    // The title's generation was tried and refused: give it its time, then look.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        cli_runs(&server).is_empty(),
        "Claude Code was not run to write: {:?}",
        cli_runs(&server)
    );

    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let r = call(&mut ws, "3", "orchestration.launchThread", titled(2)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the title", |all| {
        all.iter()
            .filter(|e| e["type"] == "thread.metadata-updated")
            .last()
            .is_some_and(|e| e["payload"]["title"] == "Generated Title")
    })
    .await;
    let runs = cli_runs(&server);
    let written = runs.last().expect("Claude Code wrote the title");
    let args: Vec<&str> = written["cli"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        args.starts_with(&["-p", "--output-format", "json", "--json-schema"])
            && args.contains(&"--strict-mcp-config")
            && args.contains(&"--no-session-persistence"),
        "{args:?}"
    );
    assert!(
        written["env"].get("CLAUDE_CODE_ENTRYPOINT").is_none(),
        "Claude Code names its own entrypoint: {written}"
    );
}

/// A release of the adapter as GitHub has them: the adapter and `claude`
/// in one archive, with the manifest that names it.
#[cfg(unix)]
fn fake_release(dir: &std::path::Path, sha: Option<&str>) -> PathBuf {
    use sha2::Digest as _;
    let stage = dir.join("stage");
    let releases = dir.join("releases").join("v0.119.0");
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::create_dir_all(&releases).unwrap();
    for (name, body) in [
        ("claude-agent-acp", FAKE),
        ("claude", "#!/bin/sh\necho '2.1.331 (Claude Code)'\n"),
    ] {
        let file = stage.join(name);
        std::fs::write(&file, body).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
    let archive = releases.join("claude-agent-acp-here.tar.gz");
    assert!(
        Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&stage)
            .args(["claude-agent-acp", "claude"])
            .status()
            .unwrap()
            .success()
    );
    let digest = hex::encode(sha2::Sha256::digest(std::fs::read(&archive).unwrap()));
    let release =
        json!({ "archive": "claude-agent-acp-here.tar.gz", "sha256": sha.unwrap_or(&digest) });
    // Whichever of these this machine is.
    let platforms: serde_json::Map<String, Value> = [
        "darwin-aarch64",
        "darwin-x86_64",
        "linux-aarch64",
        "linux-x86_64",
        "linux-aarch64-musl",
        "linux-x86_64-musl",
    ]
    .iter()
    .map(|p| ((*p).to_owned(), release.clone()))
    .collect();
    let manifest = dir.join("manifest.json");
    std::fs::write(&manifest, json!({ "version": "0.119.0", "releases": format!("file://{}", dir.join("releases").display()), "platforms": platforms }).to_string()).unwrap();
    manifest
}

/// The install's states from now until it succeeds or fails.
#[cfg(unix)]
async fn installed(ws: &mut Ws) -> Value {
    let id = fresh_id("inst");
    ws.send(Message::Text(json!({ "_tag": "Request", "id": id, "tag": "provider.install.subscribe", "payload": { "instanceId": "claudeAgent" }, "headers": [] }).to_string().into())).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let t = match tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("the install to finish")
        {
            Some(Ok(Message::Text(t))) => t,
            Some(Ok(_)) => continue,
            _ => panic!("socket closed"),
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        if v["requestId"] != id.as_str() || v["_tag"] != "Chunk" {
            continue;
        }
        ws.send(Message::Text(
            json!({ "_tag": "Ack", "requestId": id }).to_string().into(),
        ))
        .await
        .unwrap();
        if let Some(s) = v["values"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["phase"] == "succeeded" || s["phase"] == "failed")
        {
            ws.send(Message::Text(
                json!({ "_tag": "Interrupt", "requestId": id })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            return s.clone();
        }
    }
}

/// Domovoi installs the adapter itself: the one release its manifest names,
/// checked against the manifest's checksum, proved by running it, and not
/// removed while a session runs from it. A turn that finds none starts the
/// install and says so.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_adapter_is_installed_from_the_release_this_build_names() {
    let dir =
        std::env::temp_dir().join(format!("domovoi-claude-acp-release-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = fake_release(&dir, None);
    let server = start_with_env(
        "claude-acp-install",
        false,
        &[("DOMOVOI_CLAUDE_ACP_MANIFEST", manifest.to_str().unwrap())],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (
            p["installed"].as_bool(),
            p["status"].as_str(),
            p["setup"]["canInstall"].as_bool()
        ),
        (Some(false), Some("error"), Some(true)),
        "{p}"
    );
    assert!(
        p["message"].as_str().unwrap().contains("not installed"),
        "a check installs nothing: {p}"
    );

    // A turn that finds no runtime starts its install, and says so.
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    let all = until(&mut ws, "t1", "the run without a runtime", |all| {
        run_status(all, 1).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all)["message"]
            .as_str()
            .unwrap_or_default()
            .contains("installing it now"),
        "{}",
        failure_of(&all)
    );
    let done = installed(&mut ws).await;
    assert_eq!(
        (
            done["phase"].as_str(),
            done["installedVersion"].as_str(),
            done["source"].as_str(),
            done["driver"].as_str()
        ),
        (
            Some("succeeded"),
            Some("0.119.0"),
            Some("managed"),
            Some("claudeAgent")
        ),
        "{done}"
    );
    let adapter = done["executablePath"].as_str().unwrap().to_owned();
    assert!(
        adapter.contains("tools/claude-acp")
            && std::path::Path::new(&adapter)
                .with_file_name("claude")
                .is_file(),
        "the adapter with its Claude Code beside it: {adapter}"
    );
    let p = claude_entry(&mut ws).await;
    assert_eq!(
        (
            p["installed"].as_bool(),
            p["status"].as_str(),
            p["version"].as_str()
        ),
        (Some(true), Some("ready"), Some("0.119.0")),
        "{p}"
    );

    // Threads now run the install, which stays while one does.
    say(
        &mut ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    let r = call(
        &mut ws,
        "rm",
        "provider.install.remove",
        json!({ "instanceId": "claudeAgent" }),
    )
    .await;
    assert!(
        r["exit"]["cause"][0]["error"]["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("Stop Claude's running threads"),
        "a session runs from it: {r}"
    );
    let r = call(
        &mut ws,
        "fs",
        "orchestration.forceStopThread",
        json!({ "threadId": "t1" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(
        &mut ws,
        "rm2",
        "provider.install.remove",
        json!({ "instanceId": "claudeAgent" }),
    )
    .await;
    assert_eq!(
        (
            r["exit"]["value"]["phase"].as_str(),
            r["exit"]["value"]["installedVersion"].clone()
        ),
        (Some("idle"), Value::Null),
        "{r}"
    );
    assert!(!std::path::Path::new(&adapter).exists());

    // A download that is not the release the manifest names is not installed.
    fake_release(&dir, Some(&"0".repeat(64)));
    let r = call(
        &mut ws,
        "again",
        "provider.install.start",
        json!({ "instanceId": "claudeAgent" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let failed = installed(&mut ws).await;
    assert_eq!(failed["phase"], "failed", "{failed}");
    assert!(
        failed["message"].as_str().unwrap().contains("checksum"),
        "{failed}"
    );
    assert_eq!(claude_entry(&mut ws).await["installed"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The real release, installed and asked who is signed in (no session is
/// opened and no model called). `DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST` names a
/// manifest to install from: the bundled one (`apps/server/defaults/claude-acp.json`)
/// downloads it from GitHub; a copy whose `releases` is a `file://` folder
/// holding `v<version>/<archive>` installs a download kept on this machine.
///
/// `DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST=… cargo test -p domovoi-server --test provider_turns the_real_adapter_installs -- --ignored --nocapture`
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "installs the real adapter (some 200 MB); names its manifest with DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST"]
async fn the_real_adapter_installs_and_says_who_is_signed_in() {
    let Ok(manifest) = std::env::var("DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST") else {
        return;
    };
    let server = start_with_env(
        "claude-acp-live-install",
        false,
        &[
            ("DOMOVOI_CLAUDE_ACP_MANIFEST", &manifest),
            ("PATH", &std::env::var("PATH").unwrap_or_default()),
        ],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    assert_eq!(claude_entry(&mut ws).await["installed"], false);
    let started = std::time::Instant::now();
    let r = call(
        &mut ws,
        "i",
        "provider.install.start",
        json!({ "instanceId": "claudeAgent" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let done = installed(&mut ws).await;
    assert_eq!(done["phase"], "succeeded", "{done}");
    println!(
        "installed {} in {:?} at {}",
        done["installedVersion"],
        started.elapsed(),
        done["executablePath"]
    );
    let p = claude_entry(&mut ws).await;
    println!(
        "status={} auth={} label={} version={} message={}",
        p["status"], p["auth"]["status"], p["auth"]["label"], p["version"], p["message"]
    );
    assert_eq!(
        (p["installed"].as_bool(), p["version"].as_str()),
        (Some(true), done["installedVersion"].as_str())
    );
    assert_ne!(
        p["auth"]["status"], "unknown",
        "the adapter says who is signed in, or that no one is"
    );
}

/// Each turn keeps the cursor before its own message, which is where a
/// conversation is cut: undone turns leave a copy of the session that ends
/// before the first of them, and a fork is a copy of the whole of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_goes_on_in_a_copy_of_the_session_cut_at_the_undone_turn() {
    let server = start_claude_acp("claude-acp-rewind", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "one").await;
    let captured = |all: &[Value], ordinal: u64| {
        all.iter()
            .any(|e| e["type"] == "checkpoint.captured" && e["payload"]["appRunOrdinal"] == ordinal)
    };
    until(&mut ws, "t1", "the first run", |all| {
        run_status(all, 1).as_deref() == Some("completed") && captured(all, 1)
    })
    .await;
    say(&mut ws, 2, "two", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second run", |all| {
        run_status(all, 2).as_deref() == Some("completed") && captured(all, 2)
    })
    .await;
    say(&mut ws, 3, "three", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the third run", |all| {
        run_status(all, 3).as_deref() == Some("completed") && captured(all, 3)
    })
    .await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();
    let cursors: Vec<&str> = all
        .iter()
        .filter(|e| e["type"] == "provider-turn.updated")
        .filter_map(|e| e["payload"]["nativeTurnRef"]["nativeId"].as_str())
        .filter(|c| c.starts_with("before:"))
        .collect();
    assert!(
        cursors.contains(&"before:user-2"),
        "each turn keeps the point before its message: {cursors:?}"
    );

    // Back to after the first run: the next turn's session is a copy that ends before the second's message.
    let first = all
        .iter()
        .find(|e| e["type"] == "checkpoint.captured" && e["payload"]["appRunOrdinal"] == 1)
        .expect("the first run's checkpoint");
    let r = call(&mut ws, "back", "orchestration.dispatchCommand", json!({ "type": "checkpoint.rollback", "commandId": "back-1", "threadId": "t1",
        "scopeId": first["payload"]["scopeId"], "checkpointId": first["payload"]["id"], "restoreFiles": false })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the rollback", |all| {
        run_status(all, 3).as_deref() == Some("rolled_back")
            && run_status(all, 2).as_deref() == Some("rolled_back")
    })
    .await;
    say(
        &mut ws,
        4,
        "another way",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the run after the rollback", |all| {
        run_status(all, 4).as_deref() == Some("completed")
    })
    .await;
    // The adapter started since: it cuts only at a point it has named, which loading the session names again.
    let copies = sent(&server, "session/fork");
    assert_eq!(
        copies.len(),
        2,
        "tried, then again once the session was loaded: {copies:?}"
    );
    assert_eq!(
        sent(&server, "session/load")
            .iter()
            .map(|l| l["sessionId"].clone())
            .collect::<Vec<_>>(),
        [session.clone()]
    );
    assert_eq!(
        (
            copies[1]["sessionId"].clone(),
            copies[1]["cursorId"].as_str()
        ),
        (session.clone(), Some("before:user-2"))
    );
    let went_on = sent(&server, "session/prompt").last().unwrap()["sessionId"].clone();
    assert_ne!(went_on, session, "the thread goes on in the copy");
    assert_eq!(
        sent(&server, "session/new").len(),
        1,
        "nothing is forgotten but what was undone"
    );

    // A fork of the thread is a copy of the whole conversation.
    let r = call(&mut ws, "fork", "orchestration.dispatchCommand", json!({ "type": "thread.fork", "commandId": "f1", "sourceThreadId": "t1", "targetThreadId": "t2",
        "sourcePoint": { "type": "latest_stable" }, "createdBy": "user", "creationSource": "web" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(&mut ws, "go", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c9", "threadId": "t2", "createdBy": "user",
        "creationSource": "web", "dispatchMode": { "type": "queue_after_active" }, "messageId": "m9", "text": "and then?", "attachments": [] })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the fork's run", |all| {
        all.iter()
            .any(|e| e["type"] == "run.updated" && e["payload"]["status"] == "completed")
    })
    .await;
    let copies = sent(&server, "session/fork");
    assert_eq!(copies.len(), 3, "{copies:?}");
    assert_eq!(
        (
            copies[2]["sessionId"].clone(),
            copies[2].get("cursorId").cloned()
        ),
        (went_on, None),
        "all of the source's session"
    );
    let titled: Vec<Value> = sent(&server, "session/set_title")
        .iter()
        .map(|t| t["sessionId"].clone())
        .collect();
    let prompted: std::collections::BTreeSet<String> = sent(&server, "session/prompt")
        .iter()
        .filter_map(|p| p["sessionId"].as_str().map(str::to_owned))
        .collect();
    assert!(
        prompted
            .iter()
            .all(|id| titled.iter().any(|t| t == id.as_str())),
        "a copy has the thread's title too, so the adapter asks a model for none: {titled:?} {prompted:?}"
    );
}

/// Switching a thread from an Antigravity agent to Claude Code starts Claude's
/// own process for the turn, and back again Antigravity's: a live ACP process
/// is never handed a turn of another agent or instance.
#[tokio::test(flavor = "multi_thread")]
async fn switching_between_antigravity_and_claude_starts_the_new_agent() {
    let server = start_claude_acp("claude-acp-switch-provider", &[]);
    std::fs::write(server.dir.join("out").join("agy-signed-in"), "").unwrap();
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    let r = call(
        &mut ws,
        "p1",
        "projects.mutate",
        json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
            "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let gemini = json!({
        "instanceId": "antigravity", "model": "gemini-3.8-flash",
        "options": [{ "id": "thought_level", "value": "low" }]
    });
    let r = call(
        &mut ws,
        "l1",
        "orchestration.launchThread",
        json!({ "commandId": "c2", "creationSource": "web", "threadId": "t1", "projectId": "p1",
            "title": "Switch", "generateTitle": false, "modelSelection": gemini,
            "runtimeMode": "full-access", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
            "initialMessage": { "messageId": "m1", "text": "first on gemini", "attachments": [] } }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let first = until(&mut ws, "t1", "the Antigravity run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert!(
        sent(&server, "session/prompt").is_empty(),
        "Claude ran nothing before the switch"
    );
    let gemini_session = first
        .iter()
        .filter(|e| {
            e["type"] == "provider-thread.updated" && e["payload"]["driver"] == "antigravity"
        })
        .last()
        .and_then(|e| e["payload"]["nativeThreadRef"]["nativeId"].as_str())
        .expect("Antigravity's session id")
        .to_owned();

    // To Claude Code: its adapter must get the turn, not Antigravity's process.
    let r = call(
        &mut ws,
        "sw1",
        "orchestration.dispatchCommand",
        json!({ "type": "message.dispatch", "commandId": "switch-1", "threadId": "t1",
            "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" },
            "messageId": "m2", "text": "second on claude", "attachments": [],
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" } }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the Claude run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        failure_of(&all),
        Value::Null,
        "the switched turn ran on Claude without an error"
    );
    let prompts = sent(&server, "session/prompt");
    assert_eq!(
        prompts.len(),
        1,
        "Claude took the switched turn: {prompts:?}"
    );
    assert!(
        prompts[0]["prompt"]
            .to_string()
            .contains("second on claude"),
        "{:?}",
        prompts[0]
    );
    let claude_session = prompts[0]["sessionId"].clone();
    let claude_thread = all
        .iter()
        .filter(|e| {
            e["type"] == "provider-thread.updated" && e["payload"]["driver"] == "claudeAgent"
        })
        .last()
        .expect("Claude's provider thread");
    assert_eq!(
        claude_thread["payload"]["nativeThreadRef"]["nativeId"], claude_session,
        "the Claude provider thread names Claude's session, not Antigravity's"
    );
    let agy_prompts = |server: &Server| -> Vec<String> {
        agy_log(server)
            .into_iter()
            .filter(|m| m["method"] == "session/prompt")
            .map(|m| m["params"]["prompt"].to_string())
            .collect()
    };
    assert_eq!(
        agy_prompts(&server).len(),
        1,
        "Antigravity got no Claude turn"
    );

    // Back to Antigravity: its own process takes the turn (a new provider
    // thread with the conversation handed over as text), and Claude gets nothing.
    let r = call(
        &mut ws,
        "sw2",
        "orchestration.dispatchCommand",
        json!({ "type": "message.dispatch", "commandId": "switch-2", "threadId": "t1",
            "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" },
            "messageId": "m3", "text": "third on gemini", "attachments": [],
            "modelSelection": gemini }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the Antigravity run after Claude", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        failure_of(&all),
        Value::Null,
        "the turn after switching back ran on Antigravity without an error"
    );
    assert_eq!(
        sent(&server, "session/prompt").len(),
        1,
        "Claude got no Antigravity turn"
    );
    let prompts = agy_prompts(&server);
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[1].contains("third on gemini"), "{prompts:?}");
    let agy_thread = all
        .iter()
        .filter(|e| {
            e["type"] == "provider-thread.updated" && e["payload"]["driver"] == "antigravity"
        })
        .last()
        .expect("Antigravity's provider thread");
    let agy_id = agy_thread["payload"]["nativeThreadRef"]["nativeId"].clone();
    assert!(agy_id.is_string(), "{agy_thread}");
    assert_ne!(agy_id, claude_session, "not Claude's session");
    assert_ne!(
        agy_id.as_str(),
        Some(gemini_session.as_str()),
        "a new Antigravity provider thread gets its own session"
    );
}

/// The user's servers stand beside Domovoi's, a skill switched off is off in
/// Claude's settings, and a switch of the thread opens its session again.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_has_the_users_servers_and_is_resumed_with_changed_ones() {
    let server = start_claude_acp("tools-claude", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    super::agent_tools::saved(&mut ws).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    super::agent_tools::completed(&mut ws, 1).await;
    let opened = sent(&server, "session/new").pop().unwrap();
    let names = |params: &Value| -> Vec<String> {
        params["mcpServers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&opened), ["domovoi", "files", "web"]);
    let options = &opened["_meta"]["claudeCode"]["options"];
    assert_eq!(
        options["settings"],
        json!({ "skillOverrides": { "deploy": "off" }, "idleCompaction": false })
    );
    assert!(
        options["allowedTools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t.as_str().unwrap().starts_with("mcp__domovoi__")),
        "the user's servers ask"
    );
    super::agent_tools::without_files(&mut ws).await;
    let resumed = sent(&server, "session/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(names(&resumed[0]), ["domovoi", "web"]);
    super::agent_tools::kept_apart(&server);
}

/// Project `p1` and thread `t1` as [`launch`] makes them, on `model` with `options`.
async fn launch_on(
    ws: &mut Ws,
    workspace: &std::path::Path,
    runtime: &str,
    model: &str,
    options: Value,
    text: &str,
) {
    let r = call(ws, "1", "projects.mutate", json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
        "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(ws, "2", "orchestration.launchThread", json!({ "commandId": "c2", "creationSource": "web", "threadId": "t1", "projectId": "p1",
        "title": "Claude", "generateTitle": false, "modelSelection": { "instanceId": "claudeAgent", "model": model, "options": options },
        "runtimeMode": runtime, "interactionMode": "default", "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": "m1", "text": text, "attachments": [] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// The options the stand-in was sent, by id and value.
fn options_sent(server: &Server) -> Vec<(String, String)> {
    sent(server, "session/set_config_option")
        .iter()
        .map(|o| {
            (
                o["configId"].as_str().unwrap().to_owned(),
                o["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pair(id: &str, value: &str) -> (String, String) {
    (id.to_owned(), value.to_owned())
}

/// The picker's choices reach Claude: Ultrathink in the message (a command is
/// left to run), the context window in the model's id, thinking in the
/// session's settings; one the account may not use is said to be missing.
#[tokio::test(flavor = "multi_thread")]
async fn every_option_of_a_model_reaches_claude_or_is_said_to_be_missing() {
    let server = start_claude_acp("claude-acp-options", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    let ultrathink = json!([{ "id": "effort", "value": "ultrathink" }, { "id": "contextWindow", "value": "1m" }]);
    launch_on(
        &mut ws,
        &workspace,
        "full-access",
        "claude-opus-4-6",
        ultrathink.clone(),
        "plan the move",
    )
    .await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        options_sent(&server),
        [pair("model", "claude-opus-4-6[1m]")]
    );
    let prompts = || {
        sent(&server, "session/prompt")
            .iter()
            .map(|p| p["prompt"][0]["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(prompts(), ["Ultrathink:\nplan the move"]);

    say(
        &mut ws,
        2,
        "/review 7",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the command", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(prompts()[1], "/review 7", "or it would not run");

    // Thinking off is chosen as a session opens: another process, the same session.
    let turn = |n: u32, model: &str, options: Value| {
        json!({ "type": "message.dispatch", "commandId": format!("o{n}"), "threadId": "t1", "createdBy": "user", "creationSource": "web",
            "dispatchMode": { "type": "queue_after_active" }, "messageId": format!("om{n}"), "text": "go on", "attachments": [],
            "modelSelection": { "instanceId": "claudeAgent", "model": model, "options": options } })
    };
    let quiet = json!([{ "id": "thinking", "value": false }]);
    let r = call(
        &mut ws,
        "o3",
        "orchestration.dispatchCommand",
        turn(3, "claude-haiku-4-5", quiet),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the run without thinking", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    let resumed = sent(&server, "session/resume");
    assert_eq!(
        resumed.last().map(|r| {
            r["_meta"]["claudeCode"]["options"]["settings"]["alwaysThinkingEnabled"].clone()
        }),
        Some(json!(false)),
        "{resumed:?}"
    );

    std::fs::write(server.dir.join("out").join("claude-no-1m"), "").unwrap();
    let wide = json!([{ "id": "contextWindow", "value": "1m" }]);
    let r = call(
        &mut ws,
        "o4",
        "orchestration.dispatchCommand",
        turn(4, "claude-sonnet-4-6", wide),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the run in the usual window", |all| {
        run_status(all, 4).as_deref() == Some("completed")
    })
    .await;
    assert!(
        all.iter()
            .any(|e| e.to_string().contains("with a 1M context window")),
        "the turn says what it runs without"
    );
    assert_eq!(
        options_sent(&server).last(),
        Some(&pair("model", "claude-sonnet-4-6"))
    );
}

/// Auto is Claude's own mode. Where Claude Code has none (settings, or the
/// model), the thread is asked, whatever the adapter would have taken.
#[tokio::test(flavor = "multi_thread")]
async fn auto_is_claude_s_own_mode_and_never_becomes_a_looser_one() {
    let server = start_claude_acp("claude-acp-auto", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch_on(
        &mut ws,
        &workspace,
        "auto",
        "claude-haiku-5-5",
        json!([]),
        "hello",
    )
    .await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(options_sent(&server).last(), Some(&pair("mode", "auto")));
    assert!(
        !all.iter()
            .any(|e| e.to_string().contains("does not offer Auto mode"))
    );

    // A model without it.
    let modes = || {
        sent(&server, "session/set_mode")
            .iter()
            .map(|m| m["modeId"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let r = call(&mut ws, "a2", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "a2", "threadId": "t1", "createdBy": "user", "creationSource": "web",
        "dispatchMode": { "type": "queue_after_active" }, "messageId": "am2", "text": "go on", "attachments": [],
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-4-5" } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the run on a model without Auto", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(modes().last().map(String::as_str), Some("default"));
    assert!(
        all.iter()
            .any(|e| e.to_string().contains("does not offer Auto mode"))
    );
    assert!(
        !all.iter()
            .any(|e| e.to_string().contains("using Accept edits instead")),
        "the adapter's own notice names a mode the thread is not in"
    );
}

/// Settings that turn Auto mode off: the session lists none, and asks.
#[tokio::test(flavor = "multi_thread")]
async fn a_thread_asks_where_settings_turn_auto_mode_off() {
    let server = start_claude_acp("claude-acp-no-auto", &[]);
    std::fs::write(server.dir.join("out").join("claude-no-auto"), "").unwrap();
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch_on(
        &mut ws,
        &workspace,
        "auto",
        "claude-haiku-5-5",
        json!([]),
        "hello",
    )
    .await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert!(
        all.iter()
            .any(|e| e.to_string().contains("does not offer Auto mode"))
    );
    assert!(
        options_sent(&server).iter().all(|(id, _)| id != "mode")
            && sent(&server, "session/set_mode").is_empty(),
        "it asks already"
    );
}

/// A command that ends long after its run is reported: the thread shows it as
/// running meanwhile, and Claude's report is a run of its own, in which it can
/// ask, be stopped, and be written to.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_ends_after_its_run_is_reported_in_a_new_one() {
    let server = start_claude_acp(
        "claude-acp-late",
        &[("DOMOVOI_CLAUDE_COMMAND_WAIT_MS", "1500")],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "BGLATE",
    )
    .await;
    let running = |all: &[Value]| {
        last(all, "provider-thread.updated")
            .map(|p| p["pendingBackgroundTasks"].as_array().map_or(0, Vec::len))
    };
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        running(&all),
        Some(1),
        "the command goes on without the run"
    );

    std::fs::write(server.dir.join("out").join("build-done"), "").unwrap();
    let request = pending_request(&mut ws, "what its report asks").await;
    let all = events(&mut ws, &fresh_id("e"), "t1").await;
    assert_eq!(running(&all), Some(0), "the command ended");
    let run = all
        .iter()
        .find(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2)
        .unwrap()["payload"]
        .clone();
    assert_eq!(
        (&run["startedByAgent"], &run["attended"]),
        (&json!(true), &json!(true)),
        "{run}"
    );
    // Written to meanwhile: the message waits its turn.
    say(&mut ws, 3, "hello", json!({ "type": "queue_after_active" })).await;
    respond(&mut ws, &request, json!({ "decision": "accept" })).await;
    let all = until(&mut ws, "t1", "the message sent meanwhile", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        said_in(&all, "run:thread:t1:ordinal:2"),
        ["The build passed.", "Deployed: allow-once"]
    );
    assert_eq!(said_in(&all, "run:thread:t1:ordinal:3"), ["Done."]);
    assert_eq!(
        sent(&server, "session/prompt").len(),
        2,
        "Claude's own turn was not prompted"
    );
    assert_eq!(session_starts(&server).len(), 1, "one process throughout");
}

/// Stopping a turn Claude began itself stops it, and leaves the thread ready.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_claude_began_itself_can_be_stopped() {
    let server = start_claude_acp(
        "claude-acp-late-stop",
        &[("DOMOVOI_CLAUDE_COMMAND_WAIT_MS", "1500")],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "BGLATE",
    )
    .await;
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    std::fs::write(server.dir.join("out").join("build-done"), "").unwrap();
    pending_request(&mut ws, "what its report asks").await;
    let r = call(&mut ws, "stop", "orchestration.dispatchCommand",
        json!({ "type": "run.interrupt", "commandId": "stop", "threadId": "t1", "runId": "run:thread:t1:ordinal:2" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the stopped run", |all| {
        run_status(all, 2).as_deref() == Some("interrupted")
    })
    .await;
    assert_eq!(sent(&server, "session/cancel").len(), 1);
    say(&mut ws, 3, "hello", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the next run", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(said_in(&all, "run:thread:t1:ordinal:3"), ["Done."]);
}

/// Where a subscription pays only for what a person sends, Claude cannot set
/// itself to work later. An account that pays for any work, or `always`, can.
#[tokio::test(flavor = "multi_thread")]
async fn claude_schedules_nothing_a_subscription_may_not_pay_for() {
    let server = start_claude_acp("claude-acp-schedules", &[]);
    sign_in_as(&server, "subscription");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    until(&mut ws, "t1", "the attended run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let started = session_starts(&server);
    assert_eq!(started[0]["env"]["CLAUDE_CODE_DISABLE_CRON"], "1");
    let options = sent(&server, "session/new")[0]["_meta"]["claudeCode"]["options"].clone();
    assert_eq!(
        options["disallowedTools"],
        json!(["CronCreate", "ScheduleWakeup"])
    );
    assert_eq!(
        options["settings"]["idleCompaction"], false,
        "nor compacts a conversation nobody is in"
    );
    settings(&mut ws, json!({ "claudeSubscriptionUse": "always" })).await;
    say(&mut ws, 2, "hello", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the next run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        session_starts(&server).len(),
        1,
        "what may do more is not worth another process"
    );

    let paid = start_claude_acp("claude-acp-schedules-paid", &[]);
    let token = signed_in(&paid).await;
    let mut ws = socket(&paid, &token).await;
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    claude_entry(&mut ws).await;
    let workspace = workspace_repository(&paid);
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    until(&mut ws, "t1", "the paid run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_ne!(
        session_starts(&paid)[0]["env"]["CLAUDE_CODE_DISABLE_CRON"],
        "1",
        "an API key pays for any work"
    );
    assert!(
        sent(&paid, "session/new")[0]["_meta"]["claudeCode"]["options"]["disallowedTools"]
            .is_null()
    );
}

fn subagent(all: &[Value], title: &str) -> Value {
    all.iter()
        .filter(|e| e["type"] == "subagent.updated" && e["payload"]["title"] == title)
        .last()
        .unwrap_or_else(|| panic!("no subagent {title}"))["payload"]
        .clone()
}

fn waits_for(all: &[Value]) -> Vec<String> {
    last(all, "provider-thread.updated")
        .and_then(|p| p["pendingBackgroundTasks"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|task| task["description"].as_str().map(str::to_owned))
        .collect()
}

/// Subagents that go on once Claude replied keep the run open. One is stopped
/// alone, the other asks in its own name and reports.
#[tokio::test(flavor = "multi_thread")]
async fn one_subagent_is_stopped_and_the_other_goes_on() {
    let server = start_claude_acp(
        "claude-acp-stop-one",
        // Subagents are waited for as long as they work.
        &[("DOMOVOI_CLAUDE_COMMAND_WAIT_MS", "300")],
    );
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "BGAGENT",
    )
    .await;
    let request = pending_request(&mut ws, "what the subagent asks").await;
    let all = until(&mut ws, "t1", "the wait for both", |all| {
        waits_for(all).len() == 2
    })
    .await;
    let card = items(&all, "approval_request").pop().unwrap();
    assert!(
        card["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("Check the tests"),
        "{card}"
    );

    let stop = |id: &Value| json!({ "type": "subagent.stop", "commandId": fresh_id("stop"), "threadId": "t1", "subagentId": id });
    let look = subagent(&all, "Look around");
    let r = call(
        &mut ws,
        &fresh_id("r"),
        "orchestration.dispatchCommand",
        stop(&look["id"]),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the stopped subagent", |all| {
        subagent(all, "Look around")["status"] == "cancelled"
    })
    .await;
    let cancels = sent(&server, "session/cancel");
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0]["sessionId"], "agent-look");
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let now = events(&mut ws, &fresh_id("e"), "t1").await;
    assert_eq!(subagent(&now, "Check the tests")["status"], "running");
    assert_eq!(run_status(&now, 1).as_deref(), Some("running"));
    assert_eq!(waits_for(&now), ["Check the tests"]);
    drop(all);

    respond(&mut ws, &request, json!({ "decision": "accept" })).await;
    let all = until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    let tests = subagent(&all, "Check the tests");
    assert_eq!(
        (tests["status"].as_str(), tests["result"].as_str()),
        (Some("completed"), Some("The tests pass."))
    );
    assert_eq!(
        said_in(&all, "run:thread:t1:ordinal:1"),
        ["Waiting on the agents.", "All is well."]
    );
    assert!(run_status(&all, 2).is_none(), "one run for all of it");
    assert!(waits_for(&all).is_empty());
}

/// A message sent while Claude only waits for its subagents reaches it at once,
/// in the same run; a stop then ends them all.
#[tokio::test(flavor = "multi_thread")]
async fn claude_is_told_more_while_its_subagents_work() {
    let server = start_claude_acp("claude-acp-steer-wait", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(
        &mut ws,
        &workspace,
        "approval-required",
        "default",
        "BGAGENT",
    )
    .await;
    until(&mut ws, "t1", "the wait for both", |all| {
        waits_for(all).len() == 2
    })
    .await;
    say(
        &mut ws,
        2,
        "hello",
        json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the answer", |all| {
        said_in(all, "run:thread:t1:ordinal:1").len() == 2
    })
    .await;
    assert_eq!(
        said_in(&all, "run:thread:t1:ordinal:1"),
        ["Waiting on the agents.", "Done."]
    );
    assert_eq!(sent(&server, "session/prompt").len(), 2);
    until(&mut ws, "t1", "the wait again", |all| {
        waits_for(all).len() == 2 && run_status(all, 1).as_deref() == Some("running")
    })
    .await;

    let r = call(&mut ws, "stop", "orchestration.dispatchCommand",
        json!({ "type": "run.interrupt", "commandId": "stop", "threadId": "t1", "runId": "run:thread:t1:ordinal:1" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the stopped run", |all| {
        run_status(all, 1).as_deref() == Some("interrupted")
    })
    .await;
    for title in ["Look around", "Check the tests"] {
        assert_eq!(subagent(&all, title)["status"], "interrupted", "{title}");
    }
}
