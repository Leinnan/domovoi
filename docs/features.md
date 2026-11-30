# Features and workflows

Domovoi turns your own computer into a unified local control plane for every coding agent you use, accessible from your desk or your phone.

## Multi-agent support and existing sessions

Run multiple coding agents side by side in the same workspace:

- **Built-in adapters:** Claude Code (through Anthropic's Agent SDK, with a guard on what a claude.ai subscription pays for: [Claude Code in Domovoi](claude-code.md)), Codex (through OpenAI's `codex app-server`, with a guard on what a ChatGPT plan pays for: [Codex in Domovoi](codex.md)), OpenCode (`opencode`), pi (`pi`), and Google Antigravity (`agy`).
- **Any ACP agent:** Add custom [Agent Client Protocol](https://agentclientprotocol.com) agents by command or install them directly from the built-in ACP registry (including Grok, Kiro, and fx) under **Settings → Providers**.
- **Automatic session sync:** Folders you have worked in with Claude Code (`~/.claude/projects`) or Codex (`~/.codex/sessions`) appear automatically as projects. New terminal sessions sync in every minute, and continuing an imported thread in Domovoi resumes the exact underlying session (Claude Code's by its session id, or Codex `thread/resume`). Disable automatic import anytime with `--no-session-import`.

## Projects, Git workflows, and code review

- **Inline diffs and checkpoints:** Inspect every file edit inline, review uncommitted changes in the side panel, and rewind to earlier checkpoints whenever an experiment goes sideways.
- **Git worktrees:** Spin up isolated git worktrees for parallel agent tasks without polluting your main working tree.
- **GitHub, GitLab, and Linear integration:** View open issues beside each project, link issues to the threads solving them, and browse, check, comment on, and review GitHub pull requests and GitLab merge requests directly inside the app.
- **Custom project icons:** Automatic color-hashed monograms, emoji, or Lucide symbols synced across all of your devices.

## Stay in control from anywhere

- **Approvals and question cards:** Review and approve or decline sensitive tool calls and commands with diffs attached, answer structured multi-choice questions from agents, and respond directly from notifications on iOS and Android.
- **Turn steering and follow-up queue:** Steer an active turn mid-flight, or queue, edit, and reorder follow-up messages while an agent is busy.
- **Interactive persistent terminals:** Open full PTY shells inside any project. Terminals stay alive across disconnects, recover their screen buffer on reconnect, support split panes and an All-Servers view on desktop, and let you watch from another device without resizing the active desktop shell. Enable **Save the last terminal screen** in server settings to preserve visible output across server restarts.
- **Linked servers:** Connect a second Domovoi server (read-only or full access) and view its threads alongside your local machine's threads.

## Artifacts, diagrams, and live web preview

- **Versioned interactive artifacts:** Agents can publish standalone, versioned HTML pages, multi-file bundles, React/JSX previews, SVG illustrations, Mermaid diagrams, Markdown reports, and code snippets directly into a side panel with full version history.
- **Inline images and Git LFS:** Preview workspace images and Git LFS-tracked assets inline across desktop and mobile.
- **Live web preview and dev-server tunnel:** Interact with a headless browser running on your server machine (using your local Chrome, Chromium, or Edge) and open your server's local dev servers from your phone or laptop through Domovoi's built-in encrypted tunnel.

## Automation, orchestration, and usage recovery

- **Scheduled tasks and webhooks:** Schedule prompts on an interval, at fixed times and weekdays, once at a specific timestamp, or triggered by incoming webhooks with HMAC-SHA256 signature verification, filters, deduplication, and coalescing. See [Webhook tasks](remote-access.md#webhook-tasks) to expose only `/api/hooks/` through a reverse proxy.
- **Built-in MCP agent orchestration:** Running agents automatically get Domovoi's MCP tools to read and message sibling threads, delegate subtasks across models or isolated git worktrees, hand off worktrees, schedule tasks, publish artifacts, link issues and pull requests, request secrets securely (`request_secret`), and inspect the preview browser.
- **Usage meters and rate-limit recovery:** Track token usage, cache hit rates, and rate-limit windows across Claude Code, Codex, and Antigravity. Snooze threads that hit a limit and resume them automatically once the window resets (on API billing, or where the provider's subscription setting allows work no one attends).
