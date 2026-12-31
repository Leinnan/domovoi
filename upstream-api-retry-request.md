# Upstream request for claude-agent-acp (draft, not submitted)

Submit at https://github.com/agentclientprotocol/claude-agent-acp/issues/new.
Goal state needs no new issue: #1236 already asks for it, so a comment or a
thumbs-up there is enough.

**Title:** Send `api_retry` as a `notice` to clients that support session notices

**Body:**

While Claude Code retries a failed API request, a client that is not JetBrains
AIR is told nothing. The turn looks stuck, sometimes for minutes.

In 0.119.0 the `api_retry` case in `src/v1/acp-agent.ts` builds a clear warning
with `apiRetryWarning()` ("Retrying Claude, attempt 2 of 10.", "HTTP 529
(overloaded). Next attempt in 8s.") and passes it to `publishSessionFailure`.
`SessionFailureController` sends that only when `supportsAirSessionFailures` is
true, as `_meta` of a `session_info_update`. Other clients get no update.

`clientCapabilities.session.notices` already covers this kind of message, and
`model_refusal_fallback` uses it. Could `api_retry` do the same when the client
declares `session.notices` and not the AIR session failure capability?

- `severity: "warning"`, with the title and details of `apiRetryWarning()`.
- The same skip of the first attempt after a 401 or 403 (#1072).
- Ideally something that lets a client replace the previous attempt instead of
  listing each one, for example a stable id per turn, as the
  `${turnId}:error` row does for AIR.
