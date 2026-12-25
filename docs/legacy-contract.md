# Clawdex bridge: the legacy contract

Status: normative. This is what shipped Expo clients get from a 6.x bridge on `GET /rpc`: the App Store iOS app 5.2.x, the TestFlight build 5.3.0 and the Android app. The native iOS app does not use this contract; it uses [`bridge-protocol.md`](bridge-protocol.md).

Every JSON example in this document is the `frame` of a file in `contracts/legacy/`. The comment above each example names the file.

Words. **App**: a shipped Expo client. **Core**: the bridge's own model of sessions, turns, items and requests ([`acp-bridge-design.md`](plans/2026-12-25-acp-bridge-design.md), the design). **Thread**: what the app calls a session. Paths such as `api/ws.ts` are under `apps/mobile/src`; line numbers are leads, not promises.

## 1. Rules

1. `/rpc` is frozen from 6.0 on: every method, notification and field this document lists stays as it is here, and fields may be added. What 6.0 itself takes away from 5.2.3 is listed in section 11, each with what the person sees.
2. The contract is served by a pure projection of the core (`legacy/project.rs`). It never talks to an agent and holds no state about one. A fix in the core reaches both clients.
3. One dialect for every agent: the flat dialect the app already reads for OpenCode threads, plus the Codex spellings the app also reads. The table in section 7 gives both.
4. Only `codex`, `opencode` and `cursor` are visible: the three engines the shipped apps know. `cursor` is visible only on installs whose env file names it in `BRIDGE_ENABLED_ENGINES` or `BRIDGE_ACTIVE_ENGINE`, which is where 5.x showed it. The app draws every engine it does not know as Codex (`api/chatMapping.ts` 488 to 494) and would send Codex settings to it. Claude and custom agents are not listed, not readable and not creatable here. The 5.3.0 build knows the names `pi` and `claude`, but the bridge cannot tell a 5.3.0 socket from a 5.2 socket, so it gets the same answer.
5. Android has no replacement client, so this contract has no end date. Section 12 lists the tests that keep it.
6. What cannot be served fails in words. The app shows every error as `RPC <code>: <message>` (`api/ws.ts` 456), so each message is a complete sentence that says what to do.

## 2. Transport, authentication, envelope

| Thing | Rule | App code |
|---|---|---|
| Socket | `GET /rpc`, WebSocket, text frames, one JSON object per frame. | `api/ws.ts` |
| Auth | `Authorization: Bearer <token>`. `?token=` when `BRIDGE_ALLOW_QUERY_TOKEN_AUTH=true` (Android and web use it, `api/ws.ts` 687). 401 body `{"error":"unauthorized","message":"Missing or invalid bridge credentials"}` before the upgrade. | `api/ws.ts` 680 to 700 |
| Query fields | `clientType` (at most 32 characters), `clientName` (at most 64). Only used for `/status`. | not sent by the app |
| Request | `{"id":<string or number>,"method":"...","params":{...}}`. No `jsonrpc` field. A frame without `id` is ignored. | `api/ws.ts` 120 to 150 |
| Response | `{"id":<same>,"result":...}` or `{"id":<same>,"error":{"code":<int>,"message":"...","data":{...}}}`. `result` may be an object or an array. | `api/ws.ts` 440 to 460 |
| Notification | `{"method":"...","eventId":<integer>,"params":{...}}`. | `api/ws.ts` 471 to 520 |
| Frame size | The bridge accepts frames up to 32 MiB (it was 16 MiB, which broke a 20 MiB attachment after base64). | `bridge/attachments/upload` |
| Binary frame | `{"id":null,"error":{"code":-32600,"message":"Binary websocket messages are not supported"}}`, as today. | |
| Order | Requests of one socket that name the same thread take effect in the order they were sent. (Today there is no order at all.) There is no promised order between a response and the notifications its request caused; the app accepts both (`screens/MainScreen.tsx` 6547 to 6570 takes the turn id from `turn/started`, `api/client.ts` 1249 to 1256 from the response). The one exception is the order around an answered approval or question (3.2). | |
| Ping | A WebSocket ping is answered with a pong and with `bridge/ping {size}`, as today. | ignored by the app |

Numeric error codes keep their meaning:

| Code | Meaning | `data` |
|---|---|---|
| -32700 | The frame is not JSON. | |
| -32600 | Invalid request. | |
| -32601 | Unknown method, or a method this bridge no longer serves (section 4.9). | |
| -32602 | Invalid params. | |
| -32000 | Everything else: agent errors, locks, sign-in. | `code`: the error word of `bridge-protocol.md` section 14, and `retryable`. The app ignores `data`. |
| -32002 | No transcription credentials. | |
| -32003 | Forbidden. | `error`: `terminal_exec_disabled`, `github_repo_scope_required` |
| -32004 | Not found. | `error`: `approval_not_found`, `user_input_not_found` |

<!-- fixture: legacy/legacy.error.session_open_elsewhere -->
```json
{
  "id": "1798189920004-9",
  "error": {
    "code": -32000,
    "message": "This chat is open in another Codex client. Close it there, wait a minute, then send again.",
    "data": {"code": "session_open_elsewhere", "retryable": true}
  }
}
```

The `message` is the core error's own sentence, the same one the native app shows. When the error carries an action for the computer (a command to run), the legacy edge appends it, because the app can show nothing but the message: " Run `<command>` on the computer."

HTTP routes keep their shapes: `GET /health` (no auth; gains `bridge` and `protocols`, and no version: the version is given only behind the token, in `GET /status` and `bridge/runtime/read`), `GET /status` (gains `agents` and `clients`), `GET /local-image?path=` (same checks and errors as today; the path also passes `PathRules::check`, which changes nothing with the default setting).

## 3. Event ids, the first frame, replay

### 3.1 Event ids

| Rule | Why |
|---|---|
| The first `eventId` of a bridge instance is `<start time in milliseconds> * 1000 + 1`. Each notification adds one. | The app drops every event whose id is not above the last one it saw (`api/ws.ts` 494) and resets only when it sees the id 1 (`api/ws.ts` 484) or a replay answer whose `latestEventId` is below its cursor (`api/ws.ts` 572). Ids that start again at 1 are dropped until the next reconnect, and are lost for good when the new bridge has already passed the old cursor. Ids that only grow are never dropped. |
| Ids stay below 2^53. | The app reads them as JavaScript numbers. `1798189200000 * 1000` is about 1.8e15; the limit is about 9.0e15. |
| The id is assigned and the frame is stored in the replay ring in one step, under one lock (`legacy/replay.rs`). | Today the two steps are separate and the ring can be out of order. |
| Frames to one socket are written in id order. | |

If the computer's clock goes back across a restart by more than the time the bridge was down, new ids are below the app's cursor. The app then drops live events until its next reconnect, where the replay answer resets it. That is today's behaviour after every restart.

### 3.2 The first frame, and requests that are written again

Sent to each socket when it opens. It has no `eventId` and is not replayed. `instanceId` is new; the app ignores it.

<!-- fixture: legacy/legacy.connection.state.notification -->
```json
{
  "method": "bridge/connection/state",
  "params": {"at": "2026-12-25T09:12:00.004Z", "status": "connected", "instanceId": "in_01KDA7M2Q4"}
}
```

After it, the bridge writes again the `bridge/approval.requested` or `bridge/userInput.requested` notification of every request that is still open. An app that was closed when the agent asked gets them, which it never did before: a question asked while the app was closed is no longer lost (`screens/MainScreen.tsx` 7269 to 7294 stores it per thread and shows it when the thread is open). The frame is built from the open request itself, so the repeat also works after the first frame has left the replay ring.

The app shows one approval and one question per thread, and it forgets them easily. So a `requested` frame is written more than once, and its place among the other frames matters:

| Rule | Why |
|---|---|
| A repeated frame gets a new `eventId` and is kept in the ring, like every notification (3.1). | The app drops a frame whose id is not above the last one it saw (`api/ws.ts` 488 to 501). A repeat with the old id could never bring back a question the app has cleared. |
| On connect the repeats go to that socket only, the oldest request first. They are written after the answer to the socket's `bridge/events/replay` call. When no replay call has come 2 s after the socket opened, they are written then, and once more if a replay answer follows later. | A running app that reconnects asks for the replay at once (`api/ws.ts` 362); an app that was just started has no cursor and asks for nothing. A repeat that arrived before the replayed events would be handled first, and an older `turn/completed` in the replay would then clear the question (next row). Oldest first, because ids grow in the order of writing and the app keeps the frame it got last. |
| Whenever a `turn/completed` is written while a question of that thread is open, the bridge writes that thread's `bridge/userInput.requested` again right after it, to every socket. | The app clears the stored question of a thread on every `turn/completed` of that thread, whatever the turn (`screens/MainScreen.tsx` 7122 to 7131, 7169 to 7172). A question can stay open after its turn ended (section 8.5). |
| When a request of a thread stops being open and another one of the same kind is still open in that thread, the bridge writes the `requested` frame of the oldest open one again, to every socket. | A newer request takes the place of the older one in the app (`screens/MainScreen.tsx` 7249 to 7258, 7272 to 7282), and after an answer the place is empty. Nothing in the app asks for the older one while the turn runs, and for questions it has no list call at all. |
| The response to a resolve call and the `resolved` frame of its request, in any order, are written before any later `requested` frame of the same thread. | When the response arrives, the app clears the request that is on the screen, whichever it is (`screens/MainScreen.tsx` 7718 to 7722, 7757 to 7759). |
| A `bridge/approval.requested` frame of a thread leaves at the earliest one second after a `bridge/approvals/resolve` call for that thread was answered, with a result or with an error. | A banner whose button was tapped keeps its buttons disabled until the app has drawn once without it (`components/ApprovalBanner.tsx` 19 to 24), and frames that leave together arrive together. The pause also keeps a double tap on "Allow once" from allowing the next command. |

### 3.3 `bridge/events/replay`

Params `{afterEventId?, limit?}`; result `{events, hasMore, earliestEventId, latestEventId}`, as today. The answer holds every kept event after `afterEventId` and `hasMore: false`, whatever `limit` says: after a page the app goes on from the newest id it has seen, not from the end of the page, so it would skip events when a live frame arrives before the first page (`api/ws.ts` 557, 597). The ring keeps the last 2,000 notifications or 1 MiB, whichever is less. An empty ring still names a number in `latestEventId`, the last id that was given or the id before the instance's first one, and `earliestEventId` is `null` then. The app notices by `latestEventId` that ids went back (`api/ws.ts` 571 to 576).

When the ring no longer holds the events right after the cursor, the answer holds what is kept. The app misses nothing by it: after each reconnect it reads the chat list, the open chat and the open approvals by itself, and open requests are written again (3.2).

Not in the ring: `bridge/connection/state`, `bridge/ping`, `bridge/thread/list/stream/*`. Loading or reading again a chat's history adds nothing to the ring (7.2 rule 4).

<!-- fixture: legacy/legacy.events.replay.request -->
```json
{
  "id": "1798189920004-3",
  "method": "bridge/events/replay",
  "params": {"afterEventId": 1798189200000041, "limit": 200}
}
```

<!-- fixture: legacy/legacy.events.replay.response -->
```json
{
  "id": "1798189920004-3",
  "result": {
    "events": [
      {
        "method": "thread/status/changed",
        "eventId": 1798189200000042,
        "params": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "status": "running"}
      },
      {
        "method": "turn/started",
        "eventId": 1798189200000043,
        "params": {
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "turn": {"id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "status": "in_progress"}
        }
      }
    ],
    "hasMore": false,
    "earliestEventId": 1798189200000001,
    "latestEventId": 1798189200000043
  }
}
```

Text deltas are kept out of the ring's way: the bridge joins the deltas of one item for up to 50 ms before it sends them, so a long answer is a few hundred frames, not thousands.

## 4. Methods

"Served by" names the call of `acp-bridge-design.md` section 12.3 behind the method; "kept" is today's code. Shapes that are not shown here are unchanged from 5.2.3 and are pinned by the golden tests of section 12.

### 4.1 Bridge and runtime

| Method | Served by | Result | Notes | App code |
|---|---|---|---|---|
| `bridge/health/read` | kept | `{status:"ok", at, uptimeSec}` | | `api/client.ts` 347; onboarding check |
| `bridge/status/read` | kept | BridgeStatus | Gains `agents` and `clients`. | `api/client.ts` 351 |
| `bridge/capabilities/read` | `legacy::project::capabilities` | below | `activeEngine` is the default agent; `availableEngines` lists the visible agents (section 1, rule 4) that are enabled and not `notInstalled`, `unsupportedVersion` or `adapterMissing`; `supports` describes the default agent as today; `engines` is new and per agent. | `api/client.ts` 355; `screens/SettingsScreen.tsx` |
| `bridge/runtime/read` | kept | `{version, installKind, selfUpdateSupported, safeRestartSupported, latestVersion, updaterStatus}` | | `api/client.ts` 359 |
| `bridge/update/start`, `bridge/restart/start` | kept | `{ok, jobId, targetVersion?, message, logPath}` | | `api/client.ts` 385, 391 |
| `bridge/events/replay` | `Replay::after` | section 3.3 | | `api/ws.ts` 555 |
| `bridge/codex/app-server/restart` | `AgentsApi::restart` | `{ok:true, message:"Codex restarted."}` | Running Codex turns end as interrupted. | `api/client.ts` |
| `bridge/cursor/credentials/read` | `AgentsApi::view` | below | The old fields, filled from the state of the agent `cursor`. The bridge no longer sends the key to Cursor's web API to check it. | `api/client.ts` 379; `screens/SettingsScreen.tsx` 1918 to 1927 |
| `bridge/codex/auth/callback/forward` | not served | `-32000` "Sign in on the computer: run `codex login`." | No screen calls it. | `api/client.ts` 471 |

<!-- fixture: legacy/legacy.capabilities.read.response -->
```json
{
  "id": "1798189920004-21",
  "result": {
    "activeEngine": "codex",
    "availableEngines": ["codex", "opencode"],
    "unifiedChatList": true,
    "supports": {
      "reviewStart": true,
      "turnSteer": true,
      "commandOutputDelta": true,
      "selfUpdate": true,
      "browserPreview": true,
      "genericUiSurface": true
    },
    "engines": {
      "codex": {
        "state": "ready",
        "supports": {
          "reviewStart": true,
          "turnSteer": true,
          "compact": true,
          "fork": true
        }
      },
      "opencode": {
        "state": "ready",
        "supports": {
          "reviewStart": false,
          "turnSteer": true,
          "compact": false,
          "fork": true
        }
      }
    }
  }
}
```

<!-- fixture: legacy/legacy.cursor.credentials.read.response -->
```json
{
  "id": "1798189920004-23",
  "result": {
    "configured": true,
    "valid": true,
    "source": "env",
    "apiKeyName": null,
    "userEmail": null,
    "createdAt": null,
    "enabled": true,
    "runtimeAvailable": true,
    "active": false,
    "error": null
  }
}
```

| Field of the Cursor answer | Value |
|---|---|
| `enabled` | Cursor is enabled and visible on this contract. |
| `runtimeAvailable` | The `cursor-agent` program was found. |
| `active` | Cursor is the default agent. |
| `configured` | `CURSOR_API_KEY` is set, or the agent is signed in. |
| `valid` | `true` when the agent's last `session/list` or `session/new` worked; `false` when it answered that it is signed out; `null` while that is not known. The app shows "Connected" for `valid: true` with `runtimeAvailable: true`. |
| `source` | `"env"` when `CURSOR_API_KEY` is set, else `null`. |
| `apiKeyName`, `userEmail`, `createdAt` | `null`. |
| `error` | The agent's problem sentence, for example "Cursor is not installed on this computer." or the sign-in sentence; else `null`. |

