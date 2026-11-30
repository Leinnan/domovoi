//! Claude Code through its ACP adapter (`claude-agent-acp`), against a
//! scripted stand-in for the adapter: what Domovoi starts it with, who it
//! lets pay, and how its turns are recorded.
//!
//! The stand-in answers as adapter 0.113.0 does (its messages were taken from
//! the adapter's source and from the real one asked without a prompt). What a
//! model would decide is scripted by a word in the message.

use super::*;

/// The adapter's stand-in. `--version` and `--cli` (Claude Code itself: `-p`
/// text generation) as the real one takes them; else ACP on stdio.
///
/// Who is signed in is `out/claude-account`: `api_key` (the default),
/// `subscription`, `enterprise` or `none`; a credential in the environment
/// (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`) wins, as it does for
/// Claude Code. With `--hide-claude-auth` a subscription is refused.
///
/// Every start and every request is appended to `out/claude-acp.log`.
pub const FAKE: &str = r##"#!/usr/bin/python3
import json, os, sys, time, uuid

out = os.environ["FAKE_CLAUDE_OUT"]
VERSION = "0.113.0"

def log(entry):
    with open(os.path.join(out, "claude-acp.log"), "a") as f:
        f.write(json.dumps(entry) + "\n")

def account():
    if os.environ.get("ANTHROPIC_API_KEY"):
        return "api_key"
    if os.environ.get("CLAUDE_CODE_OAUTH_TOKEN"):
        return "token"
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
    if "-p" in args:
        # Text generation: answer the JSON schema's keys.
        schema = json.loads(args[args.index("--json-schema") + 1])
        prompt = sys.stdin.read()
        keys = list(schema["properties"].keys())
        open(os.path.join(out, "textgen-" + "-".join(keys) + ".txt"), "w").write(prompt)
        answers = {"title": "Generated Title", "needsRefinement": False, "branch": "add-search", "subject": "Add the search bar", "body": "- search"}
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
        self.mode = "auto"
        self.model = "default"
        self.options = {"effort": "default", "fast": "off", "ultracode": "off"}

    def modes(self):
        return [{"id": i, "name": n, "description": n} for i, n in MODES if i != "bypassPermissions" or self.bypass]

    def config(self):
        select = lambda id, cat, cur, vals: {"id": id, "name": id.title(), "category": cat, "type": "select", "currentValue": cur, "options": [{"value": v, "name": v} for v in vals]}
        listed = [select("model", "model", self.model, ["default", "opus", "sonnet", "haiku"]),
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
    # The real adapter was seen to send what the hook says first; its source has it second.
    first = response is not None and name == "Bash"
    if first:
        update(sid, hook)
    update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed" if failed else "completed", "rawOutput": raw_output,
        "content": [text_block(shown)] if shown else [], "_meta": meta})
    if response is not None and not first:
        update(sid, hook)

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
        # A subagent started in the background: Claude's reply ends, and the
        # prompt stays open until the agent reports (when FINISH is steered in).
        tool(sid, "toolu_bg", "Agent", "Look around", "think", {"description": "Look around", "prompt": "List the files", "run_in_background": True}, [text_block("List the files")])
        tool_done(sid, "toolu_bg", "Agent", "Async agent launched successfully. (This tool result is internal metadata.)\nagentId: abc123",
            {"status": "async_launched", "isAsync": True, "agentId": "abc123", "description": "Look around", "prompt": "List the files"})
        say(sid, "Waiting on the agent.")
        tool(sid, "toolu_bls", "Bash", "ls", "execute", {"command": "ls"}, [], parent="toolu_bg")
        tool_done(sid, "toolu_bls", "Bash", "a.txt", {"stdout": "a.txt", "stderr": "", "interrupted": False}, parent="toolu_bg")
        say(sid, "Looking.", "msg_child", parent="toolu_bg")
        steered = yield ("steer",)
        say(sid, "The agent found a.txt.", "msg_2")
        return "end_turn"
    if "BGSHELL" in text:
        tool(sid, "toolu_sh", "Bash", "make", "execute", {"command": "make", "description": "Build it", "run_in_background": True}, [text_block("Build it")])
        tool_done(sid, "toolu_sh", "Bash", "Command running in background with ID: bsh1. You will be notified when it completes.",
            {"stdout": "", "stderr": "", "interrupted": False, "backgroundTaskId": "bsh1"})
        say(sid, "Building in the background.")
        update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000, "cost": {"amount": 0.01, "currency": "USD"}})
        # After the prompt resolved, the command reports and Claude says how
        # it went, in a turn of its own that no prompt holds.
        state["after"] = lambda: (time.sleep(1.0), say(sid, "The build passed.", "msg_2"),
            update(sid, {"sessionUpdate": "usage_update", "used": 1100, "size": 200000, "cost": {"amount": 0.02, "currency": "USD"}, "_meta": {"_claude/origin": {"kind": "task-notification"}}}))
        return "end_turn"
    if "AGENT" in text:
        # A subagent that looks around and reports.
        tool(sid, "toolu_task", "Task", "Find files", "think", {"description": "Find files", "prompt": "List the files here"}, [text_block("List the files here")])
        say(sid, "Looking around.", "msg_child", parent="toolu_task")
        tool(sid, "toolu_ls", "Bash", "ls", "execute", {"command": "ls"}, [], parent="toolu_task")
        tool_done(sid, "toolu_ls", "Bash", "a.txt", {"stdout": "a.txt", "stderr": "", "interrupted": False}, parent="toolu_task")
        yield ("steer",)
        # The tool's own result frames the report for the model; what the agent said is in the hook's.
        tool_done(sid, "toolu_task", "Task", [{"type": "text", "text": "[Subagent hand-back] The text below is the final report of a subagent. The report follows:\n  The files are a.txt.\nagentId: abc123"}],
            {"status": "completed", "content": [{"type": "text", "text": "The files are a.txt."}], "agentId": "abc123"}, shown="The files are a.txt.")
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
    open(os.path.join(out, "user.json"), "w").write(json.dumps(state["blocks"]))
    say(sid, "Done.")
    return "end_turn"

def finish(how):
    """Resolves the open prompt."""
    pid, sid = state["prompt"]
    state["turn"] = state["prompt"] = state["waiting"] = None
    if isinstance(how, dict):
        send({"id": pid, "error": how})
    else:
        update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000, "cost": {"amount": 0.01, "currency": "USD"}})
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

