# Pi Integration Architecture

Date: May 31, 2026

## Current Status

Design for adding `pi` (the earendil-works / `@mariozechner/pi-coding-agent` terminal
coding harness) as a bridge runtime engine alongside Codex, OpenCode, and Cursor.

Pi is integrated as a **third backend shape**. Codex/Cursor are JSON-RPC app-servers
over stdio (`AppServerBridge`); OpenCode is an HTTP+SSE server (`OpencodeBackend`).
Pi is neither: it is a **pooled, single-session stdio process** speaking a
`{"type": ...}`-discriminated line protocol, wrapped by a new `PiBackend`.

## Goal

Add support for `pi` without breaking the current Codex/OpenCode/Cursor mobile flows.

The integration must preserve the existing invariants (identical to the OpenCode slice):

1. Mobile still talks to one bridge websocket at `/rpc`.
2. Mobile still consumes the existing bridge notification contract.
3. The Rust bridge remains the single live event authority for reconnect, replay,
   approvals, and user input.
4. The current Codex app-server path remains the default and must continue to work
   unchanged.

Engine-qualified ids (`pi:<sessionId>`) and all existing id-routing / list-aggregation
logic in the bridge are already engine-agnostic and require no changes beyond
registering the new `Pi` variant.

## Why pi is different (the three constraints that shape this design)

All three are confirmed against `@mariozechner/pi-coding-agent@0.73.1` type definitions
(`dist/modes/rpc/rpc-types.d.ts`, `dist/core/extensions/types.d.ts`,
`dist/core/session-manager.d.ts`) and `docs/rpc.md`.

### 1. Single active session per process → pooled process + serialized `switch_session`

Pi's RPC process holds exactly one *active* session. There is no per-request session
parameter; commands act on whatever session is currently active. To operate on another
session you send `{"type":"switch_session","sessionPath":"<file>"}` and wait for
`{"type":"response","command":"switch_session","success":true,"data":{"cancelled":false}}`.

Per the user's decision, the bridge runs **one pooled pi process** and serializes access:

- `PiBackend` holds a single child process plus an `active_session: Mutex<Option<String>>`
  (the currently-active `sessionId`).
- Every thread-scoped operation acquires a **single `turn_lock: Mutex<()>`** so two
  mobile threads cannot interleave commands on the shared process. This accepts
  head-of-line blocking across pi threads (a long pi turn blocks other pi threads until
  it yields) — an explicit, documented tradeoff of the pooled model.
- A thread-scoped op: lock `turn_lock` → if `target != active_session`, send
  `switch_session` and await its `response` → send the actual command (`prompt`,
  `abort`, `set_session_name`, …) → release once the command is acknowledged or
  (for prompts) once the turn reaches `agent_end`.

### 2. No RPC session enumeration → `thread/list` served from the filesystem

`RpcCommand` has no `list_sessions`. Sessions are append-only JSONL trees on disk under
pi's session directory (`~/.pi/agent/sessions/<encoded-cwd>/*.jsonl`), each beginning with
a `SessionHeader { type:"session", id, timestamp, cwd, parentSession? }` and carrying
`session_info` entries for the user-defined name.

`PiBackend::thread/list` therefore reads and parses that directory directly (header +
latest `session_info` name + mtime + message count), rather than issuing an RPC. This
mirrors what pi's own SDK does via `SessionManager.list(cwd)`; we reimplement the minimal
read in Rust to avoid a Node round-trip. `thread/read` likewise streams a session's JSONL.

### 3. No native tool approval → approval extension shim

Pi's RPC protocol has no tool-permission request. Gating is done **in-process** by an
extension. Confirmed mechanism:

- `pi.on("tool_call", handler)` fires before a tool executes. The handler returns
  `ToolCallEventResult { block?: boolean, reason?: string }`; `{ block: true }` denies.
- `ctx.ui.confirm(title, message, { timeout? })` returns `Promise<boolean>`. In RPC mode
  this surfaces on stdout as
  `{"type":"extension_ui_request","id":"<uuid>","method":"confirm","title":...,"message":...}`
  and blocks until the client writes back
  `{"type":"extension_ui_response","id":"<uuid>","confirmed":true|false}`.

We ship a small bundled extension (`services/rust-bridge/pi-extensions/clawdex-approval.ts`)
loaded via `pi --extension <path>`. For each gated tool it calls `ctx.ui.confirm(...)` and
maps the boolean back to `{ block: !confirmed }`. The bridge intercepts the
`extension_ui_request` on pi's stdout, emits `bridge/approval.requested`, and when mobile
resolves the approval (`accept`/`decline`) writes the matching `extension_ui_response`.

This is the *core* of pi parity, not optional polish: without it pi threads would either
auto-run every tool (unsafe) or have no approvals at all, breaking the Approve/Deny push
UX that defines the product.

## Protocol mapping (pi → bridge notification contract)