`bridge/capabilities/changed` is now really sent when an agent's state changes (the app has listened for it since 5.2, `screens/SettingsScreen.tsx` 782).

### 4.2 Thread list and read

| Method | Served by | Notes | App code |
|---|---|---|---|
| `thread/list` | `CoreApi::list` | Params read: `cursor`, `limit` (default 20, at most 200), `archived`, `cwd`. Ignored: `sortKey`, `modelProviders`, `sourceKinds`. Result `{data:[Thread], nextCursor, backwardsCursor:null}`, newest first. Never waits for an agent and never fails because one agent failed. Sub-agent sessions are not threads. | `api/client.ts` 846; `api/chatMapping.ts` 303, 365 |
| `bridge/thread/list/stream/start`, `bridge/thread/list/stream/cancel` | `CoreApi::list` | Same params, events and result as today: one `bridge/thread/list/stream/batch {streamId, includeSubAgents, limit, done, elapsedMs, data}` per limit. | `api/client.ts` 771, 779, 187 |
| `thread/loaded/list` | `CoreApi::rows_since` | `{data:[threadId]}`: the sessions that are attached now. (Today this call fails with every current Codex; the app swallows the error.) | `api/client.ts` 911 |
| `thread/read` | `SessionApi::whole`, then `legacy::project::thread_with_turns` | Params `{threadId, includeTurns}`. With `includeTurns: false` it answers from the index. With `true` it returns every turn the bridge holds (section 5), a running one with what it holds so far (start of section 7). For a session that is only being viewed it first reads what is new from the agent, at most once a second, so the app's poll follows a chat that runs in a terminal. The app polls such a chat every 5 s: every 2 s only while it believes that a turn runs. It never takes the agent's lock. Loading the history writes no notification (7.2 rule 4). The projected JSON is cached per session and `rev`. | `api/client.ts` 1970; `api/chatMapping.ts` 608, 715 |
| `bridge/workspaces/list` | `CoreApi::workspaces` | Unchanged shape: `{bridgeRoot, allowOutsideRootCwd, workspaces:[{path, chatCount, updatedAt}]}`. | `api/client.ts` 921 |

<!-- fixture: legacy/legacy.thread.list.request -->
```json
{
  "id": "1798189920004-4",
  "method": "thread/list",
  "params": {
    "cursor": null,
    "limit": 20,
    "sortKey": "updated_at",
    "modelProviders": null,
    "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"],
    "archived": false,
    "cwd": null
  }
}
```

<!-- fixture: legacy/legacy.thread.list.response -->
```json
{
  "id": "1798189920004-4",
  "result": {
    "data": [
      {
        "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
        "engine": "codex",
        "name": "Fix flaky upload test",
        "title": "Fix flaky upload test",
        "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "createdAt": 1798189331,
        "updatedAt": 1798190172,
        "status": {"type": "idle"},
        "cwd": "/home/dev/app",
        "source": "appServer"
      },
      {
        "id": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
        "engine": "opencode",
        "name": "Add dark mode",
        "title": "Add dark mode",
        "preview": "Dark mode is behind the appearance setting now.",
        "createdAt": 1798188002,
        "updatedAt": 1798188931,
        "status": {"type": "idle"},
        "cwd": "/home/dev/app",
        "source": "appServer"
      }
    ],
    "nextCursor": null,
    "backwardsCursor": null
  }
}
```

Errors of `thread/read`:

| Case | Answer |
|---|---|
| The agent no longer has the chat (`session_gone`). | `-32000` "The agent no longer has this chat. You can still read what is cached here." |
| No such chat (`not_found`). Also every `cursor:` id of the 5.x Cursor integration: the `cursor-agent` program does not have those chats. | `-32000` "This chat is not on the computer any more." |
| `includeTurns: true`, the bridge holds no turn of the chat, and its history cannot be read now (`history.state` is `unavailable`: the agent does not start, its adapter is missing, the folder is not trusted). | `-32000` with the sentence of `history.message`. Not an empty thread: the app would replace its own copy of the chat with the empty one (`screens/MainScreen.tsx` 5053 to 5069). With turns in memory the call answers them. |
| An id with an unknown prefix. | `-32602` |

An id without a prefix is tried as `<default agent>:<id>`.

### 4.3 Create, resume, rename, fork

| Method | Served by | Notes | App code |
|---|---|---|---|
| `thread/start` | `CoreApi::create` | `engine` picks the agent (default: the default agent). An agent that is not visible here or not enabled is the `agent_disabled` sentence ("Cursor is turned off on this bridge."); one that cannot run is its own sentence (example below). `cwd` null or missing means the bridge's folder; a folder that does not exist is `-32602`; a folder with its own agent settings that nobody marked as trusted is the trust sentence below. `approvalPolicy`, `model`, `config.service_tier` become options (section 9). Ignored: `sandbox`, `developerInstructions`, `baseInstructions`, `personality`, `ephemeral`, `experimentalRawEvents`, `persistExtendedHistory`, `modelProvider`. Result `{thread, model, reasoningEffort}`. | `api/client.ts` 989 to 1008 |
| `thread/resume` | `SessionApi::detail` | Does not attach to the agent and does not change any option. The app calls it before every message to an idle chat, also before the first message of a new one. Result `{threadId, thread, model, reasoningEffort}` from what the bridge knows: `model` and `reasoningEffort` are the session's values when it is loaded, else the current values of the options the bridge last saw for that agent (9.3), else `null`. A `cwd` that differs from the session's folder is ignored: an agent session cannot move. The app keeps the new folder for its Git screen by itself (`api/client.ts` 1143 to 1160). | `api/client.ts` 1164 to 1236 |
| `thread/name/set` | `SessionApi::rename` | Accepts `name` or `threadName`. `{}`. The app calls it twice, once with each spelling. | `api/client.ts` 1905, 1934 |
| `thread/fork` | `CoreApi::fork` | `{thread}`, with `turns` as `thread/read` with `includeTurns: true` gives them: the app shows the result without reading again (`screens/MainScreen.tsx` 4953 to 4968). Agents without fork: `-32000` "This agent cannot copy a chat." | `api/client.ts` 1529 |

<!-- fixture: legacy/legacy.thread.start.request -->
```json
{
  "id": "1798189920004-7",
  "method": "thread/start",
  "params": {
    "engine": "codex",
    "model": "model-a",
    "modelProvider": null,
    "cwd": null,
    "approvalPolicy": "never",
    "sandbox": "danger-full-access",
    "config": null,
    "baseInstructions": null,
    "developerInstructions": "When you need clarification, call request_user_input instead of asking only in plain text. Provide 2-3 concise options whenever possible and use isOther when free-form input is appropriate.",
    "personality": null,
    "ephemeral": null,
    "experimentalRawEvents": true,
    "persistExtendedHistory": true
  }
}
```

<!-- fixture: legacy/legacy.thread.start.response -->
```json
{
  "id": "1798189920004-7",
  "result": {
    "thread": {
      "id": "codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d",
      "engine": "codex",
      "name": null,
      "title": null,
      "preview": "",
      "createdAt": 1798191600,
      "updatedAt": 1798191600,
      "status": {"type": "idle"},
      "cwd": "/home/dev/app",
      "source": "appServer",
      "turns": []
    },
    "model": "model-a",
    "reasoningEffort": "medium"
  }
}
```

<!-- fixture: legacy/legacy.thread.resume.request -->
```json
{
  "id": "1798189920004-8",
  "method": "thread/resume",
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "history": null,
    "path": null,
    "model": "model-a",
    "modelProvider": null,
    "cwd": "/home/dev/app",
    "approvalPolicy": "never",
    "sandbox": "danger-full-access",
    "config": null,
    "baseInstructions": null,
    "developerInstructions": "When you need clarification, call request_user_input instead of asking only in plain text. Provide 2-3 concise options whenever possible and use isOther when free-form input is appropriate.",
    "personality": null,
    "experimentalRawEvents": true,
    "persistExtendedHistory": true
  }
}
```

<!-- fixture: legacy/legacy.thread.resume.response -->
```json
{
  "id": "1798189920004-8",
  "result": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "thread": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "engine": "codex",
      "name": "Fix flaky upload test",
      "title": "Fix flaky upload test",
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "createdAt": 1798189331,
      "updatedAt": 1798190172,
      "status": {"type": "idle"},
      "cwd": "/home/dev/app",
      "source": "appServer"
    },
    "model": "model-a",
    "reasoningEffort": "medium"
  }
}
```

An agent that cannot run. The command comes from the error's action (section 2):