for line in sys.stdin:
    m = json.loads(line)
    method, id, params = m.get("method"), m.get("id"), m.get("params") or {}
    if method:
        log({"method": method, "params": params})
    if method == "initialize":
        state["cursors"] = "cursors" in params.get("clientCapabilities", {}).get("session", {})
        methods = [] if GUARDED else [{"id": "claude-ai-login", "name": "Claude Subscription", "description": "Use Claude subscription ", "type": "terminal",
            "args": ["--cli", "auth", "login", "--claudeai"], "_meta": {"terminal-auth": {"command": sys.argv[0], "args": ["--cli", "auth", "login", "--claudeai"], "label": "Claude Login"}}}]
        flags = ["--hide-claude-auth"] if GUARDED else []
        methods.append({"id": "console-login", "name": "Anthropic Console", "description": "Use Anthropic Console (API usage billing)", "type": "terminal",
            "args": ["--cli", "auth", "login", "--console"], "_meta": {"terminal-auth": {"command": sys.argv[0], "args": flags + ["--cli", "auth", "login", "--console"], "label": "Anthropic Console Login"}}})
        result(id, {"protocolVersion": 1,
            "agentCapabilities": {"_meta": {"claudeCode": {"promptQueueing": True}, "authStatus": {}}, "promptCapabilities": {"image": True, "embeddedContext": True},
                "mcpCapabilities": {"http": True, "sse": True, "acp": True}, "auth": {"logout": {}, "status": {}}, "loadSession": True,
                "sessionCapabilities": {"close": {}, "fork": {}, "list": {}, "resume": {}, "systemPrompt": {"mode": {"override": {}}}}},
            "agentInfo": {"name": "@agentclientprotocol/claude-agent-acp", "title": "Claude Agent", "version": VERSION},
            "authMethods": methods, "_meta": {"steering": {"supported": True}}})
        named, status = auth_status()
        note("_auth/status_update", {"authStatus": named})
        note("auth/status_update", status)
    elif method == "auth/status":
        result(id, auth_status()[1])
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
        result(id, sessions[sid].opened())
        update(sid, {"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "review", "description": "Review a pull request", "input": {"hint": "<number>"}}, {"name": "mcp", "description": "Manage MCP servers", "input": None}]})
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
            # A model's full id is taken, and named by its alias when it has one.
            s.model = {"claude-haiku-5-5": "haiku", "claude-opus-5-5": "opus", "claude-sonnet-5-5": "sonnet"}.get(value, value)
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
        state["prompt"] = (id, sid)
        state["turn"] = turn(sid, text)
        advance()
    elif method == "_session/steering":
        if state["turn"] is not None and state["waiting"] == ("steer",):
            result(id, {"outcome": "injected"})
            advance(params)
        elif state["turn"] is not None:
            result(id, {"outcome": "injected"})
        else:
            result(id, {"outcome": "promptRequired", "reason": "noRunningTurn"})
    elif method == "session/cancel":
        if state["turn"] is not None:
            state["turn"].close()
            finish("cancelled")
    elif method in ("session/close", "session/set_title"):
        result(id, {})
    elif method is None and id is not None:
        # An answer to what the turn asked.
        if state["turn"] is not None and state["waiting"] == ("answer", id):
            advance(m)
    elif id is not None:
        error(id, -32601, "\"Method not found\": " + method, {"method": method})
"##;

/// A server whose Claude runs through the adapter's stand-in, with more
/// variables in its environment.
pub fn start_claude_acp(name: &str, env: &[(&str, &str)]) -> Server {
    // Where `start_with_env` puts the stand-ins.
    let dir = std::env::temp_dir().join(format!("domovoi-provider-turns-{name}-{}", std::process::id()));
    let adapter = dir.join("claude-agent-acp").to_string_lossy().into_owned();
    let mut all = vec![("DOMOVOI_CLAUDE_ACP_BINARY", adapter.as_str())];
    all.extend_from_slice(env);
    start_with_env(name, false, &all)
}

/// What the stand-in logged: its starts, and each request it was sent.
pub fn adapter_log(server: &Server) -> Vec<Value> {
    std::fs::read_to_string(server.dir.join("out").join("claude-acp.log")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The requests of `method` the stand-in was sent.
fn sent(server: &Server, method: &str) -> Vec<Value> {
    adapter_log(server).into_iter().filter(|m| m["method"] == method).map(|m| m["params"].clone()).collect()
}

/// The stand-in's ACP starts (not its `--cli` runs): their arguments.
fn starts(server: &Server) -> Vec<Value> {
    adapter_log(server).into_iter().filter(|m| m.get("argv").is_some()).collect()
}

fn sign_in_as(server: &Server, account: &str) {
    std::fs::write(server.dir.join("out").join("claude-account"), account).unwrap();
}

async fn claude_entry(ws: &mut Ws) -> Value {
    let r = call(ws, &fresh_id("p"), "server.refreshProviders", json!({ "instanceId": "claudeAgent" })).await;
    r["exit"]["value"]["providers"].as_array().unwrap().iter().find(|p| p["instanceId"] == "claudeAgent").cloned().unwrap_or_else(|| panic!("no Claude entry: {r}"))
}

async fn settings(ws: &mut Ws, patch: Value) {
    let r = call(ws, &fresh_id("s"), "server.updateSettings", json!({ "patch": patch })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// Project `p1` and thread `t1` on Claude in `runtime` mode, whose first message says `text`.
async fn launch(ws: &mut Ws, workspace: &std::path::Path, runtime: &str, interaction: &str, text: &str) {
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
    all.iter().filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "error").last().map(|e| e["payload"]["failure"].clone()).unwrap_or(Value::Null)
}

/// The adapter is asked who is signed in, guarded and without a session; a
/// claude.ai subscription is named and not used, until settings allow it.
#[tokio::test(flavor = "multi_thread")]
async fn the_adapter_says_who_is_signed_in_and_a_subscription_waits_for_leave() {
    let server = start_claude_acp("claude-acp-account", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;

    let p = claude_entry(&mut ws).await;
    assert_eq!((p["status"].as_str(), p["installed"].as_bool(), p["version"].as_str()), (Some("ready"), Some(true), Some("0.113.0")), "{p}");
    assert_eq!(p["auth"], json!({ "status": "authenticated", "type": "apiKey", "label": "Anthropic API key (ANTHROPIC_API_KEY)" }), "API billing is used as it is");
    assert!(p["models"].as_array().is_some_and(|m| m.iter().any(|m| m["slug"] == "claude-haiku-5-5")), "the bundled models");
    let asked = starts(&server);
    assert!(asked.iter().all(|s| s["argv"] == json!(["--hide-claude-auth"])), "asked guarded: {asked:?}");
    assert!(sent(&server, "session/new").is_empty() && sent(&server, "session/prompt").is_empty(), "no session is opened to ask");

    sign_in_as(&server, "subscription");
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["status"].as_str(), p["auth"]["status"].as_str(), p["auth"]["label"].as_str()), (Some("error"), Some("unauthenticated"), Some("Claude Max Subscription")), "{p}");
    assert!(p["message"].as_str().unwrap().contains("claude.ai subscription"), "{p}");
    assert!(p["auth"].get("email").is_none(), "the account's address is not passed on: {p}");

    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["status"].as_str(), p["auth"]["status"].as_str(), p["auth"]["type"].as_str()), (Some("ready"), Some("authenticated"), Some("claude.ai")), "{p}");

    sign_in_as(&server, "none");
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["status"].as_str(), p["auth"]["status"].as_str()), (Some("error"), Some("unauthenticated")), "{p}");
    assert!(p["message"].as_str().unwrap().contains("--cli auth login --console"), "how to sign in: {p}");

    sign_in_as(&server, "enterprise");
    settings(&mut ws, json!({ "claudeSubscriptionUse": "never" })).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["status"].as_str(), p["auth"]["label"].as_str()), (Some("ready"), Some("Claude Enterprise Subscription")), "an Enterprise plan is not held back: {p}");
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

    // `never` (the default): the adapter refuses the session, guarded.
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    let all = until(&mut ws, "t1", "the refused run", |all| run_status(all, 1).as_deref() == Some("failed")).await;
    assert!(failure_of(&all)["message"].as_str().unwrap_or_default().contains("does not use unless you allow it"), "{}", failure_of(&all));
    assert!(starts(&server).iter().all(|s| s["argv"] == json!(["--hide-claude-auth"])), "{:?}", starts(&server));
    assert!(sent(&server, "session/prompt").is_empty(), "nothing was asked of a model");
    assert!(adapter_log(&server).iter().all(|m| m.get("cli").is_none()), "nor written by one: {:?}", adapter_log(&server));

    // `attended`: the turn someone sends runs, on a launch that is not guarded.
    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    say(&mut ws, 2, "hello again", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the attended run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    assert_eq!(starts(&server).last().unwrap()["argv"], json!([]), "not guarded for a person's turn");
    assert_eq!(sent(&server, "session/prompt").len(), 1);

    // What no one attends is still refused: a scheduled task's run of the same thread.
    let task = json!({ "id": "nightly", "title": "Nightly", "prompt": "hello from the schedule", "enabled": true, "projectId": "p1", "threadMode": "continue", "threadId": "t1",
        "schedule": { "type": "interval", "everyMs": 7_200_000 }, "workspaceStrategy": { "type": "root" },
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" }, "runtimeMode": "approval-required", "interactionMode": "default" });
    let r = call(&mut ws, "task", "scheduledTasks.upsert", task).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(&mut ws, "run1", "scheduledTasks.runNow", json!({ "id": "nightly" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let all = until(&mut ws, "t1", "the schedule's refused run", |all| run_status(all, 3).as_deref() == Some("failed")).await;
    assert!(failure_of(&all)["message"].as_str().unwrap_or_default().contains("only the turns you send yourself"), "{}", failure_of(&all));
    assert_eq!(starts(&server).last().unwrap()["argv"], json!(["--hide-claude-auth"]), "the same thread, guarded for what no one attends");
    assert_eq!(sent(&server, "session/prompt").len(), 1, "no prompt of the schedule's reached a model");

    // `always`: the schedule runs too.
    settings(&mut ws, json!({ "claudeSubscriptionUse": "always" })).await;
    let r = call(&mut ws, "run2", "scheduledTasks.runNow", json!({ "id": "nightly" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the schedule's run", |all| run_status(all, 4).as_deref() == Some("completed")).await;
    assert_eq!(starts(&server).last().unwrap()["argv"], json!([]));
    assert_eq!(sent(&server, "session/prompt").len(), 2);
    let runs: Vec<Value> = all.iter().filter(|e| e["type"] == "run.created").map(|e| e["payload"]["attended"].clone()).collect();
    assert_eq!(runs, [json!(true), json!(true), Value::Null], "a run says whether someone is behind it: {runs:?}");
}

/// The adapter's starts for a thread's session (the provider check's have no thread).
fn session_starts(server: &Server) -> Vec<Value> {
    starts(server).into_iter().filter(|s| s["env"].get("DOMOVOI_THREAD_ID").is_some()).collect()
}

fn items(all: &[Value], ty: &str) -> Vec<Value> {
    all.iter().filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == ty).map(|e| e["payload"].clone()).collect()
}

/// What the stand-in was answered for each permission it asked: (tool call, option chosen).
fn answers(server: &Server) -> Vec<(String, Value)> {
    std::fs::read_to_string(server.dir.join("out").join("claude-acp-answers.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|a| (a["tool"].as_str().unwrap_or_default().to_owned(), a["answer"]["result"]["outcome"].clone()))
        .collect()
}

async fn pending_request(ws: &mut Ws, what: &str) -> Value {
    let all = until(ws, "t1", what, |all| all.iter().filter(|e| e["type"] == "runtime-request.updated").last().is_some_and(|e| e["payload"]["status"] == "pending")).await;
    all.iter().filter(|e| e["type"] == "runtime-request.updated").last().unwrap()["payload"].clone()
}

/// What the pending request asks, as its card says it.
async fn prompt_of(ws: &mut Ws, request: &Value) -> String {
    let all = events(ws, &fresh_id("e"), "t1").await;
    let card = items(&all, "approval_request").into_iter().filter(|item| item["requestId"] == request["id"]).last().unwrap_or_else(|| panic!("no card for {request}"));
    card["prompt"].as_str().unwrap_or_default().to_owned()
}

async fn respond(ws: &mut Ws, request: &Value, fields: Value) {
    let mut command = json!({ "type": "runtime-request.respond", "commandId": fresh_id("answer"), "threadId": "t1", "requestId": request["id"] });
    command.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    let r = call(ws, &fresh_id("r"), "orchestration.dispatchCommand", command).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// A session opens as Claude Code's own, with Domovoi's additions beside it:
/// its system prompt appended to, Domovoi's tools over HTTP, the thread's
/// mode, model and options written before the prompt, and nothing of a
/// parent Claude Code session or of the Agent SDK's name in its environment.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_opens_in_the_thread_s_mode_with_its_model_and_options() {
    let server = start_claude_acp("claude-acp-open", &[("CLAUDECODE", "1"), ("CLAUDE_CODE_ENTRYPOINT", "sdk-ts"), ("CLAUDE_CODE_SESSION_ID", "parent")]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "hello").await;
    let all = until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    assert!(all.iter().any(|e| says(e, "Done.")), "the reply");

    let started = session_starts(&server);
    assert_eq!(started.len(), 1, "{started:?}");
    let env = &started[0]["env"];
    assert_eq!(started[0]["argv"], json!(["--hide-claude-auth"]), "guarded by default");
    assert_eq!((env["CLAUDE_AGENT_ACP_PROTOCOL"].as_str(), env["DOMOVOI_THREAD_ID"].as_str()), (Some("v1"), Some("t1")));
    for inherited in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID"] {
        assert!(env.get(inherited).is_none(), "{inherited} is a parent session's: {env}");
    }
    assert_eq!(started[0]["cwd"].as_str().map(std::path::Path::new).and_then(|p| p.canonicalize().ok()), Some(workspace.clone()));

    let init = &sent(&server, "initialize").last().cloned().unwrap();
    assert_eq!((init["protocolVersion"].as_u64(), init["clientInfo"]["name"].as_str()), (Some(1), Some("domovoi")));
    assert_eq!(init["clientCapabilities"]["elicitation"], json!({ "form": {} }));

    let opened = &sent(&server, "session/new")[0];
    let options = &opened["_meta"]["claudeCode"]["options"];
    assert_eq!((options["allowDangerouslySkipPermissions"].as_bool(), options["forwardSubagentText"].as_bool()), (Some(false), Some(true)), "no full access for a thread that asks");
    let allowed: Vec<&str> = options["allowedTools"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!allowed.is_empty() && allowed.iter().all(|t| t.starts_with("mcp__domovoi__")), "Domovoi's read-only tools: {allowed:?}");
    assert_eq!(opened["systemPrompt"]["mode"], "append", "Claude Code's own prompt stays");
    assert!(opened["systemPrompt"]["content"][0]["text"].as_str().is_some_and(|t| t.contains("Domovoi")), "{}", opened["systemPrompt"]);
    let mcp = &opened["mcpServers"][0];
    assert_eq!((mcp["type"].as_str(), mcp["name"].as_str()), (Some("http"), Some("domovoi")));
    assert!(mcp["headers"][0]["value"].as_str().is_some_and(|v| v.starts_with("Bearer ")));

    assert_eq!(sent(&server, "session/set_title").iter().map(|t| t["title"].clone()).collect::<Vec<_>>(), [json!("Claude")], "the thread's title, so the adapter asks a model for none");
    assert_eq!(sent(&server, "session/set_mode").iter().map(|m| m["modeId"].clone()).collect::<Vec<_>>(), [json!("default")], "the thread's mode, not Claude Code's default");
    let written: Vec<(String, String)> = sent(&server, "session/set_config_option").iter().map(|o| (o["configId"].as_str().unwrap().to_owned(), o["value"].as_str().unwrap().to_owned())).collect();
    assert_eq!(written, [("model".to_owned(), "claude-haiku-5-5".to_owned()), ("effort".to_owned(), "high".to_owned())], "fast mode is not this model's to set");
    let prompt = &sent(&server, "session/prompt")[0]["prompt"];
    assert_eq!(*prompt, json!([{ "type": "text", "text": "hello" }]), "the message as it was written");
    let usage = all.iter().filter(|e| e["type"] == "provider-turn.updated").filter_map(|e| e["payload"].get("tokenUsage")).last().expect("token usage");
    assert_eq!((usage["usedTokens"].as_u64(), usage["maxTokens"].as_u64(), usage["cachedInputTokens"].as_u64()), (Some(1000), Some(200_000), Some(800)));

    // The next turn takes the same process; nothing is written twice.
    say(&mut ws, 2, "hello again", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    assert_eq!(session_starts(&server).len(), 1);
    assert_eq!(sent(&server, "session/set_config_option").len(), 2);

    // Full access needs a session opened for it: the same one, resumed.
    let r = call(&mut ws, "mode", "orchestration.dispatchCommand", json!({ "type": "thread.runtime-mode.set", "commandId": "mode-1", "threadId": "t1", "runtimeMode": "full-access" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(&mut ws, 3, "now freely", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the third run", |all| run_status(all, 3).as_deref() == Some("completed")).await;
    assert_eq!(session_starts(&server).len(), 2);
    let resumed = sent(&server, "session/resume");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["sessionId"], all.iter().filter(|e| e["type"] == "provider-thread.updated").last().unwrap()["payload"]["nativeThreadRef"]["nativeId"], "the thread's session");
    assert_eq!(resumed[0]["_meta"]["claudeCode"]["options"]["allowDangerouslySkipPermissions"], true);
    assert_eq!(sent(&server, "session/set_mode").last().unwrap()["modeId"], "bypassPermissions");
    assert!(sent(&server, "session/load").is_empty(), "a session is resumed, not replayed");
    assert!(all.iter().all(|e| !says(e, "an earlier message")), "nothing of a replay is the thread's");
}

/// Claude's tool calls are recorded as Claude Code's own, and what it asks
/// about is the user's to answer.
#[tokio::test(flavor = "multi_thread")]
async fn tool_calls_are_recorded_as_claude_code_s_and_a_command_asks_first() {
    let server = start_claude_acp("claude-acp-tools", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "TOOLS please").await;
    let request = pending_request(&mut ws, "the approval").await;
    assert_eq!((request["kind"].as_str(), prompt_of(&mut ws, &request).await.as_str()), (Some("command"), "rm -rf build"), "{request}");
    respond(&mut ws, &request, json!({ "decision": "accept" })).await;
    let all = until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;

    let commands = items(&all, "command_execution");
    let ls = commands.iter().filter(|c| c["input"] == "ls").last().expect("the listing");
    assert_eq!((ls["output"].as_str(), ls["status"].as_str()), (Some("a.txt"), Some("completed")), "{ls}");
    let edit = items(&all, "file_change").into_iter().filter(|e| e["fileName"] == "a.txt").last().expect("the edit");
    assert_eq!((edit["oldStr"].as_str(), edit["newStr"].as_str(), edit["status"].as_str()), (Some("a"), Some("b"), Some("completed")));
    let tools = items(&all, "dynamic_tool");
    let named = |name: &str| tools.iter().filter(|t| t["toolName"] == name).last().cloned().unwrap_or_else(|| panic!("no {name} call: {tools:?}"));
    assert_eq!(named("Read")["status"], "completed");
    assert_eq!((named("mcp__github__get_issue")["status"].as_str(), named("mcp__github__get_issue")["output"].as_str()), (Some("completed"), Some("Issue 7")));
    let search = all.iter().filter(|e| e["type"] == "turn-item.updated" && e["payload"]["nativeItemRef"]["nativeId"] == "toolu_s1").last().expect("the search");
    assert_eq!(search["payload"]["status"], "failed", "{search}");
    assert_eq!(answers(&server), [("toolu_b2".to_owned(), json!({ "outcome": "selected", "optionId": "allow-once" }))]);
    assert!(all.iter().any(|e| says(e, "Let me look.")) && all.iter().any(|e| says(e, "Removed it.")), "what it said before and after");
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
    let item = items(&all, "user_input_request").last().cloned().expect("the question's item");
    assert_eq!(item["requestId"], request["id"]);
    assert_eq!((item["questions"][0]["id"].as_str(), item["questions"][0]["question"].as_str(), item["questions"][0]["header"].as_str()), (Some("question_0"), Some("Which database?"), Some("DB")));
    assert_eq!(item["questions"][0]["options"][1], json!({ "label": "SQLite", "description": "A file" }));
    assert_eq!(item["questions"][1]["multiSelect"], true);

    respond(&mut ws, &request, json!({ "answers": { "question_0": ["Postgres"], "question_1": ["Auth", "A ledger"] } })).await;
    until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    let got: Value = serde_json::from_str(&std::fs::read_to_string(server.dir.join("out").join("answer.json")).unwrap()).unwrap();
    assert_eq!(got, json!({ "action": "accept", "content": { "question_0": "Postgres", "question_1": ["Auth"], "question_1_custom": "A ledger" } }));
    let all = events(&mut ws, "final", "t1").await;
    let resolved = all.iter().filter(|e| e["type"] == "runtime-request.updated").last().unwrap();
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
    let all = until(&mut ws, "t1", "the run", |all| run_status(all, 1).is_some_and(|s| matches!(s.as_str(), "completed" | "failed" | "interrupted"))).await;
    assert_eq!(run_status(&all, 1).as_deref(), Some("completed"), "a plan handed over is a turn that ended well");
    assert_eq!(sent(&server, "session/set_mode")[0]["modeId"], "plan");
    let todo = items(&all, "todo_list");
    assert_eq!(todo.last().expect("the to-do list")["steps"][0], json!({ "id": "step-1", "text": "Read code", "status": "completed" }));
    let proposed = items(&all, "proposed_plan").last().cloned().expect("a proposed plan");
    assert_eq!((proposed["markdown"].as_str(), proposed["streaming"].as_bool()), (Some("Plan:\n1. Do it"), Some(false)));
    assert!(!items(&all, "dynamic_tool").iter().any(|item| item["toolName"] == "ExitPlanMode"), "leaving plan mode is no tool call of the thread's");
    assert!(items(&all, "approval_request").is_empty(), "and no approval: the plan is the question");
    assert_eq!(answers(&server), [("toolu_plan".to_owned(), json!({ "outcome": "selected", "optionId": "reject" }))], "Claude keeps planning");

    let r = call(&mut ws, "3", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c3", "threadId": "t1", "createdBy": "user", "creationSource": "web", "dispatchMode": { "type": "queue_after_active" },
        "messageId": "m2", "text": "Implement the plan.", "attachments": [], "sourcePlanRef": { "threadId": "t1", "planId": proposed["planId"] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the implementing run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    assert_eq!(sent(&server, "session/set_mode").last().unwrap()["modeId"], "bypassPermissions", "out of plan mode, into the thread's");
    assert_eq!(session_starts(&server).len(), 1, "in the same session");
}

/// A message sent during a turn reaches it, and a stop ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_steer_reaches_the_running_turn_and_a_stop_ends_it() {
    let server = start_claude_acp("claude-acp-steer", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "WAIT for me").await;
    until(&mut ws, "t1", "the reply to start", |all| all.iter().any(|e| says(e, "Working on it"))).await;
    say(&mut ws, 2, "use tabs", json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" })).await;
    let all = until(&mut ws, "t1", "the steered run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    assert!(all.iter().any(|e| says(e, "Steered: use tabs")), "the steer landed in the turn");
    let steer = &sent(&server, "_session/steering")[0];
    assert_eq!(steer["prompt"], json!([{ "type": "text", "text": "use tabs" }]));
    assert!(!all.iter().any(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2), "no run of its own");

    say(&mut ws, 3, "WAIT again", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second reply", |all| all.iter().filter(|e| says(e, "Working on it")).count() >= 1 && run_status(all, 2).as_deref() == Some("running")).await;
    let r = call(&mut ws, "stop", "orchestration.dispatchCommand", json!({ "type": "thread.stop", "commandId": "stop-1", "threadId": "t1" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the stopped run", |all| run_status(all, 2).as_deref() == Some("interrupted")).await;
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
    let parent = until(&mut ws, "t1", "the subagent's work", |all| all.iter().any(|e| e["type"] == "subagent.updated")).await;
    let sub = parent.iter().filter(|e| e["type"] == "subagent.updated").last().unwrap()["payload"].clone();
    assert_eq!((sub["status"].as_str(), sub["prompt"].as_str(), sub["title"].as_str()), (Some("running"), Some("List the files here"), Some("Find files")));
    let child = sub["childThreadId"].as_str().unwrap().to_owned();
    let work = until(&mut ws, &child, "the child's command", |all| all.iter().any(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "command_execution" && e["payload"]["status"] == "completed")).await;
    let created = work.iter().find(|e| e["type"] == "thread.created").unwrap();
    assert_eq!((created["payload"]["lineage"]["relationshipToParent"].as_str(), created["payload"]["lineage"]["parentThreadId"].as_str()), (Some("subagent"), Some("t1")));
    let texts: Vec<&str> = work.iter().filter(|e| e["type"] == "message.updated").filter_map(|e| e["payload"]["text"].as_str()).collect();
    assert_eq!(texts, ["List the files here", "Looking around."]);
    let ls = work.iter().filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "command_execution").last().unwrap();
    assert_eq!((ls["payload"]["input"].as_str(), ls["payload"]["output"].as_str()), (Some("ls"), Some("a.txt")));

    // It reports, and Claude goes on.
    say(&mut ws, 2, "go on", json!({ "type": "steer_active", "targetRunId": "run:thread:t1:ordinal:1" })).await;
    let all = until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    let sub = all.iter().filter(|e| e["type"] == "subagent.updated").last().unwrap()["payload"].clone();
    assert_eq!((sub["status"].as_str(), sub["result"].as_str()), (Some("completed"), Some("The files are a.txt.")));
    assert!(!all.iter().any(|e| e["type"] == "message.updated" && e["payload"]["text"] == "Looking around."), "the subagent's words stay out of the parent");
    assert!(all.iter().any(|e| says(e, "Found them.")));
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
    let waiting = until(&mut ws, "t1", "the background command", |all| all.iter().any(|e| says(e, "Building in the background."))).await;
    assert_ne!(run_status(&waiting, 1).as_deref(), Some("completed"), "the run waits for the report");
    let all = until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    assert_eq!(said_in(&all, "run:thread:t1:ordinal:1"), ["Building in the background.", "The build passed."], "both are the run's");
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
    launch(&mut ws, &workspace, "approval-required", "default", "LIMIT reached").await;
    let all = until(&mut ws, "t1", "the limited run", |all| run_status(all, 1).as_deref() == Some("failed")).await;
    let failure = failure_of(&all);
    assert_eq!((failure["class"].as_str(), failure["message"].as_str()), (Some("usage_limit"), Some("You've hit your session limit")), "{failure}");
    assert!(failure["resetAt"].is_string(), "{failure}");
    let claude = claude_entry(&mut ws).await;
    let windows: Vec<(&str, f64)> = claude["usageLimits"]["windows"].as_array().expect("usage limits").iter().map(|w| (w["id"].as_str().unwrap(), w["usedPercent"].as_f64().unwrap())).collect();
    assert_eq!(windows, [("seven_day", 97.0), ("five_hour", 100.0)]);
    assert!(adapter_log(&server).iter().all(|m| m["method"] != "get_usage" && m.get("cli").is_none()), "no account read beside the turn");

    // Another kind of failure says what Claude Code said.
    say(&mut ws, 2, "BROKE", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the unpaid run", |all| run_status(all, 2).as_deref() == Some("failed")).await;
    assert_eq!(failure_of(&all)["message"], "Credit balance is too low");
}

/// What is allowed for the thread is not asked again, and is kept by
/// Domovoi: Claude is never told to write rules of its own.
#[tokio::test(flavor = "multi_thread")]
async fn allowed_for_the_thread_is_not_asked_again_and_claude_writes_no_rule() {
    let server = start_claude_acp("claude-acp-allow", &[]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "approval-required", "default", "RUNTWICE").await;
    let first = pending_request(&mut ws, "the first command").await;
    assert_eq!(prompt_of(&mut ws, &first).await, "make test");
    respond(&mut ws, &first, json!({ "decision": "acceptForSession" })).await;
    // The same command again is not asked about; another one is.
    let all = until(&mut ws, "t1", "the other command", |all| all.iter().filter(|e| e["type"] == "runtime-request.updated").last().is_some_and(|e| e["payload"]["status"] == "pending" && e["payload"]["id"] != first["id"])).await;
    let second = all.iter().filter(|e| e["type"] == "runtime-request.updated").last().unwrap()["payload"].clone();
    assert_eq!(prompt_of(&mut ws, &second).await, "make clean");
    respond(&mut ws, &second, json!({ "decision": "decline" })).await;
    until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    let once = json!({ "outcome": "selected", "optionId": "allow-once" });
    assert_eq!(answers(&server), [("toolu_run1".to_owned(), once.clone()), ("toolu_run2".to_owned(), once.clone()), ("toolu_run3".to_owned(), json!({ "outcome": "selected", "optionId": "reject" }))]);

    // The thread's later sessions allow it too (a command is matched by Domovoi, not handed to Claude as a rule).
    let r = call(&mut ws, "fs", "orchestration.forceStopThread", json!({ "threadId": "t1" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(&mut ws, 2, "RUNTWICE", json!({ "type": "queue_after_active" })).await;
    let third = until(&mut ws, "t1", "the other command again", |all| all.iter().filter(|e| e["type"] == "runtime-request.updated").last().is_some_and(|e| e["payload"]["status"] == "pending")).await;
    let third = third.iter().filter(|e| e["type"] == "runtime-request.updated").last().unwrap()["payload"].clone();
    assert_eq!(prompt_of(&mut ws, &third).await, "make clean", "`make test` was not asked about");
    respond(&mut ws, &third, json!({ "decision": "accept" })).await;
    until(&mut ws, "t1", "the second run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    let resumed = sent(&server, "session/resume");
    let allowed = resumed.last().expect("the session resumed")["_meta"]["claudeCode"]["options"]["allowedTools"].as_array().unwrap().clone();
    assert!(allowed.iter().all(|t| t.as_str().is_some_and(|t| t.starts_with("mcp__domovoi__"))), "no command rule is Claude's to read: {allowed:?}");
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
    until(&mut ws, "t1", "the run", |all| run_status(all, 1).as_deref() == Some("completed")).await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();

    say(&mut ws, 2, "hello again", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    assert_eq!(sent(&server, "session/resume").last().unwrap()["sessionId"], session, "the same session, in a new process");

    std::fs::write(server.dir.join("out").join("claude-lost"), "").unwrap();
    let r = call(&mut ws, "fs", "orchestration.forceStopThread", json!({ "threadId": "t1" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    say(&mut ws, 3, "and again", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the third run", |all| run_status(all, 3).as_deref() == Some("completed")).await;
    assert_eq!(sent(&server, "session/new").len(), 2, "a new session");
    let notice = all.iter().filter(|e| e["type"] == "turn-item.updated").map(|e| &e["payload"]).filter(|p| p.to_string().contains("no longer has this conversation")).last();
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
    until(&mut ws, "t1", "the reply to start", |all| all.iter().any(|e| says(e, "Working on it"))).await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();
    drop(ws);
    let server = restart(server);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let all = until(&mut ws, "t1", "the run that goes on", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    assert_eq!(run_status(&all, 1).as_deref(), Some("interrupted"), "cut off, not failed");
    let next = all.iter().find(|e| e["type"] == "run.created" && e["payload"]["ordinal"] == 2).unwrap();
    assert_eq!(next["payload"]["restartContinuationOfRunId"], "run:thread:t1:ordinal:1");
    assert_eq!(next["payload"]["attended"], true, "attended as the turn it continues");
    assert_eq!(sent(&server, "session/resume").last().unwrap()["sessionId"], session, "the same session, in a new process");
    let prompts = sent(&server, "session/prompt");
    assert!(prompts.last().unwrap()["prompt"].to_string().contains("restarted"), "told why it stopped: {}", prompts.last().unwrap());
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
    let titled = |n: u32| json!({ "commandId": format!("launch-{n}"), "creationSource": "web", "threadId": format!("t{n}"), "projectId": "p1",
        "title": "please add a search bar to the header", "generateTitle": true, "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-5-5" },
        "runtimeMode": "approval-required", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": format!("m{n}"), "text": "please add a search bar to the header", "attachments": [] } });
    let cli_runs = |server: &Server| adapter_log(server).into_iter().filter(|m| m.get("cli").is_some()).collect::<Vec<_>>();

    let r = call(&mut ws, "2", "orchestration.launchThread", titled(1)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the refused run", |all| all.iter().any(|e| e["type"] == "run.updated" && e["payload"]["status"] == "failed")).await;
    // The title's generation was tried and refused: give it its time, then look.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(cli_runs(&server).is_empty(), "Claude Code was not run to write: {:?}", cli_runs(&server));

    settings(&mut ws, json!({ "claudeSubscriptionUse": "attended" })).await;
    let r = call(&mut ws, "3", "orchestration.launchThread", titled(2)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the title", |all| all.iter().filter(|e| e["type"] == "thread.metadata-updated").last().is_some_and(|e| e["payload"]["title"] == "Generated Title")).await;
    let runs = cli_runs(&server);
    let written = runs.last().expect("Claude Code wrote the title");
    let args: Vec<&str> = written["cli"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(args.starts_with(&["-p", "--output-format", "json", "--json-schema"]) && args.contains(&"--strict-mcp-config") && args.contains(&"--no-session-persistence"), "{args:?}");
    assert!(written["env"].get("CLAUDE_CODE_ENTRYPOINT").is_none(), "Claude Code names its own entrypoint: {written}");
}

/// A release of the adapter as GitHub has them: the adapter and `claude`
/// in one archive, with the manifest that names it.
#[cfg(unix)]
fn fake_release(dir: &std::path::Path, sha: Option<&str>) -> PathBuf {
    use sha2::Digest as _;
    let stage = dir.join("stage");
    let releases = dir.join("releases").join("v0.113.0");
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::create_dir_all(&releases).unwrap();
    for (name, body) in [("claude-agent-acp", FAKE), ("claude", "#!/bin/sh\necho '2.1.331 (Claude Code)'\n")] {
        let file = stage.join(name);
        std::fs::write(&file, body).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let archive = releases.join("claude-agent-acp-here.tar.gz");
    assert!(Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&stage).args(["claude-agent-acp", "claude"]).status().unwrap().success());
    let digest = hex::encode(sha2::Sha256::digest(std::fs::read(&archive).unwrap()));
    let release = json!({ "archive": "claude-agent-acp-here.tar.gz", "sha256": sha.unwrap_or(&digest) });
    // Whichever of these this machine is.
    let platforms: serde_json::Map<String, Value> = ["darwin-aarch64", "darwin-x86_64", "linux-aarch64", "linux-x86_64", "linux-aarch64-musl", "linux-x86_64-musl"].iter().map(|p| ((*p).to_owned(), release.clone())).collect();
    let manifest = dir.join("manifest.json");
    std::fs::write(&manifest, json!({ "version": "0.113.0", "releases": format!("file://{}", dir.join("releases").display()), "platforms": platforms }).to_string()).unwrap();
    manifest
}

/// The install's states from now until it succeeds or fails.
#[cfg(unix)]
async fn installed(ws: &mut Ws) -> Value {
    let id = fresh_id("inst");
    ws.send(Message::Text(json!({ "_tag": "Request", "id": id, "tag": "provider.install.subscribe", "payload": { "instanceId": "claudeAgent" }, "headers": [] }).to_string().into())).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let t = match tokio::time::timeout_at(deadline, ws.next()).await.expect("the install to finish") {
            Some(Ok(Message::Text(t))) => t,
            Some(Ok(_)) => continue,
            _ => panic!("socket closed"),
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        if v["requestId"] != id.as_str() || v["_tag"] != "Chunk" {
            continue;
        }
        ws.send(Message::Text(json!({ "_tag": "Ack", "requestId": id }).to_string().into())).await.unwrap();
        if let Some(s) = v["values"].as_array().unwrap().iter().find(|s| s["phase"] == "succeeded" || s["phase"] == "failed") {
            ws.send(Message::Text(json!({ "_tag": "Interrupt", "requestId": id }).to_string().into())).await.unwrap();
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
    let dir = std::env::temp_dir().join(format!("domovoi-claude-acp-release-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = fake_release(&dir, None);
    let server = start_with_env("claude-acp-install", false, &[("DOMOVOI_CLAUDE_ACP_MANIFEST", manifest.to_str().unwrap())]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["installed"].as_bool(), p["status"].as_str(), p["setup"]["canInstall"].as_bool()), (Some(false), Some("error"), Some(true)), "{p}");
    assert!(p["message"].as_str().unwrap().contains("not installed"), "a check installs nothing: {p}");

    // A turn that finds no runtime starts its install, and says so.
    let workspace = workspace_repository(&server);
    launch(&mut ws, &workspace, "full-access", "default", "hello").await;
    let all = until(&mut ws, "t1", "the run without a runtime", |all| run_status(all, 1).as_deref() == Some("failed")).await;
    assert!(failure_of(&all)["message"].as_str().unwrap_or_default().contains("installing it now"), "{}", failure_of(&all));
    let done = installed(&mut ws).await;
    assert_eq!((done["phase"].as_str(), done["installedVersion"].as_str(), done["source"].as_str(), done["driver"].as_str()), (Some("succeeded"), Some("0.113.0"), Some("managed"), Some("claudeAgent")), "{done}");
    let adapter = done["executablePath"].as_str().unwrap().to_owned();
    assert!(adapter.contains("tools/claude-acp") && std::path::Path::new(&adapter).with_file_name("claude").is_file(), "the adapter with its Claude Code beside it: {adapter}");
    let p = claude_entry(&mut ws).await;
    assert_eq!((p["installed"].as_bool(), p["status"].as_str(), p["version"].as_str()), (Some(true), Some("ready"), Some("0.113.0")), "{p}");

    // Threads now run the install, which stays while one does.
    say(&mut ws, 2, "hello again", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the run", |all| run_status(all, 2).as_deref() == Some("completed")).await;
    let r = call(&mut ws, "rm", "provider.install.remove", json!({ "instanceId": "claudeAgent" })).await;
    assert!(r["exit"]["cause"][0]["error"]["detail"].as_str().unwrap_or_default().contains("Stop Claude's running threads"), "a session runs from it: {r}");
    let r = call(&mut ws, "fs", "orchestration.forceStopThread", json!({ "threadId": "t1" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(&mut ws, "rm2", "provider.install.remove", json!({ "instanceId": "claudeAgent" })).await;
    assert_eq!((r["exit"]["value"]["phase"].as_str(), r["exit"]["value"]["installedVersion"].clone()), (Some("idle"), Value::Null), "{r}");
    assert!(!std::path::Path::new(&adapter).exists());

    // A download that is not the release the manifest names is not installed.
    fake_release(&dir, Some(&"0".repeat(64)));
    let r = call(&mut ws, "again", "provider.install.start", json!({ "instanceId": "claudeAgent" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let failed = installed(&mut ws).await;
    assert_eq!(failed["phase"], "failed", "{failed}");
    assert!(failed["message"].as_str().unwrap().contains("checksum"), "{failed}");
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
    let Ok(manifest) = std::env::var("DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST") else { return };
    let server = start_with_env("claude-acp-live-install", false, &[("DOMOVOI_CLAUDE_ACP_MANIFEST", &manifest), ("PATH", &std::env::var("PATH").unwrap_or_default())]);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    assert_eq!(claude_entry(&mut ws).await["installed"], false);
    let started = std::time::Instant::now();
    let r = call(&mut ws, "i", "provider.install.start", json!({ "instanceId": "claudeAgent" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let done = installed(&mut ws).await;
    assert_eq!(done["phase"], "succeeded", "{done}");
    println!("installed {} in {:?} at {}", done["installedVersion"], started.elapsed(), done["executablePath"]);
    let p = claude_entry(&mut ws).await;
    println!("status={} auth={} label={} version={} message={}", p["status"], p["auth"]["status"], p["auth"]["label"], p["version"], p["message"]);
    assert_eq!((p["installed"].as_bool(), p["version"].as_str()), (Some(true), done["installedVersion"].as_str()));
    assert_ne!(p["auth"]["status"], "unknown", "the adapter says who is signed in, or that no one is");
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
    let captured = |all: &[Value], ordinal: u64| all.iter().any(|e| e["type"] == "checkpoint.captured" && e["payload"]["appRunOrdinal"] == ordinal);
    until(&mut ws, "t1", "the first run", |all| run_status(all, 1).as_deref() == Some("completed") && captured(all, 1)).await;
    say(&mut ws, 2, "two", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the second run", |all| run_status(all, 2).as_deref() == Some("completed") && captured(all, 2)).await;
    say(&mut ws, 3, "three", json!({ "type": "queue_after_active" })).await;
    let all = until(&mut ws, "t1", "the third run", |all| run_status(all, 3).as_deref() == Some("completed") && captured(all, 3)).await;
    let session = sent(&server, "session/prompt")[0]["sessionId"].clone();
    let cursors: Vec<&str> = all.iter().filter(|e| e["type"] == "provider-turn.updated").filter_map(|e| e["payload"]["nativeTurnRef"]["nativeId"].as_str()).filter(|c| c.starts_with("before:")).collect();
    assert!(cursors.contains(&"before:user-2"), "each turn keeps the point before its message: {cursors:?}");

    // Back to after the first run: the next turn's session is a copy that ends before the second's message.
    let first = all.iter().find(|e| e["type"] == "checkpoint.captured" && e["payload"]["appRunOrdinal"] == 1).expect("the first run's checkpoint");
    let r = call(&mut ws, "back", "orchestration.dispatchCommand", json!({ "type": "checkpoint.rollback", "commandId": "back-1", "threadId": "t1",
        "scopeId": first["payload"]["scopeId"], "checkpointId": first["payload"]["id"], "restoreFiles": false })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the rollback", |all| run_status(all, 3).as_deref() == Some("rolled_back") && run_status(all, 2).as_deref() == Some("rolled_back")).await;
    say(&mut ws, 4, "another way", json!({ "type": "queue_after_active" })).await;
    until(&mut ws, "t1", "the run after the rollback", |all| run_status(all, 4).as_deref() == Some("completed")).await;
    // The adapter started since: it cuts only at a point it has named, which loading the session names again.
    let copies = sent(&server, "session/fork");
    assert_eq!(copies.len(), 2, "tried, then again once the session was loaded: {copies:?}");
    assert_eq!(sent(&server, "session/load").iter().map(|l| l["sessionId"].clone()).collect::<Vec<_>>(), [session.clone()]);
    assert_eq!((copies[1]["sessionId"].clone(), copies[1]["cursorId"].as_str()), (session.clone(), Some("before:user-2")));
    let went_on = sent(&server, "session/prompt").last().unwrap()["sessionId"].clone();
    assert_ne!(went_on, session, "the thread goes on in the copy");
    assert_eq!(sent(&server, "session/new").len(), 1, "nothing is forgotten but what was undone");

    // A fork of the thread is a copy of the whole conversation.
    let r = call(&mut ws, "fork", "orchestration.dispatchCommand", json!({ "type": "thread.fork", "commandId": "f1", "sourceThreadId": "t1", "targetThreadId": "t2",
        "sourcePoint": { "type": "latest_stable" }, "createdBy": "user", "creationSource": "web" })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(&mut ws, "go", "orchestration.dispatchCommand", json!({ "type": "message.dispatch", "commandId": "c9", "threadId": "t2", "createdBy": "user",
        "creationSource": "web", "dispatchMode": { "type": "queue_after_active" }, "messageId": "m9", "text": "and then?", "attachments": [] })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the fork's run", |all| all.iter().any(|e| e["type"] == "run.updated" && e["payload"]["status"] == "completed")).await;
    let copies = sent(&server, "session/fork");
    assert_eq!(copies.len(), 3, "{copies:?}");
    assert_eq!((copies[2]["sessionId"].clone(), copies[2].get("cursorId").cloned()), (went_on, None), "all of the source's session");
}