| pi event (`type`)                         | Bridge notification                                   |
| ----------------------------------------- | ----------------------------------------------------- |
| `agent_start`                             | `turn/started` + `thread/status/changed` (working)    |
| `turn_start` / `turn_end`                 | (turn boundary bookkeeping; deltas drive item events) |
| `message_update` `text_delta`             | `item/agentMessage/delta`                             |
| `message_update` `thinking_delta`         | `item/reasoning/textDelta`                            |
| `message_update` `toolcall_delta`         | `item/started` / `item/*` (tool call projection)      |
| `tool_execution_start`                    | `item/started`                                         |
| `tool_execution_end`                      | `item/completed`                                       |
| `agent_end`                               | `turn/completed` + `thread/status/changed` (idle)      |
| `extension_ui_request` (`method:confirm`) | `bridge/approval.requested`                            |
| `extension_ui_request` (`method:input`)   | `bridge/userInput.requested`                           |
| `session_info_changed`                    | `thread/name/updated`                                  |
| `response` (command ack)                  | resolves the originating forwarded request            |

Command mapping (bridge → pi), all on the pooled process behind `turn_lock`:

| Bridge method        | pi command                                                  |
| -------------------- | ---------------------------------------------------------- |
| `thread/start`       | `new_session` → then `get_state` to capture id+file        |
| `turn/start`         | `prompt` (with `streamingBehavior:"steer"` if mid-stream)  |
| `turn/interrupt`     | `abort`                                                     |
| `turn/steer`         | `steer` / `follow_up`                                       |
| `thread/name/set`    | `set_session_name`                                          |
| `thread/fork`        | `fork` (by `entryId`)                                       |
| `thread/list`        | filesystem read of session JSONL dir (no RPC)              |
| `thread/read`        | stream session JSONL (no RPC)                               |
| approvals/resolve    | `extension_ui_response { confirmed }`                       |

## Status inference

Pi has no idle/working status token. Status is inferred:

- **working** on `agent_start`; **idle** on `agent_end` (mirrors pi's own
  `RpcClient.waitForIdle()` which resolves on `agent_end`).
- `get_state` exposes `isStreaming` / `isCompacting` for reconciliation after reconnect.

## Push notifications

Push hooks already key off `turn/completed` and `bridge/approval.requested`
(see `PushService::handle_notification`). Because `PiBackend` emits those same
notifications, **turn-finished and approval pushes work for pi with no push-layer
changes.** The reply-preview accumulator keys off `item/agentMessage/delta` +
`turn/completed`, which `PiBackend` also emits, so reply previews work too.

## Parity bar for v1

Implemented:

- `thread/list`, `thread/read`, `thread/start`, `thread/name/set`, `thread/fork`
- `turn/start`, `turn/interrupt`, `turn/steer` (steer/follow_up), streaming deltas
  (text + reasoning + tool items)
- approvals via the extension shim (`bridge/approval.*`) and `bridge/userInput.*`
- `thread/status/changed`, `turn/started`, `turn/completed`
- `model/list` — real, via pi's `get_available_models` RPC (live-verified: 6 models)
- `thread/compact/start` — via pi's `compact` command on the active session
- dual/multi-engine aggregation of `thread/list` and `thread/loaded/list`

Deferred (parity tail, matching OpenCode's open items):

- `review/start` — pi has no code-review concept; returns an explicit unsupported error
- full tool/item projection parity with Codex (rich per-tool rendering)

## Config / env

| Var                     | Purpose                          | Default |
| ----------------------- | -------------------------------- | ------- |
| `PI_CLI_BIN`            | pi binary path                   | `pi`    |
| `PI_SESSION_DIR`        | override pi session JSONL root   | pi default (`~/.pi/agent/sessions`) |
| `BRIDGE_ENABLED_ENGINES`| add `pi` to the CSV to enable    | —       |
| `BRIDGE_ACTIVE_ENGINE`  | set `pi` to make it preferred    | —       |

Pi is **opt-in**: it only starts when `pi` appears in `BRIDGE_ENABLED_ENGINES`
(or is the active engine). If the `pi` binary is missing, startup logs a warning and
the engine is skipped, exactly like the OpenCode/Cursor binaries.

## Open risks / things to validate on a real run

1. **`AssistantMessageEvent` sub-shape.** The delta union (`text_delta`/`thinking_delta`/
   `toolcall_delta` field layout) is an external `@mariozechner/pi-ai` type not present in
   the published `.d.ts`; field names below `assistantMessageEvent` are taken from
   `docs/rpc.md` examples and must be confirmed against a live stream before relying on
   exact `contentIndex`/`partial` shapes.
2. **Head-of-line blocking** under the pooled model: a long-running pi turn blocks other
   pi threads. Acceptable per decision; revisit process-per-thread if it bites.
3. **Session-name freshness** in the filesystem `thread/list`: `session_info` is appended,
   so we read the *last* one. Confirm against pi's JSONL semantics for renamed sessions.
4. **`switch_session` cancellation**: a `session_before_switch` extension could set
   `{cancelled:true}`. We treat `cancelled:true` as a soft failure and surface an error to
   the originating request rather than silently issuing the next command.