<!-- fixture: legacy/legacy.error.agent_not_installed -->
```json
{
  "id": "1798189920004-7",
  "error": {
    "code": -32000,
    "message": "Cursor is not installed on this computer. Run `curl https://cursor.com/install -fsS | bash` on the computer.",
    "data": {"code": "agent_not_installed", "retryable": false}
  }
}
```

A folder that carries its own agent settings and that nobody marked as trusted (`acp-bridge-design.md` 11.1). Shipped apps cannot ask the person, so the sentence says what to do on the computer. It is built from the agent's name, the first three of the files that were found, and the whole command: `clawdex trust <folder>` for Codex, `clawdex trust --agent opencode <folder>` for OpenCode. Only Codex keeps a record of its own, so only its sentence offers a start of the agent's program as a second way. `thread/start`, `turn/start`, `bridge/thread/queue/send` and `thread/fork` can answer it; nothing is created or sent:

<!-- fixture: legacy/legacy.error.folder_untrusted -->
```json
{
  "id": "1798189920004-7",
  "error": {
    "code": -32000,
    "message": "This folder has its own Codex settings (.codex/config.toml) and is not marked as trusted. On the computer run `clawdex trust /home/dev/app`, or open the folder once with `codex`, then try again.",
    "data": {"code": "folder_untrusted", "retryable": false}
  }
}
```

<!-- fixture: legacy/legacy.error.folder_untrusted.opencode -->
```json
{
  "id": "1798189920004-7",
  "error": {
    "code": -32000,
    "message": "This folder has its own OpenCode settings (opencode.json) and is not marked as trusted. On the computer run `clawdex trust --agent opencode /home/dev/app`, then try again.",
    "data": {"code": "folder_untrusted", "retryable": false}
  }
}
```

### 4.4 Commands the app sends as methods

| Method | Served by | Notes | App code |
|---|---|---|---|
| `review/start` | `SessionApi::send` with the text `/review` | Only when the agent advertises a `review` command. Result `{turn:{id}, reviewThreadId:<the same thread id>}`; the turn id is the id in `turn/started` (today the two differ). Otherwise `-32000` "Review is not available for this chat." | `api/client.ts` 1508 |
| `thread/compact/start` | `SessionApi::send` with the text `/compact` | Only when the agent advertises a `compact` command. `{}`. Otherwise `-32000` "Compacting is not available for this chat." | `api/client.ts` 1502 |

Both start an ordinary turn, with `turn/started` and `turn/completed`.

### 4.5 Turns and the queue

Section 6.

### 4.6 Approvals and questions

Section 8.

### 4.7 Models, settings, account

Section 9.

### 4.8 Services that do not depend on an agent

The code behind these is today's code with the fixes of `acp-bridge-design.md` section 12.6. Params and results keep their fields; added fields are named.

| Methods | Change the app can see | App code |
|---|---|---|
| `bridge/fs/list` | None. | `api/client.ts` 938 |
| `bridge/terminal/exec` | `bridge/terminal/completed` goes only to the socket that asked. An allow-list variable that is set but empty now means the default list, not "everything". | `api/client.ts` 1603 (`@` file index uses `git ls-files` through it) |
| `bridge/attachments/upload` | Uploads up to 20 MiB now work (frame limit). Same result `{path, fileName, mimeType, sizeBytes, kind}`. | `api/client.ts` 1415 |
| `bridge/voice/transcribe` | None. | `api/client.ts` 1419 |
| `bridge/git/status`, `diff`, `history`, `branches`, `stage`, `stageAll`, `unstage`, `unstageAll`, `commit`, `switch`, `push`, `clone` | `status` gains `ahead`, `behind`, `counts`, per-file `added` and `removed`, `truncated`, `detached`, `upstream`, `hasRemote` and `topLevel` (`bridge-protocol.md` 8.8); `branches` gains `truncated`. Mutations gain `timedOut`. `commit`, `push` and `clone` may take 120 s. `path` is taken literally. `diff` without a `path` param returns the whole diff as today. | `api/client.ts` 1646 to 1749; `screens/GitScreen.tsx` |
| `bridge/git/pull`, `fetch`, `restore` | New on the legacy side too (the 5.3.0 build calls them): `{code, stdout, stderr, pulled or fetched or restored, timedOut, cwd}`; `restore` also returns `path` and `action`. | 5.3.0 only |
| `bridge/push/register`, `unregister`, `list` | Section 10. | `api/client.ts` 368, 372 |
| `bridge/browser/session/create`, `sessions/list`, `session/close`, `targets/discover` | None. Tokens are random now. | `api/client.ts` 944 to 977 |
| `bridge/ui/present`, `update`, `dismiss`, `resolve` | Kept for outside callers. The bridge itself no longer produces the goal card (section 11). | `api/client.ts` 1584, 1596 |
| `bridge/github/auth/install` | None. | `api/client.ts` 1639 |

### 4.9 Methods that are gone

| Methods | Answer |
|---|---|
| The 23 forwarded app-server methods no shipped app calls: `thread/archive`, `thread/unarchive`, `thread/backgroundTerminals/clean`, `thread/rollback`, `skills/list`, `skills/config/write`, `skills/remote/list`, `skills/remote/export`, `command/exec`, `app/list`, `collaborationMode/list`, `config/value/write`, `config/batchWrite`, `config/mcpServer/reload`, `configRequirements/read`, `experimentalFeature/list`, `feedback/upload`, `fuzzyFileSearch/sessionStart`, `sessionUpdate`, `sessionStop`, `mcpServer/oauth/login`, `mcpServerStatus/list`, `mock/experimentalMethod` | `-32601` "`<method>` is not available on this bridge version." |
| The 5.3.0 build's `schedule/*`, `bridge/git/pr`, `bridge/terminal/exec/stream` | The same `-32601`. Their bridge side was never published. |

<!-- fixture: legacy/legacy.error.method_removed -->
```json
{
  "id": "1798189920004-22",
  "error": {"code": -32601, "message": "skills/list is not available on this bridge version."}
}
```

## 5. Thread, turn and item shapes

### 5.1 Thread

<!-- fixture: legacy/legacy.thread.read.request -->
```json
{
  "id": "1798189920004-5",
  "method": "thread/read",
  "params": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "includeTurns": true}
}
```

<!-- fixture: legacy/legacy.thread.read.response -->
```json
{
  "id": "1798189920004-5",
  "result": {
    "thread": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "engine": "codex",
      "name": "Fix flaky upload test",
      "title": "Fix flaky upload test",
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "createdAt": 1798189331,
      "updatedAt": 1798190172,
      "status": {"type": "idle"},
      "cwd": "/home/dev/app",
      "source": "appServer",
      "turns": [
        {
          "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "status": "completed",
          "items": [
            {
              "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:user",
              "type": "userMessage",
              "content": [
                {
                  "type": "text",
                  "text": "Find out why the upload test is flaky and fix it."
                }
              ]
            },
            {
              "id": "rs_41c07a",
              "type": "reasoning",
              "text": "The timer is module-level, so two tests share it."
            },
            {
              "id": "exec-41c0e2aa",
              "type": "commandExecution",
              "command": "npm test -- upload",
              "cwd": "/home/dev/app",
              "status": "completed",
              "aggregatedOutput": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
              "exitCode": 0
            },
            {
              "id": "patch-7e19b4c0",
              "type": "fileChange",
              "status": "completed",
              "changes": [{"path": "src/upload.ts", "kind": {"type": "update"}}],
              "diff": "--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -1,4 +1,8 @@\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n"
            },
            {
              "id": "msg_0b7d1e",
              "type": "agentMessage",
              "text": "The upload test was flaky because the retry timer was shared. I moved it into the request."
            }
          ]
        }
      ]
    }
  }
}
```

| Field | Value | Must not change because |
|---|---|---|
| `id` | The session id, `<engine>:<agent session id>`. The same string the app stored before the update. | Pins, drafts and per-chat files in the app are keyed by it. |
| `engine` | `codex`, `opencode` or `cursor`. | `api/chatMapping.ts` 488 |
| `name`, `title` | The title, or `null` when there is none. Both keys, same value. | `api/chatMapping.ts` 305 to 312 |
| `preview` | The end of the last assistant text, one line, at most 200 characters; `""` when unknown. | `api/chatMapping.ts` 378 to 386 (subtitle and title fallback) |
| `createdAt`, `updatedAt` | Integers, **seconds** since the epoch. `createdAt` falls back to `updatedAt`. | `api/chatMapping.ts` 143, 370 to 374 |
| `status` | An object: `{"type":"running"}` while a turn is not ended or a request is open, else `{"type":"idle"}`. | `api/chatMapping.ts` 193 to 266 |
| `cwd` | Absolute folder. | grouping in the drawer |
| `source` | Always `"appServer"`. | `api/chatMapping.ts` 496 (anything with a parent would be hidden as a sub-agent) |
| `turns` | Present only with `includeTurns: true`. Oldest first. | `api/chatMapping.ts` 715 |

### 5.2 Turn

| Field | Value |
|---|---|
| `id` | The core turn id. The same id in the `turn/start` result, in `bridge/thread/queue/send`, in `turn/started`, `turn/completed` and here (section 6.4). |
| `status` | `in_progress` (core states `starting`, `running`, `stopping`); `completed` (core `completed`, and `interrupted` of any kind); `failed`. These are the three words OpenCode threads have today. A stopped turn reads `completed` here, so a chat the person stopped is not drawn as an error in the list (`api/chatMapping.ts` 218 to 227 turns `interrupted` into the error state). |
| `error` | Only for `failed`: `{"message": <sentence>}`. Read by `api/chatMapping.ts` 268 to 300. |
| `items` | Section 5.3. Oldest first. |

At most one turn is `in_progress`, and it is the last one.

### 5.3 Items

The example holds one item of every type the bridge sends.

<!-- fixture: legacy/legacy.thread.read.items.response -->
```json
{
  "id": "1798189920004-6",
  "result": {
    "thread": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "engine": "codex",
      "name": "Fix flaky upload test",
      "title": "Fix flaky upload test",
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "createdAt": 1798189331,
      "updatedAt": 1798190403,
      "status": {"type": "running"},
      "cwd": "/home/dev/app",
      "source": "appServer",
      "turns": [
        {
          "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "status": "completed",
          "items": [
            {
              "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:user",
              "type": "userMessage",
              "content": [
                {
                  "type": "text",
                  "text": "Find out why the upload test is flaky and fix it."
                }
              ]
            },
            {
              "id": "rs_41c07a",
              "type": "reasoning",
              "text": "The timer is module-level, so two tests share it."
            },
            {
              "id": "read-88a1f0",
              "type": "toolCall",
              "tool": "read",
              "status": "completed",
              "args": {"path": "/home/dev/app/src/upload.ts"},
              "result": "export async function upload(file: File) {"
            },
            {
              "id": "mcp-5d02c1",
              "type": "mcpToolCall",
              "server": "docs",
              "tool": "search",
              "status": "completed",
              "result": {
                "content": [
                  {
                    "type": "text",
                    "text": "3 results for \"retry timer\""
                  }
                ]
              }
            },
            {
              "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:plan",
              "type": "toolCall",
              "tool": "Checklist",
              "status": "completed",
              "result": "[x] Reproduce the failure\n[x] Fix the timer\n[ ] Run the whole suite"
            },
            {
              "id": "exec-41c0e2aa",
              "type": "commandExecution",
              "command": "npm test -- upload",
              "cwd": "/home/dev/app",
              "status": "completed",
              "aggregatedOutput": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
              "exitCode": 0
            },
            {
              "id": "patch-7e19b4c0",
              "type": "fileChange",
              "status": "completed",
              "changes": [{"path": "src/upload.ts", "kind": {"type": "update"}}],
              "diff": "--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -1,4 +1,8 @@\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n"
            },
            {
              "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:x2",
              "type": "contextCompaction"
            },
            {
              "id": "msg_0b7d1e",
              "type": "agentMessage",
              "text": "The upload test was flaky because the retry timer was shared. I moved it into the request."
            }
          ]
        },
        {
          "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "status": "in_progress",
          "items": [
            {
              "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:user",
              "type": "userMessage",
              "content": [
                {
                  "type": "text",
                  "text": "Check @upload.ts against this screenshot."
                },
                {
                  "type": "mention",
                  "name": "upload.ts",
                  "path": "/home/dev/app/src/upload.ts"
                },
                {
                  "type": "localImage",
                  "path": "/home/dev/app/.clawdex-mobile-attachments/20261225-091955-120-4711-shot.png"
                }
              ]
            },
            {
              "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:x1",
              "type": "agentMessage",
              "text": "Note: Codex did not accept mode \"agent-full-access\". This turn runs in mode \"agent\"."
            },
            {
              "id": "exec-b7c2d9e4",
              "type": "commandExecution",
              "command": "rm -rf dist",
              "cwd": "/home/dev/app",
              "status": "failed",
              "aggregatedOutput": "Declined. It did not run."
            },
            {
              "id": "exec-5c9e0b13",
              "type": "commandExecution",
              "command": "npm run lint",
              "cwd": "/home/dev/app",
              "status": "failed",
              "aggregatedOutput": "src/upload.ts\n  14:9  error  'timer' is never reassigned\n",
              "exitCode": 1
            }
          ]
        }
      ]
    }
  }
}
```

| Core item | Legacy item | Fields | App code |
|---|---|---|---|
| `user` | `userMessage` | `id`, `content`: `{type:"text", text}`, `{type:"mention", name, path}`, `{type:"localImage", path}` | `api/chatMapping.ts` 735; `api/client.ts` 2676 to 2800 |
| `assistant` | `agentMessage` | `id`, `text` | `api/chatMapping.ts` 751 |
| `thought` | `reasoning` | `id`, `text` | `api/chatMapping.ts` 959, 1440 |
| `tool`, kind `execute` | `commandExecution` | `id`, `command`, `cwd`, `status`, `aggregatedOutput`, `exitCode` | `api/chatMapping.ts` 964 to 978 |
| `tool`, kind `edit` | `fileChange` | `id`, `status`, `changes`: `{path, kind:{type}}`, `diff` | `api/chatMapping.ts` 109, 1118; 5.3.0 reads `diff` |
| `tool`, kind `mcp` | `mcpToolCall` | `id`, `server`, `tool`, `status`, `result` or `error` | `api/chatMapping.ts` 980 |
| `tool`, any other kind | `toolCall` | `id`, `tool`, `status`, `args`, `result` | `api/chatMapping.ts` 1001 |
| `plan` with entries | `toolCall` with `tool: "Checklist"` | `result` is the list as lines `[x]`, `[~]`, `[ ]` | as above |
| `plan` with markdown | `agentMessage` | `text` is the plan | |
| `notice`, code `compacted` | `contextCompaction` | `id` | `api/chatMapping.ts` 1152 |
| `notice`, level `warning`, or code `mode_not_applied` | `agentMessage` | `text` is `Note: ` plus the notice text | |
| `request`, kind `approval` or `planReview`, open, without an option of kind `allow_once` | `agentMessage` | `id` is the request id; `text` is "Note: This request cannot be answered from this app. Press Stop to end the turn." Listed while the request is open (8.1). | |
| other `notice` items, other `request` items | not listed | The error of a failed turn is in the turn's `error`; requests travel as approvals and questions. | |

Rules:

1. **User messages echo what the client sent.** After `turn/start` the app looks in `thread/read` for the turn with the returned id and a `userMessage` whose text, mention paths and image paths equal what it sent; if it does not find one within 325 ms it adds a second copy of the message itself (`api/client.ts` 1991 to 2051, 2676 to 2709). So the `text` is stored unchanged, and `path` strings are returned exactly as received, never rewritten to a canonical form.
2. **Item ids are the core ids**, the same in live notifications and in `thread/read`.
3. **Status words.** In `thread/read`: `running` (core `pending`, `running`), `completed` (`done`), `failed` (`failed`, `declined`, `interrupted`). A command with a non-zero exit code is `failed` for every agent. A declined tool has the agent's own text as `aggregatedOutput` (`result` for a `toolCall`), or "Declined. It did not run." when the agent gave none, as Codex does. The app draws every word but `failed` as done: a refused command with any other word reads "Ran `rm -rf dist`" (`api/chatMapping.ts` 971 to 974, 995 to 1009, 1129 to 1132). The live `item/completed` says the same words, with two exceptions. A declined tool says `declined`. And a command never says `failed`: one that ran says `completed`, with its `exitCode` when it has one, and one that did not run says `declined`. A live `failed` of a command turns the line at the bottom to "Turn failed" while the turn goes on (`screens/MainScreen.tsx` 7055 to 7088), and neither a rejected command nor a failed one is a failure of the turn (7.2 rule 2). The transcript is drawn from `thread/read` alone (section 7), so the row says "Command failed" in every one of these cases.
4. **`aggregatedOutput`** is the first 8,192 bytes of the output the bridge holds, cut on a character boundary, followed by `\n[output truncated]` when it was cut. The app shows the first 8 lines (`api/chatMapping.ts` 1516 to 1556).
5. **`changes[].path`** is relative to the thread's folder when inside it. `kind.type` is `add`, `delete` or `update` (a rename is `update`). **`diff`** is the unified patch of all files of the item, at most 65,536 bytes, cut at a line end.
6. **`toolCall`**: `tool` is the agent's tool name, else the kind (`read`, `search`, `fetch`, `think`, `agent`, `other`). `args` is the call's input as a JSON object when it parses and is at most 8 KiB, else left out. `result` is the first 2,048 bytes of the output as a string, else left out.
7. **No `plan` items, ever.** The app turns its composer into plan mode when it sees a `plan` item or a plan update (`screens/MainScreen.tsx` 6710, 6753, 6995), and offers its own "Implement this plan?" card when the last completed turn holds one (`screens/mainScreenHelpers.ts` 2045 to 2063). Checklists and reviewed plans are therefore shown as a tool row and as an assistant message.
8. Items made by a sub-agent are listed in order like any other item. The sub-agent itself is a `toolCall` with `tool: "agent"`.
9. Reasoning, `Note:` messages and tool rows are ordinary items; the app's own setting decides what it shows (it hides reasoning for Codex).
10. **A tool that waits for an approval is not listed.** `thread/read` leaves a tool item out while an approval for it is open, and lists it when the answer is given. The app would write "Ran `<command>`" above the banner that asks whether the command may run. The live `item/started` is sent as always.

## 6. Turns

### 6.1 `turn/start`

<!-- fixture: legacy/legacy.turn.start.request -->
```json
{
  "id": "1798189920004-9",
  "method": "turn/start",
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "input": [{"type": "text", "text": "Now run the whole suite.", "text_elements": []}],
    "cwd": "/home/dev/app",
    "approvalPolicy": "never",
    "sandboxPolicy": null,
    "model": "model-a",
    "effort": "medium",
    "serviceTier": null,
    "summary": "auto",
    "personality": null,
    "outputSchema": null,
    "collaborationMode": {
      "mode": "default",
      "settings": {
        "model": "model-a",
        "reasoning_effort": "medium",
        "developer_instructions": null
      }
    }
  }
}
```

<!-- fixture: legacy/legacy.turn.start.response -->
```json
{
  "id": "1798189920004-9",
  "result": {"turn": {"id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "status": "in_progress", "items": []}}
}
```

| Step | What the bridge does |
|---|---|
| 1 | Reads `threadId`, `input`, `approvalPolicy`, `model`, `effort`, `serviceTier`, `collaborationMode.mode`. Ignores `cwd`, `sandboxPolicy`, `summary`, `personality`, `outputSchema`, `collaborationMode.settings`. |
| 2 | Maps `input`: `text` to a text block; `mention {name, path}` to a file block; `localImage {path}` to an image block. Paths are checked with `PathRules::check`; a path outside the allowed root is `-32602`. An unknown input type is `-32602`. |
| 3 | Maps the settings to option changes (section 9). They are applied before the prompt. The app names a model, an effort, an approval policy and a collaboration mode on every message, as the example shows. Each is compared with the session's current value, and the agent is called only for a difference. |
| 4 | Calls `SessionApi::send` with delivery `auto`, `force: true` and a `messageId` made by the bridge. |
| 5 | Answers `{turn:{id, status:"in_progress", items:[]}}` as soon as the turn is recorded: before the agent is prompted, and after the turn and its `userMessage` are readable through `thread/read`. |
| 6 | If a turn is already running, the message is queued and the answer carries the id the queued turn will have. (Today the agent decides what a second `turn/start` does.) |

Errors (nothing is recorded): `-32000` with the lock sentence (`session_open_elsewhere`; the queue call keeps the message instead, 6.2), the sign-in sentence, `agent_not_installed`, `agent_crashed` and the other agent errors, each as a sentence; the trust sentence of 4.3 (`folder_untrusted`); `-32000` "The agent no longer has this chat. You can still read what is cached here."

<!-- fixture: legacy/legacy.error.agent_signed_out -->
```json
{
  "id": "1798189920004-9",
  "error": {
    "code": -32000,
    "message": "Codex is signed out on this computer. Run `codex login` on the computer.",
    "data": {"code": "agent_signed_out", "retryable": false}
  }
}
```

After the answer, every failure is a `turn/completed` with `status: "failed"` and `error.message`.

### 6.2 The queue

| Method | Served by | Result | App code |
|---|---|---|---|
| `bridge/thread/queue/send {threadId, content, turnStart}` | as `turn/start` with `turnStart`, delivery `auto` | `{disposition:"sent", queue, turnId}` when a turn started; `{disposition:"queued", queue, turnId:null}` when it was queued, and when another program holds the chat (below) | `api/client.ts` 1283 to 1310 |
| `bridge/thread/queue/read {threadId}` | `SessionApi::detail` | QueueState | `api/client.ts` 1389 |
| `bridge/thread/queue/steer {threadId, itemId}` | `SessionApi::queue` | `{ok:true, queue}`. If the agent cannot take it now, the item moves to the front and stays queued; that is not an error. | `api/client.ts` 1398 |
| `bridge/thread/queue/cancel {threadId, itemId}` | `SessionApi::queue` | `{ok:true, queue}`; an unknown item is `-32000` "queued message not found", as today | `api/client.ts` 1408 |

<!-- fixture: legacy/legacy.queue.send.request -->
```json
{
  "id": "1798189920004-10",
  "method": "bridge/thread/queue/send",
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "content": "Then update the changelog.",
    "turnStart": {
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "input": [{"type": "text", "text": "Then update the changelog.", "text_elements": []}],
      "cwd": "/home/dev/app",
      "approvalPolicy": "untrusted",
      "sandboxPolicy": null,
      "model": "model-a",
      "effort": "medium",
      "serviceTier": null,
      "summary": "auto",
      "personality": null,
      "outputSchema": null,
      "collaborationMode": {
        "mode": "default",
        "settings": {
          "model": "model-a",
          "reasoning_effort": "medium",
          "developer_instructions": null
        }
      }
    }
  }
}
```

<!-- fixture: legacy/legacy.queue.send.sent.response -->
```json
{
  "id": "1798189920004-10",
  "result": {
    "disposition": "sent",
    "queue": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "items": [], "lastError": null},
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0"
  }
}
```

<!-- fixture: legacy/legacy.queue.send.queued.response -->
```json
{
  "id": "1798189920004-10",
  "result": {
    "disposition": "queued",
    "queue": {
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "items": [
        {
          "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9",
          "createdAt": "2026-12-25T09:18:30.005Z",
          "content": "Then update the changelog."
        }
      ],
      "lastError": null
    },
    "turnId": null
  }
}
```

QueueState is `{threadId, items:[{id, createdAt, content}], lastError}`. `id` is the core queue item id; `createdAt` is an RFC 3339 string; `content` is the display text the client sent (never empty: the app drops an item without it, `screens/mainScreenHelpers.ts` 1675 to 1720). `lastError` is `{message, operation, at, itemId}` or `null`; `operation` is `dispatch` or `steer`.

A held queue is shown through `lastError`, the only place the app shows queue trouble:

<!-- fixture: legacy/legacy.queue.read.response -->
```json
{
  "id": "1798189920004-11",
  "result": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "items": [
      {
        "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9",
        "createdAt": "2026-12-25T09:18:30.005Z",
        "content": "Then update the changelog."
      }
    ],
    "lastError": {
      "message": "The turn was stopped. Queued messages are waiting. Send a message to continue.",
      "operation": "dispatch",
      "at": "2026-12-25T09:19:02.000Z",
      "itemId": "q_01KDA7U2D5G8K1N4R7U0X3A6C9"
    }
  }
}
```

| Core hold reason | `lastError.message` |
|---|---|
| `stopped` | "The turn was stopped. Queued messages are waiting. Send a message to continue." |
| `failed` | "The last turn failed. Queued messages are waiting. Send a message to continue." |
| `declined` | "A request was declined. Queued messages are waiting. Send a message to continue." |
| `agent_exited` | "The agent stopped. Queued messages are waiting. Send a message to continue." |
| `open_elsewhere` | The lock sentence: "This chat is open in another Codex client. Close it there, wait a minute, then send again." |

The next send releases the hold; the queued messages then go first, in order. A queue does not survive a bridge restart (as today).

The reason `open_elsewhere` comes from the queue call alone. The app empties its input field before it sends and takes its copy of the message away when the call fails (`screens/MainScreen.tsx` 5761, 5902), so a refused message would have to be typed again. When another program holds the chat, `bridge/thread/queue/send` therefore does not fail: the message becomes the head of the queue, the queue is held, and the call answers `queued`. The message stays on the screen with the sentence and "Cancel". The next send tries again. While the other program still holds the chat, the hold stays and the new message waits behind the first.

<!-- fixture: legacy/legacy.queue.send.kept.response -->
```json
{
  "id": "1798189920004-10",
  "result": {
    "disposition": "queued",
    "queue": {
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "items": [
        {
          "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9",
          "createdAt": "2026-12-25T09:18:30.005Z",
          "content": "Then update the changelog."
        }
      ],
      "lastError": {
        "message": "This chat is open in another Codex client. Close it there, wait a minute, then send again.",
        "operation": "dispatch",
        "at": "2026-12-25T09:18:30.005Z",
        "itemId": "q_01KDA7U2D5G8K1N4R7U0X3A6C9"
      }
    },
    "turnId": null
  }
}
```

`bridge/thread/queue/updated` (QueueState) is sent whenever the queue of a thread changes, including when it empties.

### 6.3 Steer and stop

| Method | Served by | Result | App code |
|---|---|---|---|
| `turn/steer {threadId, expectedTurnId, input}` | `SessionApi::send` with delivery `steer` | `{turnId}`: the running turn when the message joined it; the id of the queued turn when it could not. A wrong `expectedTurnId` is `-32600` ``expected active turn id `x` but found `y` ``, as Codex answers today. No turn running: `-32000` "no active turn available to steer". | `api/client.ts` 1336 (no screen calls it; the queue's steer does) |
| `turn/interrupt {threadId, turnId}` | `SessionApi::stop` | `{}`. Safe to repeat. `turnId` is not checked: the running turn is stopped. Open approvals and questions of the thread are resolved first (section 8). If the agent does not confirm within 10 s the bridge ends the turn itself. | `api/client.ts` 1350; `screens/MainScreen.tsx` 4343 to 4498 |

<!-- fixture: legacy/legacy.turn.interrupt.request -->
```json
{
  "id": "1798189920004-12",
  "method": "turn/interrupt",
  "params": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0"}
}
```

<!-- fixture: legacy/legacy.turn.interrupt.response -->
```json
{"id": "1798189920004-12", "result": {}}
```

<!-- fixture: legacy/legacy.turn.steer.request -->
```json
{
  "id": "1798189920004-13",
  "method": "turn/steer",
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "expectedTurnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "input": [{"type": "text", "text": "Skip the slow tests.", "text_elements": []}]
  }
}
```

<!-- fixture: legacy/legacy.turn.steer.response -->
```json
{"id": "1798189920004-13", "result": {"turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0"}}
```

### 6.4 Invariants

Each has a test (section 12).

1. **One id.** The id returned by `turn/start` or `bridge/thread/queue/send` is the `turnId` of `turn/started` and `turn/completed` and the `id` of the turn in `thread/read`.
2. **Exactly one `turn/started` and one `turn/completed` per turn**, in that order, with top-level string `threadId`, `turnId` and (for completed) `status`. This holds for turns the agent starts by itself and for turns that fail before the agent is prompted.
3. **`thread/read` is ahead of the answer.** When `turn/start` answers, `thread/read` already returns the turn with its `userMessage`.
4. **Live ids equal stored ids.** Every `itemId` and `item.id` of a notification is the id `thread/read` returns for that item, once it lists the item (5.3 rule 10). An id never changes while the bridge runs: a turn found by reading keeps the id it first got, also when its first agent item arrives in a later read.
5. **Every `requested` gets a `resolved`**: when it is answered, when the turn is stopped, when the agent takes it back and when the agent's process ends. A repeated `requested` (3.2) carries the same `id`; one `resolved` closes it.

## 7. Notifications

Every frame is `{method, eventId, params}`. The bridge sends every notification to every legacy socket, as today; there is no subscription.

The app draws the transcript from `thread/read` alone. It reads the open chat every 2 s while a turn runs, and again on `thread/status/changed` and on `turn/completed` (`screens/MainScreen.tsx` 7674 to 7692, 7482, 7232). The text and output deltas below end in a place that nothing reads; they keep the "Working" line alive, and only the thought text of OpenCode threads is drawn from them. So what makes text appear on the phone while the agent writes is a rule about `thread/read`: **for a running turn it holds the open message and the output of the running command as far as they have grown, and it is never behind a frame that was sent.** The answer comes from memory, without a call to the agent: one read every 2 s per phone must be cheap.

<!-- fixture: legacy/legacy.thread.read.running.response -->
```json
{
  "id": "1798189920004-5",
  "result": {
    "thread": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "engine": "codex",
      "name": "Fix flaky upload test",
      "title": "Fix flaky upload test",
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "createdAt": 1798189331,
      "updatedAt": 1798190292,
      "status": {"type": "running"},
      "cwd": "/home/dev/app",
      "source": "appServer",
      "turns": [
        {
          "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "status": "completed",
          "items": [
            {
              "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:user",
              "type": "userMessage",
              "content": [
                {
                  "type": "text",
                  "text": "Find out why the upload test is flaky and fix it."
                }
              ]
            },
            {
              "id": "rs_41c07a",
              "type": "reasoning",
              "text": "The timer is module-level, so two tests share it."
            },
            {
              "id": "exec-41c0e2aa",
              "type": "commandExecution",
              "command": "npm test -- upload",
              "cwd": "/home/dev/app",
              "status": "completed",
              "aggregatedOutput": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
              "exitCode": 0
            },
            {
              "id": "patch-7e19b4c0",
              "type": "fileChange",
              "status": "completed",
              "changes": [{"path": "src/upload.ts", "kind": {"type": "update"}}],
              "diff": "--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -1,4 +1,8 @@\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n"
            },
            {
              "id": "msg_0b7d1e",
              "type": "agentMessage",
              "text": "The upload test was flaky because the retry timer was shared. I moved it into the request."
            }
          ]
        },
        {
          "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "status": "in_progress",
          "items": [
            {
              "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:user",
              "type": "userMessage",
              "content": [{"type": "text", "text": "Now run the whole suite."}]
            },
            {
              "id": "exec-41c0e2aa",
              "type": "commandExecution",
              "command": "npm test -- upload",
              "cwd": "/home/dev/app",
              "status": "running",
              "aggregatedOutput": "> vitest run upload\n"
            },
            {
              "id": "msg_0b7d1e",
              "type": "agentMessage",
              "text": "The upload test was flaky because "
            }
          ]
        }
      ]
    }
  }
}
```

### 7.1 What is sent

| Core change | Method | `params` | App code |
|---|---|---|---|
| A session is created through the bridge, or first appears in an agent's list after that agent's first complete list. Also once, for the agent's newest thread, when that first list arrives: the list call does not wait for a cold agent, and this makes an open drawer ask again. | `thread/started` | `{threadId, thread}` (thread without `turns`) | `navigation/DrawerContent.tsx` 766 (any of five events refreshes the list after 250 ms) |
| Title changed | `thread/name/updated` | `{threadId, threadName}` | `screens/MainScreen.tsx` 6097 |
| A turn opens; a turn ends; new content from another program was read | `thread/status/changed` | `{threadId, status}`, `status` a **string**: `running`, `completed`, `failed` or `interrupted` | `screens/MainScreen.tsx` 7388 to 7496; `screens/mainScreenHelpers.ts` 220 to 238, 2820 |
| A turn opens | `turn/started` | `{threadId, turnId, turn:{id, status:"in_progress"}}` | `screens/MainScreen.tsx` 6533 to 6592 |
| A turn ends | `turn/completed` | `{threadId, turnId, status, error?, turn:{id, status, error}}` | `screens/MainScreen.tsx` 7096 to 7234 |
| A tool or thought item appears | `item/started` | `{threadId, turnId, item}` | `screens/MainScreen.tsx` 6594 to 6728 |
| An item reaches a final status, or changes after that (a background command that ends later) | `item/completed` | `{threadId, turnId, item}` | `screens/MainScreen.tsx` 7037 to 7092 |
| Assistant text grows | `item/agentMessage/delta` | `{threadId, turnId, itemId, delta}` | `screens/MainScreen.tsx` 6481 to 6515 |
| Thought text grows | `item/reasoning/textDelta` | `{threadId, turnId, itemId, delta}` | `screens/MainScreen.tsx` 6860 |
| Command output grows | `item/commandExecution/outputDelta` | `{threadId, turnId, itemId, delta}` | `screens/MainScreen.tsx` 6889 |
| Context use changed | `thread/tokenUsage/updated` | `{threadId, turnId?, modelContextWindow, tokenUsage:{total:{totalTokens}, last:{totalTokens}, modelContextWindow}}` | `screens/MainScreen.tsx` 1109 to 1160, 6517 |
| Codex quota changed | `account/rateLimits/updated` | `{rateLimits}` (section 9.5) | `screens/MainScreen.tsx` 6086 |
| Codex sign-in state changed | `account/updated` | `{authMode, planType:null}`, `authMode` `chatgpt`, `apikey` or `null` | |
| An approval or plan review that has an `allow_once` option opens; stops being open | `bridge/approval.requested`; `bridge/approval.resolved` | section 8 | `screens/MainScreen.tsx` 7246, 7357 |
| A question opens, and again after every `turn/completed` of its thread while it is open (3.2); stops being open | `bridge/userInput.requested`; `bridge/userInput.resolved` | section 8 | `screens/MainScreen.tsx` 7269, 7296 |
| The queue of a thread changed | `bridge/thread/queue/updated` | QueueState | `screens/MainScreen.tsx` 7236 |
| Files changed in a repository (a Git call, or a turn that edited files) | `bridge/git/updated` | the result of `bridge/git/status` | ignored by 5.2; read by 5.3.0 |
| An agent's state changed | `bridge/capabilities/changed` | the result of `bridge/capabilities/read` | `screens/SettingsScreen.tsx` 782 |

A user message gets no notification: the app adds its own copy (5.3 rule 1).

<!-- fixture: legacy/legacy.thread.started.notification -->
```json
{
  "method": "thread/started",
  "eventId": 1798189200000030,
  "params": {
    "threadId": "codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d",
    "thread": {
      "id": "codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d",
      "engine": "codex",
      "name": null,
      "title": null,
      "preview": "",
      "createdAt": 1798191600,
      "updatedAt": 1798191600,
      "status": {"type": "idle"},
      "cwd": "/home/dev/app",
      "source": "appServer"
    }
  }
}
```

<!-- fixture: legacy/legacy.thread.name.updated.notification -->
```json
{
  "method": "thread/name/updated",
  "eventId": 1798189200000031,
  "params": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "threadName": "Fix flaky upload test"}
}
```

<!-- fixture: legacy/legacy.thread.status.changed.notification -->
```json
{
  "method": "thread/status/changed",
  "eventId": 1798189200000042,
  "params": {"threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "status": "running"}
}
```

<!-- fixture: legacy/legacy.turn.started.notification -->
```json
{
  "method": "turn/started",
  "eventId": 1798189200000043,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "turn": {"id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "status": "in_progress"}
  }
}
```

<!-- fixture: legacy/legacy.item.started.notification -->
```json
{
  "method": "item/started",
  "eventId": 1798189200000044,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "item": {
      "id": "exec-41c0e2aa",
      "type": "commandExecution",
      "command": "npm test -- upload",
      "cwd": "/home/dev/app",
      "status": "running"
    }
  }
}
```

<!-- fixture: legacy/legacy.item.commandExecution.outputDelta.notification -->
```json
{
  "method": "item/commandExecution/outputDelta",
  "eventId": 1798189200000045,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "itemId": "exec-41c0e2aa",
    "delta": "> vitest run upload\n"
  }
}
```

<!-- fixture: legacy/legacy.item.completed.notification -->
```json
{
  "method": "item/completed",
  "eventId": 1798189200000046,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "item": {
      "id": "exec-41c0e2aa",
      "type": "commandExecution",
      "command": "npm test -- upload",
      "cwd": "/home/dev/app",
      "status": "completed",
      "aggregatedOutput": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
      "exitCode": 0
    }
  }
}
```

A command that ended with exit code 1. The live frame says `completed`; `thread/read` says `failed` for the same item (5.3 rule 3):

<!-- fixture: legacy/legacy.item.completed.nonzero.notification -->
```json
{
  "method": "item/completed",
  "eventId": 1798189200000071,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "item": {
      "id": "exec-5c9e0b13",
      "type": "commandExecution",
      "command": "npm run lint",
      "cwd": "/home/dev/app",
      "status": "completed",
      "aggregatedOutput": "src/upload.ts\n  14:9  error  'timer' is never reassigned\n",
      "exitCode": 1
    }
  }
}
```

<!-- fixture: legacy/legacy.item.completed.fileChange.notification -->
```json
{
  "method": "item/completed",
  "eventId": 1798189200000047,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "item": {
      "id": "patch-7e19b4c0",
      "type": "fileChange",
      "status": "completed",
      "changes": [{"path": "src/upload.ts", "kind": {"type": "update"}}],
      "diff": "--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -1,4 +1,8 @@\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n"
    }
  }
}
```

<!-- fixture: legacy/legacy.item.reasoning.textDelta.notification -->
```json
{
  "method": "item/reasoning/textDelta",
  "eventId": 1798189200000048,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "itemId": "rs_41c07a",
    "delta": "The timer is module-level"
  }
}
```

<!-- fixture: legacy/legacy.item.agentMessage.delta.notification -->
```json
{
  "method": "item/agentMessage/delta",
  "eventId": 1798189200000049,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "itemId": "msg_0b7d1e",
    "delta": "The upload test was flaky because "
  }
}
```

<!-- fixture: legacy/legacy.thread.tokenUsage.updated.notification -->
```json
{
  "method": "thread/tokenUsage/updated",
  "eventId": 1798189200000050,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "modelContextWindow": 200000,
    "tokenUsage": {
      "total": {"totalTokens": 58210},
      "last": {"totalTokens": 58210},
      "modelContextWindow": 200000
    }
  }
}
```

<!-- fixture: legacy/legacy.turn.completed.notification -->
```json
{
  "method": "turn/completed",
  "eventId": 1798189200000052,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "status": "completed",
    "turn": {"id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "status": "completed", "error": null}
  }
}
```

<!-- fixture: legacy/legacy.turn.completed.failed.notification -->
```json
{
  "method": "turn/completed",
  "eventId": 1798189200000060,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
    "status": "failed",
    "error": {"message": "Codex stopped unexpectedly. Send again to restart it."},
    "turn": {
      "id": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "status": "failed",
      "error": {"message": "Codex stopped unexpectedly. Send again to restart it."}
    }
  }
}
```

<!-- fixture: legacy/legacy.turn.completed.interrupted.notification -->
```json
{
  "method": "turn/completed",
  "eventId": 1798189200000061,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "status": "interrupted",
    "turn": {"id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "status": "interrupted", "error": null}
  }
}
```

<!-- fixture: legacy/legacy.queue.updated.notification -->
```json
{
  "method": "bridge/thread/queue/updated",
  "eventId": 1798189200000067,
  "params": {
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "items": [
      {
        "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9",
        "createdAt": "2026-12-25T09:18:30.005Z",
        "content": "Then update the changelog."
      }
    ],
    "lastError": null
  }
}
```

<!-- fixture: legacy/legacy.account.rateLimits.updated.notification -->
```json
{
  "method": "account/rateLimits/updated",
  "eventId": 1798189200000068,
  "params": {
    "rateLimits": {
      "limitId": "codex",
      "limitName": null,
      "primary": {"usedPercent": 42, "windowDurationMins": 300, "resetsAt": 1798225200},
      "secondary": {"usedPercent": 7, "windowDurationMins": 10080, "resetsAt": 1798585200},
      "credits": null,
      "planType": null
    }
  }
}
```

<!-- fixture: legacy/legacy.git.updated.notification -->
```json
{
  "method": "bridge/git/updated",
  "eventId": 1798189200000069,
  "params": {
    "branch": "main",
    "clean": false,
    "raw": "## main...origin/main [ahead 1]\n M src/upload.ts",
    "cwd": "/home/dev/app",
    "files": [
      {
        "path": "src/upload.ts",
        "originalPath": null,
        "indexStatus": " ",
        "worktreeStatus": "M",
        "staged": false,
        "unstaged": true,
        "untracked": false,
        "added": 6,
        "removed": 2
      }
    ],
    "ahead": 1,
    "behind": 0,
    "counts": {"staged": 0, "unstaged": 1, "untracked": 0},
    "truncated": false,
    "detached": false,
    "upstream": "origin/main",
    "hasRemote": true,
    "topLevel": "/home/dev/app"
  }
}
```

<!-- fixture: legacy/legacy.capabilities.changed.notification -->
```json
{
  "method": "bridge/capabilities/changed",
  "eventId": 1798189200000070,
  "params": {
    "activeEngine": "codex",
    "availableEngines": ["codex", "opencode"],
    "unifiedChatList": true,
    "supports": {
      "reviewStart": true,
      "turnSteer": true,
      "commandOutputDelta": true,
      "selfUpdate": true,
      "browserPreview": true,
      "genericUiSurface": true
    },
    "engines": {
      "codex": {
        "state": "ready",
        "supports": {
          "reviewStart": true,
          "turnSteer": true,
          "compact": true,
          "fork": true
        }
      },
      "opencode": {
        "state": "ready",
        "supports": {
          "reviewStart": false,
          "turnSteer": true,
          "compact": false,
          "fork": true
        }
      }
    }
  }
}
```

### 7.2 Rules

1. **Both spellings of the turn fields.** The app reads `params.turnId ?? turn.id` and `turn.status ?? params.status` (`screens/MainScreen.tsx` 6547 to 6552, 7107 to 7113). The flat fields are what today's OpenCode threads send; the nested ones are what Codex threads send. Both are always present and always equal.
2. **Turn status words in `turn/completed`:**

| Core ending | `status` | Why |
|---|---|---|
| `completed` | `completed` | |
| `interrupted`, reason `stopped` | `interrupted` | Unchanged. The app shows "Turn stopped" on the device that pressed Stop and "Turn failed" elsewhere, and reads the chat again at once (`screens/MainScreen.tsx` 7160 to 7232). `thread/read` says `completed` for a stopped turn (5.2), so the line ends as "Turn completed" on every device. |
| `interrupted`, reason `declined` (the person rejected a request and the agent ended the turn) | `completed` | `interrupted` without a Stop on this device is drawn as a red "Turn failed". A declined request is not a failure. Codex ends the turn on its usual reject option. |
| `failed` | `failed`, with `error.message` (one sentence) | |

3. **`thread/status/changed` never carries `idle` or any other word.** The app treats a word it does not know as "working" (`screens/MainScreen.tsx` 7397 to 7410). The status event comes before `turn/started` when a turn opens and before `turn/completed` when it ends, as OpenCode threads do today. It is sent once per change, not once per agent heartbeat.
4. **Content found by reading is never sent as item frames.** A follow read that brought new items (a chat that runs in a terminal) writes one `thread/status/changed` with `completed` and nothing else. That makes the app reload the thread without showing "Working" for work the bridge cannot see. No `turn/started` or `turn/completed` is sent for turns the bridge did not run, and no push. A first load of a chat's history, a reload and a `reset` write no frame at all and leave the replay ring as it is: the app asked for the chat and gets it in the answer of `thread/read`. (An `item/completed` for an old failed command would show "Turn failed", and a long history would push every live event out of the ring.)
5. **Assistant messages** get deltas and one `item/completed` with the whole text, no `item/started`.
6. **Deltas are paced**: at most one per item every 50 ms. Output deltas carry at most 8,192 bytes; when a command writes faster, output is skipped in the live stream and is complete in `item/completed` (up to the limit of 5.3 rule 4).
7. **Never sent:** `turn/plan/updated`, `item/plan/delta` and items of type `plan` (5.3 rule 7); `codex/event/*`; `turn/diff/updated`; `item/reasoning/summaryTextDelta`, `item/reasoning/summaryPartAdded`; `item/commandExecution/terminalInteraction`; `item/mcpToolCall/progress`; `account/login/completed`; `thread/compacted`; `error`; `rawResponseItem/completed` and every other Codex pass-through; `bridge/tool.call.unsupported`; `bridge/account.chatgptAuthTokens.refresh.required`; `bridge/thread/list/stream/error` (the list cannot fail any more). The app works without each of them: OpenCode threads never had them.
8. `bridge/terminal/completed` goes only to the socket that called `bridge/terminal/exec`. `bridge/ui.present`, `bridge/ui.update`, `bridge/ui.dismiss` and `bridge/ui.resolved` are sent only as the result of the matching `bridge/ui/*` call. One exception: when a turn starts whose message begins with `/goal `, the bridge sends `bridge/ui.dismiss` with the `id` `goal-<threadId>` after `turn/started`. The app makes a card of its own for such a message and waits for the bridge's card, which no longer comes (`screens/MainScreen.tsx` 5654 to 5680, 7342 to 7354).
9. **A question is written again after every `turn/completed` of its thread while it is open** (3.2, 8.5).
10. **The end of the last turn is written once more when a thread without a running turn loses its last open request.** The frame is the `turn/completed` of the thread's last turn, with a new `eventId`, the real status and the real error. A question switches the app's composer to plan mode, and only a `turn/completed` switches it back (`screens/MainScreen.tsx` 7280, 7232, 1986). The same frame takes away the "running" mark that a request sets on the chat in the drawer for up to six hours (`navigation/drawerRuntimeIndicators.ts` 12, 60, 156 to 183). When the answer makes the agent work again, that turn follows the frame; the frame does no harm before it.

The frame of rule 8:

<!-- fixture: legacy/legacy.ui.dismiss.notification -->
```json
{
  "method": "bridge/ui.dismiss",
  "eventId": 1798189200000072,
  "params": {
    "id": "goal-codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"
  }
}
```

### 7.3 Order in a turn

`contracts/legacy/legacy.scenario.turn.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `bridge/thread/queue/send` request | the app's normal send for an existing chat |
| 2 | bridge | `thread/status/changed` `running` | may also arrive after the response |
| 3 | bridge | `turn/started` | exactly one per turn |
| 4 | bridge | response | sent when the turn is recorded; thread/read already holds the turn and its userMessage |
| 5 | bridge | `item/started` `reasoning` `rs_41c07a` |  |
| 6 | bridge | `item/reasoning/textDelta` |  |
| 7 | bridge | `item/completed` `reasoning` `rs_41c07a` |  |
| 8 | bridge | `item/started` `commandExecution` `exec-41c0e2aa` |  |
| 9 | bridge | `item/commandExecution/outputDelta` |  |
| 10 | bridge | `item/completed` `commandExecution` `exec-41c0e2aa` |  |
| 11 | bridge | `item/started` `fileChange` `patch-7e19b4c0` |  |
| 12 | bridge | `item/completed` `fileChange` `patch-7e19b4c0` |  |
| 13 | bridge | `item/agentMessage/delta` |  |
| 14 | bridge | `item/agentMessage/delta` |  |
| 15 | bridge | `item/completed` `agentMessage` `msg_0b7d1e` | agent messages also get item/completed with the whole text |
| 16 | bridge | `thread/tokenUsage/updated` |  |
| 17 | bridge | `thread/status/changed` `completed` |  |
| 18 | bridge | `turn/completed` `completed` | exactly one per turn |
| 19 | bridge | `bridge/git/updated` | the turn changed files |
| 20 | client | `thread/read` request | the app reloads the chat |
| 21 | bridge | response | the same ids as the live events |

## 8. Approvals and questions

### 8.1 The approval object

Built from a core request of kind `approval` or `planReview`. Requests of kind `signIn` are never sent here. A request without an option of kind `allow_once` is not sent as an approval either: no button of the app's banner could be served, and after an error answer the banner stays dead, Deny included (`components/ApprovalBanner.tsx` 18 to 23). The thread shows a `Note:` message instead (5.3) and reads `running` until the request is answered in the native app or the turn is stopped: Stop in the shipped app withdraws the request (6.3). Every request recorded for Codex and OpenCode has such an option.

<!-- fixture: legacy/legacy.approval.requested.notification -->
```json
{
  "method": "bridge/approval.requested",
  "eventId": 1798189200000062,
  "params": {
    "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
    "kind": "commandExecution",
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "itemId": "exec-9a3f77d1",
    "requestedAt": "2026-12-25T09:20:03.120Z",
    "reason": null,
    "command": "touch approved.txt && echo approved",
    "cwd": "/home/dev/app",
    "grantRoot": null,
    "proposedExecpolicyAmendment": [
      "Yes, and don't ask again for commands that start with `touch approved.txt`"
    ]
  }
}
```

<!-- fixture: legacy/legacy.approval.requested.fileChange.notification -->
```json
{
  "method": "bridge/approval.requested",
  "eventId": 1798189200000063,
  "params": {
    "id": "r_01KDA7QA1B2C3D4E5F6G7H8J9K",
    "kind": "fileChange",
    "threadId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
    "turnId": "t_01KDA7Q9Z8Y7X6W5V4U3T2S1R0",
    "itemId": "call_e41f",
    "requestedAt": "2026-12-25T09:26:40.000Z",
    "reason": "Edit src/config.ts",
    "command": "Edit src/config.ts",
    "cwd": "/home/dev/app",
    "grantRoot": null,
    "proposedExecpolicyAmendment": null
  }
}
```

| Field | Value | Note |
|---|---|---|
| `id` | The request id. | |
| `kind` | `fileChange` when the tool item is an edit, else `commandExecution`. | The app accepts only these two (`screens/mainScreenHelpers.ts` 3002 to 3024). |
| `threadId`, `turnId`, `itemId`, `requestedAt` | All four are non-empty strings; the app drops the approval otherwise. `turnId` is the request's turn, or `unknown-turn`. `itemId` is the tool item's id, or the request id. `requestedAt` is RFC 3339. | same |
| `command` | The command; else the request title ("Edit src/config.ts", "Implement this plan?"). | shown in the banner |
| `cwd` | The command's folder, else the thread's folder. | |
| `reason` | `null`. For a `fileChange`: the request title, as in `command`. For a plan review: "Allow implements the plan. Deny keeps planning." | For a file change the banner shows the words "File change" and `reason`, not `command` (`components/ApprovalBanner.tsx` 31 to 47). The bridge invents no reason. |
| `grantRoot` | `null`. | |
| `proposedExecpolicyAmendment` | `[<the agent's label of its rule option>]` when the request has an option that stores a lasting rule (profile `rule_options`; Codex: `accept_execpolicy_amendment`), else `null`. | A non-empty array makes the app show "Allow similar" (`components/ApprovalBanner.tsx` 30). |

### 8.2 Decisions

`bridge/approvals/resolve {id, decision}` answers `{ok:true, approval, decision}`. The rule: **never grant more than the button says.**

| Button | `decision` | Option the bridge picks | When the agent has no such option |
|---|---|---|---|
| Allow once | `accept`, `approved` | the first option of kind `allow_once` | Cannot happen: such a request is not sent as an approval (8.1). |
| Session | `acceptForSession`, `approved_for_session` | the first option whose id is session-scoped for this agent (profile `session_scope_options`; Codex: `allow_for_session`, `allow_session`, `allow_permissions_session`) | Falls back to the first `allow_once` option. OpenCode's `always` is kept for the project and for later sessions, so it is not used here (today's bridge does use it). |
| Allow similar | `{acceptWithExecpolicyAmendment:{...}}`, `{approved_execpolicy_amendment:{...}}` | the option named in `proposedExecpolicyAmendment` | Falls back to the first `allow_once` option. |
| Deny | `decline`, `denied` | the first option of kind `reject_once` (Codex: `cancel`, which also ends the turn; plan review: `revise_plan`) | answer `cancelled` |
| (push action, no button) | `cancel`, `abort` | answer `cancelled`, then stop the turn | |

Errors: `-32004` with `data.error: "approval_not_found"` when the id is unknown or the request is not open any more (answered on another device, withdrawn, expired); `-32602` with today's sentence for a decision that is none of the above.

A banner whose button was tapped has no button left, and nothing but `bridge/approval.resolved` with its id takes it away (`components/ApprovalBanner.tsx` 24 to 29). So together with `-32004` the bridge writes the `resolved` frame of that id to that socket; for an id it does not know, the frame holds the `id` and `resolvedAt`, and its other fields are `null`. When an answer is refused and the request is still open, the bridge writes `resolved` to that socket and then, after the pause of 3.2, the same `requested` again.

<!-- fixture: legacy/legacy.approvals.resolve.request -->
```json
{
  "id": "1798189920004-15",
  "method": "bridge/approvals/resolve",
  "params": {"id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6", "decision": "accept"}
}
```

<!-- fixture: legacy/legacy.approvals.resolve.response -->
```json
{
  "id": "1798189920004-15",
  "result": {
    "ok": true,
    "approval": {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "kind": "commandExecution",
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "itemId": "exec-9a3f77d1",
      "requestedAt": "2026-12-25T09:20:03.120Z",
      "reason": null,
      "command": "touch approved.txt && echo approved",
      "cwd": "/home/dev/app",
      "grantRoot": null,
      "proposedExecpolicyAmendment": [
        "Yes, and don't ask again for commands that start with `touch approved.txt`"
      ]
    },
    "decision": "accept"
  }
}
```

<!-- fixture: legacy/legacy.error.approval_not_found -->
```json
{
  "id": "1798189920004-15",
  "error": {"code": -32004, "message": "Approval not found.", "data": {"error": "approval_not_found"}}
}
```

`bridge/approval.resolved` is sent to every socket whenever the request stops being open, whoever caused it:

<!-- fixture: legacy/legacy.approval.resolved.notification -->
```json
{
  "method": "bridge/approval.resolved",
  "eventId": 1798189200000064,
  "params": {
    "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "decision": "accept",
    "resolvedAt": "2026-12-25T09:20:09.048Z"
  }
}
```

`decision` is what the legacy client sent; `cancel` when the request was withdrawn or expired or the turn was stopped; and for an answer given through the new protocol the nearest word (`accept` for an allow option, `decline` for a reject option).

`bridge/approvals/list` returns the open approvals of visible threads, newest first:

<!-- fixture: legacy/legacy.approvals.list.response -->
```json
{
  "id": "1798189920004-14",
  "result": [
    {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "kind": "commandExecution",
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "itemId": "exec-9a3f77d1",
      "requestedAt": "2026-12-25T09:20:03.120Z",
      "reason": null,
      "command": "touch approved.txt && echo approved",
      "cwd": "/home/dev/app",
      "grantRoot": null,
      "proposedExecpolicyAmendment": [
        "Yes, and don't ask again for commands that start with `touch approved.txt`"
      ]
    }
  ]
}
```

### 8.3 Questions

Built from a core request of kind `question`.

<!-- fixture: legacy/legacy.userInput.requested.notification -->
```json
{
  "method": "bridge/userInput.requested",
  "eventId": 1798189200000065,
  "params": {
    "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
    "itemId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
    "requestedAt": "2026-12-25T09:31:05.400Z",
    "questions": [
      {
        "id": "question_0",
        "header": "Question",
        "question": "Which environment?",
        "isOther": true,
        "isSecret": false,
        "options": [
          {"label": "Staging", "description": ""},
          {"label": "Production", "description": ""},
          {
            "label": "None of the above",
            "description": "Provide a different answer in the note field."
          }
        ]
      }
    ]
  }
}
```

| Field | Value |
|---|---|
| `id`, `threadId`, `turnId`, `itemId`, `requestedAt` | Non-empty strings (`screens/mainScreenHelpers.ts` 652 to 668). `itemId` is the request id. |
| `questions` | One entry per form field, in the agent's order. A companion field (the free-text partner of a choice) is not an entry of its own. An optional `text` field is left out when another entry remains: the app refuses to submit while an entry is empty (`screens/MainScreen.tsx` 7744 to 7750). |
| `questions[].id` | The field id. |
| `questions[].header` | The field's label; "Question" when it is empty or equal to `question`. The app prints both lines (`screens/MainScreen.tsx` 9461, 9462) and drops an entry without a header. |
| `questions[].question` | The field's description, else its label. Never empty. (Not the request's title: for a form with two questions Codex's title is "Which environment? (+1 more)".) |
| `questions[].options` | For `choice` and `multi` fields: `[{label, description}]`. For `boolean`: Yes and No. For `text` and `number`: `null`. |
| `questions[].isOther` | True when the field has a companion field, or is `text` or `number`. |
| `questions[].isSecret` | The field's `secret`. |

`bridge/userInput/resolve {id, answers:{<questionId>:{answers:[string]}}}` answers `{ok:true, request}`.

<!-- fixture: legacy/legacy.userInput.resolve.request -->
```json
{
  "id": "1798189920004-17",
  "method": "bridge/userInput/resolve",
  "params": {"id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D", "answers": {"question_0": {"answers": ["Staging"]}}}
}
```

<!-- fixture: legacy/legacy.userInput.resolve.response -->
```json
{
  "id": "1798189920004-17",
  "result": {
    "ok": true,
    "request": {
      "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "itemId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "requestedAt": "2026-12-25T09:31:05.400Z",
      "questions": [
        {
          "id": "question_0",
          "header": "Question",
          "question": "Which environment?",
          "isOther": true,
          "isSecret": false,
          "options": [
            {"label": "Staging", "description": ""},
            {"label": "Production", "description": ""},
            {
              "label": "None of the above",
              "description": "Provide a different answer in the note field."
            }
          ]
        }
      ]
    }
  }
}
```

The app splits every answer at commas and line breaks before it sends it, also a tapped option, trims the pieces and drops empty ones (`screens/mainScreenHelpers.ts` 997 to 1003). The bridge undoes that:

| Field type | How the strings become a value |
|---|---|
| `choice` | Split the label and the value of every option the way the app splits an answer: at commas and line breaks, each piece trimmed, empty pieces dropped. If the answer's strings equal the pieces of an option (exactly, then ignoring case), the answer is that option. Else, with a companion field, the strings joined with `", "` are the companion's value. Else `-32602` "Pick one of the listed answers." |
| `multi` | First try all strings as one option, as for `choice`. Else the strings are taken from the front: an option whose pieces come next is that option; a string that starts no option goes, joined with the others of its kind, into the companion field when there is one. |
| `text` | The strings joined with `", "`. Line breaks the person typed are lost in the app. |
| `number` | The joined text parsed as a number; else `-32602`. |
| `boolean` | `yes`, `true`, `1` and `no`, `false`, `0`, ignoring case. |

A missing answer for a required field is `-32602` "answers must map question ids to non-empty answers arrays" (today's text). An unknown or closed id is `-32004` with `data.error: "user_input_not_found"`. Together with it the bridge writes `bridge/userInput.resolved` with that id to that socket, as for approvals (8.2): the question is a window without a way out, and only an accepted answer, this frame or a `turn/completed` closes it (`screens/MainScreen.tsx` 9435 to 9442, 7313).

<!-- fixture: legacy/legacy.userInput.resolved.notification -->
```json
{
  "method": "bridge/userInput.resolved",
  "eventId": 1798189200000066,
  "params": {
    "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
    "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
    "resolvedAt": "2026-12-25T09:31:20.000Z"
  }
}
```

New: `bridge/userInput/list` returns the open questions, newest first. Shipped apps never call it; they are served by the repeat on connect (section 3.2).

<!-- fixture: legacy/legacy.userInput.list.response -->
```json
{
  "id": "1798189920004-16",
  "result": [
    {
      "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "itemId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "requestedAt": "2026-12-25T09:31:05.400Z",
      "questions": [
        {
          "id": "question_0",
          "header": "Question",
          "question": "Which environment?",
          "isOther": true,
          "isSecret": false,
          "options": [
            {"label": "Staging", "description": ""},
            {"label": "Production", "description": ""},
            {
              "label": "None of the above",
              "description": "Provide a different answer in the note field."
            }
          ]
        }
      ]
    }
  ]
}
```

Known app behaviour that stays: a question switches the app's composer to plan mode (`screens/MainScreen.tsx` 7280), and the next `turn/completed` of the thread switches it back. A message sent in between carries `collaborationMode.mode: "plan"`, and Codex and Cursor sessions then go into plan mode, as with 5.x. For a question that outlives its turn, 7.2 rule 10 writes that `turn/completed`. For OpenCode the field is ignored, as with 5.x (9.2).

### 8.4 An approval, twice answered, then Stop

`contracts/legacy/legacy.scenario.approval.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `item/started` `commandExecution` `exec-9a3f77d1` | the tool the request is about exists first; thread/read leaves it out while the request is open |
| 2 | bridge | `bridge/approval.requested` |  |
| 3 | client | `bridge/approvals/list` request | a reconnecting app asks what is open |
| 4 | bridge | response |  |
| 5 | client | `bridge/approvals/resolve` request | Allow once |
| 6 | bridge | `bridge/approval.resolved` `accept` | before or after the response |
| 7 | bridge | response | the bridge answered the agent with optionId allow_once |
| 8 | client | `bridge/approvals/resolve` request | a second device answers late |
| 9 | bridge | `bridge/approval.resolved` `accept` | written with the refusal, to the socket that asked: it takes away a banner that has no button left |
| 10 | bridge | error -32004 | as today |
| 11 | bridge | `item/completed` `commandExecution` `exec-9a3f77d1` |  |
| 12 | bridge | `item/started` `commandExecution` `exec-b7c2d9e4` |  |
| 13 | bridge | `bridge/approval.requested` | a second request in the same turn, more than a second after the last answer |
| 14 | client | `turn/interrupt` request | Stop while it is open |
| 15 | bridge | `bridge/approval.resolved` `cancel` | every requested gets a resolved |
| 16 | bridge | response |  |
| 17 | bridge | `item/completed` `commandExecution` `exec-b7c2d9e4` | the command did not run; thread/read says failed for it |
| 18 | bridge | `thread/status/changed` `interrupted` |  |
| 19 | bridge | `turn/completed` `interrupted` |  |

### 8.5 A question that stays open after its turn ended

Codex keeps working while a question waits, and its turn can end first (`acp-bridge-design.md` 5.4). The app clears its stored question on every `turn/completed` of the thread, so the bridge writes the question again (3.2). A late answer makes the agent work again; that work is a turn the agent started.

`contracts/legacy/legacy.scenario.question.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `bridge/userInput.requested` | the agent asks through a form and keeps working |
| 2 | bridge | `item/agentMessage/delta` |  |
| 3 | bridge | `item/completed` `agentMessage` `msg_4e8a12` |  |
| 4 | bridge | `thread/status/changed` `completed` |  |
| 5 | bridge | `turn/completed` `completed` | the turn ends while the question is open; the app clears its stored question here |
| 6 | bridge | `bridge/userInput.requested` | written again right after, with a new eventId; the same request id |
| 7 | client | `bridge/userInput/resolve` request | the person answers a minute later |
| 8 | bridge | `bridge/userInput.resolved` | one resolved closes the request, however often it was written |
| 9 | bridge | `turn/completed` `completed` | the thread has no running turn and no open request left: the end of its last turn once more, which takes the app out of plan mode |
| 10 | bridge | response |  |
| 11 | bridge | `thread/status/changed` `running` | the answer makes the agent work again, outside any turn the app started |
| 12 | bridge | `turn/started` | a turn the agent started: one started and one completed, like any turn |
| 13 | bridge | `item/agentMessage/delta` |  |
| 14 | bridge | `item/completed` `agentMessage` `msg_5f9b23` |  |
| 15 | bridge | `thread/status/changed` `completed` |  |
| 16 | bridge | `turn/completed` `completed` |  |

### 8.6 Two approvals at once

The rules of 3.2 in one story: the app shows the newer request, and the older one comes back when the newer one is answered.

`contracts/legacy/legacy.scenario.two-approvals.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `item/started` `commandExecution` `exec-3d8e61f0` | the agent starts two commands at once, and both ask |
| 2 | bridge | `bridge/approval.requested` |  |
| 3 | bridge | `item/started` `commandExecution` `exec-3d8e7a42` |  |
| 4 | bridge | `bridge/approval.requested` | the app shows this one; the first is still open |
| 5 | client | `bridge/approvals/resolve` request | Allow once, for the request on the screen |
| 6 | bridge | response |  |
| 7 | bridge | `bridge/approval.resolved` `accept` | the response and this frame leave before the next requested frame of the thread |
| 8 | bridge | `bridge/approval.requested` | the oldest request that is still open, again: a new eventId, the same request id, not sooner than one second after the answer |
| 9 | bridge | `item/completed` `commandExecution` `exec-3d8e7a42` |  |
| 10 | client | `bridge/approvals/resolve` request | Deny |
| 11 | bridge | `bridge/approval.resolved` `decline` |  |
| 12 | bridge | response | the bridge answered the agent with optionId cancel, which ends the turn for Codex |
| 13 | bridge | `item/completed` `commandExecution` `exec-3d8e61f0` | declined in the live frame, failed in thread/read |
| 14 | bridge | `thread/status/changed` `completed` |  |
| 15 | bridge | `turn/completed` `completed` | a declined request is not a failure of the turn |

## 9. Settings the app sends: approval mode, model, effort, plan mode, fast mode

### 9.1 When they are applied

| Call | Effect |
|---|---|
| `thread/start` | The values are applied when the agent's session is created. |
| `turn/start`, `bridge/thread/queue/send` (`turnStart`), `review/start` | Before the prompt, and only for values that differ from the session's current ones. |
| `thread/resume`, `thread/read`, everything else | Never. Opening a chat changes nothing in the agent. |

### 9.2 The mapping

When the agent does not apply a value, the person never gets less control than they asked for:

| Value not applied | Result |
|---|---|
| "Normal" approval mode, plan mode, or Cursor's ask mode | The call fails: `-32000` "Codex did not accept mode "read-only". Nothing was sent." Nothing is recorded and nothing is prompted. |
| "YOLO" (full access) | The chat is created, or the turn runs, in the agent's current mode, with a `Note:` message (5.3). |
| Model, effort, fast | The turn runs, with a `Note:` message. |

Option ids come from the agent's profile (`acp-bridge-design.md` section 6.8), not from this table; the table shows the three agents of this contract. The Cursor column is an assumption: nobody has recorded the options of a signed-in `cursor-agent acp` session.

| Legacy field | Codex | OpenCode | Cursor |
|---|---|---|---|
| `approvalPolicy: "never"` (the app's default, "YOLO") | `mode` = `agent-full-access`: no sandbox, no questions. What these users have today. | Ignored, as today. OpenCode asks according to the user's own configuration. | Ignored: no mapping exists. Cursor asks according to its own configuration. |
| `approvalPolicy: "untrusted"`, `"on-request"`, `"on-failure"` ("Normal") | `mode` = `read-only`: edits, network and writes ask. | Ignored. | Ignored. |
| `approvalPolicy: null` or missing | No change. | No change. | No change. |
| `sandbox`, `sandboxPolicy` | Ignored. The mode decides. | Ignored. | Ignored. |
| `model: "<id>"` | The option of category `model` = `<id>`. | The same; ids look like `provider/model`. | The same. |
| `model: null` | No change. | No change. | No change. |
| `effort` | The option of category `thought_level` (`reasoning_effort`), when the value is one of its choices. Otherwise no change. | The same (`effort`). | The same, when there is such an option. |
| `collaborationMode.mode: "plan"` | `collaboration_mode` = `plan` | Ignored, as in 5.x. | The mode option = `plan`. |
| `collaborationMode.mode: "ask"` (the app sends it for Cursor only) | Ignored. | Ignored. | The mode option = `ask`. |
| `collaborationMode.mode: "default"` | `collaboration_mode` = `default`, only if it is `plan` now | Ignored. | The mode the session had before this contract set `plan` or `ask`, only if it is `plan` or `ask` now. |
| `collaborationMode: null` or missing | No change. | No change. | No change. |
| `serviceTier: "fast"`, `config.service_tier: "fast"` | `fast-mode` = `fast`, when the model offers it | Ignored. | Ignored. |
| `serviceTier: null` | `fast-mode` = `off`, only if it is `fast` now | Ignored. | Ignored. |
| `developerInstructions` | Ignored. | Ignored. | Ignored. |

Measured with the Codex adapter: each change took 1 to 3 ms and returned the new value; an unknown value answered `-32602`.

What follows from this for people:

- With the app's default the agent has full access, as today. The bridge never chooses full access by itself; here the shipped app asks for it on every call.
- "Normal" maps to Codex's `read-only` mode. That is the nearest mode that asks before changes. It is not identical to today's `untrusted` policy; people may see a different number of prompts.
- A `collaborationMode` of `null` changes nothing. The app sends `null` whenever it has no model id for the chat, also while its composer says Plan (`api/client.ts` 2520 to 2522). Reading it as "leave plan mode" would let the agent edit while the phone says Plan. Only the explicit mode `default` leaves plan mode.
- Plan mode for OpenCode stays off on this contract, as in 5.x. The app switches its composer to Plan whenever a question arrives (8.3); honouring the field would put an OpenCode session into plan mode after every question. Plan mode for OpenCode is in the native app.
- For Cursor the 5.x integration put a sentence in front of the prompt for `plan` and `ask`. Now the session's mode option is set, and the call fails when the agent offers no such mode.

### 9.3 `model/list`

Params read: `threadId`, `engine`. The list comes from the first of these that exists: the session's options when `threadId` is given and the session is loaded; the agent's options for the bridge's folder, when the agent can say them without a session (Codex); the options the bridge last saw for that agent, which it keeps across restarts (`agent-options.json`). With a `threadId` whose session is being loaded, the call waits up to 5 s for the load, so a chat opened right after a bridge start gets its own list. The list is empty only for an agent that never ran through this bridge and cannot say its options without a session. It never fails because an agent is not running.

An empty list matters: without a model id the app sends `collaborationMode: null` (9.2) and skips its own fallbacks while a turn runs (`api/client.ts` 1790 to 1803).

<!-- fixture: legacy/legacy.model.list.response -->
```json
{
  "id": "1798189920004-18",
  "result": {
    "data": [
      {
        "id": "model-a",
        "model": "model-a",
        "displayName": "Model A",
        "description": "Default model.",
        "hidden": false,
        "isDefault": true,
        "supportedReasoningEfforts": [
          {
            "reasoningEffort": "low",
            "description": "Fast responses with lighter reasoning"
          },
          {
            "reasoningEffort": "medium",
            "description": "Balances speed and reasoning depth for everyday tasks"
          },
          {
            "reasoningEffort": "high",
            "description": "Greater reasoning depth for complex problems"
          }
        ],
        "defaultReasoningEffort": "medium"
      },
      {
        "id": "model-b",
        "model": "model-b",
        "displayName": "Model B",
        "description": "Smaller and faster.",
        "hidden": false,
        "isDefault": false,
        "supportedReasoningEfforts": [
          {
            "reasoningEffort": "low",
            "description": "Fast responses with lighter reasoning"
          },
          {
            "reasoningEffort": "medium",
            "description": "Balances speed and reasoning depth for everyday tasks"
          },
          {
            "reasoningEffort": "high",
            "description": "Greater reasoning depth for complex problems"
          }
        ],
        "defaultReasoningEffort": "medium"
      }
    ],
    "nextCursor": null
  }
}
```

| Field | Value | App code |
|---|---|---|
| `id`, `model` | The choice's value. | `api/client.ts` 1434 to 1500 |
| `displayName`, `description` | The choice's label and description. | |
| `isDefault` | True for the current value. | |
| `supportedReasoningEfforts` | The choices of the effort option: `{reasoningEffort, description}`. The agent reports them for the current model only; the same list is given for every model. The app keeps the words it knows (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`). | |
| `defaultReasoningEffort` | The current effort value. | |
| `providerId`, `providerName` | For ids of the form `provider/model`: the part before the slash. | |
| `hidden` | `false`. | |

### 9.4 `config/read`

`{config:{service_tier: "fast"}}` when the default agent's `fast-mode` option is `fast` for the bridge's folder, else `{config:{}}` (`api/client.ts` 1551).

### 9.5 Account and limits

| Method | Result | App code |
|---|---|---|
| `account/read` | From Codex's `auth/status`. Signed in: `{account:{type, email:null, planType:null}, requiresOpenaiAuth:true}`, `type` is `chatgpt` when the label of the active account starts with "ChatGPT", else `apiKey`: Codex sends a label and no word for the kind. Signed out: `{account:null, requiresOpenaiAuth:true}`. Codex not enabled, or state unknown: `{account:null, requiresOpenaiAuth:false}`. The bridge passes no email address on. | `api/client.ts` 449; `api/account.ts` 16 |
| `account/rateLimits/read` | `{rateLimits, rateLimitsByLimitId:{codex: rateLimits}}` from Codex's quota: the meter `primary` and the meter `secondary`, each `{usedPercent, windowDurationMins, resetsAt}` with `resetsAt` in **seconds**. No quota reported: `{rateLimits:null}`. Signed out: the sign-in sentence as `-32000`. | `api/client.ts` 434; `api/rateLimits.ts` 20 to 85 |
| `account/login/start`, `account/login/cancel`, `account/logout` | `-32000` "Sign in on the computer: run `codex login`." (for logout: "Sign out on the computer: run `codex logout`.") No shipped screen calls them. | `api/client.ts` 456 to 547 |

<!-- fixture: legacy/legacy.account.read.response -->
```json
{
  "id": "1798189920004-19",
  "result": {"account": {"type": "chatgpt", "email": null, "planType": null}, "requiresOpenaiAuth": true}
}
```

<!-- fixture: legacy/legacy.account.rateLimits.read.response -->
```json
{
  "id": "1798189920004-20",
  "result": {
    "rateLimits": {
      "limitId": "codex",
      "limitName": null,
      "primary": {"usedPercent": 42, "windowDurationMins": 300, "resetsAt": 1798225200},
      "secondary": {"usedPercent": 7, "windowDurationMins": 10080, "resetsAt": 1798585200},
      "credits": null,
      "planType": null
    },
    "rateLimitsByLimitId": {
      "codex": {
        "limitId": "codex",
        "limitName": null,
        "primary": {
          "usedPercent": 42,
          "windowDurationMins": 300,
          "resetsAt": 1798225200
        },
        "secondary": {
          "usedPercent": 7,
          "windowDurationMins": 10080,
          "resetsAt": 1798585200
        },
        "credits": null,
        "planType": null
      }
    }
  }
}
```

## 10. Push for apps registered through this contract

`bridge/push/register {token, platform?, deviceName?, events?:{turnCompleted?, approvalRequested?}}` answers `{ok:true, deviceCount}`; `bridge/push/unregister {token}` answers `{ok, removed}`; `bridge/push/list` answers `{devices:[{platform, deviceName, events, createdAt, updatedAt, tokenSuffix}]}`. Unchanged (`api/client.ts` 368, 372; `pushController.ts`). Such a registration has no device id, is keyed by its token, and keeps full text.

| Core event | Switch | Title | Body | `data` | `categoryId` |
|---|---|---|---|---|---|
| An approval opens | `approvalRequested` | "Approval needed" | "`<agent name>` is waiting for your approval in `<folder>`" | `{type:"approval_requested", threadId, approvalId}` | `approval` |
| A plan review opens | `approvalRequested` | "Plan ready" | "`<agent name>` has a plan to review in `<folder>`" | `{type:"approval_requested", threadId, approvalId}` | none |
| A question opens | `approvalRequested` | "Question from `<agent name>`" | The question, at most 140 characters | `{type:"approval_requested", threadId, approvalId:null}` | none |
| A turn ends `completed`, nothing is queued, and the turn was started by a message or produced an answer | `turnCompleted` | "Turn finished" | The last line of the answer, at most 140 characters; else "`<agent name>` finished working in `<folder>`" | `{type:"turn_completed", threadId, approvalId:null}` | none |
| A turn ends `failed` | `turnCompleted` | "Turn failed" | The error sentence | `{type:"turn_completed", threadId, approvalId:null}` | none |

<!-- fixture: legacy/legacy.push.payload.approval -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "Approval needed",
        "body": "Codex is waiting for your approval in app",
        "data": {
          "type": "approval_requested",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6"
        },
        "sound": "default",
        "priority": "high",
        "categoryId": "approval"
      }
    ]
  },
  "response": {"status": 200, "body": {"data": [{"status": "ok", "id": "XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX"}]}}
}
```

<!-- fixture: legacy/legacy.push.payload.finished -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "Turn finished",
        "body": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "data": {
          "type": "turn_completed",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": null
        },
        "sound": "default",
        "priority": "high"
      }
    ]
  },
  "response": {"status": 200, "body": {"data": [{"status": "ok", "id": "XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX"}]}}
}
```

<!-- fixture: legacy/legacy.push.payload.planReview -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "Plan ready",
        "body": "Codex has a plan to review in app",
        "data": {
          "type": "approval_requested",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J"
        },
        "sound": "default",
        "priority": "high"
      }
    ]
  },
  "response": {"status": 200, "body": {"data": [{"status": "ok", "id": "XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX"}]}}
}
```

A plan review has no category, so its notification has no Approve button: the app's `approve` action sends `accept`, which would start the whole implementation from a lock screen that does not show the plan (`pushNotifications.ts` 58 to 69). A tap opens the thread, where the plan and the banner are. No push is sent for a request that is not sent as an approval (8.1).

Differences from 5.2.3: the agent's real name instead of "Codex"; "Turn failed" for failures; a push for questions; none for turns the person stopped or declined, for sub-agent work, for work done in another program, or for agents this contract does not show. The app's actions keep working: `approve` sends `bridge/approvals/resolve` with `accept`, `deny` with `decline` (`App.tsx` 339 to 405). A tap on a question push opens the thread, where the repeated `bridge/userInput.requested` shows the question.

## 11. What degrades, and what the person sees

| # | What | Before | After | What the person sees |
|---|---|---|---|---|
| 1 | Cursor | A third engine through its own server and an API key | The `cursor-agent` program over ACP; experimental, because nobody has run a signed-in session against this bridge | Chats made through the old integration are not listed. Opening a pinned one: "This chat is not on the computer any more." New Cursor chats need `cursor-agent` on the computer ("Cursor is not installed on this computer." with the install command) and a sign-in there, or `CURSOR_API_KEY` in the env file. The Settings card shows the state. Approval modes of the app are not mapped (9.2). |
| 2 | Claude and custom agents | Not there | Not there on this contract | Nothing. They appear in the native app. |
| 3 | A Codex chat that is running in a terminal | Live text through the session-file tailer | Finished messages and tools, about 5 s later | The chat updates in steps. No "Working" line for work the bridge cannot see. A waiting approval in the terminal is not shown on the phone. |
| 4 | Sending to a chat another program holds | Two writers at once | Kept, not sent | The message stays on the screen as a queued message, with the sentence "This chat is open in another Codex client. Close it there, wait a minute, then send again." The next send tries again (6.2). |
| 5 | Goal card (`bridge/ui.present` from the tailer) | Shown for Codex goals | Not produced. The app's own "Starting" card is taken away when the turn starts (7.2 rule 8) | No card stays. `/goal` still works as text; the work shows as turns. |
| 6 | Checklist updates | A "Plan" card (and the composer switched to plan mode) | A tool row "Checklist" | Steps as a tool row; the composer keeps its mode. |
| 7 | Plan review in plan mode | The app's own "Implement this plan?" card after the turn | An approval banner during the turn: Allow once implements, Deny keeps planning | The plan as a message, then the banner. The push says "Plan ready" and has no buttons. |
| 8 | "Session" on OpenCode approvals | OpenCode's `always` (kept for the project) | Allow once | The next similar command asks again. |
| 9 | Deny on a Codex command | The command is skipped, the turn goes on. Its row says "Ran" | Codex offers only a reject that ends the turn. The row says that the command did not run | "Command failed", and "Declined. It did not run." when the row is opened. The turn ends as completed; the person types what to do instead. |
| 10 | "Normal" approval mode on Codex | Policy `untrusted` | Mode `read-only` | Possibly a different number of prompts. |
| 11 | Account page | Type, email, plan | Type only | Email and plan are empty. |
| 12 | Sign-in from the phone | Client methods existed, no screen used them | Not served | Nothing. Sign-in happens on the computer, or in the native app. |
| 13 | Item times | Invented by the app | Invented by the app | No change. |
| 14 | A command with a non-zero exit code | OpenCode: "Ran". Codex: "Command failed", and "Turn failed" at the bottom until the next event | "Command failed" for every agent, in the transcript only (5.3 rule 3) | The row says that the command failed. The line at the bottom keeps saying "Working". |
| 15 | Renaming an OpenCode chat | Stored by OpenCode | Stored by the bridge (OpenCode has no title call) | The new name on the phone; OpenCode's own terminal keeps its title. |
| 16 | Changing a chat's folder in the Git screen | The thread moved | The agent's session stays in its folder | Git works in the new folder; the agent keeps working in the old one. |
| 17 | Sub-agent threads | Separate threads with a selector | Rows inside the parent chat | No "Agents" chip; the sub-agent's steps are in the transcript. |
| 18 | MCP tool images, command "terminal interaction" lines, reasoning summaries as separate parts | Shown for Codex | Not sent | Plain tool rows and one reasoning text. |
| 19 | 5.3.0 only: schedules, open pull request, streaming terminal, skills and MCP lists | Bridge side never published | `-32601` with a sentence | Those screens show the sentence. |
| 20 | 5.3.0 only: `pi` and `claude` engines | Bridge side never published | Not listed | Nothing. |
| 21 | A folder with its own agent settings (`.codex/`; `opencode.json`, `opencode.jsonc`, `.opencode/`) that nobody marked as trusted | Codex: opened, with those settings off. OpenCode: opened, with those settings on | Not opened | New chat, send and fork answer the trust sentence of 4.3. After the command of that sentence on the computer it works; for Codex also after one start of `codex` in that folder. Folders without such settings, folders Codex already has a decision for, and projects in which OpenCode was used on the computer before are not affected. |
| 22 | A chat whose history cannot be read now (the agent does not start, Node is missing) | An agent error, or an empty chat | `thread/read` fails with the sentence | The sentence. The app keeps its own copy of the chat. |
| 23 | An approval the agent offers without an "allow once" choice | Not seen with Codex or OpenCode | Not shown as a banner | A `Note:` line in the chat. Stop ends the turn; the native app can answer the request. |

What gets better for shipped apps, without an app update: one failing agent no longer empties the chat list; the bridge answers before agents are ready; a question asked while the app was closed appears, and a question that outlives its turn stays; 20 MiB attachments work; queued messages are never sent into a running turn or lost behind a stuck queue; approval cards disappear when the agent dies or the turn is stopped; a stop always ends; replay is in order and survives a bridge restart.

## 12. Tests that keep this contract

`contracts/legacy/` holds the example frames of this document. `tests/legacy_contract.rs` and one Jest file (`api/__tests__/legacyContract.test.ts`) load them.

| # | Test | Passes when |
|---|---|---|
| L1 | **Recorded goldens.** Before any code is deleted, record with the 5.2.3 bridge the frames of one OpenCode turn (`reasoning`, a command, an answer) and of `thread/read`, `thread/list`, `bridge/capabilities/read`, `bridge/runtime/read`, `bridge/workspaces/list`, `bridge/fs/list`, `bridge/git/status`, `bridge/approvals/list`, `bridge/thread/queue/read`. | For the same scripted session, the new bridge's frames have the same methods in the same order and, per frame, a superset of the recorded keys with the same value types. |
| L2 | **Fixture equality.** | Each single frame of `contracts/legacy/` is produced byte-equal (after JSON normalisation) by `legacy::project` from the matching core objects: those of the matching v2 fixture where there is one. |
| L3 | **Scenario replay.** The legacy scenarios, driven by the scripted agent. | Client frames in; the notifications come out in the fixture's order, and each request gets the fixture's response. The position of a response among the notifications is not compared. |
| L4 | **Invariants of 6.4** over every scenario and over 1,000 random actor runs. | All five hold. |
| L5 | **The app's own screen.** A Jest test plays every file of `contracts/legacy/` on the shipped app's main screen, through the app's own socket client and API client. A new or changed file is played without a change to the test. | After every frame the screen says what the frames say: every message once, the right line at the bottom, the open request with buttons that work, the queued message with its sentence. No event was dropped by the id filter. |
| L6 | **The app's own requests.** The exact payloads of `thread/start`, `thread/resume`, `turn/start`, `bridge/thread/queue/send`, `thread/list`, `model/list` as the app sends them (the request examples of this document). | Each is accepted, and the result has the fields the client reads. |
| L7 | **Event ids.** Start, emit, restart, emit. | Ids after the restart are above every id before it; the ring is in id order under 32 concurrent writers. |
| L8 | **Decision table of 8.2** against the option sets recorded for Codex and OpenCode, and against a scripted request without an `allow_once` option. | The picked option is never broader than the button; `Session` on OpenCode picks `once`; the scripted request produces no `bridge/approval.requested` and no push, and `thread/read` holds the `Note:` message. |
| L9 | **Answer mapping of 8.3**, including tapped options whose label holds a comma, a line break, or spaces at its ends. | The agent receives the option, not its pieces. |
| L10 | **Words.** | `thread/status/changed` only ever carries the four words of 7.2; no frame has `type: "plan"`; no method of the "never sent" list appears; no live `item/completed` of a command says `failed`; a rejected command says `declined` in the live frame and `failed` in `thread/read`; `thread/read` lists no tool whose approval is open. |
| L11 | **Kept tests.** The 84 Rust tests of 5.x whose behaviour must not change (the 3 queue tests and the 7 approval tests among them are rewritten against the session actor and `legacy/approvals.rs`, with the same assertions about the wire) and the 22 whose assertions change with the wire. | Green. |
| L12 | **By hand, before `latest`.** The App Store build, the TestFlight build and the Android build against a pre-release: pair, list, open, send, stream, approve, answer a question, stop, queue two messages, attach an image, Git status and commit, update and restart from Settings (on an install made by `clawdex init` in another folder than the package, which is the normal layout). | The smoke list of `docs/setup-and-operations.md` passes on each. |
| L13 | **History is silent.** `thread/read` of a scripted history of 3,000 items; then a follow read that finds two new items. | The first read writes no notification and leaves the ring unchanged. The follow read writes exactly one `thread/status/changed` with `completed`. |
| L14 | **Questions stay.** (a) A question is open and its turn completes. (b) A socket reconnects with a cursor that is older than a `turn/completed` of the question's thread; the frames go through `HostBridgeWsClient` and the app's event handler. (c) A new socket sends no replay call. | (a) The question frame follows `turn/completed` with a new `eventId` and is in the ring. (b) After the replay answer the question is written again, and the app still holds it. (c) The repeat arrives 2 s after the socket opened. In (b) no repeat is written before the replay answer. |
| L15 | **Null is no change.** `turn/start` with `collaborationMode: null` on a Codex session that is in plan mode; `model/list` right after a bridge start with a stored `agent-options.json`; `turn/start` with mode `plan` on an OpenCode session. | No option call is made and the session stays in plan mode; the list is not empty; OpenCode's mode does not change. |
| L16 | **Unreadable history.** `thread/read` with `includeTurns: true` while the agent cannot start, without and with turns in memory. | `-32000` with the sentence; then the turns. |
| L17 | **Folder trust.** `thread/start` in a folder whose `.codex/config.toml` names a command, with no trust record; then the command of the sentence, and the same call. The same for OpenCode with `opencode.json`. | The trust sentence with the whole command; the folder's command did not run (the marker file of the drill in `acp-bridge-design.md` 16.6 is absent). After the command of the sentence the call works. |
| L18 | **Requests that are written again** (3.2). Two approvals are open and the newer one is answered; an answer to the older one with a decision that is no known word is refused (`-32602`); a new socket connects while both a question and an approval are open. | The older `requested` frame follows the response and the `resolved` frame, not sooner than one second after the answer. The refused answer gets `resolved` and then, a second later, `requested` again. The new socket gets its repeats after the replay answer, the oldest request first. |
| L19 | **A running turn can be read.** While a scripted agent streams text and command output, `thread/read` is called after every notification. | Each answer holds at least the text and the output of the frames written before it. No call went to the agent. |

## Appendix. Fixture index

The example files show what the new core produces. A call that is kept as today's code keeps the tests it has today. A test for a name that has no example is written from the text.

These methods and notifications have no example frame of their own (of some, the index holds the answer; a short name such as `stage` stands for the call of its row): `GET /rpc`, `/rpc`, `GET /health`, `GET /status`, `GET /local-image?path=`, `bridge/update/start`, `account/login/cancel`, `account/login/completed`, `account/login/start`, `account/logout`, `account/rateLimits/read`, `account/read`, `account/updated`, `app/list`, `bridge/account.chatgptAuthTokens.refresh.required`, `bridge/attachments/upload`, `bridge/browser/session/create`, `bridge/capabilities/read`, `bridge/codex/app-server/restart`, `bridge/codex/auth/callback/forward`, `bridge/cursor/credentials/read`, `bridge/fs/list`, `bridge/git/pr`, `bridge/git/pull`, `bridge/git/status`, `bridge/github/auth/install`, `bridge/health/read`, `bridge/ping`, `bridge/push/list`, `bridge/push/register`, `bridge/push/unregister`, `bridge/restart/start`, `bridge/runtime/read`, `bridge/status/read`, `bridge/terminal/completed`, `bridge/terminal/exec`, `bridge/terminal/exec/stream`, `bridge/thread/list/stream/*`, `bridge/thread/list/stream/batch`, `bridge/thread/list/stream/cancel`, `bridge/thread/list/stream/error`, `bridge/thread/list/stream/start`, `bridge/thread/queue/cancel`, `bridge/thread/queue/read`, `bridge/thread/queue/steer`, `bridge/tool.call.unsupported`, `bridge/ui.present`, `bridge/ui/*`, `bridge/ui/present`, `bridge/userInput/list`, `bridge/voice/transcribe`, `bridge/workspaces/list`, `codex/event/*`, `collaborationMode/list`, `command/exec`, `config/batchWrite`, `config/mcpServer/reload`, `config/read`, `config/value/write`, `configRequirements/read`, `experimentalFeature/list`, `feedback/upload`, `fuzzyFileSearch/sessionStart`, `sessionUpdate`, `sessionStop`, `item/commandExecution/terminalInteraction`, `item/mcpToolCall/progress`, `item/plan/delta`, `item/reasoning/summaryPartAdded`, `item/reasoning/summaryTextDelta`, `mcpServer/oauth/login`, `mcpServerStatus/list`, `mock/experimentalMethod`, `model/list`, `rawResponseItem/completed`, `review/start`, `schedule/*`, `sessions/list`, `skills/config/write`, `skills/remote/export`, `skills/remote/list`, `targets/discover`, `thread/archive`, `thread/backgroundTerminals/clean`, `thread/compact/start`, `thread/compacted`, `thread/fork`, `thread/loaded/list`, `thread/name/set`, `thread/rollback`, `thread/unarchive`, `turn/diff/updated`, `turn/plan/updated`.

These fields and words have no example: `Authorization: Bearer <token>`, `?token=`, `action`, `add`, `agent`, `agents`, `apiKey`, `approved`, `ask`, `branches`, `clients`, `clone`, `commit`, `delete`, `denied`, `fetch`, `fetched`, `installKind`, `jobId`, `latestVersion`, `minimal`, `none`, `other`, `plan`, `platform`, `protocols`, `pulled`, `push`, `restore`, `restored`, `review`, `size`, `stage`, `stageAll`, `stderr`, `stdout`, `switch`, `targetVersion`, `think`, `timedOut`, `token`, `unauthorized`, `unregister`, `unstage`, `unstageAll`, `uptimeSec`, `version`, `workspaces`, `abort`, `acceptForSession`, `acceptWithExecpolicyAmendment`, `allowOutsideRootCwd`, `apikey`, `approvalRequested`, `approve`, `approved_execpolicy_amendment`, `approved_for_session`, `authMode`, `bridgeRoot`, `chatCount`, `clientName`, `clientType`, `deny`, `deviceCount`, `deviceName`, `devices`, `elapsedMs`, `fileName`, `github_repo_scope_required`, `includeSubAgents`, `logPath`, `mimeType`, `no`, `on-failure`, `on-request`, `pi`, `providerId`, `providerName`, `reviewThreadId`, `safeRestartSupported`, `selfUpdateSupported`, `service_tier`, `sizeBytes`, `streamId`, `terminal_exec_disabled`, `tokenSuffix`, `turnCompleted`, `unknown-turn`, `updaterStatus`, `user_input_not_found`, `xhigh`, `yes`, `\n[output truncated]`.

| File in `contracts/legacy/` | Direction | Kind |
|---|---|---|
| `legacy.connection.state.notification.json` | bridge | notification |
| `legacy.events.replay.request.json` | client | request |
| `legacy.events.replay.response.json` | bridge | response |
| `legacy.thread.list.request.json` | client | request |
| `legacy.thread.list.response.json` | bridge | response |
| `legacy.thread.read.request.json` | client | request |
| `legacy.thread.read.response.json` | bridge | response |
| `legacy.thread.read.items.response.json` | bridge | response |
| `legacy.thread.read.running.response.json` | bridge | response |
| `legacy.thread.start.request.json` | client | request |
| `legacy.thread.start.response.json` | bridge | response |
| `legacy.thread.resume.request.json` | client | request |
| `legacy.thread.resume.response.json` | bridge | response |
| `legacy.turn.start.request.json` | client | request |
| `legacy.turn.start.response.json` | bridge | response |
| `legacy.queue.send.request.json` | client | request |
| `legacy.queue.send.sent.response.json` | bridge | response |
| `legacy.queue.send.queued.response.json` | bridge | response |
| `legacy.queue.send.kept.response.json` | bridge | response |
| `legacy.queue.read.response.json` | bridge | response |
| `legacy.turn.interrupt.request.json` | client | request |
| `legacy.turn.interrupt.response.json` | bridge | response |
| `legacy.turn.steer.request.json` | client | request |
| `legacy.turn.steer.response.json` | bridge | response |
| `legacy.approvals.list.response.json` | bridge | response |
| `legacy.approvals.resolve.request.json` | client | request |
| `legacy.approvals.resolve.response.json` | bridge | response |
| `legacy.userInput.list.response.json` | bridge | response |
| `legacy.userInput.resolve.request.json` | client | request |
| `legacy.userInput.resolve.response.json` | bridge | response |
| `legacy.model.list.response.json` | bridge | response |
| `legacy.account.read.response.json` | bridge | response |
| `legacy.account.rateLimits.read.response.json` | bridge | response |
| `legacy.capabilities.read.response.json` | bridge | response |
| `legacy.cursor.credentials.read.response.json` | bridge | response |
| `legacy.error.session_open_elsewhere.json` | bridge | error |
| `legacy.error.agent_signed_out.json` | bridge | error |
| `legacy.error.method_removed.json` | bridge | error |
| `legacy.error.agent_not_installed.json` | bridge | error |
| `legacy.error.folder_untrusted.json` | bridge | error |
| `legacy.error.folder_untrusted.opencode.json` | bridge | error |
| `legacy.error.approval_not_found.json` | bridge | error |
| `legacy.thread.started.notification.json` | bridge | notification |
| `legacy.thread.name.updated.notification.json` | bridge | notification |
| `legacy.thread.status.changed.notification.json` | bridge | notification |
| `legacy.turn.started.notification.json` | bridge | notification |
| `legacy.item.started.notification.json` | bridge | notification |
| `legacy.item.commandExecution.outputDelta.notification.json` | bridge | notification |
| `legacy.item.completed.notification.json` | bridge | notification |
| `legacy.item.completed.fileChange.notification.json` | bridge | notification |
| `legacy.item.reasoning.textDelta.notification.json` | bridge | notification |
| `legacy.item.agentMessage.delta.notification.json` | bridge | notification |
| `legacy.thread.tokenUsage.updated.notification.json` | bridge | notification |
| `legacy.turn.completed.notification.json` | bridge | notification |
| `legacy.turn.completed.failed.notification.json` | bridge | notification |
| `legacy.turn.completed.interrupted.notification.json` | bridge | notification |
| `legacy.approval.requested.notification.json` | bridge | notification |
| `legacy.approval.requested.fileChange.notification.json` | bridge | notification |
| `legacy.approval.resolved.notification.json` | bridge | notification |
| `legacy.userInput.requested.notification.json` | bridge | notification |
| `legacy.userInput.resolved.notification.json` | bridge | notification |
| `legacy.queue.updated.notification.json` | bridge | notification |
| `legacy.account.rateLimits.updated.notification.json` | bridge | notification |
| `legacy.git.updated.notification.json` | bridge | notification |
| `legacy.capabilities.changed.notification.json` | bridge | notification |
| `legacy.item.completed.nonzero.notification.json` | bridge | notification |
| `legacy.ui.dismiss.notification.json` | bridge | notification |
| `legacy.push.payload.approval.json` | bridge | http |
| `legacy.push.payload.finished.json` | bridge | http |
| `legacy.push.payload.planReview.json` | bridge | http |
| `legacy.scenario.turn.json` | both | scenario, 21 frames |
| `legacy.scenario.approval.json` | both | scenario, 19 frames |
| `legacy.scenario.two-approvals.json` | both | scenario, 15 frames |
| `legacy.scenario.question.json` | both | scenario, 16 frames |
