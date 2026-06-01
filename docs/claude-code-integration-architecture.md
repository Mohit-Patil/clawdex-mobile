# Claude Code Integration Architecture

Date: May 31, 2026

## Current Status

Design for adding `claude` (Anthropic's Claude Code CLI, v2.1.158+) as a bridge runtime
engine alongside Codex, OpenCode, Cursor, and pi.

Claude Code is integrated as a **per-thread, long-lived bidirectional stdio process**
speaking Claude Code's NDJSON stream-json protocol with the SDK control-request
permission channel. It is wrapped by a new `ClaudeCodeBackend`.

This is the 5th engine. All engine-qualified id routing, list aggregation, capabilities,
push hooks, and the mobile chat contract are already engine-agnostic; adding `ClaudeCode`
is: a new backend + a `RuntimeBackendRef::ClaudeCode` variant + match arms + config/enum
wiring + a mobile label/badge.

## Goal

Add Claude Code without breaking Codex/OpenCode/Cursor/pi. Preserve the invariants:

1. Mobile talks to one bridge websocket at `/rpc`.
2. Mobile consumes the existing bridge notification contract unchanged.
3. The Rust bridge stays the single live event authority (reconnect, replay, approvals).
4. Codex remains the default and works unchanged.

Engine-qualified ids are `claude:<sessionId>`.

## How Claude Code differs from the other engines

Verified live against Claude Code 2.1.158 (`claude --help` + real captured traffic).

### 1. Per-thread process (NOT pooled like pi)

Each Claude Code session lives in its own process. Unlike pi (one pooled process,
serialized `switch_session`), `ClaudeCodeBackend` runs **one `claude` child per active
thread**, keyed by sessionId. This is simpler (no head-of-line blocking) and matches
claude's streaming + permission + interrupt model, which all require a live stdin channel
to that session's process. Idle threads can be torn down and reopened via `--resume`.

A concurrency cap (`CLAUDE_MAX_PROCESSES`, default 8) bounds simultaneous children.

### 2. Bidirectional stream-json + control protocol

Spawn:

```
claude --print \
  --input-format stream-json --output-format stream-json --verbose \
  --include-partial-messages \
  --permission-mode default \
  --session-id <uuid>            # new thread; or --resume <uuid> to reopen
  [--model <alias|id>] [--add-dir <workdir>]
```

Run with `current_dir = workdir`, stdin/stdout/stderr piped. Do NOT pass
`--dangerously-skip-permissions` (that disables the approval channel). `--verbose` is
mandatory with `-p --output-format stream-json`.

- **Start a turn**: write one NDJSON line to stdin:
  `{"type":"user","message":{"role":"user","content":"<prompt>"}}`. Follow-up turns =
  another `user` line on the same process; session continues automatically (no resend).
- **Stream**: read stdout NDJSON; the line discriminant is `type`.

### 3. Permission via control_request (the approval channel)

When claude wants to use a tool (in `--permission-mode default`), it emits on stdout:

```json
{"type":"control_request","request_id":"req_1_…",
 "request":{"subtype":"can_use_tool","tool_name":"Bash",
            "input":{"command":"ls -la","description":"…"}}}
```

The bridge maps this to `bridge/approval.requested` (thread_id `claude:<sid>`,
command/desc from `input`, approval id = the `request_id`). On mobile resolve, the bridge
writes a control_response to stdin echoing the SAME `request_id`:

- **accept** → `{"type":"control_response","response":{"subtype":"success",
  "request_id":"req_1_…","response":{"behavior":"allow","updatedInput":<original input>}}}`
  — NOTE: `updatedInput` is REQUIRED on allow; echo the original tool input unchanged.
- **decline** → `…"response":{"behavior":"deny","message":"Denied from Clawdex Mobile"}`

After allow, claude runs the tool and emits `assistant`(tool_use) + `user`(tool_result).
After deny, the model receives the denial message as the tool result and continues.

### 4. No native session listing → filesystem scan

Sessions are JSONL at `~/.claude/projects/<encoded-cwd>/<session-id>.jsonl`, where
`<encoded-cwd>` = the canonicalized absolute cwd with **both `/` and `.` replaced by `-`**
(e.g. `/tmp/cc-probe/ws` → `-tmp-cc-probe-ws`). (This differs from pi's
`--…--`/`/\:`→`-` rule.) Canonicalize cwd first (macOS `/tmp`→`/private/tmp`).

There is no header line like pi's `{type:"session"}`; the first `user`/`assistant` line
carries `cwd`+`sessionId`+`timestamp`. Title = the `summary` line if present, else the
first user message text. `thread/list` scans the dir; `thread/read` streams the file.

## Protocol mapping (claude → bridge contract)

| claude stdout line / block                | Bridge notification                                |
| ----------------------------------------- | -------------------------------------------------- |
| `system`/`init`                           | capabilities (tools, model); thread idle           |
| first `assistant`/activity after a `user` | `turn/started` + `thread/status/changed` (working) |
| `assistant` text block / text_delta       | `item/agentMessage/delta`                          |
| `assistant` thinking / thinking_delta     | `item/reasoning/textDelta`                          |
| `assistant` tool_use block                | `item/started`                                     |
| `user` tool_result block                  | `item/completed`                                   |
| `control_request` `can_use_tool`          | `bridge/approval.requested`                         |
| `result`                                  | `turn/completed` + `thread/status/changed` (idle)  |

Command mapping (bridge → claude):

| Bridge method      | claude action                                                       |
| ------------------ | ------------------------------------------------------------------ |
| `thread/start`     | spawn child with fresh `--session-id <uuid>`; read init            |
| `turn/start`       | stdin `{"type":"user","message":{"role":"user","content":…}}`      |
| `turn/interrupt`   | stdin `control_request{subtype:"interrupt"}`; fallback SIGTERM     |
| `thread/list`      | scan `~/.claude/projects/<encoded-cwd>/*.jsonl` (no spawn)         |
| `thread/read`      | stream a session jsonl file (no spawn)                             |
| approvals/resolve  | stdin `control_response` allow(updatedInput)/deny(message)         |

## Status inference

claude has no idle/working token. Working starts on the first assistant/tool activity
after a `user` line; idle on the `result` line (also carries `is_error`, final text,
`total_cost_usd`).

## Push notifications

Push hooks key off `turn/completed` and `bridge/approval.requested`, and the reply-preview
accumulator off `item/agentMessage/delta` + `turn/completed`. `ClaudeCodeBackend` emits
all of these, so turn-finished + approval pushes and reply previews work with **no
push-layer changes** — identical to pi.

## Parity bar for v1

Implemented:
- `thread/list`, `thread/read`, `thread/start`
- `thread/name/set` — bridge-side persisted name-override map
  (`<projects>/.clawdex-claude-names.json`), applied in `thread/list`/`thread/read`,
  since claude has no live-rename RPC (`--name` is spawn-only)
- `thread/fork` — `claude --resume <src> --fork-session --session-id <new-uuid>`; the
  fork inherits history and registers under the bridge-minted id (live-verified: recall
  across the fork)
- `turn/start`, `turn/interrupt`, `turn/steer` (queued user message on the live child),
  streaming deltas (text + reasoning + tool items)
- approvals via the control protocol (`bridge/approval.*`)
- `model/list` — static Anthropic aliases (opus/sonnet/haiku); claude has no headless
  model-list source
- `thread/status/changed`, `turn/started`, `turn/completed`
- multi-engine aggregation of `thread/list` and `thread/loaded/list`

Deferred (parity tail):
- `review/start` — claude has no code-review concept; returns an explicit unsupported error
- `thread/compact/start` — not exposed headlessly by claude (auto-compaction only)
- full per-tool item projection
- session resume edge cases (resume can fork the session id — we mint the new id up front
  via `--session-id` alongside `--fork-session`, avoiding a blocking init-line read)

## Config / env

| Var                     | Purpose                                   | Default |
| ----------------------- | ----------------------------------------- | ------- |
| `CLAUDE_CLI_BIN`        | claude binary path                        | `claude`|
| `CLAUDE_PROJECTS_DIR`   | override `~/.claude/projects`             | default |
| `CLAUDE_MAX_PROCESSES`  | cap concurrent per-thread children        | `8`     |
| `CLAUDE_DEFAULT_MODEL`  | `--model` value for new threads (optional)| unset   |
| `BRIDGE_ENABLED_ENGINES`| add `claude` to the CSV to enable         | —       |
| `BRIDGE_ACTIVE_ENGINE`  | set `claude` to make it preferred         | —       |

Claude Code is opt-in: starts only when `claude` is in `BRIDGE_ENABLED_ENGINES` (or is
active). Missing binary → log a warning and skip the engine (like the others).

## Open risks / validate live

1. **Interrupt round-trip**: framing (`control_request{subtype:"interrupt"}`) confirmed,
   exact abort behavior to confirm against a real running turn.
2. **Per-thread process count** under many concurrent threads — `CLAUDE_MAX_PROCESSES` cap;
   revisit pooling-via-resume if it bites.
3. **Resume forking the session id** — handle by reading the post-resume session_id.
4. **`updatedInput` required on allow** — must echo original tool input, not bare allow.
5. **encoded-cwd uses `/` AND `.` → `-`** (distinct from pi) — canonicalize cwd first.
