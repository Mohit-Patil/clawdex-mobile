# Clawdex bridge protocol v2

Status: normative. This is the wire contract between the bridge and the native app. Protocol number: **1**.

Every JSON example in this document is the `frame` of a file in `contracts/v2/`. The comment above each example names the file. Engineers on both sides load these files in their tests.

Words used here. **Bridge**: the program on the user's computer. **Agent**: a coding agent the bridge runs (Codex, OpenCode, Claude, Cursor, or one the user configured). **Session**: one conversation with one agent. **Turn**: one stretch of agent work. **Item**: one row of a session's timeline. **Request**: something an agent waits on a person for.

The legacy contract on `GET /rpc` is a different protocol. It is described in [`legacy-contract.md`](legacy-contract.md) and is not changed by this document.

## 1. Transport

| Thing | Rule |
|---|---|
| Socket | `GET /v2/rpc`, WebSocket. `ws://` on a private network, `wss://` when the user put TLS in front. |
| Frames | One JSON object per frame, UTF-8. No batches. The client writes text frames only; a binary frame closes the socket with code 1003. The bridge writes text frames too, unless the client accepts packed ones (1.1). |
| Size | The bridge never sends a frame above `limits.frameBytes` (262,144 bytes). The bridge accepts frames up to `limits.requestBytes` (1,048,576 bytes); a larger frame closes the socket with code 1009. File bytes never travel on the socket. |
| Keep-alive | The bridge sends a WebSocket ping every 20 s and closes a socket that did not answer for 40 s. The bridge answers every ping of a client with a pong at once. A client that can see pings treats 45 s without any frame or ping as a dead socket and reconnects. A client that cannot see them (`URLSessionWebSocketTask` answers pings itself and hides them) sends its own ping every 20 s and treats 10 s without the pong as a dead socket. |
| Files | `POST /v2/uploads` and `GET /v2/files` over HTTP on the same host and port (section 12). |
| Health | `GET /health`, no auth (section 3.3). |
| Several clients | Any number of sockets may be open at once, also several from one device. Every socket gets the notifications it is entitled to. |

Close codes the bridge uses:

| Code | Meaning | What the client does |
|---|---|---|
| 1000 | Normal close. | Nothing. |
| 1001 | The bridge is shutting down or restarting. | Reconnect with back-off, then resume (section 10). |
| 1003 | A binary frame was sent. | Fix the client. |
| 1009 | A frame was above `requestBytes`. | Fix the client. Use uploads for large content. |
| 4001 | `hello` did not arrive within 10 s. | Reconnect and send `hello` first. |
| 4008 | This client fell too far behind: more than 4 MiB of frames were waiting, or it missed more changes than the bridge remembers. | Reconnect and resume. Nothing is lost, because resume is by state. |

iOS note. `URLSessionWebSocketTask.maximumMessageSize` defaults to 1 MiB, which is above `frameBytes`. No frame of the bridge is larger than `frameBytes`, whatever a message, a queue or an output holds: long texts are cut and read in pages (6.5, 6.8, section 11). Plain `ws://` works under every App Transport Security policy that was tested. Plain `http://` to a Tailscale address (`100.64.0.0/10`) or a `*.ts.net` name needs the ATS exception keys described in the iOS design; with them, uploads and downloads work on the same hosts as the socket.

### 1.1 Packed frames

A client that names `deflate` in `accepts` of `hello` gets the answer to that call, and every frame after it, as a **binary** frame. All binary frames of one socket together are one raw DEFLATE stream (RFC 1951, no zlib or gzip header). The bridge flushes the stream after each frame, so each frame can be unpacked as soon as it is there, and one frame unpacked is one JSON text. The stream remembers what earlier frames said, which is what makes it small: a client unpacks every binary frame, in order, with one inflater per socket, also those whose content it ignores.

`limits.frameBytes` is the size of the unpacked text. A client ends the socket when a frame unpacks to more than that.

A bridge that does not know the word keeps writing text, and so does one that refuses the `hello`. A client therefore reads both kinds at any time. A socket on which packing began stays packed.

## 2. Authentication

| Rule | Detail |
|---|---|
| Token | The bridge has one token, `BRIDGE_AUTH_TOKEN`. It is the token the pairing QR code carries (section 2.1). |
| Where | `Authorization: Bearer <token>` on the WebSocket upgrade request and on every HTTP request under `/v2/`. |
| No query token | `?token=` is never accepted under `/v2/`. It stays available on the legacy socket when the operator allows it. |
| Wrong or missing token | HTTP 401 with a JSON body. The upgrade is refused, no socket opens. |
| Bridge without a token | A bridge that runs with `BRIDGE_ALLOW_INSECURE_NO_AUTH=true` and no token answers 403 on every `/v2/` path. The new protocol gives nothing to a peer without the token. |

<!-- fixture: http.unauthorized -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/rpc",
    "headers": {"Authorization": "Bearer <wrong token>", "Upgrade": "websocket"}
  },
  "response": {
    "status": 401,
    "headers": {"Content-Type": "application/json"},
    "body": {"error": "unauthorized", "message": "Missing or invalid bridge credentials"}
  }
}
```

### 2.1 Pairing payload

The computer shows a QR code (`clawdex init`, the bridge start, the menu-bar app). Its text is one of two JSON objects. They are the ones 5.x prints, so one code pairs the shipped app and the native app.

<!-- fixture: pairing.qr.full -->
```json
{
  "type": "clawdex-bridge-pair",
  "bridgeUrl": "http://100.101.102.103:8787",
  "bridgeToken": "3f9c1e7a5b2d4c6e8f0a1b3c5d7e9f1a3f9c1e7a5b2d4c6e"
}
```

<!-- fixture: pairing.qr.token -->
```json
{"type": "clawdex-bridge-token", "bridgeToken": "3f9c1e7a5b2d4c6e8f0a1b3c5d7e9f1a3f9c1e7a5b2d4c6e"}
```

| Rule | Detail |
|---|---|
| Keys | `bridgeUrl` and `bridgeToken`. Also accept `url` and `token`. Trim both values. A payload without a token is not a pairing code. |
| `type` | Compare without case. Accept `clawdex-bridge-pair`, `clawdex/bridge-pair`, `clawdex-bridge-token`, `clawdex/bridge-token` and a missing `type`. Anything else is not a pairing code. |
| Token only | The second form has no address. Keep the address the person typed, or the address of the computer that is being paired again. |
| Link form | Also accept a link with the scheme `clawdex:` whose query has `bridgeUrl` (or `url`) and `bridgeToken` (or `token`). The bridge does not print this form. |
| Base address | `bridgeUrl` is `http://<host>:<port>` or `https://<host>[:<port>]`. An IPv6 host is in brackets. Read a value without a scheme as `http://`. Drop trailing slashes. A path, if there is one, is kept as a prefix. |
| Derived addresses | Socket: the base with `http` turned into `ws` and `https` into `wss`, plus `/v2/rpc`. Uploads: base plus `/v2/uploads`. Files: base plus `/v2/files`. Health: base plus `/health`. |
| What it is not | The payload carries no bridge id and no protocol number. The client learns both from `GET /health` and `hello`. |

## 3. Handshake and versions

### 3.1 `hello`

The first request on a socket must be `hello`. Any other request before it is answered with the error `hello_required`. If no `hello` arrives within 10 s the bridge closes the socket with code 4001. Other requests may be written right behind `hello` without waiting for its response; they are handled after it.

The client says which protocol numbers it speaks. The bridge answers with the highest number both sides support. If there is none, the response is the error `protocol_unsupported`, which carries the bridge's range and which side is too old.

### 3.2 Versioning rule

- The protocol number is an integer. This document describes number 1.
- Within one number the bridge only makes additive changes: new methods, new notifications, new event types, new optional fields, new enum values, new error codes, new item kinds.
- Both sides must ignore what they do not know (section 17 lists the fallback for every enum).
- A change that is not additive gets a new number. The bridge keeps serving the previous number for at least 12 months after the next one ships, because the app and the bridge update on different days.
- `features` in the `hello` response names optional groups that this bridge instance has turned on. A method of a group that is off answers with a typed error (`terminal_disabled`, `transcription_unavailable`, `not_supported`).
- A client can probe for a single method: an unknown method always answers `-32601` with `data.code` `method_not_found`.

### 3.3 Telling an old bridge from a wrong token from something else

| What the client sees | Meaning | What to show |
|---|---|---|
| `GET /v2/rpc` answers 401 | The token is wrong. | "This computer no longer accepts the saved pairing. Scan the QR code again." |
| `GET /v2/rpc` answers 404 and `GET /health` answers JSON with `"status":"ok"` but without `protocols` | The bridge is older than 6.0. | "Update the bridge: run `clawdex update` on the computer." The app may connect to the legacy socket only to call `bridge/update/start`. |
| `GET /v2/rpc` answers 403 | The bridge runs without a token. | "This bridge runs without a token. Set one up with `clawdex init`." |
| `hello` answers `protocol_unsupported` | App and bridge share no protocol number. | The `message` of the error. `data.side` says which one to update. |
| `GET /health` fails or is not JSON | Not a bridge, or not reachable. | "Cannot reach the computer." |
| The upgrade fails with any other status (426, 502, 503), or the client cannot see the status at all | Not known yet. | Call `GET /health`. JSON with `protocols`: the bridge is there, so retry the socket with back-off and show "Connecting". JSON without `protocols`: the row for an old bridge. No JSON: "Cannot reach the computer." |

A client that cannot read the status of a refused upgrade (some WebSocket libraries only report "failed") gets the same answers over HTTP: `GET /v2/files` without a `path` answers 401 for a wrong token, 403 for a bridge without a token, 400 `invalid_params` for a good token, and 404 on an old bridge.

`GET /health` needs no token, so it says little: it gains `bridge` and `protocols` and keeps the old fields. The bridge's version is not in it; `hello` and the authenticated `GET /status` carry it. `at` is an ISO string, as in 5.x; it is the only time in this contract that is not an integer.

<!-- fixture: http.health -->
```json
{
  "request": {"method": "GET", "path": "/health", "headers": {}},
  "response": {
    "status": 200,
    "headers": {"Content-Type": "application/json"},
    "body": {
      "status": "ok",
      "at": "2026-12-25T17:02:10.900Z",
      "uptimeSec": 37930,
      "bridge": "clawdex",
      "protocols": {"legacy": true, "v2": {"min": 1, "max": 1}}
    }
  }
}
```

<!-- fixture: http.old_bridge -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/rpc",
    "headers": {"Authorization": "Bearer <token>", "Upgrade": "websocket"}
  },
  "response": {"status": 404, "headers": {}, "bodyBytes": 0}
}
```

## 4. Envelope

JSON-RPC 2.0.

| Frame | Shape |
|---|---|
| Request (client to bridge) | `{"jsonrpc":"2.0","id":<integer or string>,"method":"<name>","params":{...}}`. `params` is always an object; `{}` when empty. |
| Response | `{"jsonrpc":"2.0","id":<same id>,"result":{...}}`. `result` is always an object. |
| Error | `{"jsonrpc":"2.0","id":<same id>,"error":{"code":<integer>,"message":"<sentence for people>","data":{"code":"<stable word>","retryable":<bool>,...}}}` |
| Notification (bridge to client) | `{"jsonrpc":"2.0","method":"<name>","params":{...}}`. No `id`. |

- The client never sends notifications and the bridge never sends requests.
- Ids are chosen by the client and must be unique among its requests that are still open on this socket.
- The numeric `error.code` is `-32601` for an unknown method, `-32602` for bad parameters, `-32700` for a frame that is not JSON, and `-32000` for everything else. Clients switch on `error.data.code`, never on the number or the message.
- A frame that is not JSON, or has no usable `id`, is answered with an error frame whose `id` is `null` and whose `data.code` is `invalid_request`. It is the only frame with a `null` id.
- Times are integers: milliseconds since the Unix epoch, on the bridge's clock. Field names of times end in `At`. `hello` returns the bridge's current time as `bridge.now`, so a client can show durations without trusting its own clock.
- Ids are opaque strings. Do not parse them.
- Byte counts and offsets are in UTF-8 bytes.

## 5. Ordering guarantees

1. Frames on one socket arrive in the order the bridge wrote them.
2. Requests of one socket that name the same session take effect in the order they were sent. Responses may arrive in a different order than the requests; match them by `id`.
3. Each session has a counter `rev`. It grows by one with every committed change to that session's timeline or detail. The number is assigned in the same step as the change. A change of a summary field (6.2) is a change of the detail: it is committed as a `session` event as well as sent in `sessions.changed`. So a client never copies a row into the detail of a session it has open, and `listRev` in a detail always equals `listRev` of the session's row.
4. A `session.event` notification carries `prev` and `rev`. For a subscribed socket, `prev` of each notification equals `rev` of the one before it for that session. If it does not, the client lost its place and opens the session again (section 10, step 9).
5. The responses to `session.open` and `session.create` are cuts. Each holds the state at `rev = R`. The next `session.event` for that session on this socket has `prev == R`, and none with `rev <= R` is written after the response. For `session.create`, and for `session.open` on a socket that was not subscribed to the session, none is written before the response either.
6. A `delta` event for an item is never sent before the `item` event that created the item.
7. The session list has its own counter, `listRev`, with the same rules. `sessions.changed` carries the new value in `rev`; each row carries the value of its last change in `listRev`.
8. There is no ordering between the response to a request and the notifications that the request causes, except for rule 5. A client must accept either order.
9. `request.changed` and `agents.changed` carry whole objects. A request never goes back to `open`, so the client keeps the object that is not `open` if it ever holds two versions.
10. `session.history` and `item.read` are not cuts. A page can be older than an event that arrived before it. When a client stores a turn or an item, it keeps the copy with the higher `rev`.
11. The items of a session are ordered by `seq` (6.5). A new item always gets a higher `seq` than every item the session holds, so an event never puts an item between two others. If the bridge ever has to (a re-read of the agent's history found one), it sends `reset`.

## 6. Objects

All objects may gain fields. `null` and a missing field mean the same thing unless a table says otherwise. "opt" marks fields that may be missing or `null`. The bridge writes either form, and the fixtures show both (`exitCode: null` on a running command, no `exitCode` on an edit); a decoder must take both. Numbers are JSON numbers: counts, times and byte sizes are integers, `usedPercent` and `cost` may have decimals.

### 6.1 Agent

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | `codex`, `opencode`, `claude`, `cursor`, or the id of a custom agent. |
| `name` | string | | Name to show. Use it in every sentence that names the agent. |
| `iconKey` | string | | `codex`, `opencode`, `claude`, `cursor` or `generic`. |
| `state` | string | | `checking`, `notInstalled`, `unsupportedVersion`, `adapterMissing`, `disabled`, `stopped`, `starting`, `ready`, `signedOut`, `crashed`, `unresponsive`. `stopped` is healthy: the process starts on first use. |
| `problem` | object | opt | Present when the agent cannot be used now. `code` (an error code of section 14), `message` (a sentence), `action` (opt). |
| `problem.action` | object | opt | `kind`: `command` (show `command` to run on the computer), `signIn` (call `agents.signIn`), `restart` (call `agents.restart`). `label`: button or caption text. |
| `version` | string | opt | Version of the user's agent program. |
| `adapterVersion` | string | opt | Version of the ACP adapter, when the agent needs one. |
| `experimental` | bool | | True for agents that were not tested end to end (Claude, Cursor, custom agents). |
| `listedAt` | integer | opt | When this bridge instance last read this agent's session list. Missing: not read yet, or it cannot be read now. The session list then lacks this agent's sessions, and that says nothing about whether they exist (section 10, step 4). |
| `auth.state` | string | | `signedIn`, `signedOut`, `unknown` (the agent does not report it). |
| `auth.account` | string | opt | Short label of the account, when the agent reports one. Never an email address. |
| `auth.methods` | array | | Ways to sign in. Each: `id`, `kind` (`deviceCode`, `browser`, `terminal`, `apiKey`, `other`), `label`, `fromPhone` (bool: can be completed from the phone through `agents.signIn`), `command` (opt: what to run on the computer). |
| `can` | object | | What this agent can do at all: `list`, `follow` (read a session without owning it), `steer`, `fork`, `delete`, `rename`, `images`, `questions`, `signOut`. All bool. |
| `defaults.mode` | string | opt | The approval mode new sessions get when the client names none. `null` means the agent's own default. Set with `agents.set`. |
| `quota` | array | opt | Usage limits when the agent reports them. Each: `id`, `label`, `usedPercent` (number, 0 to 100), `window` (opt, ISO-8601 duration), `resetsAt` (opt, never in the past: an entry whose reset time has passed is dropped until the agent reports again). |

### 6.2 Session summary (a row of the list)

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | `<agentId>:<the agent's own session id>`. Ids of threads known to older apps stay valid. |
| `agentId` | string | | |
| `title` | string | | May be empty for a new session. |
| `cwd` | string | | Absolute folder on the computer. |
| `createdAt` | integer | opt | |
| `updatedAt` | integer | | Last activity the bridge knows of. Streamed text does not move it. |
| `phase` | string | | Computed by the bridge, first match wins: `needsApproval` (an approval or plan review is open), `needsAnswer` (a question is open), `working` (a turn is not ended), `failed` (the last turn failed), `idle`. |
| `phaseAt` | integer | | Since when the phase holds. |
| `activeTurnId` | string | opt | The turn that is running. |
| `activeTurnStartedAt` | integer | opt | When that turn started. Use it for "working for 12 min": `phaseAt` starts again each time a request opens or is answered. |
| `lastTurn` | object | opt | The newest ended turn, when it ran through this bridge: `id`, `state`, `endReason`, `endedAt` (opt), `errorCode` (opt: `error.code` of a failed turn, so a row can say why). `null` when the session has no ended turn, or when its newest ended turn ran in another program. |
| `open` | object | | Open requests: `approvals` (approvals and plan reviews), `questions`. |
| `queued` | integer | | Messages waiting in the queue. |
| `preview` | string | | End of the newest assistant text of the session, at most 200 characters, one line. Empty until there is one. It changes when an assistant message is complete, not with every chunk, and not when a turn ends without new text. |
| `unread` | bool | | True when something that deserves attention happened after `seenAt`: a turn ended as completed or failed, or a request opened. A turn the person stopped does not count. It is computed from times only, so it also turns true while a client is watching; that client then calls `session.seen` (section 10, step 15). |
| `seenAt` | integer | opt | Last time any device reported the session as seen (`session.seen`). Shared by all devices. A send, a create, an answer to a request and a queue change by a client count as seen at that moment. |
| `archived` | bool | | Kept by the bridge. Archived sessions are left out of lists unless asked for. |
| `origin` | string | | `bridge` (created through this bridge, by any app; also after a restart) or `elsewhere` (found in the agent's own list, for example started in a terminal). A message from an app does not change it. |
| `lock` | string | | `none`; `here` (this bridge holds the agent's session open and can write); `elsewhere` (the last attempt to write failed because another program holds it). |
| `elsewhereAt` | integer | opt | Last time the bridge saw activity in this session that it did not cause. |
| `listRev` | integer | | Value of the list counter at this row's last change. |

### 6.3 Session (detail)

A session detail has every field of the summary, plus:

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `options` | array of Option | | The agent's settings for this session, as the agent describes them (section 6.9). |
| `commands` | array | | Slash commands the agent advertises. Each: `name`, `description`, `hint` (opt: what to type after it). Send one as a text message `/name args`. |
| `queue.items` | array of QueueItem | | Messages waiting, in order. |
| `queue.held` | object | opt | Present when the queue is paused: `reason` (`stopped`, `failed`, `declined`, `agent_exited`, `open_elsewhere`), `message`. |
| `can` | object | | What is possible right now: `send`, `steer`, `stop`, `queue`, `fork`, `rename`, `delete`, `images`, `release`, `setOptions`. All bool. `stop` is true while a turn has not ended, and while work that outlived its turn runs and the agent can end it (8.4 `session.stop`). `rename` is true for every agent: the bridge keeps the title when the agent cannot. `release` is false for an agent that cannot close a session. |
| `usage` | object | opt | Context use: `used`, `size` (tokens), `cost` (opt, number), `currency` (opt: the unit of `cost` as the agent names it, for example `USD`). Ignore when `size` is 0. Show `cost` without a unit when `currency` is missing. |
| `history.state` | string | | `ready`; `loading` (the bridge is still reading the agent's history: the timeline in this answer is what is in memory, often nothing, and a `reset` event follows when the read ends); `unavailable` (the agent could not be asked; `history.message` says why; the timeline is what is in memory). Section 10, step 8 says what a client does with its cached copy. |

### 6.4 Turn

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | Made by the bridge before the agent is touched. The same id in `session.send` responses, events and history. |
| `origin` | string | | `user` (started by a message through this bridge), `agent` (work the agent started outside a prompt: a goal, a late answer, a background result), `elsewhere` (done in another client and read from the agent's history). |
| `state` | string | | `starting` (accepted, the agent has not been prompted yet), `running`, `stopping` (Stop was asked, the agent has not confirmed), `completed`, `interrupted`, `failed`. |
| `startedAt` | integer | opt | Missing for history the bridge did not see. |
| `endedAt` | integer | opt | |
| `endReason` | string | opt | Set when the turn ended. `end_turn`; `stopped` (the person stopped it, or restarted the agent or switched it off); `declined` (the person rejected a request and the agent ended the turn); `refusal`; `max_tokens`; `max_turn_requests`; `error`; `agent_exited`; `bridge_restarted`; `unknown` (history from elsewhere). |
| `error` | object | opt | For `failed`: `code` (section 14), `message`, `retryable`, `retryAt` (opt). |
| `messageId` | string | opt | The client's id of the message that started the turn. |
| `finalItemId` | string | opt | The assistant item that is the turn's answer. Set when the turn completes. |
| `files` | array | | Files changed by the turn so far: `path`, `oldPath` (opt), `change`, `added`, `removed`, `noDiff` (opt), `tooLarge` (opt), as in an edit item (6.5). The union of its edit items. |
| `steps` | integer | | Number of `tool` items of the turn that have no `parentItemId`, counted when this object was written. Exact once the turn has ended. While the turn runs it can lag, because a new step alone does not send the turn again: show the larger of `steps` and the number of such items you hold. |
| `rev` | integer | | Session counter at this turn's last change. |

### 6.5 Item

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | Unique within the session. Stable for the life of the bridge instance. |
| `seq` | integer | | Position in the session's timeline. Draw items in rising `seq`. It never changes while the bridge instance lives, and a new item gets a higher value than every item the session holds. Values are not dense. |
| `turnId` | string | opt | The turn the item belongs to. The items of one turn are usually next to each other but need not be: work that outlives its turn can add an item after a later turn began. A client that groups by turn orders the groups by their first item. |
| `kind` | string | | `user`, `assistant`, `thought`, `tool`, `plan`, `request`, `notice`. |
| `status` | string | | `pending` (not started, or waiting for a person), `running`, `done`, `failed`, `declined`, `interrupted`. Failure is decided by the bridge (a non-zero exit code is a failure whatever the agent said). |
| `createdAt` | integer | opt | Arrival time at the bridge. For history read from the agent it is decoded from the agent's ids where they carry a time, else missing. |
| `title` | string | | One line. Always filled, so an unknown kind can still be drawn. |
| `text` | string | | Body. For `assistant`, `thought`, `notice`: the text. For `user`: the message's text blocks joined by a newline; draw this, not the text blocks of `user.content`. For `plan`: a text form of the plan. For `tool`: empty. At most `limits.inlineTextBytes`; then `truncated` is true and `item.read` returns the rest. |
| `textBytes` | integer | | Full length of the text in UTF-8 bytes. |
| `truncated` | bool | | True when `text` is shorter than the full text. |
| `parentItemId` | string | opt | Set on items produced by a sub-agent: the id of the `tool` item (kind `agent`) that stands for the sub-agent. |
| `rev` | integer | | Session counter at this item's last change. |
| `user`, `tool`, `plan`, `request`, `notice` | object | opt | Payload for the kind of the same name. |

`user` payload: `messageId` (opt, the client's id), `intent` (`turn`, `queued`, `steer`), `origin` (`client`, `elsewhere`), `content` (array of the blocks the bridge shows, section 6.8; use it for attachments).

`tool` payload:

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `kind` | string | | `execute`, `read`, `edit`, `search`, `fetch`, `think`, `agent` (a sub-agent), `mcp`, `other`. |
| `name` | string | opt | The agent's tool name. |
| `command` | string | opt | For `execute`: the command line, without a shell wrapper. |
| `cwd` | string | opt | |
| `exitCode` | integer | opt | Missing while the command runs and when the agent reports none. |
| `background` | bool | opt | True for a command that outlives its turn. |
| `startedAt`, `endedAt` | integer | opt | `startedAt` is set when the call first runs. A call that waits for an approval has none, so a duration never includes the wait. |
| `locations` | array | | Files the call touches: `path` (absolute), `line` (opt). |
| `input` | string | opt | The call's arguments as JSON text, at most 8 KiB. |
| `output` | object | opt | `bytes` (total output so far), `tail` (the last `limits.outputTailBytes` at most), `truncated` (true when `tail` is not everything). The rest through `item.read`. |
| `files` | array | opt | For `edit`: one entry per file: `path` (relative to `cwd` when inside it), `oldPath` (opt, for renames), `change` (`add`, `modify`, `delete`, `rename`), `added`, `removed` (line counts), `tooLarge` (opt: the patch is too large to send), `noDiff` (opt: the agent sent no patch for this file; the counts are 0 and `item.read` answers `not_found`). The patch text through `item.read`. |
| `mcp` | object | opt | `server`, `tool`. |
| `review` | object | opt | When the agent's own reviewer judged the call: `status` (`approved`, `denied`, `pending`), `rationale` (opt). |
| `made` | array | opt | What the call made for the person to look at. Missing when that is nothing. Each: `kind` (`image`; `page`: HTML that can be used, not only looked at; `file`), `name`, and `path` (absolute, opt), `url` (`https`, opt) or both. Fetch the bytes with `GET /v2/files?path=`. It holds the pictures and pages of the output, new files of an edit that are pictures, pages or documents, and pages that the agent published. A call of the kind `read` can have pictures too: the agent looked at them, it did not make them. At most 8 KiB: of a call that makes more, the first ones. |

`plan` payload: either `entries` (array of `text`, `status`: `pending`, `in_progress`, `completed`) or `markdown` (a plan proposed for review).

`notice` payload: `level` (`info`, `warning`, `error`), `code` (a word: `retrying`, `compacted`, `agent_notice`, `mode_not_applied`, `agent_crashed`, `stop_forced`, `not_recorded`, or the error word of a failed turn; draw an unknown word by `level`), `retryAt` (opt) and `attempt` (opt) for `retrying`. `title` and `text` are ready to show (example in 9.1).

`request` payload: the Request object of section 6.6. The item's `id` equals the request's `id`. For a plan review the plan text is not in the request: it is the item named by `aboutItemId` (kind `plan`).

### 6.6 Request

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | Global. Enough to answer without knowing the session. |
| `sessionId` | string | opt | Missing for sign-in requests. |
| `agentId` | string | | |
| `turnId` | string | opt | A request may outlive its turn. |
| `aboutItemId` | string | opt | The item the request is about: the tool item for an approval, the plan item for a plan review, and for a question the tool call it came from when there is one. |
| `kind` | string | | `approval`, `planReview`, `question`, `signIn`. |
| `state` | string | | `open`, `answered`, `withdrawn` (the agent took it back, or the turn was stopped), `expired` (the agent process ended). |
| `title` | string | | One line: the command, the file, or the question. |
| `detail` | object | | For approvals: `toolKind`, `command` (opt), `cwd` (opt), `paths` (opt, array). May be empty. |
| `options` | array | opt | For `approval` and `planReview`: the agent's options, complete and in the agent's order. Each: `optionId`, `name` (show it as the button text), `kind` (`allow_once`, `allow_always`, `reject_once`, `reject_always`; for colour and order only), `endsTurn` (bool, opt: true when choosing this option also ends the turn). Two options may share a `kind` and mean different things, so never pick an option by `kind` alone. |
| `fields` | array | opt | For `question`: the form. Each: `id`, `label`, `description` (opt), `type` (`choice`, `multi`, `text`, `number`, `boolean`), `options` (opt: `value`, `label`, `description`), `required`, `default` (opt), `secret`, `otherFieldId` (opt: the id of the text field that goes with this choice field; that companion is the next entry of `fields`). Draw a companion as its base field's "own answer" input, not as a question of its own; 8.5 says what to send. The bridge removes no option of the agent, also not one like "None of the above". |
| `declineEndsTurn` | bool | opt | For `question`: true when the action `decline` ends the turn (the queue is then held), false when the agent goes on without the answer. Missing when the bridge does not know. |
| `url`, `code`, `message` | string | opt | For `signIn`: the page to open (always `https`), the code to type there, and the agent's sentence. |
| `createdAt` | integer | | |
| `resolvedAt` | integer | opt | |
| `resolution` | object | opt | When not open: `by` (`client`, `agent`, `bridge`), `client` (opt: `name` and `deviceId` (opt) of the client that answered; a shipped Expo app has no device id and the name `Clawdex`), and what was answered: `optionId`, `answers` or `action`. |

### 6.7 Queue item

`id`, `turnId` (the id the turn will have), `messageId` (opt), `content` (array of the blocks the bridge shows, 6.8), `createdAt`.

A queued message cannot be changed in place. To edit one, remove it (`queue.update`, `op: "remove"`) and send the new text with a new `messageId`; it goes to the end of the queue.

### 6.8 Content blocks

Sent by the client in `session.send` and `session.create`:

| Block | Fields | Meaning |
|---|---|---|
| `text` | `text` | Plain text. A slash command is a text block that starts with `/`. |
| `file` | `path`, `name` (opt) | A mention of a file or a folder on the computer. `path` is absolute or relative to the session's folder. |
| `image` | `path` | An image that already exists on the computer. |
| `upload` | `uploadId` | A file sent before with `POST /v2/uploads`. |

Shown by the bridge in `user` items:

| Block | Fields |
|---|---|
| `text` | `text` |
| `file` | `path`, `name` |
| `image` | `path`, `name`, `mime`, `bytes`, `width` (opt), `height` (opt). Fetch the bytes with `GET /v2/files?path=`. |

A `text` block shown by the bridge holds at most `limits.blockTextBytes` (4,096) bytes. A longer one is cut at a character boundary and has `truncated: true`. This keeps a session detail small however long the queued messages are. The whole text of a user item is `Item.text`, with `item.read` for what is above the inline limit. A queued message has no other copy: the device that sent it holds the full text, and other devices show the cut one and do not offer to edit it.

### 6.9 Option

| Field | Type | Opt | Meaning |
|---|---|---|---|
| `id` | string | | The agent's id of the setting. |
| `label` | string | | |
| `description` | string | opt | |
| `category` | string | | `mode`, `model`, `effort`, `other`. |
| `type` | string | | `select` or `switch`. |
| `value` | string or bool | | Current value: a string for `select`, a bool for `switch`. A decoder keeps an option whose `type` or value type it does not know and shows it as text that cannot be changed. |
| `choices` | array | opt | For `select`: `value`, `label`, `description` (opt), `group` (opt), `access` (opt). |
| `choices[].access` | string | opt | Only on choices that change how much the agent may do without asking: `ask`, `auto`, `full`, `plan`, `unknown`. Tint `full` as a warning. |

### 6.10 Error data

`error.data` always has `code` (string) and `retryable` (bool). It may have `retryAfterMs`, `retryAt`, `agentId`, `sessionId`, `action` (same shape as `Agent.problem.action`), `actions` (array of words the client may offer: `retry`, `fork`, `force`) and fields named in section 14.

## 7. Method index

| Group | Methods |
|---|---|
| Handshake and bridge | `hello`, `bridge.status`, `bridge.update`, `bridge.restart`, `client.setState` |
| Agents | `agents.list`, `agents.options`, `agents.trustFolder`, `agents.signIn`, `agents.signOut`, `agents.set`, `agents.restart` |
| Sessions | `sessions.list`, `session.create`, `session.open`, `session.leave`, `session.history`, `session.setOption`, `session.rename`, `session.archive`, `session.delete`, `session.fork`, `session.release`, `session.seen` |
| Messages and turns | `session.send`, `session.stop`, `queue.update` |
| Requests | `request.resolve` |
| Item content | `item.read` |
| Files | `workspaces.list`, `fs.list`, `fs.search` |
| Git | `git.status`, `git.diff`, `git.history`, `git.branches`, `git.stage`, `git.unstage`, `git.stageAll`, `git.unstageAll`, `git.restore`, `git.commit`, `git.switch`, `git.push`, `git.pull`, `git.fetch`, `git.clone` |
| Other services | `terminal.exec`, `voice.transcribe`, `push.register`, `push.unregister`, `preview.create`, `preview.close`, `preview.discover` |

Every method can answer `invalid_params`, `internal` and `bridge_shutting_down`. The "Errors" line of each method lists the others. Section 14 says what each code means and what the app shows.

## 8. Methods

### 8.1 Handshake and bridge

#### `hello`

Opens the session of this socket, negotiates the protocol number and returns everything the first screen needs: the agents, the session list (whole or only what changed) and every open request.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `protocol.min`, `protocol.max` | integer | yes | Protocol numbers the client speaks. |
| `client.name` | string | yes | For logs and for "answered on ...". |
| `client.version` | string | yes | |
| `client.platform` | string | yes | `ios`, `android`, `macos`, `web`, `test`. |
| `client.deviceId` | string | yes | Stable per installation. Ties this socket to the device's push registration. |
| `resume.instanceId` | string | no | The `bridge.instanceId` the client last saw. |
| `resume.listRev` | integer | no | The list counter the client holds. |
| `accepts` | array of strings | no | Shorter forms that the client can read. `deflate`: packed frames (1.1). `patch`: of a session's detail only what changed (9.1), and no lists the client has in the answer to `session.open` (8.3). Without a word the client gets the long form. |

| Result | Type | Meaning |
|---|---|---|
| `protocol` | integer | The number in use on this socket. |
| `bridge.id` | string | Stable across restarts. Identifies the computer in push payloads and in the app's storage. |
| `bridge.instanceId` | string | New on every start of the bridge. When it differs from the one the client stored, every stored `rev` and `listRev` is void. |
| `bridge.version`, `bridge.name`, `bridge.platform` | string | Bridge version, computer name, build target. |
| `bridge.now` | integer | The bridge's clock. |
| `bridge.root`, `bridge.allowOutsideRoot` | string, bool | The bridge's working folder and whether sessions and file calls may leave it. |
| `limits` | object | Section 15. |
| `features` | array of string | Optional groups that are on: `git`, `terminal`, `voice`, `preview`, `push`, `update`. |
| `defaultAgentId` | string | The agent to preselect for a new session. |
| `agents` | array of Agent | Every agent, also those that cannot be used. `listedAt` says whose sessions the list below can hold. |
| `sessions.mode` | string | `snapshot`: `sessions` is the first page of the whole list (sorted as in `sessions.list`, at most 50) and replaces the client's list, with the exception of step 4 in section 10; `nextCursor` continues it through `sessions.list`. `delta`: `sessions` holds only rows changed after `resume.listRev`, and `removed` holds ids to drop; `nextCursor` is `null` and means nothing, so the client keeps the cursor it holds. |
| `sessions.rev` | integer | The list counter this answer matches. |
| `sessions.sessions`, `sessions.removed`, `sessions.nextCursor` | | Rows, removed ids, cursor or `null`. |
| `requests` | array of Request | The open requests on the bridge, oldest first, at most 50: for badges and for answering without opening a session. The `open` counts of the session rows are always complete, so a client that sees a row with more open requests than it holds opens that session. |

The bridge answers with `delta` only when `resume.instanceId` matches and at most 200 rows changed. Errors: `protocol_unsupported`.

`hello` never waits for an agent. Right after a bridge start the list is still being read: an agent without `listedAt` has not delivered its sessions yet, and an empty list then means "loading", not "no sessions".

First connection:

<!-- fixture: hello.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "hello",
  "params": {
    "protocol": {"min": 1, "max": 1},
    "client": {"name": "clawdex-ios", "version": "6.0.0", "platform": "ios", "deviceId": "d_3f9a52c17e04"}
  }
}
```

<!-- fixture: hello.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "protocol": 1,
    "bridge": {
      "id": "br_4f7c2a9e1b3d",
      "instanceId": "in_01KDA7M2Q4",
      "version": "6.0.0",
      "name": "dev-laptop",
      "platform": "linux-x64",
      "now": 1798218131004,
      "root": "/home/dev",
      "allowOutsideRoot": true
    },
    "limits": {
      "frameBytes": 262144,
      "requestBytes": 1048576,
      "uploadBytes": 26214400,
      "fileBytes": 67108864,
      "pageItems": 100,
      "inlineTextBytes": 65536,
      "blockTextBytes": 4096,
      "outputTailBytes": 8192,
      "outputKeepBytes": 1048576,
      "diffBytes": 196608,
      "messageIdTtlMs": 86400000
    },
    "features": ["git", "terminal", "voice", "preview", "push", "update"],
    "defaultAgentId": "codex",
    "agents": [
      {
        "id": "codex",
        "name": "Codex",
        "iconKey": "codex",
        "state": "ready",
        "problem": null,
        "version": "0.180.0",
        "adapterVersion": "2.18.0",
        "experimental": false,
        "auth": {
          "state": "signedIn",
          "account": "ChatGPT",
          "methods": [
            {
              "id": "chat-gpt-device-code",
              "kind": "deviceCode",
              "label": "Sign in with ChatGPT",
              "fromPhone": true
            },
            {
              "id": "api-key",
              "kind": "apiKey",
              "label": "Use an API key",
              "fromPhone": false,
              "command": "codex login --with-api-key"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": true
        },
        "defaults": {"mode": null},
        "listedAt": 1798180202410,
        "quota": [
          {
            "id": "primary",
            "label": "5h limit",
            "usedPercent": 42,
            "window": "PT5H",
            "resetsAt": 1798225200000
          },
          {
            "id": "secondary",
            "label": "Weekly limit",
            "usedPercent": 7,
            "window": "P7D",
            "resetsAt": 1798585200000
          }
        ]
      },
      {
        "id": "opencode",
        "name": "OpenCode",
        "iconKey": "opencode",
        "state": "ready",
        "problem": null,
        "version": "2.6.7",
        "adapterVersion": null,
        "experimental": false,
        "auth": {
          "state": "unknown",
          "account": null,
          "methods": [
            {
              "id": "opencode-login",
              "kind": "terminal",
              "label": "Sign in from a terminal",
              "fromPhone": false,
              "command": "opencode auth login"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": 1798180203095,
        "quota": null
      },
      {
        "id": "claude",
        "name": "Claude",
        "iconKey": "claude",
        "state": "adapterMissing",
        "problem": {
          "code": "agent_adapter_missing",
          "message": "The Claude adapter is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Run on the computer",
            "command": "clawdex agents install claude"
          }
        },
        "version": "2.1.330",
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "cursor",
        "name": "Cursor",
        "iconKey": "cursor",
        "state": "notInstalled",
        "problem": {
          "code": "agent_not_installed",
          "message": "Cursor is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Install Cursor",
            "command": "curl https://cursor.com/install -fsS | bash"
          }
        },
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      }
    ],
    "sessions": {
      "mode": "snapshot",
      "rev": 1846,
      "sessions": [
        {
          "id": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
          "agentId": "opencode",
          "title": "Add retry to uploader",
          "cwd": "/home/dev/app",
          "createdAt": 1798216802000,
          "updatedAt": 1798217920511,
          "phase": "needsApproval",
          "phaseAt": 1798217920511,
          "activeTurnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
          "activeTurnStartedAt": 1798217882040,
          "lastTurn": null,
          "open": {"approvals": 1, "questions": 0},
          "queued": 0,
          "preview": "I will run the tests first.",
          "unread": true,
          "seenAt": null,
          "archived": false,
          "origin": "bridge",
          "lock": "none",
          "elsewhereAt": null,
          "listRev": 1846
        },
        {
          "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "agentId": "codex",
          "title": "Fix flaky upload test",
          "cwd": "/home/dev/app",
          "createdAt": 1798189331000,
          "updatedAt": 1798190172870,
          "phase": "idle",
          "phaseAt": 1798190172870,
          "activeTurnId": null,
          "activeTurnStartedAt": null,
          "lastTurn": {
            "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
            "state": "completed",
            "endReason": "end_turn",
            "endedAt": 1798190172870
          },
          "open": {"approvals": 0, "questions": 0},
          "queued": 0,
          "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
          "unread": true,
          "seenAt": 1798190040000,
          "archived": false,
          "origin": "bridge",
          "lock": "none",
          "elsewhereAt": null,
          "listRev": 1844
        },
        {
          "id": "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40",
          "agentId": "codex",
          "title": "Refactor config loader",
          "cwd": "/home/dev/tools",
          "createdAt": 1798185690000,
          "updatedAt": 1798188249000,
          "phase": "idle",
          "phaseAt": 1798188249000,
          "activeTurnId": null,
          "activeTurnStartedAt": null,
          "lastTurn": null,
          "open": {"approvals": 0, "questions": 0},
          "queued": 0,
          "preview": "Done. The loader now reads one file.",
          "unread": false,
          "seenAt": null,
          "archived": false,
          "origin": "elsewhere",
          "lock": "none",
          "elsewhereAt": null,
          "listRev": 1820
        }
      ],
      "removed": [],
      "nextCursor": null
    },
    "requests": [
      {
        "id": "r_01KDA7QF6H9L2P5S8V1Y4B7E0G",
        "sessionId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
        "agentId": "opencode",
        "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
        "aboutItemId": "call_3f9a",
        "kind": "approval",
        "state": "open",
        "title": "npm test",
        "detail": {"toolKind": "execute", "command": "npm test", "cwd": "/home/dev/app"},
        "options": [
          {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
          {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
          {
            "optionId": "reject",
            "name": "Reject",
            "kind": "reject_once",
            "endsTurn": true
          }
        ],
        "createdAt": 1798217920511,
        "resolvedAt": null,
        "resolution": null
      }
    ]
  }
}
```

Reconnection to the same bridge instance:

<!-- fixture: hello.resume.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 2,
  "method": "hello",
  "params": {
    "protocol": {"min": 1, "max": 1},
    "client": {"name": "clawdex-ios", "version": "6.0.0", "platform": "ios", "deviceId": "d_3f9a52c17e04"},
    "resume": {"instanceId": "in_01KDA7M2Q4", "listRev": 1841},
    "accepts": ["deflate", "patch"]
  }
}
```

<!-- fixture: hello.resume.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 2,
  "result": {
    "protocol": 1,
    "bridge": {
      "id": "br_4f7c2a9e1b3d",
      "instanceId": "in_01KDA7M2Q4",
      "version": "6.0.0",
      "name": "dev-laptop",
      "platform": "linux-x64",
      "now": 1798218131004,
      "root": "/home/dev",
      "allowOutsideRoot": true
    },
    "limits": {
      "frameBytes": 262144,
      "requestBytes": 1048576,
      "uploadBytes": 26214400,
      "fileBytes": 67108864,
      "pageItems": 100,
      "inlineTextBytes": 65536,
      "blockTextBytes": 4096,
      "outputTailBytes": 8192,
      "outputKeepBytes": 1048576,
      "diffBytes": 196608,
      "messageIdTtlMs": 86400000
    },
    "features": ["git", "terminal", "voice", "preview", "push", "update"],
    "defaultAgentId": "codex",
    "agents": [
      {
        "id": "codex",
        "name": "Codex",
        "iconKey": "codex",
        "state": "ready",
        "problem": null,
        "version": "0.180.0",
        "adapterVersion": "2.18.0",
        "experimental": false,
        "auth": {
          "state": "signedIn",
          "account": "ChatGPT",
          "methods": [
            {
              "id": "chat-gpt-device-code",
              "kind": "deviceCode",
              "label": "Sign in with ChatGPT",
              "fromPhone": true
            },
            {
              "id": "api-key",
              "kind": "apiKey",
              "label": "Use an API key",
              "fromPhone": false,
              "command": "codex login --with-api-key"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": true
        },
        "defaults": {"mode": null},
        "listedAt": 1798180202410,
        "quota": [
          {
            "id": "primary",
            "label": "5h limit",
            "usedPercent": 42,
            "window": "PT5H",
            "resetsAt": 1798225200000
          },
          {
            "id": "secondary",
            "label": "Weekly limit",
            "usedPercent": 7,
            "window": "P7D",
            "resetsAt": 1798585200000
          }
        ]
      },
      {
        "id": "opencode",
        "name": "OpenCode",
        "iconKey": "opencode",
        "state": "ready",
        "problem": null,
        "version": "2.6.7",
        "adapterVersion": null,
        "experimental": false,
        "auth": {
          "state": "unknown",
          "account": null,
          "methods": [
            {
              "id": "opencode-login",
              "kind": "terminal",
              "label": "Sign in from a terminal",
              "fromPhone": false,
              "command": "opencode auth login"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": 1798180203095,
        "quota": null
      },
      {
        "id": "claude",
        "name": "Claude",
        "iconKey": "claude",
        "state": "adapterMissing",
        "problem": {
          "code": "agent_adapter_missing",
          "message": "The Claude adapter is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Run on the computer",
            "command": "clawdex agents install claude"
          }
        },
        "version": "2.1.330",
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "cursor",
        "name": "Cursor",
        "iconKey": "cursor",
        "state": "notInstalled",
        "problem": {
          "code": "agent_not_installed",
          "message": "Cursor is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Install Cursor",
            "command": "curl https://cursor.com/install -fsS | bash"
          }
        },
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      }
    ],
    "sessions": {
      "mode": "delta",
      "rev": 1846,
      "sessions": [
        {
          "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "agentId": "codex",
          "title": "Fix flaky upload test",
          "cwd": "/home/dev/app",
          "createdAt": 1798189331000,
          "updatedAt": 1798190172870,
          "phase": "idle",
          "phaseAt": 1798190172870,
          "activeTurnId": null,
          "activeTurnStartedAt": null,
          "lastTurn": {
            "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
            "state": "completed",
            "endReason": "end_turn",
            "endedAt": 1798190172870
          },
          "open": {"approvals": 0, "questions": 0},
          "queued": 0,
          "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
          "unread": true,
          "seenAt": 1798190040000,
          "archived": false,
          "origin": "bridge",
          "lock": "none",
          "elsewhereAt": null,
          "listRev": 1844
        },
        {
          "id": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
          "agentId": "opencode",
          "title": "Add retry to uploader",
          "cwd": "/home/dev/app",
          "createdAt": 1798216802000,
          "updatedAt": 1798217920511,
          "phase": "needsApproval",
          "phaseAt": 1798217920511,
          "activeTurnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
          "activeTurnStartedAt": 1798217882040,
          "lastTurn": null,
          "open": {"approvals": 1, "questions": 0},
          "queued": 0,
          "preview": "I will run the tests first.",
          "unread": true,
          "seenAt": null,
          "archived": false,
          "origin": "bridge",
          "lock": "none",
          "elsewhereAt": null,
          "listRev": 1846
        }
      ],
      "removed": [],
      "nextCursor": null
    },
    "requests": [
      {
        "id": "r_01KDA7QF6H9L2P5S8V1Y4B7E0G",
        "sessionId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
        "agentId": "opencode",
        "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
        "aboutItemId": "call_3f9a",
        "kind": "approval",
        "state": "open",
        "title": "npm test",
        "detail": {"toolKind": "execute", "command": "npm test", "cwd": "/home/dev/app"},
        "options": [
          {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
          {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
          {
            "optionId": "reject",
            "name": "Reject",
            "kind": "reject_once",
            "endsTurn": true
          }
        ],
        "createdAt": 1798217920511,
        "resolvedAt": null,
        "resolution": null
      }
    ]
  }
}
```

One second after a bridge restart: the agents are being looked for and no list has been read. The client keeps its cached rows (section 10, step 4).

<!-- fixture: hello.starting.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 60,
  "method": "hello",
  "params": {
    "protocol": {"min": 1, "max": 1},
    "client": {"name": "clawdex-ios", "version": "6.0.0", "platform": "ios", "deviceId": "d_3f9a52c17e04"},
    "resume": {"instanceId": "in_01KDA7M2Q4", "listRev": 1846}
  }
}
```

<!-- fixture: hello.starting.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 60,
  "result": {
    "protocol": 1,
    "bridge": {
      "id": "br_4f7c2a9e1b3d",
      "instanceId": "in_01KDAR5T9W",
      "version": "6.0.0",
      "name": "dev-laptop",
      "platform": "linux-x64",
      "now": 1798220401250,
      "root": "/home/dev",
      "allowOutsideRoot": true
    },
    "limits": {
      "frameBytes": 262144,
      "requestBytes": 1048576,
      "uploadBytes": 26214400,
      "fileBytes": 67108864,
      "pageItems": 100,
      "inlineTextBytes": 65536,
      "blockTextBytes": 4096,
      "outputTailBytes": 8192,
      "outputKeepBytes": 1048576,
      "diffBytes": 196608,
      "messageIdTtlMs": 86400000
    },
    "features": ["git", "terminal", "voice", "preview", "push", "update"],
    "defaultAgentId": "codex",
    "agents": [
      {
        "id": "codex",
        "name": "Codex",
        "iconKey": "codex",
        "state": "checking",
        "problem": null,
        "version": null,
        "adapterVersion": null,
        "experimental": false,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "opencode",
        "name": "OpenCode",
        "iconKey": "opencode",
        "state": "checking",
        "problem": null,
        "version": null,
        "adapterVersion": null,
        "experimental": false,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "claude",
        "name": "Claude",
        "iconKey": "claude",
        "state": "checking",
        "problem": null,
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null,
        "listedAt": null
      },
      {
        "id": "cursor",
        "name": "Cursor",
        "iconKey": "cursor",
        "state": "checking",
        "problem": null,
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null,
        "listedAt": null
      }
    ],
    "sessions": {"mode": "snapshot", "rev": 0, "sessions": [], "removed": [], "nextCursor": null},
    "requests": []
  }
}
```

#### `bridge.status`

Version and update state of the bridge. No params.

| Result | Type | Meaning |
|---|---|---|
| `version`, `latestVersion` | string | `latestVersion` may be `null` when the registry could not be asked. |
| `updateAvailable` | bool | |
| `installKind` | string | `publishedCli`, `sourceCheckout`, `unknown`. |
| `canUpdate`, `canRestart` | bool | False for installs the bridge cannot update or restart by itself. |
| `update` | object, opt | The running or last update or restart job: `jobId`, `state` (`running`, `succeeded`, `failed`), `targetVersion` (opt), `message`, `startedAt`, `finishedAt` (opt). |
| `shuttingDown` | bool | |
| `startedAt` | integer | |
| `clients` | integer | Sockets connected now, both protocols. |

<!-- fixture: bridge.status.request -->
```json
{"jsonrpc": "2.0", "id": 3, "method": "bridge.status", "params": {}}
```

<!-- fixture: bridge.status.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 3,
  "result": {
    "version": "6.0.0",
    "latestVersion": "6.0.1",
    "updateAvailable": true,
    "installKind": "publishedCli",
    "canUpdate": true,
    "canRestart": true,
    "update": null,
    "shuttingDown": false,
    "startedAt": 1798180200000,
    "clients": 2
  }
}
```

#### `bridge.update`

Starts the self-update. Progress arrives as `bridge.changed`; the socket then closes with code 1001 and the bridge comes back with a new `instanceId`. Params: `version` (string, opt; `null` means the latest). Result: `update` (the job). Errors: `not_supported` (this install cannot update itself).

<!-- fixture: bridge.update.request -->
```json
{"jsonrpc": "2.0", "id": 4, "method": "bridge.update", "params": {"version": null}}
```

<!-- fixture: bridge.update.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 4,
  "result": {
    "update": {
      "jobId": "job_01KDA80Q2M",
      "state": "running",
      "targetVersion": "6.0.1",
      "message": "Installing clawdex-mobile@6.0.1",
      "startedAt": 1798218300000,
      "finishedAt": null
    }
  }
}
```

#### `bridge.restart`

Restarts the bridge without changing its version. No params. Result: `update` (the job). Errors: `not_supported`.

<!-- fixture: bridge.restart.request -->
```json
{"jsonrpc": "2.0", "id": 5, "method": "bridge.restart", "params": {}}
```

<!-- fixture: bridge.restart.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 5,
  "result": {
    "update": {
      "jobId": "job_01KDA81T5P",
      "state": "running",
      "targetVersion": null,
      "message": "Restarting the bridge",
      "startedAt": 1798218300000,
      "finishedAt": null
    }
  }
}
```

#### `client.setState`

Tells the bridge whether the app is in front. The bridge sends no push for a session to a device that has a socket in front and is subscribed to that session. A new socket counts as in front until told otherwise, and stops counting when it misses a pong (section 16). A socket can outlive a short time in the background: send `foreground: true` when the app comes back.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `foreground` | bool | yes | |
| `calm` | bool | no | The phone saves data, for example in Low Data Mode. A `session.event` that holds nothing but text that grew and the use of the context then waits up to 500 ms for more, and text that belongs together arrives in one piece. Everything else is told at once, after the text that waited. Without the field nothing changes; a new socket is not calm. |

Result: empty.

<!-- fixture: client.setState.request -->
```json
{"jsonrpc": "2.0", "id": 6, "method": "client.setState", "params": {"foreground": true}}
```

<!-- fixture: client.setState.response -->
```json
{"jsonrpc": "2.0", "id": 6, "result": {}}
```

<!-- fixture: client.setState.calm.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "method": "client.setState",
  "params": {
    "foreground": true,
    "calm": true
  }
}
```

<!-- fixture: client.setState.calm.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "result": {}
}
```

### 8.2 Agents

#### `agents.list`

Params: `refresh` (bool, opt): look for the agents' programs again before answering. Result: `agents`.

<!-- fixture: agents.list.request -->
```json
{"jsonrpc": "2.0", "id": 7, "method": "agents.list", "params": {"refresh": true}}
```

<!-- fixture: agents.list.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "result": {
    "agents": [
      {
        "id": "codex",
        "name": "Codex",
        "iconKey": "codex",
        "state": "ready",
        "problem": null,
        "version": "0.180.0",
        "adapterVersion": "2.18.0",
        "experimental": false,
        "auth": {
          "state": "signedIn",
          "account": "ChatGPT",
          "methods": [
            {
              "id": "chat-gpt-device-code",
              "kind": "deviceCode",
              "label": "Sign in with ChatGPT",
              "fromPhone": true
            },
            {
              "id": "api-key",
              "kind": "apiKey",
              "label": "Use an API key",
              "fromPhone": false,
              "command": "codex login --with-api-key"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": true
        },
        "defaults": {"mode": null},
        "listedAt": 1798180202410,
        "quota": [
          {
            "id": "primary",
            "label": "5h limit",
            "usedPercent": 42,
            "window": "PT5H",
            "resetsAt": 1798225200000
          },
          {
            "id": "secondary",
            "label": "Weekly limit",
            "usedPercent": 7,
            "window": "P7D",
            "resetsAt": 1798585200000
          }
        ]
      },
      {
        "id": "opencode",
        "name": "OpenCode",
        "iconKey": "opencode",
        "state": "ready",
        "problem": null,
        "version": "2.6.7",
        "adapterVersion": null,
        "experimental": false,
        "auth": {
          "state": "unknown",
          "account": null,
          "methods": [
            {
              "id": "opencode-login",
              "kind": "terminal",
              "label": "Sign in from a terminal",
              "fromPhone": false,
              "command": "opencode auth login"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": 1798180203095,
        "quota": null
      },
      {
        "id": "claude",
        "name": "Claude",
        "iconKey": "claude",
        "state": "adapterMissing",
        "problem": {
          "code": "agent_adapter_missing",
          "message": "The Claude adapter is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Run on the computer",
            "command": "clawdex agents install claude"
          }
        },
        "version": "2.1.330",
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "cursor",
        "name": "Cursor",
        "iconKey": "cursor",
        "state": "notInstalled",
        "problem": {
          "code": "agent_not_installed",
          "message": "Cursor is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Install Cursor",
            "command": "curl https://cursor.com/install -fsS | bash"
          }
        },
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      }
    ]
  }
}
```

#### `agents.options`

The settings and commands an agent offers for a new session in a folder, before the session exists. Use it to draw the mode and model pickers of the "new chat" screen.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `agentId` | string | yes | |
| `cwd` | string | yes | Absolute folder. |

| Result | Type | Meaning |
|---|---|---|
| `options` | array of Option | An agent that cannot describe its options before a session exists returns those of the newest session the bridge had with it, or an empty array. |
| `commands` | array | As in the session detail. |
| `start.mode` | string, opt | The value of the `mode` option a new session in this folder gets when `session.create` names none. `null` when nobody knows before the session exists. |
| `start.source` | string | How the bridge knows: `default` (the stored `Agent.defaults.mode`), `agent` (the agent answered for this folder), `lastSession` (the mode of the newest session the bridge had with this agent), `unknown` (`start.mode` is `null`). |

The call creates no session and starts no turn. It may start the agent's process.

**The mode a session starts with is the mode the person saw.** A client shows `start.mode` on its new-session screen, with the choice's own `label` and `access`. When `start.mode` is not `null` the client sends it back as `options.mode` in `session.create`; the session then has that mode before the first prompt is written, or `session.create` fails with `option_rejected` and nothing is created. When it is `null` the client says so ("<agent name> chooses when the session starts") and shows the real mode from the `session.create` result. A client that lets the person pick another mode sends that one.

Errors: `not_found`, `agent_not_installed`, `agent_unsupported_version`, `agent_adapter_missing`, `agent_disabled`, `agent_crashed`, `agent_unresponsive`, `cwd_invalid`, `path_outside_root`, `folder_untrusted`.

<!-- fixture: agents.options.request -->
```json
{"jsonrpc": "2.0", "id": 8, "method": "agents.options", "params": {"agentId": "codex", "cwd": "/home/dev/app"}}
```

<!-- fixture: agents.options.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 8,
  "result": {
    "options": [
      {
        "id": "mode",
        "label": "Mode",
        "category": "mode",
        "type": "select",
        "value": "agent",
        "choices": [
          {
            "value": "read-only",
            "label": "Read-only",
            "description": "Requires approval to edit files and access the internet.",
            "access": "ask"
          },
          {
            "value": "workspace-write",
            "label": "Workspace access",
            "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
            "access": "ask"
          },
          {
            "value": "agent",
            "label": "Auto review",
            "description": "Only ask for actions detected as potentially unsafe",
            "access": "auto"
          },
          {
            "value": "agent-full-access",
            "label": "Full access",
            "description": "Unrestricted access to the internet and any file on your computer",
            "access": "full"
          }
        ]
      },
      {
        "id": "model",
        "label": "Model",
        "category": "model",
        "type": "select",
        "value": "model-a",
        "choices": [
          {"value": "model-a", "label": "Model A", "description": "Default model."},
          {
            "value": "model-b",
            "label": "Model B",
            "description": "Smaller and faster."
          }
        ]
      },
      {
        "id": "reasoning_effort",
        "label": "Reasoning effort",
        "category": "effort",
        "type": "select",
        "value": "medium",
        "choices": [
          {
            "value": "low",
            "label": "Low",
            "description": "Fast responses with lighter reasoning"
          },
          {
            "value": "medium",
            "label": "Medium",
            "description": "Balances speed and reasoning depth for everyday tasks"
          },
          {
            "value": "high",
            "label": "High",
            "description": "Greater reasoning depth for complex problems"
          }
        ]
      },
      {
        "id": "fast-mode",
        "label": "Speed",
        "category": "other",
        "type": "select",
        "value": "off",
        "choices": [
          {
            "value": "off",
            "label": "Standard",
            "description": "Default speed, normal usage"
          },
          {
            "value": "fast",
            "label": "Fast",
            "description": "1.5x speed, increased usage"
          }
        ]
      },
      {
        "id": "collaboration_mode",
        "label": "Collaboration mode",
        "category": "other",
        "type": "select",
        "value": "default",
        "choices": [
          {"value": "default", "label": "Default"},
          {
            "value": "plan",
            "label": "Plan",
            "description": "Plan before making changes",
            "access": "plan"
          }
        ]
      }
    ],
    "commands": [
      {"name": "compact", "description": "Summarise the conversation to free context."},
      {"name": "review", "description": "Review uncommitted changes."},
      {"name": "plan", "description": "Switch to plan mode.", "hint": "what to plan"}
    ],
    "start": {"mode": "agent", "source": "agent"}
  }
}
```

An agent that cannot say before a session exists, on a bridge that has had no session with it:

<!-- fixture: agents.options.unknown.request -->
```json
{"jsonrpc": "2.0", "id": 61, "method": "agents.options", "params": {"agentId": "opencode", "cwd": "/home/dev/app"}}
```

<!-- fixture: agents.options.unknown.response -->
```json
{"jsonrpc": "2.0", "id": 61, "result": {"options": [], "commands": [], "start": {"mode": null, "source": "unknown"}}}
```

#### `agents.trustFolder`

Records that the person trusts a folder's own agent settings. Some agents load settings from the folder they work in, and such settings can start programs on the computer (for Codex: `.codex/config.toml`; for OpenCode: `opencode.json`, `.opencode`). The bridge hands such a folder to the agent only after a decision: one recorded here, one made on the computer (`clawdex trust`), the agent's own record, or, for an agent that keeps no record, a session that the person made in that project with the agent's own program. Until then every call that would hand the folder over (`agents.options`, `session.create`, `session.open`, `session.send`, `session.setOption`, `session.fork`) fails with `folder_untrusted`, whose `data` names the agent, the project root and the files that were found. A session that passed once can be refused later: the check is made again whenever the bridge hands the folder to the agent, and settings can appear in a folder at any time. The client shows them, asks, calls this method and repeats its call.

Params: `agentId` (required), `cwd` (required: the folder of the refused call). Result: `agentId`, `root` (the project root the decision is recorded for: the nearest parent with `.git`, else `cwd`), `trustedAt`. The decision is for one agent and one project root, is kept across restarts and does not expire. Errors: `not_found`, `cwd_invalid`, `path_outside_root`.

<!-- fixture: agents.trustFolder.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 62,
  "method": "agents.trustFolder",
  "params": {"agentId": "codex", "cwd": "/home/dev/app/packages/api"}
}
```

<!-- fixture: agents.trustFolder.response -->
```json
{"jsonrpc": "2.0", "id": 62, "result": {"agentId": "codex", "root": "/home/dev/app", "trustedAt": 1798218450000}}
```

#### `agents.signIn`

Starts a sign-in that can be finished from the phone. Only methods with `fromPhone: true` are accepted. The result carries a request of kind `signIn` with a link and, for device-code logins, a code. The request stays open until the agent reports that the person signed in (`request.changed` with state `answered`, then `agents.changed`), or until it is cancelled with `request.resolve`.

Params: `agentId` (required), `methodId` (required). Result: `request`, `agent`. Errors: `not_found`, `not_supported` (the method must be run on the computer; `data.action.command` says what to run), `agent_not_installed`, `agent_adapter_missing`, `agent_crashed`, `agent_unresponsive`.

<!-- fixture: agents.signIn.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 9,
  "method": "agents.signIn",
  "params": {"agentId": "codex", "methodId": "chat-gpt-device-code"}
}
```

<!-- fixture: agents.signIn.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 9,
  "result": {
    "request": {
      "id": "r_01KDA7SJ8K1N4R7U0X3A6C9F2H",
      "sessionId": null,
      "agentId": "codex",
      "turnId": null,
      "aboutItemId": null,
      "kind": "signIn",
      "state": "open",
      "title": "Sign in to ChatGPT",
      "detail": {},
      "url": "https://auth.example.com/codex/device",
      "code": "ABCD-12345",
      "message": "Sign in to ChatGPT and enter this code: ABCD-12345",
      "createdAt": 1798218361000,
      "resolvedAt": null,
      "resolution": null
    },
    "agent": {
      "id": "codex",
      "name": "Codex",
      "iconKey": "codex",
      "state": "signedOut",
      "problem": {
        "code": "agent_signed_out",
        "message": "Codex is signed out on this computer.",
        "action": {"kind": "signIn", "label": "Sign in"}
      },
      "version": "0.180.0",
      "adapterVersion": "2.18.0",
      "experimental": false,
      "auth": {
        "state": "signedOut",
        "account": null,
        "methods": [
          {
            "id": "chat-gpt-device-code",
            "kind": "deviceCode",
            "label": "Sign in with ChatGPT",
            "fromPhone": true
          },
          {
            "id": "api-key",
            "kind": "apiKey",
            "label": "Use an API key",
            "fromPhone": false,
            "command": "codex login --with-api-key"
          }
        ]
      },
      "can": {
        "list": true,
        "follow": true,
        "steer": true,
        "fork": true,
        "delete": true,
        "rename": true,
        "images": true,
        "questions": true,
        "signOut": true
      },
      "defaults": {"mode": null},
      "listedAt": 1798180202410,
      "quota": null
    }
  }
}
```

#### `agents.signOut`

Params: `agentId`. Result: `agent`. Errors: `not_found`, `not_supported` (see `Agent.can.signOut`).

<!-- fixture: agents.signOut.request -->
```json
{"jsonrpc": "2.0", "id": 10, "method": "agents.signOut", "params": {"agentId": "codex"}}
```

<!-- fixture: agents.signOut.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 10,
  "result": {
    "agent": {
      "id": "codex",
      "name": "Codex",
      "iconKey": "codex",
      "state": "signedOut",
      "problem": {
        "code": "agent_signed_out",
        "message": "Codex is signed out on this computer.",
        "action": {"kind": "signIn", "label": "Sign in"}
      },
      "version": "0.180.0",
      "adapterVersion": "2.18.0",
      "experimental": false,
      "auth": {
        "state": "signedOut",
        "account": null,
        "methods": [
          {
            "id": "chat-gpt-device-code",
            "kind": "deviceCode",
            "label": "Sign in with ChatGPT",
            "fromPhone": true
          },
          {
            "id": "api-key",
            "kind": "apiKey",
            "label": "Use an API key",
            "fromPhone": false,
            "command": "codex login --with-api-key"
          }
        ]
      },
      "can": {
        "list": true,
        "follow": true,
        "steer": true,
        "fork": true,
        "delete": true,
        "rename": true,
        "images": true,
        "questions": true,
        "signOut": true
      },
      "defaults": {"mode": null},
      "listedAt": 1798180202410,
      "quota": null
    }
  }
}
```

#### `agents.set`

Stores a per-agent default on the bridge, so every device agrees. Params: `agentId` (required), `defaults.mode` (string or `null`): the approval mode new sessions get when `session.create` names none; `null` restores the agent's own default. A call without the key `defaults.mode` changes nothing: this is the one place where a missing key and `null` differ. Result: `agent`. Errors: `not_found`.

<!-- fixture: agents.set.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 11,
  "method": "agents.set",
  "params": {"agentId": "codex", "defaults": {"mode": "read-only"}}
}
```

<!-- fixture: agents.set.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 11,
  "result": {
    "agent": {
      "id": "codex",
      "name": "Codex",
      "iconKey": "codex",
      "state": "ready",
      "problem": null,
      "version": "0.180.0",
      "adapterVersion": "2.18.0",
      "experimental": false,
      "auth": {
        "state": "signedIn",
        "account": "ChatGPT",
        "methods": [
          {
            "id": "chat-gpt-device-code",
            "kind": "deviceCode",
            "label": "Sign in with ChatGPT",
            "fromPhone": true
          },
          {
            "id": "api-key",
            "kind": "apiKey",
            "label": "Use an API key",
            "fromPhone": false,
            "command": "codex login --with-api-key"
          }
        ]
      },
      "can": {
        "list": true,
        "follow": true,
        "steer": true,
        "fork": true,
        "delete": true,
        "rename": true,
        "images": true,
        "questions": true,
        "signOut": true
      },
      "defaults": {"mode": "read-only"},
      "listedAt": 1798180202410,
      "quota": [
        {
          "id": "primary",
          "label": "5h limit",
          "usedPercent": 42,
          "window": "PT5H",
          "resetsAt": 1798225200000
        },
        {
          "id": "secondary",
          "label": "Weekly limit",
          "usedPercent": 7,
          "window": "P7D",
          "resetsAt": 1798585200000
        }
      ]
    }
  }
}
```

#### `agents.restart`

Stops the agent's process and starts it again. Running turns of that agent end as `interrupted` with `stopped`, in every session, so a client asks first. It is also the only way to end work that the agent itself cannot stop (`session.stop` answered `stopped: false`). Params: `agentId`. Result: `agent`. Errors: `not_found`, `agent_not_installed`.

<!-- fixture: agents.restart.request -->
```json
{"jsonrpc": "2.0", "id": 12, "method": "agents.restart", "params": {"agentId": "codex"}}
```

<!-- fixture: agents.restart.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 12,
  "result": {
    "agent": {
      "id": "codex",
      "name": "Codex",
      "iconKey": "codex",
      "state": "starting",
      "problem": null,
      "version": "0.180.0",
      "adapterVersion": "2.18.0",
      "experimental": false,
      "auth": {
        "state": "signedIn",
        "account": "ChatGPT",
        "methods": [
          {
            "id": "chat-gpt-device-code",
            "kind": "deviceCode",
            "label": "Sign in with ChatGPT",
            "fromPhone": true
          },
          {
            "id": "api-key",
            "kind": "apiKey",
            "label": "Use an API key",
            "fromPhone": false,
            "command": "codex login --with-api-key"
          }
        ]
      },
      "can": {
        "list": true,
        "follow": true,
        "steer": true,
        "fork": true,
        "delete": true,
        "rename": true,
        "images": true,
        "questions": true,
        "signOut": true
      },
      "defaults": {"mode": null},
      "listedAt": 1798180202410,
      "quota": null
    }
  }
}
```

### 8.3 Sessions

#### `sessions.list`

A page of the session list, sorted by `updatedAt`, newest first; rows with the same time are sorted by `id`. Answered from the bridge's index; it never waits for an agent. The index holds the sessions of the agents whose list this bridge instance has read (`Agent.listedAt`).

| Param | Type | Req | Meaning |
|---|---|---|---|
| `cursor` | string | no | From a previous page or from `hello`. |
| `limit` | integer | no | Default 50, at most 100. |
| `query` | string | no | Case-insensitive match on title, folder and preview. |
| `agentId` | string | no | Only this agent. |
| `cwd` | string | no | Only this folder. |
| `archived` | bool | no | Default false. True returns only archived sessions. |
| `refresh` | bool | no | Ask the agents for their lists now. Changes arrive as `sessions.changed`. |

Result: `rev`, `sessions`, `nextCursor` (`null` at the end). A cursor belongs to the bridge instance that made it. A cursor of another instance, or one the bridge cannot place any more, answers `cursor_expired`: start again without a cursor. Errors: `cursor_expired`.

<!-- fixture: sessions.list.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 13,
  "method": "sessions.list",
  "params": {"cursor": null, "limit": 2, "query": null, "agentId": null, "cwd": null, "archived": false}
}
```

<!-- fixture: sessions.list.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 13,
  "result": {
    "rev": 1846,
    "sessions": [
      {
        "id": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
        "agentId": "opencode",
        "title": "Add retry to uploader",
        "cwd": "/home/dev/app",
        "createdAt": 1798216802000,
        "updatedAt": 1798217920511,
        "phase": "needsApproval",
        "phaseAt": 1798217920511,
        "activeTurnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
        "activeTurnStartedAt": 1798217882040,
        "lastTurn": null,
        "open": {"approvals": 1, "questions": 0},
        "queued": 0,
        "preview": "I will run the tests first.",
        "unread": true,
        "seenAt": null,
        "archived": false,
        "origin": "bridge",
        "lock": "none",
        "elsewhereAt": null,
        "listRev": 1846
      },
      {
        "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
        "agentId": "codex",
        "title": "Fix flaky upload test",
        "cwd": "/home/dev/app",
        "createdAt": 1798189331000,
        "updatedAt": 1798190172870,
        "phase": "idle",
        "phaseAt": 1798190172870,
        "activeTurnId": null,
        "activeTurnStartedAt": null,
        "lastTurn": {
          "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "state": "completed",
          "endReason": "end_turn",
          "endedAt": 1798190172870
        },
        "open": {"approvals": 0, "questions": 0},
        "queued": 0,
        "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "unread": true,
        "seenAt": 1798190040000,
        "archived": false,
        "origin": "bridge",
        "lock": "none",
        "elsewhereAt": null,
        "listRev": 1844
      }
    ],
    "nextCursor": "lc_7QmX2a"
  }
}
```

#### `session.create`

Creates a session and, if `message` is given, sends its first message in the same call.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `createId` | string | yes | A UUID made by the client. A repeat with the same id returns the same session and starts nothing new, for 24 h and across a bridge restart. |
| `agentId` | string | yes | |
| `cwd` | string | yes | Absolute folder. Must exist. |
| `options` | object | no | Option id to value, applied at creation. When `mode` is absent the bridge uses `Agent.defaults.mode`, and when that is `null` the agent's own default. A client that showed a mode sends it (`agents.options`, `start`). |
| `message.messageId` | string | with `message` | As in `session.send`. |
| `message.content` | array | with `message` | Content blocks. |

| Result | Type | Meaning |
|---|---|---|
| `session` | Session | The detail, with the options the session really has. |
| `rev` | integer | The session counter this answer matches. |
| `turns`, `items` | arrays | The whole timeline at `rev`: empty without `message`, else the new turn and its `user` item. |
| `requests` | array of Request | Always empty for a new session. |
| `before` | string, opt | Always `null`. |
| `send` | object, opt | The result of `session.send`, present when `message` was given. |
| `duplicate` | bool | True when this `createId` was seen before. |

The result has the shape of a `session.open` snapshot, without `mode`, plus `send` and `duplicate`. The socket is subscribed to the new session, and the response is a cut (section 5, rule 5): no `session.event` of the new session is written to this socket before the response, and the first one after it has `prev == rev`. A repeat with the same `createId`, on this or another socket, returns the session as it is now, subscribes that socket too and starts nothing. A repeat that arrives while the first call still runs joins it: it starts nothing and gets the same answer, with `duplicate: true`. The session comes to be although the first caller is gone.

The call answers when the agent has created the session, normally within two seconds; an agent that has to start first can take up to 90 s (section 15).

Errors: `folder_untrusted`, `agent_not_installed`, `agent_unsupported_version`, `agent_adapter_missing`, `agent_disabled`, `agent_signed_out`, `agent_crashed`, `agent_unresponsive`, `agent_error`, `option_rejected` (the agent did not apply a requested option; nothing was created), `cwd_invalid`, `path_outside_root`, `upload_not_found`, `too_large`.

<!-- fixture: session.create.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 14,
  "method": "session.create",
  "params": {
    "createId": "5b0e7c11-2a4f-4d0b-b1a9-51b5a9b0c7de",
    "agentId": "codex",
    "cwd": "/home/dev/app",
    "options": {"mode": "read-only"},
    "message": {
      "messageId": "9b2e4d70-5a1c-4f3e-8d6b-7c8a9b0c1d2e",
      "content": [{"type": "text", "text": "Find out why the upload test is flaky and fix it."}]
    }
  }
}
```

<!-- fixture: session.create.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 14,
  "result": {
    "session": {
      "id": "codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d",
      "agentId": "codex",
      "title": "",
      "cwd": "/home/dev/app",
      "createdAt": 1798218480120,
      "updatedAt": 1798218480120,
      "phase": "working",
      "phaseAt": 1798218480120,
      "activeTurnId": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4",
      "activeTurnStartedAt": 1798218480120,
      "lastTurn": null,
      "open": {"approvals": 0, "questions": 0},
      "queued": 0,
      "preview": "",
      "unread": false,
      "seenAt": 1798218480120,
      "archived": false,
      "origin": "bridge",
      "lock": "here",
      "elsewhereAt": null,
      "listRev": 1850,
      "options": [
        {
          "id": "mode",
          "label": "Mode",
          "category": "mode",
          "type": "select",
          "value": "read-only",
          "choices": [
            {
              "value": "read-only",
              "label": "Read-only",
              "description": "Requires approval to edit files and access the internet.",
              "access": "ask"
            },
            {
              "value": "workspace-write",
              "label": "Workspace access",
              "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
              "access": "ask"
            },
            {
              "value": "agent",
              "label": "Auto review",
              "description": "Only ask for actions detected as potentially unsafe",
              "access": "auto"
            },
            {
              "value": "agent-full-access",
              "label": "Full access",
              "description": "Unrestricted access to the internet and any file on your computer",
              "access": "full"
            }
          ]
        },
        {
          "id": "model",
          "label": "Model",
          "category": "model",
          "type": "select",
          "value": "model-a",
          "choices": [
            {
              "value": "model-a",
              "label": "Model A",
              "description": "Default model."
            },
            {
              "value": "model-b",
              "label": "Model B",
              "description": "Smaller and faster."
            }
          ]
        },
        {
          "id": "reasoning_effort",
          "label": "Reasoning effort",
          "category": "effort",
          "type": "select",
          "value": "medium",
          "choices": [
            {
              "value": "low",
              "label": "Low",
              "description": "Fast responses with lighter reasoning"
            },
            {
              "value": "medium",
              "label": "Medium",
              "description": "Balances speed and reasoning depth for everyday tasks"
            },
            {
              "value": "high",
              "label": "High",
              "description": "Greater reasoning depth for complex problems"
            }
          ]
        },
        {
          "id": "fast-mode",
          "label": "Speed",
          "category": "other",
          "type": "select",
          "value": "off",
          "choices": [
            {
              "value": "off",
              "label": "Standard",
              "description": "Default speed, normal usage"
            },
            {
              "value": "fast",
              "label": "Fast",
              "description": "1.5x speed, increased usage"
            }
          ]
        },
        {
          "id": "collaboration_mode",
          "label": "Collaboration mode",
          "category": "other",
          "type": "select",
          "value": "default",
          "choices": [
            {"value": "default", "label": "Default"},
            {
              "value": "plan",
              "label": "Plan",
              "description": "Plan before making changes",
              "access": "plan"
            }
          ]
        }
      ],
      "commands": [
        {
          "name": "compact",
          "description": "Summarise the conversation to free context."
        },
        {"name": "review", "description": "Review uncommitted changes."},
        {
          "name": "plan",
          "description": "Switch to plan mode.",
          "hint": "what to plan"
        }
      ],
      "queue": {"held": null, "items": []},
      "can": {
        "send": true,
        "steer": true,
        "stop": true,
        "queue": true,
        "fork": true,
        "rename": true,
        "delete": true,
        "images": true,
        "release": true,
        "setOptions": true
      },
      "usage": null,
      "history": {"state": "ready"}
    },
    "rev": 2,
    "turns": [
      {
        "id": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4",
        "origin": "user",
        "state": "starting",
        "startedAt": 1798218480120,
        "endedAt": null,
        "endReason": null,
        "error": null,
        "messageId": "9b2e4d70-5a1c-4f3e-8d6b-7c8a9b0c1d2e",
        "finalItemId": null,
        "files": [],
        "steps": 0,
        "rev": 2
      }
    ],
    "items": [
      {
        "id": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4:user",
        "seq": 1,
        "turnId": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4",
        "kind": "user",
        "status": "done",
        "createdAt": 1798218480120,
        "title": "You",
        "text": "Find out why the upload test is flaky and fix it.",
        "textBytes": 49,
        "truncated": false,
        "rev": 2,
        "user": {
          "messageId": "9b2e4d70-5a1c-4f3e-8d6b-7c8a9b0c1d2e",
          "intent": "turn",
          "origin": "client",
          "content": [
            {
              "type": "text",
              "text": "Find out why the upload test is flaky and fix it."
            }
          ]
        }
      }
    ],
    "requests": [],
    "before": null,
    "send": {
      "disposition": "started",
      "turnId": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4",
      "itemId": "t_01KDA7V7M0Q3T6W9Y2B5D8F1H4:user",
      "queueItemId": null,
      "duplicate": false
    },
    "duplicate": false
  }
}
```

#### `session.open`

Returns the session's state and subscribes this socket to its events. Opening never takes the agent's writer lock, so a session that is open in a terminal can be read.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `sessionId` | string | yes | |
| `have.rev` | integer | no | The session counter the client holds. Send it only when the stored `instanceId` equals the current one. |
| `have.firstItemId` | string | no | The oldest item the client holds, when it let go of older ones and has no cursor for them. |
| `limit` | integer | no | Items in a snapshot. Default 60, at most `limits.pageItems`. |

| Result | Type | Meaning |
|---|---|---|
| `mode` | string | `snapshot`: replace the client's copy of this session with the result, unless `history.state` is not `ready` (section 10, step 8). `delta`: upsert the returned turns and items by id; everything else the client holds is still valid. |
| `rev` | integer | The session counter this answer matches. |
| `session` | Session | Complete, with one exception: for a client that accepts `patch`, a delta leaves out `options`, `commands` or both when they did not change after `have.rev`. The client keeps the ones it holds. |
| `turns` | array of Turn | Snapshot: the turns of the returned items. Delta: turns changed after `have.rev`. |
| `items` | array of Item | Snapshot: the newest items, in timeline order (rising `seq`), with no hole between them. Delta: items changed after `have.rev`, in timeline order; some can be older than everything the client holds (section 10, step 11). |
| `requests` | array of Request | The open requests of this session, complete, oldest first. A request can be older than the items of a snapshot; it is shown as a card all the same. |
| `before` | string, opt | Snapshot: cursor for older items, `null` when there are none. In a delta it is `null`, and the client keeps the cursor it holds. Only when `have.firstItemId` was sent and that item is known, it is the cursor for what is older than that item, or `null` when nothing is. |

The bridge answers with `delta` when `have.rev` is still valid for this session and the changed objects fit one frame (at most 200 objects and `frameBytes`); otherwise with `snapshot`. A snapshot never exceeds `frameBytes`: the bridge returns fewer items than `limit` when needed.

A client that sent `have.firstItemId` and gets a delta with `before: null` cannot tell "nothing older" from "the bridge does not know the item" (or does not know the field). If it did let go of older items, it opens the session again without `have`.

When the bridge has not read this session's history yet, the call waits for the agent: normally well under a second, at most 5 s. If the read is still running then, the result is a snapshot with `history.state` `loading` and the items the bridge holds, often none; when the read ends the bridge sends a `reset` event and the client opens the session again. If the agent cannot be asked, the result is a snapshot with `history.state` `unavailable`, `history.message` and the items the bridge holds; that is not an error. In both cases a client keeps showing its cached copy (section 10, step 8).

Errors: `not_found`, `folder_untrusted` (only for an agent that has to load a session to read it, such as OpenCode: loading hands it the folder. Codex reads the history without the folder, so its sessions can be read before anybody trusts it).

A session row of an agent whose list has not been read yet does not exist on the bridge: `not_found` for it is not final (section 10, step 7).

<!-- fixture: session.open.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 15,
  "method": "session.open",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "limit": 5}
}
```

<!-- fixture: session.open.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 15,
  "result": {
    "mode": "snapshot",
    "rev": 2231,
    "session": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "title": "Fix flaky upload test",
      "cwd": "/home/dev/app",
      "createdAt": 1798189331000,
      "updatedAt": 1798190172870,
      "phase": "idle",
      "phaseAt": 1798190172870,
      "activeTurnId": null,
      "activeTurnStartedAt": null,
      "lastTurn": {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "state": "completed",
        "endReason": "end_turn",
        "endedAt": 1798190172870
      },
      "open": {"approvals": 0, "questions": 0},
      "queued": 0,
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "unread": true,
      "seenAt": 1798190040000,
      "archived": false,
      "origin": "bridge",
      "lock": "none",
      "elsewhereAt": null,
      "listRev": 1844,
      "options": [
        {
          "id": "mode",
          "label": "Mode",
          "category": "mode",
          "type": "select",
          "value": "agent",
          "choices": [
            {
              "value": "read-only",
              "label": "Read-only",
              "description": "Requires approval to edit files and access the internet.",
              "access": "ask"
            },
            {
              "value": "workspace-write",
              "label": "Workspace access",
              "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
              "access": "ask"
            },
            {
              "value": "agent",
              "label": "Auto review",
              "description": "Only ask for actions detected as potentially unsafe",
              "access": "auto"
            },
            {
              "value": "agent-full-access",
              "label": "Full access",
              "description": "Unrestricted access to the internet and any file on your computer",
              "access": "full"
            }
          ]
        },
        {
          "id": "model",
          "label": "Model",
          "category": "model",
          "type": "select",
          "value": "model-a",
          "choices": [
            {
              "value": "model-a",
              "label": "Model A",
              "description": "Default model."
            },
            {
              "value": "model-b",
              "label": "Model B",
              "description": "Smaller and faster."
            }
          ]
        },
        {
          "id": "reasoning_effort",
          "label": "Reasoning effort",
          "category": "effort",
          "type": "select",
          "value": "medium",
          "choices": [
            {
              "value": "low",
              "label": "Low",
              "description": "Fast responses with lighter reasoning"
            },
            {
              "value": "medium",
              "label": "Medium",
              "description": "Balances speed and reasoning depth for everyday tasks"
            },
            {
              "value": "high",
              "label": "High",
              "description": "Greater reasoning depth for complex problems"
            }
          ]
        },
        {
          "id": "fast-mode",
          "label": "Speed",
          "category": "other",
          "type": "select",
          "value": "off",
          "choices": [
            {
              "value": "off",
              "label": "Standard",
              "description": "Default speed, normal usage"
            },
            {
              "value": "fast",
              "label": "Fast",
              "description": "1.5x speed, increased usage"
            }
          ]
        },
        {
          "id": "collaboration_mode",
          "label": "Collaboration mode",
          "category": "other",
          "type": "select",
          "value": "default",
          "choices": [
            {"value": "default", "label": "Default"},
            {
              "value": "plan",
              "label": "Plan",
              "description": "Plan before making changes",
              "access": "plan"
            }
          ]
        }
      ],
      "commands": [
        {
          "name": "compact",
          "description": "Summarise the conversation to free context."
        },
        {"name": "review", "description": "Review uncommitted changes."},
        {
          "name": "plan",
          "description": "Switch to plan mode.",
          "hint": "what to plan"
        }
      ],
      "queue": {"held": null, "items": []},
      "can": {
        "send": true,
        "steer": false,
        "stop": false,
        "queue": true,
        "fork": true,
        "rename": true,
        "delete": true,
        "images": true,
        "release": false,
        "setOptions": true
      },
      "usage": {"used": 58210, "size": 200000},
      "history": {"state": "ready"}
    },
    "turns": [
      {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "origin": "user",
        "state": "completed",
        "startedAt": 1798190020002,
        "endedAt": 1798190172870,
        "endReason": "end_turn",
        "error": null,
        "messageId": "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33",
        "finalItemId": "msg_0b7d1e",
        "files": [{"path": "src/upload.ts", "change": "modify", "added": 6, "removed": 2}],
        "steps": 2,
        "rev": 2231
      }
    ],
    "items": [
      {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3:user",
        "seq": 3,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "user",
        "status": "done",
        "createdAt": 1798190020002,
        "title": "You",
        "text": "Find out why the upload test is flaky and fix it.",
        "textBytes": 49,
        "truncated": false,
        "rev": 2190,
        "user": {
          "messageId": "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33",
          "intent": "turn",
          "origin": "client",
          "content": [
            {
              "type": "text",
              "text": "Find out why the upload test is flaky and fix it."
            }
          ]
        }
      },
      {
        "id": "rs_41c07a",
        "seq": 4,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "thought",
        "status": "done",
        "createdAt": 1798190021310,
        "title": "Thinking",
        "text": "The timer is module-level, so two tests share it.",
        "textBytes": 49,
        "truncated": false,
        "rev": 2192
      },
      {
        "id": "exec-41c0e2aa",
        "seq": 5,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "tool",
        "status": "done",
        "createdAt": 1798190046410,
        "title": "npm test -- upload",
        "text": "",
        "textBytes": 0,
        "truncated": false,
        "rev": 2215,
        "tool": {
          "kind": "execute",
          "name": "exec_command",
          "command": "npm test -- upload",
          "cwd": "/home/dev/app",
          "exitCode": 0,
          "background": false,
          "startedAt": 1798190046410,
          "endedAt": 1798190059095,
          "locations": [],
          "output": {
            "bytes": 44,
            "tail": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
            "truncated": false
          }
        }
      },
      {
        "id": "patch-7e19b4c0",
        "seq": 6,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "tool",
        "status": "done",
        "createdAt": 1798190102077,
        "title": "Edit src/upload.ts",
        "text": "",
        "textBytes": 0,
        "truncated": false,
        "rev": 2222,
        "tool": {
          "kind": "edit",
          "name": "apply_patch",
          "startedAt": 1798190102077,
          "endedAt": 1798190102140,
          "locations": [{"path": "/home/dev/app/src/upload.ts"}],
          "files": [
            {
              "path": "src/upload.ts",
              "change": "modify",
              "added": 6,
              "removed": 2
            }
          ]
        }
      },
      {
        "id": "msg_0b7d1e",
        "seq": 7,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "assistant",
        "status": "done",
        "createdAt": 1798190170114,
        "title": "Codex",
        "text": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "textBytes": 90,
        "truncated": false,
        "rev": 2230
      }
    ],
    "requests": [],
    "before": "c_3"
  }
}
```

With a known `rev`:

<!-- fixture: session.open.delta.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 16,
  "method": "session.open",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "have": {"rev": 2207}, "limit": 60}
}
```

<!-- fixture: session.open.delta.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 16,
  "result": {
    "mode": "delta",
    "rev": 2231,
    "session": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "title": "Fix flaky upload test",
      "cwd": "/home/dev/app",
      "createdAt": 1798189331000,
      "updatedAt": 1798190172870,
      "phase": "idle",
      "phaseAt": 1798190172870,
      "activeTurnId": null,
      "activeTurnStartedAt": null,
      "lastTurn": {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "state": "completed",
        "endReason": "end_turn",
        "endedAt": 1798190172870
      },
      "open": {"approvals": 0, "questions": 0},
      "queued": 0,
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "unread": true,
      "seenAt": 1798190040000,
      "archived": false,
      "origin": "bridge",
      "lock": "none",
      "elsewhereAt": null,
      "listRev": 1844,
      "options": [
        {
          "id": "mode",
          "label": "Mode",
          "category": "mode",
          "type": "select",
          "value": "agent",
          "choices": [
            {
              "value": "read-only",
              "label": "Read-only",
              "description": "Requires approval to edit files and access the internet.",
              "access": "ask"
            },
            {
              "value": "workspace-write",
              "label": "Workspace access",
              "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
              "access": "ask"
            },
            {
              "value": "agent",
              "label": "Auto review",
              "description": "Only ask for actions detected as potentially unsafe",
              "access": "auto"
            },
            {
              "value": "agent-full-access",
              "label": "Full access",
              "description": "Unrestricted access to the internet and any file on your computer",
              "access": "full"
            }
          ]
        },
        {
          "id": "model",
          "label": "Model",
          "category": "model",
          "type": "select",
          "value": "model-a",
          "choices": [
            {
              "value": "model-a",
              "label": "Model A",
              "description": "Default model."
            },
            {
              "value": "model-b",
              "label": "Model B",
              "description": "Smaller and faster."
            }
          ]
        },
        {
          "id": "reasoning_effort",
          "label": "Reasoning effort",
          "category": "effort",
          "type": "select",
          "value": "medium",
          "choices": [
            {
              "value": "low",
              "label": "Low",
              "description": "Fast responses with lighter reasoning"
            },
            {
              "value": "medium",
              "label": "Medium",
              "description": "Balances speed and reasoning depth for everyday tasks"
            },
            {
              "value": "high",
              "label": "High",
              "description": "Greater reasoning depth for complex problems"
            }
          ]
        },
        {
          "id": "fast-mode",
          "label": "Speed",
          "category": "other",
          "type": "select",
          "value": "off",
          "choices": [
            {
              "value": "off",
              "label": "Standard",
              "description": "Default speed, normal usage"
            },
            {
              "value": "fast",
              "label": "Fast",
              "description": "1.5x speed, increased usage"
            }
          ]
        },
        {
          "id": "collaboration_mode",
          "label": "Collaboration mode",
          "category": "other",
          "type": "select",
          "value": "default",
          "choices": [
            {"value": "default", "label": "Default"},
            {
              "value": "plan",
              "label": "Plan",
              "description": "Plan before making changes",
              "access": "plan"
            }
          ]
        }
      ],
      "commands": [
        {
          "name": "compact",
          "description": "Summarise the conversation to free context."
        },
        {"name": "review", "description": "Review uncommitted changes."},
        {
          "name": "plan",
          "description": "Switch to plan mode.",
          "hint": "what to plan"
        }
      ],
      "queue": {"held": null, "items": []},
      "can": {
        "send": true,
        "steer": false,
        "stop": false,
        "queue": true,
        "fork": true,
        "rename": true,
        "delete": true,
        "images": true,
        "release": false,
        "setOptions": true
      },
      "usage": {"used": 58210, "size": 200000},
      "history": {"state": "ready"}
    },
    "turns": [
      {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "origin": "user",
        "state": "completed",
        "startedAt": 1798190020002,
        "endedAt": 1798190172870,
        "endReason": "end_turn",
        "error": null,
        "messageId": "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33",
        "finalItemId": "msg_0b7d1e",
        "files": [{"path": "src/upload.ts", "change": "modify", "added": 6, "removed": 2}],
        "steps": 2,
        "rev": 2231
      }
    ],
    "items": [
      {
        "id": "exec-41c0e2aa",
        "seq": 5,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "tool",
        "status": "done",
        "createdAt": 1798190046410,
        "title": "npm test -- upload",
        "text": "",
        "textBytes": 0,
        "truncated": false,
        "rev": 2215,
        "tool": {
          "kind": "execute",
          "name": "exec_command",
          "command": "npm test -- upload",
          "cwd": "/home/dev/app",
          "exitCode": 0,
          "background": false,
          "startedAt": 1798190046410,
          "endedAt": 1798190059095,
          "locations": [],
          "output": {
            "bytes": 44,
            "tail": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
            "truncated": false
          }
        }
      },
      {
        "id": "patch-7e19b4c0",
        "seq": 6,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "tool",
        "status": "done",
        "createdAt": 1798190102077,
        "title": "Edit src/upload.ts",
        "text": "",
        "textBytes": 0,
        "truncated": false,
        "rev": 2222,
        "tool": {
          "kind": "edit",
          "name": "apply_patch",
          "startedAt": 1798190102077,
          "endedAt": 1798190102140,
          "locations": [{"path": "/home/dev/app/src/upload.ts"}],
          "files": [
            {
              "path": "src/upload.ts",
              "change": "modify",
              "added": 6,
              "removed": 2
            }
          ]
        }
      },
      {
        "id": "msg_0b7d1e",
        "seq": 7,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "assistant",
        "status": "done",
        "createdAt": 1798190170114,
        "title": "Codex",
        "text": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "textBytes": 90,
        "truncated": false,
        "rev": 2230
      }
    ],
    "requests": [],
    "before": null
  }
}
```

The same for a client that accepts `patch`, has only the newest items and holds the lists of the detail:

<!-- fixture: session.open.short.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 17,
  "method": "session.open",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "have": {
      "rev": 2207,
      "firstItemId": "msg_0b7d1e"
    },
    "limit": 60
  }
}
```

<!-- fixture: session.open.short.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 17,
  "result": {
    "mode": "delta",
    "rev": 2231,
    "session": {
      "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "title": "Fix flaky upload test",
      "cwd": "/home/dev/app",
      "createdAt": 1798189331000,
      "updatedAt": 1798190172870,
      "phase": "idle",
      "phaseAt": 1798190172870,
      "activeTurnId": null,
      "activeTurnStartedAt": null,
      "lastTurn": {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "state": "completed",
        "endReason": "end_turn",
        "endedAt": 1798190172870
      },
      "open": {
        "approvals": 0,
        "questions": 0
      },
      "queued": 0,
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "unread": true,
      "seenAt": 1798190040000,
      "archived": false,
      "origin": "bridge",
      "lock": "none",
      "elsewhereAt": null,
      "listRev": 1844,
      "queue": {
        "held": null,
        "items": []
      },
      "can": {
        "send": true,
        "steer": false,
        "stop": false,
        "queue": true,
        "fork": true,
        "rename": true,
        "delete": true,
        "images": true,
        "release": false,
        "setOptions": true
      },
      "usage": {
        "used": 58210,
        "size": 200000
      },
      "history": {
        "state": "ready"
      }
    },
    "turns": [
      {
        "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "origin": "user",
        "state": "completed",
        "startedAt": 1798190020002,
        "endedAt": 1798190172870,
        "endReason": "end_turn",
        "error": null,
        "messageId": "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33",
        "finalItemId": "msg_0b7d1e",
        "files": [
          {
            "path": "src/upload.ts",
            "change": "modify",
            "added": 6,
            "removed": 2
          }
        ],
        "steps": 2,
        "rev": 2231
      }
    ],
    "items": [
      {
        "id": "msg_0b7d1e",
        "seq": 7,
        "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
        "kind": "assistant",
        "status": "done",
        "createdAt": 1798190170114,
        "title": "Codex",
        "text": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "textBytes": 90,
        "truncated": false,
        "rev": 2230
      }
    ],
    "requests": [],
    "before": "c_3"
  }
}
```

A session whose agent cannot be asked. The timeline is empty, and the client keeps its cached copy:

<!-- fixture: session.open.unavailable.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 63,
  "method": "session.open",
  "params": {"sessionId": "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40", "limit": 60}
}
```

<!-- fixture: session.open.unavailable.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 63,
  "result": {
    "mode": "snapshot",
    "rev": 1,
    "session": {
      "id": "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40",
      "agentId": "codex",
      "title": "Refactor config loader",
      "cwd": "/home/dev/tools",
      "createdAt": 1798185690000,
      "updatedAt": 1798188249000,
      "phase": "idle",
      "phaseAt": 1798188249000,
      "activeTurnId": null,
      "activeTurnStartedAt": null,
      "lastTurn": null,
      "open": {"approvals": 0, "questions": 0},
      "queued": 0,
      "preview": "Done. The loader now reads one file.",
      "unread": false,
      "seenAt": null,
      "archived": false,
      "origin": "elsewhere",
      "lock": "none",
      "elsewhereAt": null,
      "listRev": 1820,
      "options": [
        {
          "id": "mode",
          "label": "Mode",
          "category": "mode",
          "type": "select",
          "value": "agent",
          "choices": [
            {
              "value": "read-only",
              "label": "Read-only",
              "description": "Requires approval to edit files and access the internet.",
              "access": "ask"
            },
            {
              "value": "workspace-write",
              "label": "Workspace access",
              "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
              "access": "ask"
            },
            {
              "value": "agent",
              "label": "Auto review",
              "description": "Only ask for actions detected as potentially unsafe",
              "access": "auto"
            },
            {
              "value": "agent-full-access",
              "label": "Full access",
              "description": "Unrestricted access to the internet and any file on your computer",
              "access": "full"
            }
          ]
        },
        {
          "id": "model",
          "label": "Model",
          "category": "model",
          "type": "select",
          "value": "model-a",
          "choices": [
            {
              "value": "model-a",
              "label": "Model A",
              "description": "Default model."
            },
            {
              "value": "model-b",
              "label": "Model B",
              "description": "Smaller and faster."
            }
          ]
        },
        {
          "id": "reasoning_effort",
          "label": "Reasoning effort",
          "category": "effort",
          "type": "select",
          "value": "medium",
          "choices": [
            {
              "value": "low",
              "label": "Low",
              "description": "Fast responses with lighter reasoning"
            },
            {
              "value": "medium",
              "label": "Medium",
              "description": "Balances speed and reasoning depth for everyday tasks"
            },
            {
              "value": "high",
              "label": "High",
              "description": "Greater reasoning depth for complex problems"
            }
          ]
        },
        {
          "id": "fast-mode",
          "label": "Speed",
          "category": "other",
          "type": "select",
          "value": "off",
          "choices": [
            {
              "value": "off",
              "label": "Standard",
              "description": "Default speed, normal usage"
            },
            {
              "value": "fast",
              "label": "Fast",
              "description": "1.5x speed, increased usage"
            }
          ]
        },
        {
          "id": "collaboration_mode",
          "label": "Collaboration mode",
          "category": "other",
          "type": "select",
          "value": "default",
          "choices": [
            {"value": "default", "label": "Default"},
            {
              "value": "plan",
              "label": "Plan",
              "description": "Plan before making changes",
              "access": "plan"
            }
          ]
        }
      ],
      "commands": [
        {
          "name": "compact",
          "description": "Summarise the conversation to free context."
        },
        {"name": "review", "description": "Review uncommitted changes."},
        {
          "name": "plan",
          "description": "Switch to plan mode.",
          "hint": "what to plan"
        }
      ],
      "queue": {"held": null, "items": []},
      "can": {
        "send": false,
        "steer": false,
        "stop": false,
        "queue": true,
        "fork": false,
        "rename": true,
        "delete": false,
        "images": true,
        "release": false,
        "setOptions": false
      },
      "usage": null,
      "history": {"state": "unavailable", "message": "Codex is signed out on this computer."}
    },
    "turns": [],
    "items": [],
    "requests": [],
    "before": null
  }
}
```

#### `session.leave`

Ends this socket's subscription. The agent's session is not touched. Params: `sessionId`. Result: empty. Leaving a session that was not open is not an error.

<!-- fixture: session.leave.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 17,
  "method": "session.leave",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"}
}
```

<!-- fixture: session.leave.response -->
```json
{"jsonrpc": "2.0", "id": 17, "result": {}}
```

#### `session.history`

Older items. Params: `sessionId` (required), `before` (required, the cursor from `session.open` or from the previous page), `limit` (opt, default 60, at most `limits.pageItems`). Result: `turns`, `items` (timeline order, directly before the items the cursor came with), `before` (cursor or `null`). The answer is not a cut: an object in it can be older than the copy an event already delivered, so keep the copy with the higher `rev`. A cursor belongs to one bridge instance and one loaded timeline; after a `reset`, or with a cursor of another instance, the answer is `cursor_expired` and the client opens the session again. Errors: `not_found`, `cursor_expired`.

<!-- fixture: session.history.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 18,
  "method": "session.history",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "before": "c_3", "limit": 50}
}
```

<!-- fixture: session.history.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 18,
  "result": {
    "turns": [
      {
        "id": "h_5d0c93ab17e4f2a6",
        "origin": "elsewhere",
        "state": "completed",
        "startedAt": null,
        "endedAt": null,
        "endReason": "unknown",
        "error": null,
        "messageId": null,
        "finalItemId": "msg_02c4aa",
        "files": [],
        "steps": 0,
        "rev": 1
      }
    ],
    "items": [
      {
        "id": "h_5d0c93ab17e4f2a6:user",
        "seq": 1,
        "turnId": "h_5d0c93ab17e4f2a6",
        "kind": "user",
        "status": "done",
        "createdAt": 1798189331000,
        "title": "You",
        "text": "Where is the upload retry configured?",
        "textBytes": 37,
        "truncated": false,
        "rev": 1,
        "user": {
          "messageId": null,
          "intent": "turn",
          "origin": "elsewhere",
          "content": [{"type": "text", "text": "Where is the upload retry configured?"}]
        }
      },
      {
        "id": "msg_02c4aa",
        "seq": 2,
        "turnId": "h_5d0c93ab17e4f2a6",
        "kind": "assistant",
        "status": "done",
        "createdAt": null,
        "title": "Codex",
        "text": "In src/upload.ts, in the function retryUpload.",
        "textBytes": 46,
        "truncated": false,
        "rev": 1
      }
    ],
    "before": null
  }
}
```

#### `session.setOption`

Changes one of the agent's settings for this session. Params: `sessionId`, `optionId`, `value` (string or bool). Result: `optionId`, `value` (the value the agent reports after the change). The full option list follows in a `session` event. Errors: `not_found`, `agent_error` (the agent refused, for example while a turn runs), `session_open_elsewhere`, `folder_untrusted`, `agent_*`.

<!-- fixture: session.setOption.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 21,
  "method": "session.setOption",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "optionId": "mode", "value": "read-only"}
}
```

<!-- fixture: session.setOption.response -->
```json
{"jsonrpc": "2.0", "id": 21, "result": {"optionId": "mode", "value": "read-only"}}
```

#### `session.rename`

Params: `sessionId`, `title`. Result: `title`. When the agent cannot store titles (`Agent.can.rename` false) the bridge keeps the title itself. The call succeeds for every agent, and `Session.can.rename` is always true. Errors: `not_found`.

<!-- fixture: session.rename.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 22,
  "method": "session.rename",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "title": "Upload test fix"}
}
```

<!-- fixture: session.rename.response -->
```json
{"jsonrpc": "2.0", "id": 22, "result": {"title": "Upload test fix"}}
```

#### `session.archive`

Archiving is a mark kept by the bridge. It hides the session from the default list on every device. Params: `sessionId`, `archived` (bool). Result: `archived`. Errors: `not_found`.

<!-- fixture: session.archive.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 23,
  "method": "session.archive",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "archived": true}
}
```

<!-- fixture: session.archive.response -->
```json
{"jsonrpc": "2.0", "id": 23, "result": {"archived": true}}
```

#### `session.delete`

Deletes the session in the agent's own store. This cannot be undone. Params: `sessionId`. Result: empty. Errors: `not_found`, `not_supported` (`Agent.can.delete` is false: archive instead), `session_open_elsewhere`.

<!-- fixture: session.delete.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 24,
  "method": "session.delete",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"}
}
```

<!-- fixture: session.delete.response -->
```json
{"jsonrpc": "2.0", "id": 24, "result": {}}
```

#### `session.fork`

Creates a new session with the same history. Use it when a session is held by another program. Params: `sessionId`, `createId` (as in `session.create`; a repeat that arrives while the first call runs joins it). Result: `session`, `duplicate`. The socket is not subscribed to the new session: call `session.open`. The original is not attached for it, so the call also works while another program holds the original. Errors: `not_found`, `not_supported`, `folder_untrusted`, `agent_*`.

<!-- fixture: session.fork.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 25,
  "method": "session.fork",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "createId": "c2f1a0b9-8d7e-4c6b-a5f4-3e2d1c0b9a8f"
  }
}
```

<!-- fixture: session.fork.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 25,
  "result": {
    "session": {
      "id": "codex:0199a3c4-1f5b-7e02-a7d9-0c1b2a3d4e5f",
      "agentId": "codex",
      "title": "Fix flaky upload test (fork)",
      "cwd": "/home/dev/app",
      "createdAt": 1798218570000,
      "updatedAt": 1798218570000,
      "phase": "idle",
      "phaseAt": 1798218570000,
      "activeTurnId": null,
      "activeTurnStartedAt": null,
      "lastTurn": null,
      "open": {"approvals": 0, "questions": 0},
      "queued": 0,
      "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
      "unread": false,
      "seenAt": 1798218570000,
      "archived": false,
      "origin": "bridge",
      "lock": "none",
      "elsewhereAt": null,
      "listRev": 1851,
      "options": [
        {
          "id": "mode",
          "label": "Mode",
          "category": "mode",
          "type": "select",
          "value": "agent",
          "choices": [
            {
              "value": "read-only",
              "label": "Read-only",
              "description": "Requires approval to edit files and access the internet.",
              "access": "ask"
            },
            {
              "value": "workspace-write",
              "label": "Workspace access",
              "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
              "access": "ask"
            },
            {
              "value": "agent",
              "label": "Auto review",
              "description": "Only ask for actions detected as potentially unsafe",
              "access": "auto"
            },
            {
              "value": "agent-full-access",
              "label": "Full access",
              "description": "Unrestricted access to the internet and any file on your computer",
              "access": "full"
            }
          ]
        },
        {
          "id": "model",
          "label": "Model",
          "category": "model",
          "type": "select",
          "value": "model-a",
          "choices": [
            {
              "value": "model-a",
              "label": "Model A",
              "description": "Default model."
            },
            {
              "value": "model-b",
              "label": "Model B",
              "description": "Smaller and faster."
            }
          ]
        },
        {
          "id": "reasoning_effort",
          "label": "Reasoning effort",
          "category": "effort",
          "type": "select",
          "value": "medium",
          "choices": [
            {
              "value": "low",
              "label": "Low",
              "description": "Fast responses with lighter reasoning"
            },
            {
              "value": "medium",
              "label": "Medium",
              "description": "Balances speed and reasoning depth for everyday tasks"
            },
            {
              "value": "high",
              "label": "High",
              "description": "Greater reasoning depth for complex problems"
            }
          ]
        },
        {
          "id": "fast-mode",
          "label": "Speed",
          "category": "other",
          "type": "select",
          "value": "off",
          "choices": [
            {
              "value": "off",
              "label": "Standard",
              "description": "Default speed, normal usage"
            },
            {
              "value": "fast",
              "label": "Fast",
              "description": "1.5x speed, increased usage"
            }
          ]
        },
        {
          "id": "collaboration_mode",
          "label": "Collaboration mode",
          "category": "other",
          "type": "select",
          "value": "default",
          "choices": [
            {"value": "default", "label": "Default"},
            {
              "value": "plan",
              "label": "Plan",
              "description": "Plan before making changes",
              "access": "plan"
            }
          ]
        }
      ],
      "commands": [
        {
          "name": "compact",
          "description": "Summarise the conversation to free context."
        },
        {"name": "review", "description": "Review uncommitted changes."},
        {
          "name": "plan",
          "description": "Switch to plan mode.",
          "hint": "what to plan"
        }
      ],
      "queue": {"held": null, "items": []},
      "can": {
        "send": true,
        "steer": false,
        "stop": false,
        "queue": true,
        "fork": true,
        "rename": true,
        "delete": true,
        "images": true,
        "release": false,
        "setOptions": true
      },
      "usage": {"used": 58210, "size": 200000},
      "history": {"state": "ready"}
    },
    "duplicate": false
  }
}
```

#### `session.release`

Gives the agent's session back, so that another program on the computer (the agent's terminal UI) can continue it at once. Refused while a turn runs. Params: `sessionId`. Result: `lock`. Errors: `not_found`, `turn_running`, `not_supported` (the agent cannot close a session; `can.release` is false), `agent_error`.

<!-- fixture: session.release.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 26,
  "method": "session.release",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"}
}
```

<!-- fixture: session.release.response -->
```json
{"jsonrpc": "2.0", "id": 26, "result": {"lock": "none"}}
```

#### `session.seen`

Reports that the person looked at the session. Params: `sessionId`, `at` (integer, opt; default now). Leave `at` out: it is on the bridge's clock, and a value above the bridge's now is lowered to it. The bridge keeps the largest value. Result: `seenAt`, `unread`. A `sessions.changed` follows for every device. Section 10, step 15 says when to call it.

<!-- fixture: session.seen.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 27,
  "method": "session.seen",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "at": 1798218150000}
}
```

<!-- fixture: session.seen.response -->
```json
{"jsonrpc": "2.0", "id": 27, "result": {"seenAt": 1798218150000, "unread": false}}
```

### 8.4 Messages and turns

#### `session.send`

Sends a message. The bridge owns the turn and the queue: an agent never sees two prompts at once.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `sessionId` | string | yes | |
| `messageId` | string | yes | A UUID made by the client. A repeat sends nothing and answers `duplicate: true` with what became of the message, for `limits.messageIdTtlMs` (24 h). Across a bridge restart this holds for a message that started a turn or was steered. A message that was only queued is gone with the queue, and a repeat after the restart is a new message (section 10, step 3). |
| `content` | array | yes | Content blocks (section 6.8). At least one. The text may be long, up to what `requestBytes` allows; what the bridge shows of it is cut (6.5, 6.8). |
| `delivery` | string | no | `auto` (default): start a turn when the session is idle, else queue. `queue`: always put it at the end of the queue. `steer`: put it into the running turn if the agent can take it now; otherwise it becomes the first queue item, or starts a turn when none runs any more. |
| `force` | bool | no | Send although the session was active in another client a moment ago (answers the `session_active_elsewhere` error). |

| Result | Type | Meaning |
|---|---|---|
| `disposition` | string | `started` (a turn was started with it), `queued`, `steered` (it joined the running turn). With `duplicate: true` it is the state now, not the first answer: a message that was queued and has started since answers `started`, and one that was taken out of the queue answers `removed`. |
| `turnId` | string | The turn it started, will start, or joined. For `removed`: the id it would have had; no such turn exists. |
| `itemId` | string, opt | The `user` item, when one exists already (`started`, `steered`). |
| `queueItemId` | string, opt | For `queued`. |
| `duplicate` | bool | True when this `messageId` was seen before. |

Rules:

1. The response is sent when the message is recorded, not when the agent answers. Everything after that point is reported through events: a failure of the agent is a turn that ends `failed`.
2. If the session is not attached to the agent, the bridge attaches it first and waits up to 10 s. A refusal that arrives in that time is an error response and nothing is recorded: `session_open_elsewhere`, `session_gone`, `folder_untrusted`, `cwd_invalid` (the folder of the chat is gone and the agent cannot open the chat without it), `agent_signed_out`, and the other `agent_*` codes. Messages that already wait in the queue are then held. The client keeps the message and may repeat the call with the same `messageId`. If attaching takes longer than 10 s, the bridge records the turn in state `starting` and answers `started`; a refusal that arrives later ends that turn as `failed` with the same code in `Turn.error`.
3. A send to a session whose queue is held releases the hold. Queued messages go first, in order.
4. An unknown `delivery` value is treated as `auto`. An unknown content block type is `invalid_params`: the bridge never drops part of a message silently.
5. A message sent after `session.stop`, or after an answer that ends the turn (a rejecting option, a declined question), often arrives while the turn is still ending. It is queued, and that ending does not hold the queue: when the turn has ended the queue goes on. The person's "stop, then say what to do" is never left waiting behind a paused queue.
6. A turn that failed is not run again by repeating its `messageId`: the answer is `started` with `duplicate: true` and nothing is sent. To try the message again, send it with a new `messageId`.

Errors: `not_found`, `session_gone`, `session_open_elsewhere`, `session_active_elsewhere`, `folder_untrusted`, `agent_not_installed`, `agent_unsupported_version`, `agent_adapter_missing`, `agent_disabled`, `agent_signed_out`, `agent_crashed`, `agent_unresponsive`, `upload_not_found`, `path_not_found`, `path_outside_root`, `too_large`.

<!-- fixture: session.send.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 19,
  "method": "session.send",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "messageId": "0c9d1f6a-7e2b-4b8f-9a3c-1d2e3f4a5b6c",
    "content": [{"type": "text", "text": "Also run the linter and fix what it finds."}],
    "delivery": "auto"
  }
}
```

<!-- fixture: session.send.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 19,
  "result": {
    "disposition": "started",
    "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
    "itemId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:user",
    "queueItemId": null,
    "duplicate": false
  }
}
```

After `session_active_elsewhere`, the person chose to send anyway:

<!-- fixture: session.send.force.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 64,
  "method": "session.send",
  "params": {
    "sessionId": "opencode:ses_d5540c21a7f3QmT8Ks19LpXeRb",
    "messageId": "b41c7d02-9e3a-4f6b-8c5d-2a1b0c9d8e7f",
    "content": [{"type": "text", "text": "Go on with the uploader."}],
    "delivery": "auto",
    "force": true
  }
}
```

<!-- fixture: session.send.force.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 64,
  "result": {
    "disposition": "started",
    "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
    "itemId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2:user",
    "queueItemId": null,
    "duplicate": false
  }
}
```

A repeat for a message that another device took out of the queue:

<!-- fixture: session.send.removed.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 65,
  "method": "session.send",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "messageId": "7d3b1f08-6a2c-4e5d-9f1a-0b2c3d4e5f6a",
    "content": [{"type": "text", "text": "And bump the version."}],
    "delivery": "auto"
  }
}
```

<!-- fixture: session.send.removed.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 65,
  "result": {
    "disposition": "removed",
    "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
    "itemId": null,
    "queueItemId": null,
    "duplicate": true
  }
}
```

#### `session.stop`

Stops the running turn, or work that outlived its turn. Safe to repeat. Params: `sessionId`.

Result: `state` (`stopping` when a turn is being stopped, `idle` when no turn was running), `turnId` (opt), `stopped` (bool: true when this call stopped or is stopping something).

| Case | What the bridge does | Result |
|---|---|---|
| A turn runs | It withdraws the session's open requests, asks the agent to cancel, and marks the turn `stopping`. When the agent confirms, the turn ends `interrupted` with `endReason` `stopped`. If the agent does not confirm within 10 s the bridge closes the agent's session, or stops the process of an agent that cannot close one, and ends the turn itself with the same result and a notice item. The queue is held, unless a message was sent after the stop (`session.send`, rule 5). | `stopping`, `stopped: true` |
| A send waits for its attach and no turn has started yet (`session.send`, rule 2) | The turn is recorded at once, so the send answers `started`, and it ends `interrupted` with `endReason` `stopped`. Nothing is sent to the agent. | `stopping`, `stopped: true` |
| No turn runs, but a tool item is still `running` (a background command, a sub-agent), and the agent can end it | It closes the agent's session, which ends that work. The items become `interrupted` and `lock` becomes `none`. | `idle`, `stopped: true` |
| The same, and the agent cannot end it (recorded for OpenCode: a background command of a sub-agent goes on whatever is sent) | Nothing. `can.stop` is false in this state, so a client does not offer Stop. `agents.restart` ends the work, and with it every running turn of that agent. | `idle`, `stopped: false` |
| Nothing runs | Nothing. | `idle`, `stopped: false` |

`can.stop` covers work whose items are outside the client's window: a client offers Stop whenever it is true.

Errors: `not_found`.

<!-- fixture: session.stop.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 20,
  "method": "session.stop",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"}
}
```

<!-- fixture: session.stop.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 20,
  "result": {"state": "stopping", "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", "stopped": true}
}
```

#### `queue.update`

| Param | Type | Req | Meaning |
|---|---|---|---|
| `sessionId` | string | yes | |
| `op` | string | yes | `remove` (drop one item), `steer` (try to put one item into the running turn; if the agent cannot take it, the item moves to the front), `resume` (release a held queue), `clear` (drop all items and the hold). |
| `queueItemId` | string | for `remove`, `steer` | |

Result: `queue` (`held`, `items`) after the change, and for `remove` the flag `removed`: true when this call took the item out, false when it was not in the queue any more (it had started, or another device had removed it). An unknown `queueItemId` is not an error: the result shows the queue as it is. There is no op that changes a queued message: see 6.7. Errors: `not_found`.

<!-- fixture: queue.update.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 28,
  "method": "queue.update",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "op": "remove",
    "queueItemId": "q_01KDA7U6F9J2M5Q8T1W4Z7B0E3"
  }
}
```

<!-- fixture: queue.update.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 28,
  "result": {
    "queue": {
      "held": null,
      "items": [
        {
          "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9",
          "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
          "messageId": "3a7c5e91-2b4d-4c6f-9e8a-1f0b2d3c4e5a",
          "content": [{"type": "text", "text": "Then update the changelog."}],
          "createdAt": 1798190405000
        }
      ]
    },
    "removed": true
  }
}
```

Putting a queued message into the running turn:

<!-- fixture: queue.update.steer.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 66,
  "method": "queue.update",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "op": "steer",
    "queueItemId": "q_01KDA7U2D5G8K1N4R7U0X3A6C9"
  }
}
```

<!-- fixture: queue.update.steer.response -->
```json
{"jsonrpc": "2.0", "id": 66, "result": {"queue": {"held": null, "items": []}}}
```

Dropping everything that waits, and the hold:

<!-- fixture: queue.update.clear.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 67,
  "method": "queue.update",
  "params": {"sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", "op": "clear"}
}
```

<!-- fixture: queue.update.clear.response -->
```json
{"jsonrpc": "2.0", "id": 67, "result": {"queue": {"held": null, "items": []}}}
```

### 8.5 Requests

#### `request.resolve`

Answers a request. The first answer wins. The call is safe to repeat and safe to race with another device.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `requestId` | string | yes | |
| `optionId` | string | one of | For `approval` and `planReview`: the `optionId` of one of the request's options, unchanged. |
| `answers` | object | one of | For `question`: field id to value, only for the fields that were answered. Values are typed as the field says: string for `choice` and `text`, array of strings for `multi`, number, bool. A `choice` value is the `value` of one of the field's options. |
| `action` | string | one of | `decline`: the person will not answer a question. This is what "Skip" sends; `declineEndsTurn` on the request says whether the agent then goes on or ends the turn. `cancel`: dismiss a sign-in. For a question `cancel` is accepted and is at least as final as `decline`, so a client has no use for it there. |

| Result | Type | Meaning |
|---|---|---|
| `applied` | bool | True when this call resolved the request. False when it was not open any more; then nothing was sent to the agent. |
| `request` | Request | The request as it is now. When `applied` is false, `request.state` and `request.resolution` say what happened and who did it. |

A request that is not open is therefore a normal result, not an error. To tell the agent why something was rejected, resolve the request and then send a message with `session.send`; rule 5 there makes sure the message is not left behind a held queue.

Answering a choice field that has a companion (`otherFieldId`):

| The person | Send |
|---|---|
| picks an option | `answers[<field id>]` = the option's `value` |
| types an answer of their own | `answers[<otherFieldId>]` = the text, and leave the choice field out |
| picks an option and adds a remark | both |

Each of the three counts as an answer to a `required` field. The bridge turns it into what the agent expects. A `multi` field with a companion works the same way: the array, the text, or both.

Errors: `not_found` (no such request on this bridge instance), `option_unknown` (`optionId` is not one of the request's options), `invalid_answer` (`data.field` names the field: a required field without an answer, a value of the wrong type, a `choice` value that is not an option).

<!-- fixture: request.resolve.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 29,
  "method": "request.resolve",
  "params": {"requestId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6", "optionId": "allow_once"}
}
```

<!-- fixture: request.resolve.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 29,
  "result": {
    "applied": true,
    "request": {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "aboutItemId": "exec-9a3f77d1",
      "kind": "approval",
      "state": "answered",
      "title": "touch approved.txt && echo approved",
      "detail": {
        "toolKind": "execute",
        "command": "touch approved.txt && echo approved",
        "cwd": "/home/dev/app"
      },
      "options": [
        {"optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once"},
        {
          "optionId": "accept_execpolicy_amendment",
          "name": "Yes, and don't ask again for commands that start with `touch approved.txt`",
          "kind": "allow_always"
        },
        {
          "optionId": "cancel",
          "name": "No, and tell Codex what to do differently",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798190403120,
      "resolvedAt": 1798190409002,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "optionId": "allow_once"
      }
    }
  }
}
```

A second answer, from this or another device:

<!-- fixture: request.resolve.repeat.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 30,
  "method": "request.resolve",
  "params": {"requestId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6", "optionId": "cancel"}
}
```

<!-- fixture: request.resolve.repeat.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 30,
  "result": {
    "applied": false,
    "request": {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "aboutItemId": "exec-9a3f77d1",
      "kind": "approval",
      "state": "answered",
      "title": "touch approved.txt && echo approved",
      "detail": {
        "toolKind": "execute",
        "command": "touch approved.txt && echo approved",
        "cwd": "/home/dev/app"
      },
      "options": [
        {"optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once"},
        {
          "optionId": "accept_execpolicy_amendment",
          "name": "Yes, and don't ask again for commands that start with `touch approved.txt`",
          "kind": "allow_always"
        },
        {
          "optionId": "cancel",
          "name": "No, and tell Codex what to do differently",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798190403120,
      "resolvedAt": 1798190409002,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "optionId": "allow_once"
      }
    }
  }
}
```

A question, answered with an option and a text:

<!-- fixture: request.resolve.answers.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 31,
  "method": "request.resolve",
  "params": {
    "requestId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
    "answers": {"question_0": "Staging", "question_1": "Deploy after the tests pass."}
  }
}
```

<!-- fixture: request.resolve.answers.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 31,
  "result": {
    "applied": true,
    "request": {
      "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "aboutItemId": null,
      "kind": "question",
      "state": "answered",
      "title": "Which environment? (+1 more)",
      "detail": {},
      "fields": [
        {
          "id": "question_0",
          "label": "Which environment?",
          "type": "choice",
          "required": false,
          "options": [
            {"value": "Staging", "label": "Staging"},
            {"value": "Production", "label": "Production"},
            {
              "value": "None of the above",
              "label": "None of the above",
              "description": "Provide a different answer in the note field."
            }
          ],
          "otherFieldId": "question_0_note",
          "secret": false
        },
        {
          "id": "question_0_note",
          "label": "Additional answer or note",
          "type": "text",
          "required": false,
          "secret": false
        },
        {
          "id": "question_1",
          "label": "Any notes?",
          "type": "text",
          "required": false,
          "secret": false
        }
      ],
      "declineEndsTurn": false,
      "createdAt": 1798191065400,
      "resolvedAt": 1798191100000,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "answers": {
          "question_0": "Staging",
          "question_1": "Deploy after the tests pass."
        }
      }
    }
  }
}
```

The same question answered with the person's own words, through the companion field:

<!-- fixture: request.resolve.other.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 68,
  "method": "request.resolve",
  "params": {"requestId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D", "answers": {"question_0_note": "Canary"}}
}
```

<!-- fixture: request.resolve.other.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 68,
  "result": {
    "applied": true,
    "request": {
      "id": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "aboutItemId": null,
      "kind": "question",
      "state": "answered",
      "title": "Which environment? (+1 more)",
      "detail": {},
      "fields": [
        {
          "id": "question_0",
          "label": "Which environment?",
          "type": "choice",
          "required": false,
          "options": [
            {"value": "Staging", "label": "Staging"},
            {"value": "Production", "label": "Production"},
            {
              "value": "None of the above",
              "label": "None of the above",
              "description": "Provide a different answer in the note field."
            }
          ],
          "otherFieldId": "question_0_note",
          "secret": false
        },
        {
          "id": "question_0_note",
          "label": "Additional answer or note",
          "type": "text",
          "required": false,
          "secret": false
        },
        {
          "id": "question_1",
          "label": "Any notes?",
          "type": "text",
          "required": false,
          "secret": false
        }
      ],
      "declineEndsTurn": false,
      "createdAt": 1798191065400,
      "resolvedAt": 1798191100000,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "answers": {"question_0_note": "Canary"}
      }
    }
  }
}
```

A plan review. The options are the agent's; the first one starts the work:

<!-- fixture: request.resolve.plan.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 69,
  "method": "request.resolve",
  "params": {"requestId": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J", "optionId": "implement_plan"}
}
```

<!-- fixture: request.resolve.plan.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 69,
  "result": {
    "applied": true,
    "request": {
      "id": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
      "aboutItemId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2:plan:01a2aaa0-4326-7b43-83d2-c2c290ee2148",
      "kind": "planReview",
      "state": "answered",
      "title": "Implement this plan?",
      "detail": {},
      "options": [
        {
          "optionId": "implement_plan",
          "name": "Yes, implement this plan",
          "kind": "allow_once"
        },
        {
          "optionId": "revise_plan",
          "name": "No, and tell Codex what to do differently",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798191130000,
      "resolvedAt": 1798191182000,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "optionId": "implement_plan"
      }
    }
  }
}
```

Cancelling a sign-in:

<!-- fixture: request.resolve.cancel.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 32,
  "method": "request.resolve",
  "params": {"requestId": "r_01KDA7SJ8K1N4R7U0X3A6C9F2H", "action": "cancel"}
}
```

<!-- fixture: request.resolve.cancel.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 32,
  "result": {
    "applied": true,
    "request": {
      "id": "r_01KDA7SJ8K1N4R7U0X3A6C9F2H",
      "sessionId": null,
      "agentId": "codex",
      "turnId": null,
      "aboutItemId": null,
      "kind": "signIn",
      "state": "withdrawn",
      "title": "Sign in to ChatGPT",
      "detail": {},
      "url": "https://auth.example.com/codex/device",
      "code": "ABCD-12345",
      "message": "Sign in to ChatGPT and enter this code: ABCD-12345",
      "createdAt": 1798218361000,
      "resolvedAt": 1798218390000,
      "resolution": {
        "by": "client",
        "client": {"name": "clawdex-ios", "deviceId": "d_3f9a52c17e04"},
        "action": "cancel"
      }
    }
  }
}
```

### 8.6 Item content

#### `item.read`

Reads content that is not inline: long text, command output, a file's patch, a tool's input.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `sessionId`, `itemId` | string | yes | |
| `part` | string | yes | `text`, `output`, `diff`, `input`. |
| `path` | string | for `diff` | A `path` of the item's `tool.files`. |
| `offset` | integer | no | Byte offset, default 0. An offset inside a character, or below `dropped`, is moved up to the next character the bridge has. |
| `limit` | integer | no | Bytes, default and maximum 196,608. The bridge cuts at a character boundary, and earlier when the encoded text would not fit one frame (text full of quotes or escape codes grows when encoded). So `text` can be shorter than `limit`: always go on from `nextOffset`. |

| Result | Type | Meaning |
|---|---|---|
| `part` | string | |
| `text` | string | |
| `offset` | integer | Offset of `text` in the whole part. It can be higher than the offset that was asked for. |
| `nextOffset` | integer, opt | Where to continue; `null` at the end. |
| `bytes` | integer | Size of the whole part. |
| `dropped` | integer | `output` only: bytes at the start that the bridge no longer has (it keeps the last `limits.outputKeepBytes` per command). Offsets count from the start of what was produced. |
| `path`, `tooLarge` | | `diff` only. The text is one unified patch for that file, built by the bridge whatever the agent sent. `tooLarge` is true when the patch was above `limits.diffBytes` and is cut. |
| `lineNumbers` | bool | `diff` only. True when the hunk headers hold real positions in the file. False when the agent reported hunks without positions; each hunk then starts at line 1 and the app must not show line numbers. |

Errors: `not_found` (no such session, item or part; also a `diff` for a file that has `noDiff`).

<!-- fixture: item.read.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 33,
  "method": "item.read",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "itemId": "exec-41c0e2aa",
    "part": "output",
    "offset": 0,
    "limit": 65536
  }
}
```

<!-- fixture: item.read.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 33,
  "result": {
    "part": "output",
    "text": "> vitest run upload\n ✓ upload.spec.ts (3)\n",
    "offset": 0,
    "nextOffset": null,
    "bytes": 44,
    "dropped": 0
  }
}
```

<!-- fixture: item.read.diff.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 34,
  "method": "item.read",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "itemId": "patch-7e19b4c0",
    "part": "diff",
    "path": "src/upload.ts"
  }
}
```

<!-- fixture: item.read.diff.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 34,
  "result": {
    "part": "diff",
    "path": "src/upload.ts",
    "text": "--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -1,4 +1,8 @@\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n",
    "offset": 0,
    "nextOffset": null,
    "bytes": 276,
    "lineNumbers": false,
    "tooLarge": false
  }
}
```

The rest of a long answer. The item had `truncated: true` and `textBytes` 150,000. This is the start of the second page, asked for with a small `limit` to keep the example short:

<!-- fixture: item.read.text.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 70,
  "method": "item.read",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "itemId": "msg_3d7f21",
    "part": "text",
    "offset": 65536,
    "limit": 256
  }
}
```

<!-- fixture: item.read.text.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 70,
  "result": {
    "part": "text",
    "text": "The second cause is in the retry loop. It reads the shared timer after the first await, so a slow upload sees the value another test wrote. Moving the timer into the request removes the shared state, and the loop no longer needs the guard.",
    "offset": 65536,
    "nextOffset": 65775,
    "bytes": 150000
  }
}
```

Output of a command that wrote 4 MiB, more than the bridge keeps. The first 3,145,728 bytes are gone. The client asked from offset 0 and the answer starts where the kept part starts:

<!-- fixture: item.read.dropped.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 71,
  "method": "item.read",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "itemId": "exec-c41d77e9",
    "part": "output",
    "offset": 0,
    "limit": 64
  }
}
```

<!-- fixture: item.read.dropped.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 71,
  "result": {
    "part": "output",
    "text": "building 51201/90000\nbuilding 51202/90000\nbuilding 51203/90000\n",
    "offset": 3145728,
    "nextOffset": 3145791,
    "bytes": 4194304,
    "dropped": 3145728
  }
}
```

### 8.7 Files

All paths are checked against the bridge's root policy: when `bridge.allowOutsideRoot` is false, a path outside `bridge.root` answers `path_outside_root`. One exception, for looking only: what lies in the folder of a known session can be searched (`fs.search`), read (section 12.2) and mentioned in a message.

#### `workspaces.list`

Folders that have sessions, newest first. Params: `limit` (opt, default 50, at most 200). Result: `root`, `allowOutsideRoot`, `workspaces` (`path`, `sessions`, `updatedAt`).

<!-- fixture: workspaces.list.request -->
```json
{"jsonrpc": "2.0", "id": 35, "method": "workspaces.list", "params": {"limit": 50}}
```

<!-- fixture: workspaces.list.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 35,
  "result": {
    "root": "/home/dev",
    "allowOutsideRoot": true,
    "workspaces": [
      {"path": "/home/dev/app", "sessions": 14, "updatedAt": 1798217920511},
      {"path": "/home/dev/tools", "sessions": 3, "updatedAt": 1798188249000}
    ]
  }
}
```

#### `fs.list`

One folder, for the folder picker. Params: `path` (opt, default the root), `includeHidden` (opt, default false), `directoriesOnly` (opt, default true). Result: `root`, `path`, `parentPath` (`null` at the top the client may go), `entries` (`name`, `path`, `kind`: `directory` or `file`, `hidden`, `isGitRepo`). At most 1,000 entries, folders first, and fewer when they would not fit one frame; `truncated` says when there were more. Errors: `path_outside_root`, `path_not_found`, `timeout`.

<!-- fixture: fs.list.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 36,
  "method": "fs.list",
  "params": {"path": "/home/dev", "includeHidden": false, "directoriesOnly": true}
}
```

<!-- fixture: fs.list.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 36,
  "result": {
    "root": "/home/dev",
    "path": "/home/dev",
    "parentPath": "/home",
    "entries": [
      {
        "name": "app",
        "path": "/home/dev/app",
        "kind": "directory",
        "hidden": false,
        "isGitRepo": true
      },
      {
        "name": "tools",
        "path": "/home/dev/tools",
        "kind": "directory",
        "hidden": false,
        "isGitRepo": true
      }
    ],
    "truncated": false
  }
}
```

#### `fs.search`

Finds files by name for `@` mentions. Fast and bounded: the bridge keeps a file index per folder for 10 s (Git's file list where the folder is a repository, else a walk that skips hidden folders and `node_modules`, at most 20,000 files).

Params: `cwd` (required), `query` (required; empty returns the first entries), `limit` (opt, default 50, at most 200). Result: `cwd`, `entries` (`path` relative to `cwd`, `name`, `kind`), `truncated` (the index hit its bound, or the entries were cut to fit one frame). Errors: `cwd_invalid`, `path_outside_root`, `timeout`.

<!-- fixture: fs.search.request -->
```json
{"jsonrpc": "2.0", "id": 37, "method": "fs.search", "params": {"cwd": "/home/dev/app", "query": "upl", "limit": 20}}
```

<!-- fixture: fs.search.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 37,
  "result": {
    "cwd": "/home/dev/app",
    "entries": [
      {"path": "src/upload.ts", "name": "upload.ts", "kind": "file"},
      {"path": "test/upload.spec.ts", "name": "upload.spec.ts", "kind": "file"}
    ],
    "truncated": false
  }
}
```

### 8.8 Git

Git calls run `git` in `cwd` on the computer and work on the whole repository that `cwd` belongs to. Calls that change something return `cwd` and the process result: `ok`, `code` (opt: missing when the process was killed), `stdout`, `stderr`, `timedOut`, and a flag named after the action. A call that names a `path` returns it. A Git failure (`ok: false`) is a result, not an error, so the app can show Git's own words. Network calls (`push`, `pull`, `fetch`, `clone`) and `git.commit`, whose hooks can run linters and tests, may take up to 120 s; the others 30 s. Calls that only read (`status`, `diff`, `history`, `branches`, and `fs.search`) start no program that the settings of the repository name: no monitor, hook, diff program, filter or fetch of missing objects. So changes inside a submodule do not show, only another commit of it. Git never prompts: a missing credential fails with Git's message. After every change, and after every turn that changed files, subscribers get `git.changed`.

Errors for every Git call: `not_a_git_repo`, `cwd_invalid`, `path_outside_root`. `stdout` and `stderr` are cut to 64 KiB each.

#### `git.status`

Params: `cwd`. Result: `cwd`, `topLevel` (the top folder of the repository), `branch` (on a detached HEAD: the first seven letters of the commit's hash), `detached` (bool), `upstream` (opt: the branch this one follows, for example `origin/main`), `hasRemote` (bool: the repository has at least one remote), `clean`, `ahead`, `behind` (both 0 without an upstream), `counts` (`staged`, `unstaged`, `untracked`), `files` (`path`, `originalPath` for renames, `indexStatus`, `worktreeStatus` as Git's porcelain letters, `staged`, `unstaged`, `untracked`, `added`, `removed`). `files` holds at most 500 entries; `truncated` is true when there are more, and `counts` always covers all of them. `files[].path` starts at `topLevel`, also when `cwd` is a folder below it. `git.diff`, `git.stage`, `git.unstage` and `git.restore` take exactly these names as `path`.

What a client can offer: Push when `hasRemote` and (`ahead` > 0 or there is no `upstream`: `git.push` publishes such a branch and sets its upstream); Pull when `upstream` is set and `behind` > 0; neither on a detached HEAD.

<!-- fixture: git.status.request -->
```json
{"jsonrpc": "2.0", "id": 38, "method": "git.status", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.status.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 38,
  "result": {
    "cwd": "/home/dev/app",
    "topLevel": "/home/dev/app",
    "branch": "main",
    "detached": false,
    "upstream": "origin/main",
    "hasRemote": true,
    "clean": false,
    "ahead": 0,
    "behind": 0,
    "counts": {"staged": 0, "unstaged": 1, "untracked": 1},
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
      },
      {
        "path": "approved.txt",
        "originalPath": null,
        "indexStatus": "?",
        "worktreeStatus": "?",
        "staged": false,
        "unstaged": false,
        "untracked": true,
        "added": 0,
        "removed": 0
      }
    ],
    "truncated": false
  }
}
```

#### `git.diff`

The unified diff of one file. Params: `cwd`, `path` (required), `staged` (opt, default false). Result: `cwd`, `path`, `diff`, `bytes` (size of the whole diff), `tooLarge` (true when the diff was above `limits.diffBytes`; `diff` then holds the first part, cut at a line end).

<!-- fixture: git.diff.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 39,
  "method": "git.diff",
  "params": {"cwd": "/home/dev/app", "path": "src/upload.ts", "staged": false}
}
```

<!-- fixture: git.diff.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 39,
  "result": {
    "cwd": "/home/dev/app",
    "path": "src/upload.ts",
    "diff": "diff --git a/src/upload.ts b/src/upload.ts\nindex 3b1c0de..a94f2e1 100644\n--- a/src/upload.ts\n+++ b/src/upload.ts\n@@ -16,4 +16,8 @@ import { send } from \"./send\";\n export async function retryUpload(file: File) {\n-  const timer = sharedTimer;\n-  await send(file, timer);\n+  const timer = createTimer();\n+  try {\n+    await send(file, timer);\n+  } finally {\n+    timer.stop();\n+  }\n }\n",
    "bytes": 382,
    "tooLarge": false
  }
}
```

#### `git.history`

Params: `cwd`, `limit` (opt, default 12, at most 100). Result: `cwd`, `commits` (`hash`, `shortHash`, `subject`, `authorName`, `authoredAt`, `refNames`, `isHead`).

<!-- fixture: git.history.request -->
```json
{"jsonrpc": "2.0", "id": 40, "method": "git.history", "params": {"cwd": "/home/dev/app", "limit": 12}}
```

<!-- fixture: git.history.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 40,
  "result": {
    "cwd": "/home/dev/app",
    "commits": [
      {
        "hash": "9f2c4e7a1b3d5f60718293a4b5c6d7e8f9012345",
        "shortHash": "9f2c4e7",
        "subject": "Add upload retry",
        "authorName": "Dev",
        "authoredAt": 1798186320000,
        "refNames": ["HEAD -> main"],
        "isHead": true
      }
    ]
  }
}
```

#### `git.branches`

Params: `cwd`. Result: `cwd`, `current` (opt: missing on a detached HEAD), `branches` (`name`, `remote`, `current`; the current one first, then the local ones, then those of the remotes), `truncated` (true when the list was cut to fit one frame).

<!-- fixture: git.branches.request -->
```json
{"jsonrpc": "2.0", "id": 41, "method": "git.branches", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.branches.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 41,
  "result": {
    "cwd": "/home/dev/app",
    "current": "main",
    "branches": [
      {"name": "main", "remote": false, "current": true},
      {"name": "origin/main", "remote": true, "current": false}
    ],
    "truncated": false
  }
}
```

#### `git.stage`

Params: `cwd`, `path` (taken literally, never as a pattern). Result flag: `staged`.

<!-- fixture: git.stage.request -->
```json
{"jsonrpc": "2.0", "id": 42, "method": "git.stage", "params": {"cwd": "/home/dev/app", "path": "src/upload.ts"}}
```

<!-- fixture: git.stage.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 42,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "staged": true,
    "path": "src/upload.ts"
  }
}
```

#### `git.unstage`

Params: `cwd`, `path`. Result flag: `unstaged`.

<!-- fixture: git.unstage.request -->
```json
{"jsonrpc": "2.0", "id": 43, "method": "git.unstage", "params": {"cwd": "/home/dev/app", "path": "src/upload.ts"}}
```

<!-- fixture: git.unstage.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 43,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "unstaged": true,
    "path": "src/upload.ts"
  }
}
```

#### `git.stageAll`

Params: `cwd`. Result flag: `staged`.

<!-- fixture: git.stageAll.request -->
```json
{"jsonrpc": "2.0", "id": 44, "method": "git.stageAll", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.stageAll.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 44,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "staged": true
  }
}
```

#### `git.unstageAll`

Params: `cwd`. Result flag: `unstaged`.

<!-- fixture: git.unstageAll.request -->
```json
{"jsonrpc": "2.0", "id": 45, "method": "git.unstageAll", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.unstageAll.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 45,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "unstaged": true
  }
}
```

#### `git.restore`

Discards the changes of one file. This cannot be undone; the app must ask first. Params: `cwd`, `path` (a file, not a folder; must be exactly one entry of the status). Result flag: `restored`, plus `action`: `restored` (a tracked file is back at its committed content) or `deleted` (an untracked or newly added file was removed from disk). A renamed file gets its old name back.

<!-- fixture: git.restore.request -->
```json
{"jsonrpc": "2.0", "id": 46, "method": "git.restore", "params": {"cwd": "/home/dev/app", "path": "src/upload.ts"}}
```

<!-- fixture: git.restore.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 46,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "restored": true,
    "path": "src/upload.ts",
    "action": "restored"
  }
}
```

#### `git.commit`

Commits what is staged, nothing else. With nothing staged Git refuses, and the result says so (`ok: false`). Params: `cwd`, `message`. Result flag: `committed`.

<!-- fixture: git.commit.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 47,
  "method": "git.commit",
  "params": {"cwd": "/home/dev/app", "message": "Fix shared retry timer in upload"}
}
```

<!-- fixture: git.commit.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 47,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "[main 3b1d9c2] Fix shared retry timer in upload\n 1 file changed, 18 insertions(+), 4 deletions(-)\n",
    "stderr": "",
    "timedOut": false,
    "committed": true
  }
}
```

#### `git.switch`

Params: `cwd`, `branch`. Result flag: `switched`.

<!-- fixture: git.switch.request -->
```json
{"jsonrpc": "2.0", "id": 48, "method": "git.switch", "params": {"cwd": "/home/dev/app", "branch": "fix/upload-timer"}}
```

<!-- fixture: git.switch.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 48,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "Switched to branch 'fix/upload-timer'\n",
    "timedOut": false,
    "switched": true
  }
}
```

#### `git.push`

Pushes the current branch. A branch without an upstream is published to the first remote and follows it afterwards. Without a remote the result is a failure with Git's words. Params: `cwd`. Result flag: `pushed`. The example shows a failure reported as a result.

<!-- fixture: git.push.request -->
```json
{"jsonrpc": "2.0", "id": 49, "method": "git.push", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.push.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 49,
  "result": {
    "cwd": "/home/dev/app",
    "ok": false,
    "code": 128,
    "stdout": "",
    "stderr": "fatal: could not read Username for 'https://git.example.com': terminal prompts disabled\n",
    "timedOut": false,
    "pushed": false
  }
}
```

#### `git.pull`

Fast-forward only. Params: `cwd`. Result flag: `pulled`.

<!-- fixture: git.pull.request -->
```json
{"jsonrpc": "2.0", "id": 50, "method": "git.pull", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.pull.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 50,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "Already up to date.\n",
    "stderr": "",
    "timedOut": false,
    "pulled": true
  }
}
```

#### `git.fetch`

Fetches all remotes and prunes. Params: `cwd`. Result flag: `fetched`.

<!-- fixture: git.fetch.request -->
```json
{"jsonrpc": "2.0", "id": 51, "method": "git.fetch", "params": {"cwd": "/home/dev/app"}}
```

<!-- fixture: git.fetch.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 51,
  "result": {
    "cwd": "/home/dev/app",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "",
    "timedOut": false,
    "fetched": true
  }
}
```

#### `git.clone`

Params: `url`, `parentPath` (opt, default the root), `directoryName`. Result: `cwd` (the new folder) and flag `cloned`.

<!-- fixture: git.clone.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 52,
  "method": "git.clone",
  "params": {"url": "https://git.example.com/dev/tools.git", "parentPath": "/home/dev", "directoryName": "tools2"}
}
```

<!-- fixture: git.clone.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 52,
  "result": {
    "cwd": "/home/dev/tools2",
    "ok": true,
    "code": 0,
    "stdout": "",
    "stderr": "Cloning into 'tools2'...\n",
    "timedOut": false,
    "cloned": true
  }
}
```

### 8.9 Other services

#### `terminal.exec`

Runs one command on the computer and returns its output. The operator's gates apply unchanged: the call is refused when terminal commands are turned off, and when the first word of the command is not on the allow-list. The output goes to the caller only.

Params: `command` (required), `cwd` (opt), `timeoutMs` (opt, default 30,000, at most 120,000). Result: `command`, `cwd`, `code` (opt: missing when the command was killed at the time limit), `stdout`, `stderr`, `timedOut`, `durationMs`. `stdout` and `stderr` keep their last 64 KiB each, and less when the encoded response would not fit one frame; `stdoutTruncated` and `stderrTruncated` say so. Errors: `terminal_disabled`, `command_not_allowed`, `cwd_invalid`, `path_outside_root`.

<!-- fixture: terminal.exec.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 53,
  "method": "terminal.exec",
  "params": {"command": "git log --oneline -3", "cwd": "/home/dev/app", "timeoutMs": 15000}
}
```

<!-- fixture: terminal.exec.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 53,
  "result": {
    "command": "git log --oneline -3",
    "cwd": "/home/dev/app",
    "code": 0,
    "stdout": "9f2c4e7 Add upload retry\n",
    "stderr": "",
    "timedOut": false,
    "durationMs": 41,
    "stdoutTruncated": false,
    "stderrTruncated": false
  }
}
```

#### `voice.transcribe`

Turns an uploaded recording into text. Params: `uploadId` (an audio file sent with `POST /v2/uploads`), `prompt` (opt). Result: `text`. Errors: `upload_not_found`, `transcription_unavailable`, `too_large`, `timeout` (the service was too slow), `internal` (the service failed; the sentence says why).

<!-- fixture: voice.transcribe.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 54,
  "method": "voice.transcribe",
  "params": {"uploadId": "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c", "prompt": null}
}
```

<!-- fixture: voice.transcribe.response -->
```json
{"jsonrpc": "2.0", "id": 54, "result": {"text": "Run the upload tests again."}}
```

#### `push.register`

Registers this device for push notifications, or replaces its registration.

| Param | Type | Req | Meaning |
|---|---|---|---|
| `deviceId` | string | yes | The same id as in `hello`. One registration per device: a repeat replaces token and settings. Every other registration with the same `token` is removed, also one that a 5.x bridge stored for the shipped app (it has no device id). So no event arrives twice after the phone moved to the native app. |
| `provider` | string | yes | `expo`. |
| `token` | string | yes | The provider's token for this device. |
| `name` | string | no | For the list on the computer. |
| `events` | object | no | `finished`, `failed`, `approval`, `question` (bool each, default true). |
| `detail` | string | no | `full` (default): the notification text holds the command or the end of the reply. `minimal`: no content. The notification names the folder, the computer, what happened and the agent. |

Result: `registered`. Section 16 describes the payload.

<!-- fixture: push.register.request -->
```json
{
  "jsonrpc": "2.0",
  "id": 55,
  "method": "push.register",
  "params": {
    "deviceId": "d_3f9a52c17e04",
    "provider": "expo",
    "token": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
    "name": "Phone",
    "events": {"finished": true, "failed": true, "approval": true, "question": true},
    "detail": "full"
  }
}
```

<!-- fixture: push.register.response -->
```json
{"jsonrpc": "2.0", "id": 55, "result": {"registered": true}}
```

#### `push.unregister`

Params: `deviceId`. Result: `removed`.

<!-- fixture: push.unregister.request -->
```json
{"jsonrpc": "2.0", "id": 56, "method": "push.unregister", "params": {"deviceId": "d_3f9a52c17e04"}}
```

<!-- fixture: push.unregister.response -->
```json
{"jsonrpc": "2.0", "id": 56, "result": {"removed": true}}
```

#### `preview.create`

Opens a browser preview of a web server that runs on the computer. Params: `targetUrl` (a loopback URL). Result: `previewId`, `targetUrl`, `previewPort`, `previewBaseUrl`, `bootstrapPath` (open `previewBaseUrl + bootstrapPath` in a web view), `createdAt`. `previewBaseUrl` is the address the operator set for previews (`BRIDGE_PREVIEW_CONNECT_URL`), else `http://`, the host this client connected to, and `previewPort`. Errors: `not_supported`, `invalid_params`.

<!-- fixture: preview.create.request -->
```json
{"jsonrpc": "2.0", "id": 57, "method": "preview.create", "params": {"targetUrl": "http://127.0.0.1:5173"}}
```

<!-- fixture: preview.create.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 57,
  "result": {
    "previewId": "pv_01KDA83C7R",
    "targetUrl": "http://127.0.0.1:5173",
    "previewPort": 8788,
    "previewBaseUrl": "http://192.0.2.10:8788",
    "bootstrapPath": "/__clawdex/bootstrap?sid=pv_01KDA83C7R&st=3kq9w2x8v5n1m7b4c6z0",
    "createdAt": 1798218720000
  }
}
```

#### `preview.close`

Params: `previewId`. Result: `closed`.

<!-- fixture: preview.close.request -->
```json
{"jsonrpc": "2.0", "id": 58, "method": "preview.close", "params": {"previewId": "pv_01KDA83C7R"}}
```

<!-- fixture: preview.close.response -->
```json
{"jsonrpc": "2.0", "id": 58, "result": {"closed": true}}
```

#### `preview.discover`

Looks for web servers on the computer's loopback ports. No params. Result: `scannedAt`, `suggestions` (`targetUrl`, `port`, `label`).

<!-- fixture: preview.discover.request -->
```json
{"jsonrpc": "2.0", "id": 59, "method": "preview.discover", "params": {}}
```

<!-- fixture: preview.discover.response -->
```json
{
  "jsonrpc": "2.0",
  "id": 59,
  "result": {
    "scannedAt": 1798218718000,
    "suggestions": [{"targetUrl": "http://127.0.0.1:5173", "port": 5173, "label": "Vite dev server"}]
  }
}
```

## 9. Notifications

The bridge sends six notifications. A client that does not know a notification ignores it.

| Notification | Sent to | Carries |
|---|---|---|
| `session.event` | Sockets subscribed to the session (`session.open`, `session.create`) | Changes of one session, in order. |
| `sessions.changed` | Every socket after `hello` | Changed rows of the list and removed ids. |
| `request.changed` | Every socket after `hello` | One request, whole, when it opens and when it stops being open. |
| `agents.changed` | Every socket after `hello` | The whole agent list. |
| `bridge.changed` | Every socket after `hello` | The bridge status (update progress, shutting down). |
| `git.changed` | Sockets subscribed to a session whose folder is in that repository | The Git status of a folder. |

### 9.1 `session.event`

| Field | Type | Meaning |
|---|---|---|
| `sessionId` | string | |
| `prev` | integer | The session counter before the first change in this frame. |
| `rev` | integer | The session counter after the last change in this frame. One frame may hold several change sets. |
| `events` | array | In order. Each has a `type`. |

| Event `type` | Fields | What the client does |
|---|---|---|
| `session` | `session` (Session) | Replace the session detail. |
| `patch` | `session` (some fields of a Session) | Only for a client that accepts `patch`, in place of `session`. Set these fields of the session detail that the client holds; `null` takes a field away. Every other field stays. A field is always whole: a changed queue is the new queue. |
| `turn` | `turn` (Turn) | Insert or replace by `id`. |
| `item` | `item` (Item) | Insert or replace by `id`. The item's place is its `seq`: a new item has a higher `seq` than every item of the session, a replaced item keeps its `seq`. The full item wins over anything deltas built, with the one exception of step 13 in section 10 (a cut text). An item that lies before everything the client holds is dropped (step 11). |
| `delta` | `itemId`, `field` (`text` or `output`), `offset`, `text` | Append `text` to the item's text, or to its output tail. `offset` is the number of bytes of that field that came before this delta. A delta for an item the client does not hold is ignored. |
| `reset` | `reason` | Drop the client's turns, items and history cursor of this session and call `session.open` without `have`. `reason` is `rebuilt` (the bridge had to rebuild the timeline from the agent's history), `loaded` (a history read that an earlier answer called `loading` has ended) or `lagged` (this socket fell too far behind). All three are handled the same way. |
| anything else | | Ignore. The frame's `rev` still counts. |

Pacing. The bridge merges deltas: at most one delta per item and field every 50 ms, and at most 8,192 bytes of command output per delta (older output of a fast command is skipped in the stream; `output.bytes` and `item.read` have all of it). An item that was skipped ahead says so through its offset: see step 13 of section 10.

Cost. While an agent streams text and nothing else, a subscribed socket gets at most 20 frames a second for that session, each with one `delta` event and at most 400 bytes beside the text it carries. Streamed text writes no `session` event and no `sessions.changed` frame: `updatedAt` and `preview` do not move with it (6.2). A `session` event carries the whole detail with its options, and is written only when the detail changes: a turn starts or ends, a request opens or closes, the queue or an option changes, the agent reports its use of the context. For a client that accepts `patch` the bridge remembers which detail the socket was told, and writes only the fields that differ from it: a long list of models or commands then travels once. When it cannot be sure what the client holds, it writes the whole detail as a `session` event, so a client that accepts `patch` reads both.

<!-- fixture: session.event.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2231,
    "rev": 2232,
    "events": [
      {
        "type": "turn",
        "turn": {
          "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "origin": "user",
          "state": "starting",
          "startedAt": 1798190400012,
          "endedAt": null,
          "endReason": null,
          "error": null,
          "messageId": "0c9d1f6a-7e2b-4b8f-9a3c-1d2e3f4a5b6c",
          "finalItemId": null,
          "files": [],
          "steps": 0,
          "rev": 2232
        }
      },
      {
        "type": "item",
        "item": {
          "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:user",
          "seq": 8,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "user",
          "status": "done",
          "createdAt": 1798190400012,
          "title": "You",
          "text": "Also run the linter and fix what it finds.",
          "textBytes": 42,
          "truncated": false,
          "rev": 2232,
          "user": {
            "messageId": "0c9d1f6a-7e2b-4b8f-9a3c-1d2e3f4a5b6c",
            "intent": "turn",
            "origin": "client",
            "content": [
              {
                "type": "text",
                "text": "Also run the linter and fix what it finds."
              }
            ]
          }
        }
      },
      {
        "type": "session",
        "session": {
          "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "agentId": "codex",
          "title": "Fix flaky upload test",
          "cwd": "/home/dev/app",
          "createdAt": 1798189331000,
          "updatedAt": 1798190400012,
          "phase": "working",
          "phaseAt": 1798190400012,
          "activeTurnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "activeTurnStartedAt": 1798190400012,
          "lastTurn": {
            "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
            "state": "completed",
            "endReason": "end_turn",
            "endedAt": 1798190172870
          },
          "open": {"approvals": 0, "questions": 0},
          "queued": 0,
          "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
          "unread": false,
          "seenAt": 1798190400012,
          "archived": false,
          "origin": "bridge",
          "lock": "here",
          "elsewhereAt": null,
          "listRev": 1847,
          "options": [
            {
              "id": "mode",
              "label": "Mode",
              "category": "mode",
              "type": "select",
              "value": "agent",
              "choices": [
                {
                  "value": "read-only",
                  "label": "Read-only",
                  "description": "Requires approval to edit files and access the internet.",
                  "access": "ask"
                },
                {
                  "value": "workspace-write",
                  "label": "Workspace access",
                  "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
                  "access": "ask"
                },
                {
                  "value": "agent",
                  "label": "Auto review",
                  "description": "Only ask for actions detected as potentially unsafe",
                  "access": "auto"
                },
                {
                  "value": "agent-full-access",
                  "label": "Full access",
                  "description": "Unrestricted access to the internet and any file on your computer",
                  "access": "full"
                }
              ]
            },
            {
              "id": "model",
              "label": "Model",
              "category": "model",
              "type": "select",
              "value": "model-a",
              "choices": [
                {
                  "value": "model-a",
                  "label": "Model A",
                  "description": "Default model."
                },
                {
                  "value": "model-b",
                  "label": "Model B",
                  "description": "Smaller and faster."
                }
              ]
            },
            {
              "id": "reasoning_effort",
              "label": "Reasoning effort",
              "category": "effort",
              "type": "select",
              "value": "medium",
              "choices": [
                {
                  "value": "low",
                  "label": "Low",
                  "description": "Fast responses with lighter reasoning"
                },
                {
                  "value": "medium",
                  "label": "Medium",
                  "description": "Balances speed and reasoning depth for everyday tasks"
                },
                {
                  "value": "high",
                  "label": "High",
                  "description": "Greater reasoning depth for complex problems"
                }
              ]
            },
            {
              "id": "fast-mode",
              "label": "Speed",
              "category": "other",
              "type": "select",
              "value": "off",
              "choices": [
                {
                  "value": "off",
                  "label": "Standard",
                  "description": "Default speed, normal usage"
                },
                {
                  "value": "fast",
                  "label": "Fast",
                  "description": "1.5x speed, increased usage"
                }
              ]
            },
            {
              "id": "collaboration_mode",
              "label": "Collaboration mode",
              "category": "other",
              "type": "select",
              "value": "default",
              "choices": [
                {"value": "default", "label": "Default"},
                {
                  "value": "plan",
                  "label": "Plan",
                  "description": "Plan before making changes",
                  "access": "plan"
                }
              ]
            }
          ],
          "commands": [
            {
              "name": "compact",
              "description": "Summarise the conversation to free context."
            },
            {
              "name": "review",
              "description": "Review uncommitted changes."
            },
            {
              "name": "plan",
              "description": "Switch to plan mode.",
              "hint": "what to plan"
            }
          ],
          "queue": {"held": null, "items": []},
          "can": {
            "send": true,
            "steer": true,
            "stop": true,
            "queue": true,
            "fork": true,
            "rename": true,
            "delete": true,
            "images": true,
            "release": true,
            "setOptions": true
          },
          "usage": {"used": 58210, "size": 200000},
          "history": {"state": "ready"}
        }
      }
    ]
  }
}
```

<!-- fixture: session.event.patch.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2240,
    "rev": 2241,
    "events": [
      {
        "type": "patch",
        "session": {
          "usage": {
            "used": 48210,
            "size": 258400
          },
          "updatedAt": 1798190131000
        }
      }
    ]
  }
}
```

<!-- fixture: session.event.delta.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2239,
    "rev": 2240,
    "events": [
      {
        "type": "delta",
        "itemId": "msg_1c9e4f",
        "field": "text",
        "offset": 0,
        "text": "Fixed two lint errors "
      }
    ]
  }
}
```

<!-- fixture: session.event.reset.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2260,
    "rev": 2261,
    "events": [{"type": "reset", "reason": "rebuilt"}]
  }
}
```

A plan that waits for review: the plan is an item of kind `plan`, the request names it in `aboutItemId`, and both arrive in one frame.

<!-- fixture: session.event.plan.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2310,
    "rev": 2311,
    "events": [
      {
        "type": "item",
        "item": {
          "id": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2:plan:01a2aaa0-4326-7b43-83d2-c2c290ee2148",
          "seq": 14,
          "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
          "kind": "plan",
          "status": "pending",
          "createdAt": 1798191129300,
          "title": "Plan",
          "text": "# Greeting plan\n\n1. Read src/greet.txt\n2. Change the greeting\n",
          "textBytes": 62,
          "truncated": false,
          "rev": 2311,
          "plan": {
            "markdown": "# Greeting plan\n\n1. Read src/greet.txt\n2. Change the greeting\n"
          }
        }
      },
      {
        "type": "item",
        "item": {
          "id": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J",
          "seq": 15,
          "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
          "kind": "request",
          "status": "pending",
          "createdAt": 1798191130000,
          "title": "Plan review",
          "text": "Implement this plan?",
          "textBytes": 20,
          "truncated": false,
          "rev": 2311,
          "request": {
            "id": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J",
            "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
            "agentId": "codex",
            "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
            "aboutItemId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2:plan:01a2aaa0-4326-7b43-83d2-c2c290ee2148",
            "kind": "planReview",
            "state": "open",
            "title": "Implement this plan?",
            "detail": {},
            "options": [
              {
                "optionId": "implement_plan",
                "name": "Yes, implement this plan",
                "kind": "allow_once"
              },
              {
                "optionId": "revise_plan",
                "name": "No, and tell Codex what to do differently",
                "kind": "reject_once",
                "endsTurn": true
              }
            ],
            "createdAt": 1798191130000,
            "resolvedAt": null,
            "resolution": null
          }
        }
      },
      {
        "type": "session",
        "session": {
          "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "agentId": "codex",
          "title": "Fix flaky upload test",
          "cwd": "/home/dev/app",
          "createdAt": 1798189331000,
          "updatedAt": 1798191130000,
          "phase": "needsApproval",
          "phaseAt": 1798191130000,
          "activeTurnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
          "activeTurnStartedAt": 1798191060000,
          "lastTurn": {
            "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
            "state": "completed",
            "endReason": "end_turn",
            "endedAt": 1798190172870
          },
          "open": {"approvals": 1, "questions": 0},
          "queued": 0,
          "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
          "unread": true,
          "seenAt": 1798191060000,
          "archived": false,
          "origin": "bridge",
          "lock": "here",
          "elsewhereAt": null,
          "listRev": 1862,
          "options": [
            {
              "id": "mode",
              "label": "Mode",
              "category": "mode",
              "type": "select",
              "value": "agent",
              "choices": [
                {
                  "value": "read-only",
                  "label": "Read-only",
                  "description": "Requires approval to edit files and access the internet.",
                  "access": "ask"
                },
                {
                  "value": "workspace-write",
                  "label": "Workspace access",
                  "description": "Edit workspace files; ask before writing outside the workspace or accessing the network.",
                  "access": "ask"
                },
                {
                  "value": "agent",
                  "label": "Auto review",
                  "description": "Only ask for actions detected as potentially unsafe",
                  "access": "auto"
                },
                {
                  "value": "agent-full-access",
                  "label": "Full access",
                  "description": "Unrestricted access to the internet and any file on your computer",
                  "access": "full"
                }
              ]
            },
            {
              "id": "model",
              "label": "Model",
              "category": "model",
              "type": "select",
              "value": "model-a",
              "choices": [
                {
                  "value": "model-a",
                  "label": "Model A",
                  "description": "Default model."
                },
                {
                  "value": "model-b",
                  "label": "Model B",
                  "description": "Smaller and faster."
                }
              ]
            },
            {
              "id": "reasoning_effort",
              "label": "Reasoning effort",
              "category": "effort",
              "type": "select",
              "value": "medium",
              "choices": [
                {
                  "value": "low",
                  "label": "Low",
                  "description": "Fast responses with lighter reasoning"
                },
                {
                  "value": "medium",
                  "label": "Medium",
                  "description": "Balances speed and reasoning depth for everyday tasks"
                },
                {
                  "value": "high",
                  "label": "High",
                  "description": "Greater reasoning depth for complex problems"
                }
              ]
            },
            {
              "id": "fast-mode",
              "label": "Speed",
              "category": "other",
              "type": "select",
              "value": "off",
              "choices": [
                {
                  "value": "off",
                  "label": "Standard",
                  "description": "Default speed, normal usage"
                },
                {
                  "value": "fast",
                  "label": "Fast",
                  "description": "1.5x speed, increased usage"
                }
              ]
            },
            {
              "id": "collaboration_mode",
              "label": "Collaboration mode",
              "category": "other",
              "type": "select",
              "value": "plan",
              "choices": [
                {"value": "default", "label": "Default"},
                {
                  "value": "plan",
                  "label": "Plan",
                  "description": "Plan before making changes",
                  "access": "plan"
                }
              ]
            }
          ],
          "commands": [
            {
              "name": "compact",
              "description": "Summarise the conversation to free context."
            },
            {
              "name": "review",
              "description": "Review uncommitted changes."
            },
            {
              "name": "plan",
              "description": "Switch to plan mode.",
              "hint": "what to plan"
            }
          ],
          "queue": {"held": null, "items": []},
          "can": {
            "send": true,
            "steer": true,
            "stop": true,
            "queue": true,
            "fork": true,
            "rename": true,
            "delete": true,
            "images": true,
            "release": true,
            "setOptions": true
          },
          "usage": {"used": 58210, "size": 200000},
          "history": {"state": "ready"}
        }
      }
    ]
  }
}
```

A sub-agent: a `tool` item of kind `agent`, and the sub-agent's own items, which name it in `parentItemId`.

<!-- fixture: session.event.subagent.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2241,
    "rev": 2243,
    "events": [
      {
        "type": "item",
        "item": {
          "id": "call_sub_41",
          "seq": 14,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "tool",
          "status": "running",
          "createdAt": 1798190404000,
          "title": "Explore the upload code",
          "text": "",
          "textBytes": 0,
          "truncated": false,
          "rev": 2242,
          "tool": {
            "kind": "agent",
            "name": "spawn_agent",
            "startedAt": 1798190404000,
            "endedAt": null,
            "locations": []
          }
        }
      },
      {
        "type": "item",
        "item": {
          "id": "msg_sub_1",
          "seq": 15,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "assistant",
          "status": "done",
          "createdAt": 1798190405000,
          "title": "Codex",
          "text": "Looking at src/upload.ts.",
          "textBytes": 25,
          "truncated": false,
          "rev": 2243,
          "parentItemId": "call_sub_41"
        }
      },
      {
        "type": "item",
        "item": {
          "id": "read-sub-1",
          "seq": 16,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "tool",
          "status": "done",
          "createdAt": 1798190405200,
          "title": "Read src/upload.ts",
          "text": "",
          "textBytes": 0,
          "truncated": false,
          "parentItemId": "call_sub_41",
          "rev": 2243,
          "tool": {
            "kind": "read",
            "name": "read_file",
            "startedAt": 1798190405200,
            "endedAt": 1798190405260,
            "locations": [{"path": "/home/dev/app/src/upload.ts"}]
          }
        }
      }
    ]
  }
}
```

What a call made for the person to look at: a generated picture, and a page that the agent also published.

<!-- fixture: session.event.made.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2243,
    "rev": 2245,
    "events": [
      {
        "type": "item",
        "item": {
          "id": "ig_1",
          "seq": 17,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "tool",
          "status": "done",
          "createdAt": 1798190410000,
          "title": "Image generation",
          "text": "",
          "textBytes": 0,
          "truncated": false,
          "rev": 2244,
          "tool": {
            "kind": "other",
            "name": "image_generation",
            "startedAt": 1798190410000,
            "endedAt": 1798190414000,
            "locations": [],
            "made": [
              {
                "kind": "image",
                "name": "cat.png",
                "path": "/home/dev/.clawdex/uploads/2d711642b726b044.png"
              }
            ]
          }
        }
      },
      {
        "type": "item",
        "item": {
          "id": "toolu_1",
          "seq": 18,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "tool",
          "status": "done",
          "createdAt": 1798190420000,
          "title": "Artifact",
          "text": "",
          "textBytes": 0,
          "truncated": false,
          "rev": 2245,
          "tool": {
            "kind": "other",
            "name": "Artifact",
            "startedAt": 1798190420000,
            "endedAt": 1798190424000,
            "locations": [],
            "made": [
              {
                "kind": "page",
                "name": "sales.html",
                "path": "/tmp/claude/sales.html",
                "url": "https://claude.ai/code/artifact/12ab"
              }
            ]
          }
        }
      }
    ]
  }
}
```

An agent that tries again to reach its model: one `notice` item per turn, replaced whole at every try. `attempt` counts the tries. `retryAt` is there only when the agent says when it will try next (OpenCode does, Codex does not). The turn stays `running`; the notice is the only sign that it is waiting.

<!-- fixture: session.event.retrying.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "session.event",
  "params": {
    "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
    "prev": 2245,
    "rev": 2246,
    "events": [
      {
        "type": "item",
        "item": {
          "id": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:x2",
          "seq": 13,
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "kind": "notice",
          "status": "done",
          "createdAt": 1798190409000,
          "title": "Trying again",
          "text": "Reconnecting... waiting for network",
          "textBytes": 35,
          "truncated": false,
          "rev": 2246,
          "notice": {"level": "warning", "code": "retrying", "attempt": 3}
        }
      }
    ]
  }
}
```

### 9.2 `sessions.changed`

`rev` (the list counter after this change), `sessions` (changed rows, whole), `removed` (ids of sessions that no longer exist). At most one frame every 300 ms; rows that changed several times appear once.

<!-- fixture: sessions.changed.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "sessions.changed",
  "params": {
    "rev": 1847,
    "sessions": [
      {
        "id": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
        "agentId": "codex",
        "title": "Fix flaky upload test",
        "cwd": "/home/dev/app",
        "createdAt": 1798189331000,
        "updatedAt": 1798190400012,
        "phase": "working",
        "phaseAt": 1798190400012,
        "activeTurnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
        "activeTurnStartedAt": 1798190400012,
        "lastTurn": {
          "id": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "state": "completed",
          "endReason": "end_turn",
          "endedAt": 1798190172870
        },
        "open": {"approvals": 0, "questions": 0},
        "queued": 0,
        "preview": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "unread": false,
        "seenAt": 1798190400012,
        "archived": false,
        "origin": "bridge",
        "lock": "here",
        "elsewhereAt": null,
        "listRev": 1847
      }
    ],
    "removed": []
  }
}
```

### 9.3 `request.changed`

`request` (Request). Sent when a request opens and when its state changes. The same request also appears as an item of kind `request` in its session's timeline; both carry the same object.

<!-- fixture: request.changed.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "request.changed",
  "params": {
    "request": {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "aboutItemId": "exec-9a3f77d1",
      "kind": "approval",
      "state": "open",
      "title": "touch approved.txt && echo approved",
      "detail": {
        "toolKind": "execute",
        "command": "touch approved.txt && echo approved",
        "cwd": "/home/dev/app"
      },
      "options": [
        {"optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once"},
        {
          "optionId": "accept_execpolicy_amendment",
          "name": "Yes, and don't ask again for commands that start with `touch approved.txt`",
          "kind": "allow_always"
        },
        {
          "optionId": "cancel",
          "name": "No, and tell Codex what to do differently",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798190403120,
      "resolvedAt": null,
      "resolution": null
    }
  }
}
```

An approval for a file change. `detail.paths` names the files; the patch is read with `item.read` from the item in `aboutItemId`:

<!-- fixture: request.changed.edit.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "request.changed",
  "params": {
    "request": {
      "id": "r_01KDA7QW5T8X1A4D7G0K3N6R9U",
      "sessionId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
      "agentId": "opencode",
      "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
      "aboutItemId": "call_e7b2",
      "kind": "approval",
      "state": "open",
      "title": "3 files",
      "detail": {
        "toolKind": "edit",
        "paths": ["src/upload.ts", "src/retry.ts", "test/upload.test.ts"]
      },
      "options": [
        {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
        {
          "optionId": "reject",
          "name": "Reject",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798217970000,
      "resolvedAt": null,
      "resolution": null
    }
  }
}
```

A question with a multiple-choice field and companion fields (the form OpenCode sends). Declining it ends the turn:

<!-- fixture: request.changed.question.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "request.changed",
  "params": {
    "request": {
      "id": "r_01KDA7RA9C2F5J8M1Q4T7W0Z3B",
      "sessionId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
      "agentId": "opencode",
      "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
      "aboutItemId": "call_7c1e",
      "kind": "question",
      "state": "open",
      "title": "Questions",
      "detail": {},
      "fields": [
        {
          "id": "q0",
          "label": "Color",
          "description": "Which color?",
          "type": "choice",
          "required": false,
          "options": [
            {"value": "Red", "label": "Red", "description": "Warm"},
            {"value": "Blue", "label": "Blue", "description": "Cold"}
          ],
          "otherFieldId": "q0_custom",
          "secret": false
        },
        {
          "id": "q0_custom",
          "label": "Color (other)",
          "description": "Type your own answer",
          "type": "text",
          "required": false,
          "secret": false
        },
        {
          "id": "q1",
          "label": "Sizes",
          "description": "Which sizes?",
          "type": "multi",
          "required": false,
          "options": [
            {"value": "S", "label": "S", "description": "Small"},
            {"value": "L", "label": "L", "description": "Large"}
          ],
          "otherFieldId": "q1_custom",
          "secret": false
        },
        {
          "id": "q1_custom",
          "label": "Sizes (other)",
          "description": "Add your own answer",
          "type": "text",
          "required": false,
          "secret": false
        }
      ],
      "declineEndsTurn": true,
      "createdAt": 1798218012000,
      "resolvedAt": null,
      "resolution": null
    }
  }
}
```

Answered from a shipped Expo app on the legacy socket. There is no device id:

<!-- fixture: request.changed.legacy.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "request.changed",
  "params": {
    "request": {
      "id": "r_01KDA7QF6H9L2P5S8V1Y4B7E0G",
      "sessionId": "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ",
      "agentId": "opencode",
      "turnId": "t_01KDA7T4J7P0R3V6X9Z2C5E8G1",
      "aboutItemId": "call_3f9a",
      "kind": "approval",
      "state": "answered",
      "title": "npm test",
      "detail": {"toolKind": "execute", "command": "npm test", "cwd": "/home/dev/app"},
      "options": [
        {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
        {
          "optionId": "reject",
          "name": "Reject",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798217920511,
      "resolvedAt": 1798217930000,
      "resolution": {"by": "client", "client": {"name": "Clawdex"}, "optionId": "once"}
    }
  }
}
```

The agent's process ended while the request was open:

<!-- fixture: request.changed.expired.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "request.changed",
  "params": {
    "request": {
      "id": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
      "agentId": "codex",
      "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
      "aboutItemId": "exec-9a3f77d1",
      "kind": "approval",
      "state": "expired",
      "title": "touch approved.txt && echo approved",
      "detail": {
        "toolKind": "execute",
        "command": "touch approved.txt && echo approved",
        "cwd": "/home/dev/app"
      },
      "options": [
        {"optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once"},
        {
          "optionId": "accept_execpolicy_amendment",
          "name": "Yes, and don't ask again for commands that start with `touch approved.txt`",
          "kind": "allow_always"
        },
        {
          "optionId": "cancel",
          "name": "No, and tell Codex what to do differently",
          "kind": "reject_once",
          "endsTurn": true
        }
      ],
      "createdAt": 1798190403120,
      "resolvedAt": 1798190415003,
      "resolution": {"by": "bridge"}
    }
  }
}
```

### 9.4 `agents.changed`

`agents` (the whole list). Sent when an agent's state, sign-in, quota or defaults change, and when the bridge has read an agent's session list for the first time (`listedAt` appears). The rows of that list are sent in `sessions.changed` before this notification, so a client that sees `listedAt` appear holds every row the agent has.

<!-- fixture: agents.changed.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "agents.changed",
  "params": {
    "agents": [
      {
        "id": "codex",
        "name": "Codex",
        "iconKey": "codex",
        "state": "crashed",
        "problem": {
          "code": "agent_crashed",
          "message": "Codex stopped unexpectedly. It starts again with your next message.",
          "action": {"kind": "restart", "label": "Restart Codex"}
        },
        "version": "0.180.0",
        "adapterVersion": "2.18.0",
        "experimental": false,
        "auth": {
          "state": "signedIn",
          "account": "ChatGPT",
          "methods": [
            {
              "id": "chat-gpt-device-code",
              "kind": "deviceCode",
              "label": "Sign in with ChatGPT",
              "fromPhone": true
            },
            {
              "id": "api-key",
              "kind": "apiKey",
              "label": "Use an API key",
              "fromPhone": false,
              "command": "codex login --with-api-key"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": true
        },
        "defaults": {"mode": null},
        "listedAt": 1798180202410,
        "quota": null
      },
      {
        "id": "opencode",
        "name": "OpenCode",
        "iconKey": "opencode",
        "state": "ready",
        "problem": null,
        "version": "2.6.7",
        "adapterVersion": null,
        "experimental": false,
        "auth": {
          "state": "unknown",
          "account": null,
          "methods": [
            {
              "id": "opencode-login",
              "kind": "terminal",
              "label": "Sign in from a terminal",
              "fromPhone": false,
              "command": "opencode auth login"
            }
          ]
        },
        "can": {
          "list": true,
          "follow": true,
          "steer": true,
          "fork": true,
          "delete": true,
          "rename": true,
          "images": true,
          "questions": true,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": 1798180203095,
        "quota": null
      },
      {
        "id": "claude",
        "name": "Claude",
        "iconKey": "claude",
        "state": "adapterMissing",
        "problem": {
          "code": "agent_adapter_missing",
          "message": "The Claude adapter is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Run on the computer",
            "command": "clawdex agents install claude"
          }
        },
        "version": "2.1.330",
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      },
      {
        "id": "cursor",
        "name": "Cursor",
        "iconKey": "cursor",
        "state": "notInstalled",
        "problem": {
          "code": "agent_not_installed",
          "message": "Cursor is not installed on this computer.",
          "action": {
            "kind": "command",
            "label": "Install Cursor",
            "command": "curl https://cursor.com/install -fsS | bash"
          }
        },
        "version": null,
        "adapterVersion": null,
        "experimental": true,
        "auth": {"state": "unknown", "account": null, "methods": []},
        "can": {
          "list": false,
          "follow": false,
          "steer": false,
          "fork": false,
          "delete": false,
          "rename": false,
          "images": false,
          "questions": false,
          "signOut": false
        },
        "defaults": {"mode": null},
        "listedAt": null,
        "quota": null
      }
    ]
  }
}
```

### 9.5 `bridge.changed`

`bridge` (the object `bridge.status` returns). Sent when an update becomes available, while an update or restart runs, and before the bridge shuts down.

<!-- fixture: bridge.changed.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "bridge.changed",
  "params": {
    "bridge": {
      "version": "6.0.0",
      "latestVersion": "6.0.1",
      "updateAvailable": true,
      "installKind": "publishedCli",
      "canUpdate": true,
      "canRestart": true,
      "update": {
        "jobId": "job_01KDA80Q2M",
        "state": "succeeded",
        "targetVersion": "6.0.1",
        "message": "Updated to 6.0.1. Restarting.",
        "startedAt": 1798218300000,
        "finishedAt": 1798218348000
      },
      "shuttingDown": true,
      "startedAt": 1798180200000,
      "clients": 2
    }
  }
}
```

### 9.6 `git.changed`

`cwd`, `status` (the object `git.status` returns). Sent after a Git call changed something and after a turn that changed files.

<!-- fixture: git.changed.notification -->
```json
{
  "jsonrpc": "2.0",
  "method": "git.changed",
  "params": {
    "cwd": "/home/dev/app",
    "status": {
      "cwd": "/home/dev/app",
      "topLevel": "/home/dev/app",
      "branch": "main",
      "detached": false,
      "upstream": "origin/main",
      "hasRemote": true,
      "clean": false,
      "ahead": 0,
      "behind": 0,
      "counts": {"staged": 0, "unstaged": 1, "untracked": 1},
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
        },
        {
          "path": "approved.txt",
          "originalPath": null,
          "indexStatus": "?",
          "worktreeStatus": "?",
          "staged": false,
          "unstaged": false,
          "untracked": true,
          "added": 0,
          "removed": 0
        }
      ],
      "truncated": false
    }
  }
}
```

## 10. How a client gets to a correct screen: snapshot, delta, resume

The client stores, per bridge: `instanceId`, `listRev`, the session rows, and per cached session its `rev`, turns and items.

**Connect**

1. Open `GET /v2/rpc` with the bearer token. On a failed upgrade use the table in section 3.3; do not retry a 401, 403 or 404 in a loop.
2. Send `hello`. Include `resume` if an `instanceId` is stored. Requests of the outbox may be written right behind it.
3. Read `bridge.instanceId`. If it differs from the stored one: forget every stored `rev`, `listRev` and cursor, and keep cached content only as a placeholder until fresh state arrives. A queue does not survive a bridge restart, so every message of the outbox that was acknowledged as `queued` is in doubt: it may have run before the restart or it may be lost. Mark it "not confirmed". When its session has been opened (step 8), a turn or a `user` item with its `messageId` settles it as sent. If there is none, show "Not sent" with "Send again". Sending again with the same `messageId` is safe in every case: if the message did start a turn, the bridge answers `duplicate: true`.
4. Apply `sessions`. `mode` `snapshot`: replace the list with `sessions.sessions`; fetch further pages with `sessions.list` and `nextCursor` when the person scrolls. One exception: for every agent in `agents` that has no `listedAt`, keep the cached rows of that agent as placeholders, marked as not confirmed. Its sessions have not been read yet, so their absence says nothing, and an empty list is then "loading", not "no sessions". When a later `agents.changed` shows `listedAt` for that agent, drop its placeholders that no row has confirmed. `mode` `delta`: upsert the rows by `id`, remove the ids in `removed`, keep the list cursor. Store `sessions.rev` as `listRev`.
5. Replace the set of open requests with `requests`.
6. Replace the agent list with `agents`.

**Open a session**

7. For every session on screen call `session.open`. Send `have.rev` only if step 3 kept it. `not_found` is final only when the session's agent has `listedAt`. Otherwise keep the cached copy on screen and call again after the next `agents.changed`.
8. Apply the response. `snapshot` with `history.state` `ready`: replace turns and items of that session with the result and store `before`. `snapshot` with any other `history.state`: keep the cached turns and items, mark them as not current and show `history.message` when there is one; after `loading` a `reset` event follows. `delta`: upsert `turns` and `items` as in step 11. In every case replace the session detail (but keep the lists that a delta leaves out, 8.3), replace the session's open requests with `requests`, and store `rev`.

**Stay correct**

9. For each `session.event`: if `prev` is not the stored `rev`, discard the frame and go to step 7 for that session (with `have.rev`). Otherwise apply the events in order and store `rev`.
10. For each `sessions.changed`: upsert rows, remove ids, store `rev` as `listRev`. Ignore a row whose `listRev` is lower than the one held. Do not copy a row into the detail of an open session: a `session` event brings the same change (section 5, rule 3).
11. Storing turns and items, wherever they come from (an event, a delta answer, a history page): upsert by `id` and keep the copy with the higher `rev`. Order items by `seq`. An item whose `seq` is lower than the lowest `seq` the client holds lies in a part of the timeline that is not loaded: drop it; the page that covers it brings the current copy. This happens when an old background command ends or an old request is answered. The request itself is never lost this way, because requests are stored on their own (step 12).
12. For each `request.changed`: store the request by `id`. Never replace a request that is not `open` with one that is `open`.
13. For a `delta` event on `text`: let `n` be the number of bytes the client holds for the item's text. `offset == n`: append. `offset < n`: drop the first `n - offset` bytes of the delta's text (cut on a character boundary) and append the rest. `offset > n`: the client's copy has a hole; mark it as incomplete, keep appending for display, and call `item.read` when the person opens the item. For a `delta` on `output` the client holds a tail, not the whole: let `n` be `output.bytes` as last known plus the bytes appended since. The same three cases apply; after appending, keep only the last `limits.outputTailBytes`, and set `output.bytes` to `offset` plus the length of the delta. An `item` event replaces what deltas built, with one exception: when it has `truncated: true` and the client holds at least `textBytes` bytes of that text without a hole, the client keeps its own text and takes every other field. Otherwise the end of a long answer would vanish from the screen at the moment it is complete.
14. On `reset`: forget the session's `rev`, items, turns and history cursor, then step 7 without `have`.
15. Seen. While a session is on screen and the app is in front, call `session.seen` without `at` after each turn that ends and each request that opens, at most once every 2 s, and once when the session comes on screen. `unread` turns true for a moment in between; that is expected.

**Leave and come back**

16. When a session leaves the screen, call `session.leave`: the rows of the list tell how it goes on, and with `have.rev` it costs little to open it again. An app that switches back and forth can wait a few seconds first. When the app goes to the background, call `client.setState {foreground: false}`; the system will close the socket soon after. If the socket is still alive when the app comes back, call `client.setState {foreground: true}`.
17. When the socket dies, reconnect with back-off (1 s, 2 s, 5 s, then every 10 s) and start at step 1. Nothing is replayed: step 2 and step 7 return what changed, or a snapshot when too much changed.

**Send**

18. Give every message a `messageId` before the first attempt and show it at once as a local row.
19. Call `session.send`. On a response, replace the local row by the item or queue item it names; if neither has arrived yet (section 5, rule 8), keep the local row until an item or a queue item with that `messageId` does. On an error, keep the row and show the error's `message` with the actions the code allows. A queued message that leaves `queue.items` in a `session` event, with no turn of its `messageId` in the same frame or before it, was taken out of the queue by another device: mark the local row "Removed from the queue" and offer to send it again with a new `messageId`.
20. If the socket dies before the response, send the same call again after reconnecting. `duplicate: true` means the first attempt arrived, and `disposition` says what became of it. Do not repeat a send or a create that is older than `limits.messageIdTtlMs` without asking the person: the bridge has forgotten the id and would run it a second time. To run the message of a failed turn again, use a new `messageId`.

**Requests**

21. Call `request.resolve`. `applied: true`: done. `applied: false`: show what `request.resolution` says ("Answered on another device", "Withdrawn"). A repeat after a lost response is safe.

Scenario files show these steps as frame sequences:

`scenario.resume-after-gap.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `hello` request 1 | New socket, same bridge instance. The client kept listRev 1841 and rev 2207 for the open chat. A send was on its way when the old socket died. |
| 2 | bridge | response 1 | instanceId is unchanged, so the stored revs are valid. Two rows changed. nextCursor is null in a delta and means nothing. |
| 3 | client | `session.open` request 2 |  |
| 4 | bridge | response 2 | Only objects changed after rev 2207. The lost send did arrive: its turn and its user item are here. This response is the cut: the next event has prev 2232. |
| 5 | client | `session.send` request 3 | The outbox repeats the send whose response was lost. |
| 6 | bridge | response 3 | duplicate: the first attempt started turn T2. Nothing is sent to the agent again. |
| 7 | bridge | `session.event` rev 2232 -> 2233: turn | Live events continue. prev equals the rev the client holds. |

`scenario.resume-after-bridge-restart.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `hello` request 1 | The bridge was restarted while the phone was away. The outbox holds a send whose response never came. |
| 2 | bridge | response 1 | instanceId differs: the client drops every stored rev and cursor. codex and opencode have listedAt, so their rows replace the cached ones. |
| 3 | client | `session.open` request 2 | No have, because the instance changed. |
| 4 | bridge | response 2 | Content comes back from the agent. Turn ids, times and endings come from the bridge's turn ledger. The outbox message is settled: a turn carries its messageId. |

`scenario.bridge-starting.json`: a client that reconnects one second after a bridge restart, before any agent has been asked for its sessions.

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `hello` request 141 | One second after the bridge was restarted, for example by an update. |
| 2 | bridge | response 141 | A new instanceId. No agent has listedAt, so the empty list means loading: the client keeps its cached rows as placeholders. |
| 3 | client | `session.open` request 142 | The chat that was on screen. |
| 4 | bridge | error 142: `not_found` | Not final: codex has no listedAt yet. The cached chat stays on screen. |
| 5 | bridge | `sessions.changed` | The sessions of codex, read from the agent. |
| 6 | bridge | `agents.changed` | codex has listedAt now, and its rows came first. Cached rows of codex that no row confirmed are dropped. |
| 7 | client | `session.open` request 143 |  |
| 8 | bridge | response 143 |  |

`scenario.history-loading.json`: a session whose history takes longer than the wait of `session.open`.

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.open` request 131 | The first open of this chat on this bridge instance. The agent is slow to read it. |
| 2 | bridge | response 131 | After 5 s the bridge answers with what it has. The client keeps its cached copy on screen and marks it as not current. |
| 3 | bridge | `session.event` rev 1 -> 2: reset | The read has ended. |
| 4 | client | `session.open` request 132 | No have after a reset. |
| 5 | bridge | response 132 | history.state is ready: this snapshot replaces the cached copy. |

## 11. Paging and large content

| Content | Inline | On demand |
|---|---|---|
| Session list | First page of 50 in `hello` | `sessions.list` with `nextCursor` |
| Timeline | Newest items, at most `limit` and one frame | `session.history` with `before` |
| Assistant, thought and user text | Up to `inlineTextBytes` (65,536); then `truncated: true` and the first part | `item.read` part `text` |
| Command output | `output.tail`: the last `outputTailBytes` (8,192) at most, plus `bytes` and `truncated` | `item.read` part `output`; the bridge keeps the last `outputKeepBytes` (1 MiB) per command |
| File changes | Per file: path, change, added and removed lines | `item.read` part `diff` with `path`: one unified patch per file, at most `diffBytes` |
| Tool input | Up to 8 KiB as JSON text | `item.read` part `input` |
| Message text in `user.content` and in queue items | Up to `blockTextBytes` (4,096) per text block; then `truncated: true` on the block | For a `user` item: `Item.text` and `item.read`. For a queued message: none |
| Images and files | Path, name, type, size, pixel size | `GET /v2/files` |
| Uncommitted changes | `git.status` with line counts per file | `git.diff` per file |

Rules:

- Open requests do not depend on paging: `session.open` returns every open request of the session in `requests`, and `hello` and `request.changed` carry them too.
- A snapshot and a history page hold items that follow each other without a hole. A client's loaded part of a timeline is therefore one stretch: from the lowest `seq` it holds to the newest item.
- Cursors are opaque and valid for the life of the bridge instance. A cursor from another instance, or from a timeline that was reset since, answers `cursor_expired`; the client then starts again from the top (`session.open`, or `sessions.list` without a cursor).
- When the bridge has to rebuild a timeline, item ids made by agents stay the same, turn ids stay the same for turns the bridge ran, and the session gets a `reset` event.

## 12. Uploads and downloads over HTTP

File bytes travel over HTTP, never over the socket. Both endpoints need the bearer token.

### 12.1 `POST /v2/uploads`

The request body is the raw file.

| Header | Req | Meaning |
|---|---|---|
| `Authorization` | yes | `Bearer <token>` |
| `Content-Type` | yes | The file's media type. |
| `Content-Length` | yes | Chunked bodies are refused with 411. |
| `X-Upload-Id` | yes | A UUID made by the client. A repeat with the same id returns the stored upload with `duplicate: true` and stores nothing new. |
| `X-File-Name` | no | The file's name, percent-encoded UTF-8. Default `upload`. The bridge strips folders and unsafe characters. |

| Response field | Type | Meaning |
|---|---|---|
| `uploadId` | string | Use it in a content block `{"type":"upload","uploadId":"..."}` or in `voice.transcribe`. |
| `path` | string | Where the file is on the computer. Agents read it from there. |
| `name`, `mime`, `bytes` | | |
| `kind` | string | `image`, `audio`, `file`. |
| `width`, `height` | integer, opt | For images the bridge can measure (PNG, JPEG, GIF, WebP). |
| `duplicate` | bool | |

Status codes: 201 (stored), 200 (repeat), 400 `invalid_params`, 401, 408 `timeout` (the body stopped arriving for 30 s), 411 `invalid_params` (no `Content-Length`), 413 `too_large` (above `limits.uploadBytes`, 25 MiB), 500 `internal` (the file could not be stored, for example on a full disk), 503 `bridge_shutting_down`. Uploads live in the bridge's attachment folder and are deleted after 30 days.

<!-- fixture: http.upload -->
```json
{
  "request": {
    "method": "POST",
    "path": "/v2/uploads",
    "headers": {
      "Authorization": "Bearer <token>",
      "Content-Type": "image/png",
      "Content-Length": "48213",
      "X-Upload-Id": "8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c",
      "X-File-Name": "screenshot.png"
    },
    "bodyBytes": 48213
  },
  "response": {
    "status": 201,
    "headers": {"Content-Type": "application/json"},
    "body": {
      "uploadId": "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c",
      "path": "/home/dev/.clawdex-mobile-attachments/2026-12/u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c-screenshot.png",
      "name": "screenshot.png",
      "mime": "image/png",
      "bytes": 48213,
      "kind": "image",
      "width": 1170,
      "height": 2532,
      "duplicate": false
    }
  }
}
```

<!-- fixture: http.upload.too_large -->
```json
{
  "request": {
    "method": "POST",
    "path": "/v2/uploads",
    "headers": {
      "Authorization": "Bearer <token>",
      "Content-Type": "video/mp4",
      "Content-Length": "73400320",
      "X-Upload-Id": "1d2e3f4a-5b6c-4d7e-8f9a-0b1c2d3e4f5a",
      "X-File-Name": "recording.mp4"
    },
    "bodyBytes": 0
  },
  "response": {
    "status": 413,
    "headers": {"Content-Type": "application/json"},
    "body": {
      "error": {
        "code": "too_large",
        "message": "Attachments can be at most 25 MiB.",
        "retryable": false,
        "limit": 26214400
      }
    }
  }
}
```

### 12.2 `GET /v2/files` and `HEAD /v2/files`

Returns a file from the computer: an uploaded attachment, an image an agent mentioned, or a source file for the file viewer.

| Query or header | Req | Meaning |
|---|---|---|
| `path` | yes | Absolute path, percent-encoded. |
| `Authorization` | yes | |
| `Range` | no | One byte range. The answer is 206 with `Content-Range`, or 416 `invalid_params` when the range lies outside the file. |
| `If-None-Match` | no | The `ETag` of a cached copy. The answer is 304 when it still matches. |
| `maxPixel` | no | A picture is wanted for a place this many pixels wide and high at most, from 1 to 8,192. See below. |
| `Accept-Encoding` | no | With `gzip`, text of 1 KiB to 8 MiB is packed (`Content-Encoding: gzip`), unless a range is asked for. |

| Response header | Meaning |
|---|---|
| `Content-Type` | Detected from the content. Text files are `text/plain; charset=utf-8`. |
| `Content-Length` | Always present. `HEAD` returns it without a body, so the client can decide before downloading. |
| `ETag`, `Last-Modified` | Derived from size and modification time, the `ETag` also from `maxPixel`. A packed answer has the same tag as a weak one (`W/"..."`); both match. |
| `Accept-Ranges` | `bytes` |
| `Cache-Control` | `private, max-age=0, must-revalidate`: cache, but ask with `If-None-Match`. |
| `X-Clawdex-Binary` | `1` when the first 8 KiB hold a NUL byte or are not UTF-8, else `0`. |
| `X-Image-Width`, `X-Image-Height` | For images the bridge can measure. |

Which paths are served:

- With `bridge.allowOutsideRoot` true (the operator's default): any regular file the bridge's user can read, as with today's folder listing.
- With it false: only files under `bridge.root`, under the folder of a known session, or in the attachment folder. Anything else is 403 `path_outside_root`.
- Never, in either mode: the bridge's own state folder (`~/.clawdex`) and its environment file. These hold the token and saved credentials.
- Folders are 400 `invalid_params`, and so is a request without `path`. Files above `limits.fileBytes` (64 MiB) are 413 `too_large`. A disk that does not answer in time is 408 `timeout`.

Smaller pictures. With `maxPixel` the bridge scales a PNG, JPEG or WebP picture down so that its longer side has at most that many pixels, turned the way its camera data say, and sends it as a JPEG, or as a PNG when something in it is transparent. `Content-Type`, `Content-Length` and the size headers are then those of the smaller picture. It sends the file as it is when that is at most 96 KiB, when it moves (GIF), when it is of another kind or cannot be read, when it has more than 64 million pixels, and when the result would not be at least a tenth smaller. So a client looks at `Content-Type`, not at the name of the file. A bridge that does not know `maxPixel` sends the file as it is. An app shows such a picture in a row of the chat and asks for the whole file when the person opens it.

<!-- fixture: http.file -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/files?path=%2Fhome%2Fdev%2Fapp%2Fdocs%2Fchart.png",
    "headers": {"Authorization": "Bearer <token>"}
  },
  "response": {
    "status": 200,
    "headers": {
      "Content-Type": "image/png",
      "Content-Length": "20480",
      "ETag": "\"5f1c-67c0a1b2\"",
      "Last-Modified": "Fri, 25 Dec 2026 09:15:02 GMT",
      "Accept-Ranges": "bytes",
      "Cache-Control": "private, max-age=0, must-revalidate",
      "X-Clawdex-Binary": "1",
      "X-Image-Width": "800",
      "X-Image-Height": "600"
    },
    "bodyBytes": 20480
  }
}
```

<!-- fixture: http.file.preview -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/files?path=%2Fhome%2Fdev%2Fapp%2Fdocs%2Fchart.png&maxPixel=1200",
    "headers": {
      "Authorization": "Bearer <token>"
    }
  },
  "response": {
    "status": 200,
    "headers": {
      "Content-Type": "image/jpeg",
      "Content-Length": "148302",
      "ETag": "\"1f4a10-67c0a1b2-1200\"",
      "Last-Modified": "Fri, 25 Dec 2026 09:15:02 GMT",
      "Accept-Ranges": "bytes",
      "Cache-Control": "private, max-age=0, must-revalidate",
      "X-Clawdex-Binary": "1",
      "X-Image-Width": "1200",
      "X-Image-Height": "780"
    },
    "bodyBytes": 148302
  }
}
```

<!-- fixture: http.file.range -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/files?path=%2Fhome%2Fdev%2Fapp%2Fsrc%2Fupload.ts",
    "headers": {"Authorization": "Bearer <token>", "Range": "bytes=0-1023"}
  },
  "response": {
    "status": 206,
    "headers": {
      "Content-Type": "text/plain; charset=utf-8",
      "Content-Length": "1024",
      "Content-Range": "bytes 0-1023/5310",
      "ETag": "\"14be-67c0a1f0\"",
      "Accept-Ranges": "bytes",
      "Cache-Control": "private, max-age=0, must-revalidate",
      "X-Clawdex-Binary": "0"
    },
    "bodyBytes": 1024
  }
}
```

<!-- fixture: http.file.not_modified -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/files?path=%2Fhome%2Fdev%2Fapp%2Fdocs%2Fchart.png",
    "headers": {"Authorization": "Bearer <token>", "If-None-Match": "\"5f1c-67c0a1b2\""}
  },
  "response": {"status": 304, "headers": {"ETag": "\"5f1c-67c0a1b2\""}, "bodyBytes": 0}
}
```

<!-- fixture: http.file.outside_root -->
```json
{
  "request": {
    "method": "GET",
    "path": "/v2/files?path=%2Fetc%2Fpasswd",
    "headers": {"Authorization": "Bearer <token>"}
  },
  "response": {
    "status": 403,
    "headers": {"Content-Type": "application/json"},
    "body": {
      "error": {
        "code": "path_outside_root",
        "message": "The bridge does not give access to /etc/passwd.",
        "retryable": false,
        "path": "/etc/passwd",
        "root": "/home/dev"
      }
    }
  }
}
```

### 12.3 HTTP error bodies

Errors under `/v2/` answer `{"error":{"code":"<word>","message":"<sentence>","retryable":<bool>,...}}` with the codes of section 14. The status follows the word: `invalid_params` 400 (411 when its `field` is `Content-Length`, 416 when it is `Range`), `path_outside_root` 403, `path_not_found` 404, `timeout` 408, `too_large` 413, `bridge_shutting_down` 503, any other word 500. The one exception is 401, which keeps the body older clients know (section 2).

`scenario.upload-and-send.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | HTTP POST /v2/uploads -> 201 | The body is the raw file. The response names the upload. |
| 2 | client | `session.send` request 101 |  |
| 3 | bridge | `session.event` rev 2231 -> 2232: turn, item, session | The item's text is the message text. user.content carries the image's path and size; the app fetches the bytes from GET /v2/files. |
| 4 | bridge | response 101 |  |

## 13. Idempotent calls

| Call | Key | Kept for | Repeat returns |
|---|---|---|---|
| `session.send` | `messageId` | 24 h (`messageIdTtlMs`); across bridge restarts for messages that started a turn or were steered | What became of the message, `duplicate: true` |
| `session.create`, `session.fork` | `createId` | 24 h, across bridge restarts | The same session, `duplicate: true` |
| `POST /v2/uploads` | `X-Upload-Id` | The life of the upload | The stored upload, `duplicate: true` |
| `request.resolve` | `requestId` | The life of the bridge instance | `applied: false` and the request as it is |
| `push.register` | `deviceId` | Until unregistered | Replaces the registration |
| `session.stop`, `session.leave`, `session.seen`, `session.archive`, `session.rename`, `queue.update`, `agents.trustFolder` | | | The same end state |

A queued message does not survive a bridge restart. After a restart the client sees a new `instanceId` and an empty queue, looks for its queued messages among the turns (section 10, step 3), and the person can send the ones that did not run again with the same `messageId`.

A client repeats a send or a create by itself only while it is younger than `messageIdTtlMs`. After that it asks.

## 14. Errors

`error.message` is always a sentence the app can show as it is. The table says what else the app should do.

| `data.code` | When | What the app shows or does |
|---|---|---|
| `method_not_found` | Unknown method (numeric code -32601). | Treat the feature as missing. |
| `invalid_params` | Bad or missing parameters (numeric code -32602). `data.field` names one. | A bug: log it, show a generic failure. |
| `invalid_request` | The frame is not JSON, or it has no usable `id` (numeric code -32700). The error frame's `id` is `null`. | A bug: log it. |
| `hello_required` | A request before `hello`. | Send `hello`. |
| `protocol_unsupported` | No common protocol number. `data.supported` is the bridge's range; `data.side` is `bridge_too_old` or `app_too_old`. | The message, with the matching update action. |
| `not_found` | The thing named is not known. `data.what` is `session`, `item`, `request`, `agent` or `part`. | Remove it from the screen. One exception: a session of an agent whose list has not been read yet (section 10, step 7). |
| `folder_untrusted` | The folder has settings of its own for this agent, and nobody has decided to trust them. `data.agentId`, `data.root` (the project root), `data.files` (what was found, at most 20 files, relative to the root; one that lies above the root starts with `../`). Nothing was handed to the agent. | Show the files and ask. On "Trust": `agents.trustFolder`, then repeat the call. |
| `cursor_expired` | A paging cursor is from another bridge instance, or from a timeline that was reset since. | No message. Start again from the top: `session.open`, or `sessions.list` without a cursor. |
| `turn_running` | The call needs a session without a running turn (`session.release`). | The message. |
| `session_gone` | The agent no longer has the session. | Keep the cached history readable, disable the composer, offer a new chat. |
| `agent_not_installed` | The agent's program was not found. | The message and `data.action.command` to run on the computer. |
| `agent_unsupported_version` | The agent's program is too old. `data.found`, `data.needed`. | The message and the command. |
| `agent_adapter_missing` | The agent's adapter is not installed. | The message and the command. |
| `agent_disabled` | The operator turned the agent off. | The message. |
| `agent_signed_out` | The agent needs a sign-in. | The sign-in sheet (`agents.signIn`), or the command for terminal methods. |
| `agent_crashed` | The agent's process ended. Retryable. | "Try again": the next call starts it. |
| `agent_unresponsive` | The agent did not answer in time. Retryable. | The message and "Restart" (`agents.restart`). |
| `agent_error` | The agent answered with an error the bridge has no better code for. `data.agentCode`. | The message. |
| `quota_exceeded` | The agent's usage limit is reached. Retryable. `data.retryAt` when known. | "Limited until ..." |
| `session_open_elsewhere` | Another program holds the agent's session for writing. Retryable. `data.retryAfterMs`, `data.actions`: `retry`, `fork`. | The message with "Try again" and "Continue in a copy". |
| `session_active_elsewhere` | The session was active in another client a moment ago. Retryable. `data.elsewhereAt`, `data.actions`: `force`. | Ask, then repeat with `force: true`. |
| `option_rejected` | The agent did not apply an option at creation. `data.optionId`, `data.value`. | The message. Nothing was created. |
| `option_unknown` | `optionId` is not one of the request's options. `data.requestId`. | Refresh the request. |
| `invalid_answer` | A required field is missing or has the wrong type. `data.requestId`, `data.field`. | Mark the field. |
| `not_supported` | The agent or this bridge cannot do it. `data.capability`. | Hide the action; show the message if it was explicit. |
| `cwd_invalid` | The folder does not exist or is not a folder. `data.cwd`. | The message. |
| `path_outside_root` | The path is outside what the operator allows. `data.path`, `data.root`. | The message. |
| `path_not_found` | No such file or folder. `data.path`. | The message. |
| `terminal_disabled` | Terminal commands are off. | Hide the terminal. |
| `command_not_allowed` | The command is not on the allow-list. `data.command`, `data.allowed`. | The message. |
| `not_a_git_repo` | The folder is not a repository. `data.cwd`. | The empty state of the Git screen. |
| `too_large` | A frame, a message, an upload or a file is above a limit. `data.limit`. | The message. |
| `timeout` | A command, a Git call, the disk, an upload that stopped arriving or the transcription service took too long. Retryable. `data.timeoutMs`. | The message with "Try again". |
| `upload_not_found` | The upload id is unknown or expired. `data.uploadId`. | Ask to attach the file again. |
| `transcription_unavailable` | Voice transcription is not configured. | Hide dictation through the bridge. |
| `bridge_shutting_down` | The bridge is stopping. Retryable, `data.retryAfterMs`. | Reconnect, then repeat. |
| `internal` | A bug in the bridge, or a failure of the computer that has no word of its own (a full disk, a transcription service that fails); the sentence says which. Retryable. | The message. |

Codes that appear only in `Turn.error.code`: `refused` (the agent refused the request), `output_limit` (the agent hit its output limit), `request_limit` (the agent hit its request limit for one turn), `provider_error` (the agent's model provider failed), `bridge_restarted`, and from the table above `agent_crashed`, `agent_unresponsive`, `agent_signed_out`, `agent_error`, `quota_exceeded`, `session_open_elsewhere`, `option_rejected` (a mode change that was waiting for this turn was refused by the agent; nothing was sent to it), `folder_untrusted`, `cwd_invalid`. Of the first five, `provider_error` and `bridge_restarted` are retryable; `refused`, `output_limit` and `request_limit` are not.

`retryable` follows from the word: it is true for the rows that say "Retryable" and false for the others. One exception: `provider_error` is not retryable when the agent's error says that the context is full or that the request is not valid.

An unknown code is shown with its `message`; `retryable` decides whether a retry button appears.

<!-- fixture: error.method_not_found -->
```json
{
  "jsonrpc": "2.0",
  "id": 9001,
  "error": {
    "code": -32601,
    "message": "Unknown method: session.teleport",
    "data": {"code": "method_not_found", "retryable": false}
  }
}
```

<!-- fixture: error.invalid_params -->
```json
{
  "jsonrpc": "2.0",
  "id": 9002,
  "error": {
    "code": -32602,
    "message": "sessionId is required.",
    "data": {"code": "invalid_params", "retryable": false, "field": "sessionId"}
  }
}
```

<!-- fixture: error.invalid_request -->
```json
{
  "jsonrpc": "2.0",
  "id": null,
  "error": {
    "code": -32700,
    "message": "That frame is not valid JSON.",
    "data": {"code": "invalid_request", "retryable": false}
  }
}
```

<!-- fixture: error.hello_required -->
```json
{
  "jsonrpc": "2.0",
  "id": 9003,
  "error": {
    "code": -32000,
    "message": "Send hello before any other request.",
    "data": {"code": "hello_required", "retryable": false}
  }
}
```

<!-- fixture: error.protocol_unsupported -->
```json
{
  "jsonrpc": "2.0",
  "id": 9004,
  "error": {
    "code": -32000,
    "message": "This bridge is older than the app. Run `clawdex update` on the computer.",
    "data": {
      "code": "protocol_unsupported",
      "retryable": false,
      "supported": {"min": 1, "max": 1},
      "side": "bridge_too_old"
    }
  }
}
```

<!-- fixture: error.not_found -->
```json
{
  "jsonrpc": "2.0",
  "id": 9005,
  "error": {
    "code": -32000,
    "message": "This chat is not on the computer any more.",
    "data": {"code": "not_found", "retryable": false, "what": "session"}
  }
}
```

<!-- fixture: error.folder_untrusted -->
```json
{
  "jsonrpc": "2.0",
  "id": 9034,
  "error": {
    "code": -32000,
    "message": "This folder has its own Codex settings (.codex/config.toml). Trust them to go on.",
    "data": {
      "code": "folder_untrusted",
      "retryable": false,
      "agentId": "codex",
      "root": "/home/dev/app",
      "files": [".codex/config.toml"]
    }
  }
}
```

<!-- fixture: error.cursor_expired -->
```json
{
  "jsonrpc": "2.0",
  "id": 9035,
  "error": {
    "code": -32000,
    "message": "That page is no longer available. Load the list again.",
    "data": {"code": "cursor_expired", "retryable": false}
  }
}
```

<!-- fixture: error.turn_running -->
```json
{
  "jsonrpc": "2.0",
  "id": 9036,
  "error": {
    "code": -32000,
    "message": "Wait until the turn has ended, or stop it first.",
    "data": {
      "code": "turn_running",
      "retryable": false,
      "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"
    }
  }
}
```

<!-- fixture: error.session_gone -->
```json
{
  "jsonrpc": "2.0",
  "id": 9006,
  "error": {
    "code": -32000,
    "message": "The agent no longer has this chat. You can still read what is cached here.",
    "data": {"code": "session_gone", "retryable": false}
  }
}
```

<!-- fixture: error.agent_not_installed -->
```json
{
  "jsonrpc": "2.0",
  "id": 9007,
  "error": {
    "code": -32000,
    "message": "OpenCode is not installed on this computer.",
    "data": {
      "code": "agent_not_installed",
      "retryable": false,
      "agentId": "opencode",
      "action": {
        "kind": "command",
        "label": "Install OpenCode",
        "command": "curl -fsSL https://opencode.ai/install | bash"
      }
    }
  }
}
```

<!-- fixture: error.agent_unsupported_version -->
```json
{
  "jsonrpc": "2.0",
  "id": 9008,
  "error": {
    "code": -32000,
    "message": "Codex 0.150.0 is too old. Version 0.166.0 or newer is needed.",
    "data": {
      "code": "agent_unsupported_version",
      "retryable": false,
      "agentId": "codex",
      "found": "0.150.0",
      "needed": "0.166.0",
      "action": {
        "kind": "command",
        "label": "Update Codex",
        "command": "npm i -g @openai/codex@latest"
      }
    }
  }
}
```

<!-- fixture: error.agent_adapter_missing -->
```json
{
  "jsonrpc": "2.0",
  "id": 9009,
  "error": {
    "code": -32000,
    "message": "The Claude adapter is not installed on this computer.",
    "data": {
      "code": "agent_adapter_missing",
      "retryable": false,
      "agentId": "claude",
      "action": {
        "kind": "command",
        "label": "Run on the computer",
        "command": "clawdex agents install claude"
      }
    }
  }
}
```

<!-- fixture: error.agent_disabled -->
```json
{
  "jsonrpc": "2.0",
  "id": 9010,
  "error": {
    "code": -32000,
    "message": "Claude is turned off on this bridge.",
    "data": {"code": "agent_disabled", "retryable": false, "agentId": "claude"}
  }
}
```

<!-- fixture: error.agent_signed_out -->
```json
{
  "jsonrpc": "2.0",
  "id": 9011,
  "error": {
    "code": -32000,
    "message": "Codex is signed out on this computer.",
    "data": {
      "code": "agent_signed_out",
      "retryable": false,
      "agentId": "codex",
      "action": {"kind": "signIn", "label": "Sign in"}
    }
  }
}
```

<!-- fixture: error.agent_crashed -->
```json
{
  "jsonrpc": "2.0",
  "id": 9012,
  "error": {
    "code": -32000,
    "message": "Codex stopped unexpectedly. Send again to restart it.",
    "data": {"code": "agent_crashed", "retryable": true, "agentId": "codex"}
  }
}
```

<!-- fixture: error.agent_unresponsive -->
```json
{
  "jsonrpc": "2.0",
  "id": 9013,
  "error": {
    "code": -32000,
    "message": "Codex did not answer in time.",
    "data": {
      "code": "agent_unresponsive",
      "retryable": true,
      "agentId": "codex",
      "action": {"kind": "restart", "label": "Restart Codex"}
    }
  }
}
```

<!-- fixture: error.agent_error -->
```json
{
  "jsonrpc": "2.0",
  "id": 9014,
  "error": {
    "code": -32000,
    "message": "The agent refused this change: model-c is not available for this account.",
    "data": {"code": "agent_error", "retryable": false, "agentId": "codex", "agentCode": -32603}
  }
}
```

<!-- fixture: error.quota_exceeded -->
```json
{
  "jsonrpc": "2.0",
  "id": 9015,
  "error": {
    "code": -32000,
    "message": "You have reached the Codex usage limit. It resets at 19:00.",
    "data": {"code": "quota_exceeded", "retryable": true, "agentId": "codex", "retryAt": 1798225200000}
  }
}
```

<!-- fixture: error.session_open_elsewhere -->
```json
{
  "jsonrpc": "2.0",
  "id": 9016,
  "error": {
    "code": -32000,
    "message": "This chat is open in another Codex client. Close it there, wait a minute, then send again.",
    "data": {
      "code": "session_open_elsewhere",
      "retryable": true,
      "retryAfterMs": 60000,
      "sessionId": "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40",
      "actions": ["retry", "fork"]
    }
  }
}
```

<!-- fixture: error.session_active_elsewhere -->
```json
{
  "jsonrpc": "2.0",
  "id": 9017,
  "error": {
    "code": -32000,
    "message": "This chat was active in another client a moment ago. Send anyway?",
    "data": {
      "code": "session_active_elsewhere",
      "retryable": true,
      "sessionId": "opencode:ses_d5540c21a7f3QmT8Ks19LpXeRb",
      "elsewhereAt": 1798218100000,
      "actions": ["force"]
    }
  }
}
```

<!-- fixture: error.option_rejected -->
```json
{
  "jsonrpc": "2.0",
  "id": 9018,
  "error": {
    "code": -32000,
    "message": "Codex did not accept mode \"read-only\". The chat was not created.",
    "data": {"code": "option_rejected", "retryable": false, "optionId": "mode", "value": "read-only"}
  }
}
```

<!-- fixture: error.option_unknown -->
```json
{
  "jsonrpc": "2.0",
  "id": 9019,
  "error": {
    "code": -32000,
    "message": "That choice is no longer offered for this request.",
    "data": {"code": "option_unknown", "retryable": false, "requestId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6"}
  }
}
```

<!-- fixture: error.invalid_answer -->
```json
{
  "jsonrpc": "2.0",
  "id": 9020,
  "error": {
    "code": -32000,
    "message": "Pick one of the listed answers for \"Which environment?\", or type your own.",
    "data": {
      "code": "invalid_answer",
      "retryable": false,
      "requestId": "r_01KDA7PC4F7J0M3P6S9V2Y5A8D",
      "field": "question_0"
    }
  }
}
```

<!-- fixture: error.not_supported -->
```json
{
  "jsonrpc": "2.0",
  "id": 9021,
  "error": {
    "code": -32000,
    "message": "Claude cannot continue a chat in a copy.",
    "data": {"code": "not_supported", "retryable": false, "agentId": "claude", "capability": "fork"}
  }
}
```

<!-- fixture: error.cwd_invalid -->
```json
{
  "jsonrpc": "2.0",
  "id": 9022,
  "error": {
    "code": -32000,
    "message": "The folder /home/dev/gone does not exist.",
    "data": {"code": "cwd_invalid", "retryable": false, "cwd": "/home/dev/gone"}
  }
}
```

<!-- fixture: error.path_outside_root -->
```json
{
  "jsonrpc": "2.0",
  "id": 9023,
  "error": {
    "code": -32000,
    "message": "The bridge does not give access to /etc.",
    "data": {"code": "path_outside_root", "retryable": false, "path": "/etc", "root": "/home/dev"}
  }
}
```

<!-- fixture: error.path_not_found -->
```json
{
  "jsonrpc": "2.0",
  "id": 9024,
  "error": {
    "code": -32000,
    "message": "The file /home/dev/app/missing.png does not exist.",
    "data": {"code": "path_not_found", "retryable": false, "path": "/home/dev/app/missing.png"}
  }
}
```

<!-- fixture: error.terminal_disabled -->
```json
{
  "jsonrpc": "2.0",
  "id": 9025,
  "error": {
    "code": -32000,
    "message": "Terminal commands are turned off on this bridge.",
    "data": {"code": "terminal_disabled", "retryable": false}
  }
}
```

<!-- fixture: error.command_not_allowed -->
```json
{
  "jsonrpc": "2.0",
  "id": 9026,
  "error": {
    "code": -32000,
    "message": "The command \"rm\" is not on this bridge's allow-list.",
    "data": {
      "code": "command_not_allowed",
      "retryable": false,
      "command": "rm",
      "allowed": ["pwd", "ls", "cat", "git"]
    }
  }
}
```

<!-- fixture: error.not_a_git_repo -->
```json
{
  "jsonrpc": "2.0",
  "id": 9027,
  "error": {
    "code": -32000,
    "message": "/home/dev/notes is not a Git repository.",
    "data": {"code": "not_a_git_repo", "retryable": false, "cwd": "/home/dev/notes"}
  }
}
```

<!-- fixture: error.too_large -->
```json
{
  "jsonrpc": "2.0",
  "id": 9028,
  "error": {
    "code": -32000,
    "message": "That message is larger than this bridge accepts (1 MiB). Attach big files instead.",
    "data": {"code": "too_large", "retryable": false, "limit": 1048576}
  }
}
```

<!-- fixture: error.timeout -->
```json
{
  "jsonrpc": "2.0",
  "id": 9029,
  "error": {
    "code": -32000,
    "message": "The command did not finish in 120 seconds.",
    "data": {"code": "timeout", "retryable": true, "timeoutMs": 120000}
  }
}
```

<!-- fixture: error.upload_not_found -->
```json
{
  "jsonrpc": "2.0",
  "id": 9030,
  "error": {
    "code": -32000,
    "message": "That attachment is no longer on the bridge. Attach it again.",
    "data": {
      "code": "upload_not_found",
      "retryable": false,
      "uploadId": "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c"
    }
  }
}
```

<!-- fixture: error.transcription_unavailable -->
```json
{
  "jsonrpc": "2.0",
  "id": 9031,
  "error": {
    "code": -32000,
    "message": "Voice transcription is not set up on this computer.",
    "data": {"code": "transcription_unavailable", "retryable": false}
  }
}
```

<!-- fixture: error.bridge_shutting_down -->
```json
{
  "jsonrpc": "2.0",
  "id": 9032,
  "error": {
    "code": -32000,
    "message": "The bridge is restarting. Try again in a few seconds.",
    "data": {"code": "bridge_shutting_down", "retryable": true, "retryAfterMs": 5000}
  }
}
```

<!-- fixture: error.internal -->
```json
{
  "jsonrpc": "2.0",
  "id": 9033,
  "error": {
    "code": -32000,
    "message": "Something went wrong inside the bridge. The log on the computer has the details.",
    "data": {"code": "internal", "retryable": true}
  }
}
```

## 15. Limits

`hello` returns them in `limits`. A client reads them from there and does not hard-code them.

| Limit | Value | Meaning |
|---|---|---|
| `frameBytes` | 262,144 | Largest frame the bridge sends. |
| `requestBytes` | 1,048,576 | Largest frame the bridge accepts. Bounds the length of a message. |
| `uploadBytes` | 26,214,400 | Largest upload. |
| `fileBytes` | 67,108,864 | Largest file `GET /v2/files` serves. |
| `pageItems` | 100 | Largest page of items. |
| `inlineTextBytes` | 65,536 | Largest inline item text. |
| `blockTextBytes` | 4,096 | Largest text block in `user.content` and in a queue item. |
| `outputTailBytes` | 8,192 | Largest inline output tail and largest output delta. |
| `outputKeepBytes` | 1,048,576 | Output the bridge keeps per command. |
| `diffBytes` | 196,608 | Largest patch per file. |
| `messageIdTtlMs` | 86,400,000 | How long `messageId` and `createId` are remembered. |

Other bounds: 200 changed objects per delta answer; one text delta per item and field every 50 ms; one `sessions.changed` every 300 ms; 4 MiB of waiting frames per socket before close code 4008; 10 s for `hello`; 5 s that `session.open` waits for a history read; 10 s that `session.send` waits for an attach; 64 requests of one socket without an answer, after which the bridge reads no further from that socket until one is answered.

A call that asks an agent can take long: up to 90 s when the agent's program has to start first, and then up to 90 s for the agent's answer to `session.create` and `session.fork`, 60 s for `agents.options`, `agents.signOut`, `session.setOption`, `session.rename` and `session.delete`. After that the call answers `agent_unresponsive`. A client that waits less repeats `session.create` or `session.fork` with the same `createId`, and the repeat joins the first call.

## 16. Push notifications

The bridge sends pushes through the Expo push service to devices registered with `push.register`. Content leaves the private network on this path; `detail: "minimal"` keeps commands and reply text out of it.

| `data.kind` | Sent when | Subtitle | Body (`detail` `full`) |
|---|---|---|---|
| `approval` | A request of kind `approval` opens. | "Approve a command", for an edit "Approve a change", for everything else "Approval needed" | The request title, at most 180 characters. |
| `planReview` | A request of kind `planReview` opens. It belongs to the event group `approval` of `push.register`. | "Plan ready" | "`<agent name>` has a plan to review in `<folder name>`", in every `detail` mode. |
| `question` | A request of kind `question` opens. | "Question" | The first question, at most 180 characters. |
| `finished` | A turn ends `completed`, nothing is queued, and the turn was started by a message or produced an answer. | "Finished" | The last line of the answer, at most 180 characters. |
| `failed` | A turn ends `failed`. Not for turns the person stopped or declined. | "Failed" | The error message. |

With `detail: "minimal"` the body is the agent's name. So it is for a turn that finished without an answer.

Every push to a device registered through this protocol has the title "`<folder name>` · `<computer name>`": the last part of the session's folder and `bridge.name`. Two notifications of one app are stacked on a lock screen, and of the covered one only the title stays readable. So the title says where, and the subtitle says what happened. Both hold no content and are sent in both `detail` modes. Registrations of the shipped apps get what they get today (`legacy-contract.md` section 10).

Not sent when the device has a socket that is in front and subscribed to that session. A socket is in front from `hello`, or from `client.setState {foreground: true}`, until `client.setState {foreground: false}`, until it closes, or until it misses a pong: the bridge pings every 20 s, and a pong that is not back within 5 s ends it. A phone that left the network could not say goodbye, so the bridge remembers the pushes it held back for a socket during its last 25 s (at most 20). When that socket then misses a pong, or closes without `foreground: false`, the bridge sends the ones that still matter: requests that are still open, and turns that ended. Such a push is late by at most 25 s, not lost.

Tokens the push service reports as dead (`details.error` `DeviceNotRegistered` in its answer) are removed.

`data` fields: `v` (2), `kind`, `bridgeId`, `sessionId`, `turnId` (opt), `requestId` (opt), `agentId`, `agentName`, `folder` (the last part of the session's folder), and for approvals `allowOptionId` and `rejectOptionId`: the first option of kind `allow_once` and the first of kind `reject_once`, when the request has them. `categoryId` is `approval` when both are present, so the system can offer the two actions; an action handler calls `request.resolve` with that option id. There is no quick action for "always". A plan review has no option ids and no `categoryId`: approving a plan starts the whole implementation, and nobody should do that from a lock screen without reading it. The tap opens the session.

The `data` object also carries three fields that apps on the legacy contract read: `type` (`approval_requested` or `turn_completed`), `threadId` and `approvalId`. The native app ignores them.

The three examples show the HTTP call the bridge makes to the push service. The app receives `title`, `subtitle`, `body`, `categoryId` and `data` through the system.

<!-- fixture: push.payload.approval -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "headers": {"Content-Type": "application/json"},
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "app · dev-laptop",
        "subtitle": "Approve a command",
        "body": "touch approved.txt && echo approved",
        "sound": "default",
        "priority": "high",
        "categoryId": "approval",
        "data": {
          "v": 2,
          "kind": "approval",
          "bridgeId": "br_4f7c2a9e1b3d",
          "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "turnId": "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0",
          "requestId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
          "agentId": "codex",
          "agentName": "Codex",
          "folder": "app",
          "allowOptionId": "allow_once",
          "rejectOptionId": "cancel",
          "type": "approval_requested",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6"
        }
      }
    ]
  },
  "response": {
    "status": 200,
    "headers": {"Content-Type": "application/json"},
    "body": {"data": [{"status": "ok", "id": "00000000-0000-4000-8000-000000000001"}]}
  }
}
```

<!-- fixture: push.payload.finished -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "headers": {"Content-Type": "application/json"},
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "app · dev-laptop",
        "subtitle": "Finished",
        "body": "The upload test was flaky because the retry timer was shared. I moved it into the request.",
        "sound": "default",
        "priority": "high",
        "data": {
          "v": 2,
          "kind": "finished",
          "bridgeId": "br_4f7c2a9e1b3d",
          "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "turnId": "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3",
          "requestId": null,
          "agentId": "codex",
          "agentName": "Codex",
          "folder": "app",
          "type": "turn_completed",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": null
        }
      }
    ]
  },
  "response": {
    "status": 200,
    "headers": {"Content-Type": "application/json"},
    "body": {"data": [{"status": "ok", "id": "00000000-0000-4000-8000-000000000001"}]}
  }
}
```

<!-- fixture: push.payload.planReview -->
```json
{
  "request": {
    "method": "POST",
    "url": "https://exp.host/--/api/v2/push/send",
    "headers": {"Content-Type": "application/json"},
    "body": [
      {
        "to": "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]",
        "title": "app · dev-laptop",
        "subtitle": "Plan ready",
        "body": "Codex has a plan to review in app",
        "sound": "default",
        "priority": "high",
        "data": {
          "v": 2,
          "kind": "planReview",
          "bridgeId": "br_4f7c2a9e1b3d",
          "sessionId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "turnId": "t_01KDA7R1K6N9S2U5W8Y3A6D9F2",
          "requestId": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J",
          "agentId": "codex",
          "agentName": "Codex",
          "folder": "app",
          "type": "approval_requested",
          "threadId": "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10",
          "approvalId": "r_01KDA7RK3M6P9S2V5Y8B1D4G7J"
        }
      }
    ]
  },
  "response": {
    "status": 200,
    "headers": {"Content-Type": "application/json"},
    "body": {"data": [{"status": "ok", "id": "00000000-0000-4000-8000-000000000001"}]}
  }
}
```

## 17. Unknown values

Both sides must accept what they do not know. The fallbacks:

| Unknown | Receiver does |
|---|---|
| Field in any object | Ignores it. |
| Notification method | Ignores it. |
| Event `type` in `session.event` | Ignores the event; the frame's `rev` still counts. |
| Item `kind` | Draws a generic row from `title` and `text`. |
| Item `status` | Treats it as `done`. |
| Request `state` | Treats the request as not open: no buttons. |
| Question field `type` | Draws it as `text`. If the field is required, shows "Answer this on the computer" in place of the form. |
| `mode` of `hello.sessions` and of `session.open` | Treats it as `snapshot`. |
| `disposition` | Keeps the local row until an item or a queue item with the `messageId` arrives. |
| Delta `field` | Ignores the event. |
| `reset` `reason` | Handles the reset as always. |
| `history.state` | Treats it as `unavailable`: keeps the cached copy. |
| `held.reason` | Shows `held.message`. |
| `resolution.by` | Shows "Answered". |
| Tool `kind` | Treats it as `other`. |
| Turn `state` | `running` when `endedAt` is missing, else `completed`. |
| Turn `endReason` | Shows nothing special. |
| Turn `origin`, `user.intent`, `user.origin` | Shows nothing special. |
| File `change` | Treats it as `modify`. |
| Plan entry `status` | Treats it as `pending`. |
| `review.status` | Shows nothing. |
| Session `phase` | Treats it as `idle`. |
| Session `lock`, `origin` | Treats them as `none` and `bridge`. |
| Request `kind` | Shows `title` and the options if there are any; otherwise "Answer this on the computer". |
| Option `kind` of a request | Neutral button. |
| Option `type` or `category` | Shows the option read-only, in the group `other`. |
| `choices[].access` | Treats it as `unknown`. |
| `start.source` | Shows `start.mode` when there is one, else the sentence for `unknown`. |
| Agent `state` | Not ready; shows `problem.message` if present. |
| `iconKey` | Treats it as `generic`. |
| `auth.state` | Treats it as `unknown`. |
| `problem.action.kind` | Shows `label` as text, without a button. |
| `installKind` | Treats it as `unknown`. |
| Push `data.kind` | A tap opens the session named in `data`. |
| Sign-in method `kind` | Treats it as `other` with `fromPhone` as given. |
| Notice `code`, `level` | Shows the text; level `info`. |
| Content block type in an item | Shows "[attachment]". |
| Error `data.code` | Shows `message`; uses `retryable`. |
| `features` entry | Ignores it. |
| `accepts` entry sent by a client | The bridge ignores it. |
| Param field sent by a client | The bridge ignores it. |
| `delivery` value | The bridge treats it as `auto`. |
| Content block type sent by a client, `op`, `part`, `action`, push `provider` | The bridge answers `invalid_params`. |
| Push `detail` sent by a client | The bridge treats it as `minimal`. |
| `client.platform` sent by a client | The bridge keeps it as text. |

A word the bridge wrote to its own files is read the same way after a downgrade: an older bridge that finds a word it does not know in a stored record skips that record and logs it; it never rewrites the file without it.

## 18. Scenarios

Each file in `contracts/v2/` whose name starts with `scenario.` is a sequence of frames `{"direction","kind","frame","note"}`. They are normative for order and content. A scenario does not show every `sessions.changed` frame. A replay test ignores a `sessions.changed` frame whose rows equal the rows of a `session` event that the same socket got before it.

`scenario.text-turn-command-diff.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.send` request 21 |  |
| 2 | bridge | `session.event` rev 2231 -> 2232: turn, item, session | The turn and the user item exist before the agent is touched. |
| 3 | bridge | response 21 | Events caused by a request may arrive before or after its response. |
| 4 | bridge | `sessions.changed` |  |
| 5 | bridge | `session.event` rev 2232 -> 2233: turn |  |
| 6 | bridge | `session.event` rev 2233 -> 2234: item |  |
| 7 | bridge | `session.event` rev 2234 -> 2235: delta:text |  |
| 8 | bridge | `session.event` rev 2235 -> 2236: item, item |  |
| 9 | bridge | `session.event` rev 2236 -> 2237: delta:output |  |
| 10 | bridge | `session.event` rev 2237 -> 2238: delta:output |  |
| 11 | bridge | `session.event` rev 2238 -> 2239: item | Exit code 1: the bridge decides the item failed. |
| 12 | bridge | `session.event` rev 2239 -> 2240: item, turn | The turn is sent again because its files changed. steps is exact at this moment. |
| 13 | bridge | `session.event` rev 2240 -> 2241: item |  |
| 14 | bridge | `session.event` rev 2241 -> 2242: delta:text |  |
| 15 | bridge | `session.event` rev 2242 -> 2243: delta:text |  |
| 16 | bridge | `session.event` rev 2243 -> 2244: item, turn, session | Exactly one end per turn. The full item replaces whatever the deltas built. unread turns true: it is computed from times only. |
| 17 | bridge | `sessions.changed` |  |
| 18 | client | `session.seen` request 22 | The chat is on screen and the app is in front, so the client reports it as seen (section 10, step 15). |
| 19 | bridge | `session.event` rev 2244 -> 2245: session | A change of a summary field is a session event for subscribers and a row for everyone. |
| 20 | bridge | response 22 |  |
| 21 | bridge | `sessions.changed` |  |

`scenario.approval.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.send` request 31 |  |
| 2 | bridge | `session.event` rev 2231 -> 2232: turn, item, session |  |
| 3 | bridge | response 31 |  |
| 4 | bridge | `session.event` rev 2232 -> 2233: turn |  |
| 5 | bridge | `session.event` rev 2233 -> 2234: item, item, session | The request is an item in the timeline and an object of its own. The command has no startedAt while it waits. |
| 6 | bridge | `request.changed` | Sent to every connection, so Home and a notification action can answer without opening the chat. |
| 7 | bridge | `sessions.changed` |  |
| 8 | client | `request.resolve` request 32 |  |
| 9 | bridge | response 32 |  |
| 10 | bridge | `request.changed` |  |
| 11 | bridge | `session.event` rev 2234 -> 2235: item, item, session | phaseAt starts again. activeTurnStartedAt does not, so a timer for the turn keeps counting. |
| 12 | bridge | `session.event` rev 2235 -> 2236: delta:output |  |
| 13 | bridge | `session.event` rev 2236 -> 2237: item |  |
| 14 | bridge | `session.event` rev 2237 -> 2238: item, turn, session |  |
| 15 | bridge | `sessions.changed` |  |

`scenario.question.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `session.event` rev 2300 -> 2301: item, session | The agent asked through a form. The bridge parsed the schema into fields. question_0_note is the companion of question_0. |
| 2 | bridge | `request.changed` |  |
| 3 | bridge | `sessions.changed` |  |
| 4 | client | `request.resolve` request 41 |  |
| 5 | bridge | response 41 |  |
| 6 | bridge | `request.changed` |  |
| 7 | bridge | `session.event` rev 2301 -> 2302: item, session |  |

`scenario.steer.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.send` request 51 | A turn is running and session.can.steer is true. |
| 2 | bridge | `session.event` rev 2240 -> 2241: item |  |
| 3 | bridge | response 51 | The agent took the text into the running turn. |
| 4 | client | `session.send` request 52 | Same wish on a chat whose agent cannot take it now. |
| 5 | bridge | `session.event` rev 96 -> 97: session |  |
| 6 | bridge | response 52 | Not steered. The message waits first in the queue and the answer says so. |

`scenario.queue.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.send` request 61 | A turn is running, so delivery auto queues. |
| 2 | bridge | `session.event` rev 2240 -> 2241: session |  |
| 3 | bridge | response 61 | turnId is the id the turn will have when it starts. |
| 4 | client | `session.send` request 62 |  |
| 5 | bridge | `session.event` rev 2241 -> 2242: session |  |
| 6 | bridge | response 62 |  |
| 7 | client | `session.send` request 63 | A repeat with the same messageId, for example after a lost response. |
| 8 | bridge | response 63 | Nothing new was queued. disposition is the message's state now: it still waits. |
| 9 | client | `queue.update` request 64 |  |
| 10 | bridge | `session.event` rev 2242 -> 2243: session |  |
| 11 | bridge | response 64 |  |
| 12 | bridge | `session.event` rev 2243 -> 2245: item, turn, turn, item, session | Two change sets in one frame: the turn completed, and the next queued message started. Any other ending holds the queue. |
| 13 | bridge | `sessions.changed` |  |

`scenario.cancel.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.stop` request 71 | A command is running and one message is queued. |
| 2 | bridge | `session.event` rev 2250 -> 2251: turn |  |
| 3 | bridge | response 71 |  |
| 4 | bridge | `session.event` rev 2251 -> 2252: item, turn, session | The agent confirmed after 28 ms. Without a confirmation the bridge ends the turn itself after 10 s. The message was queued before the stop, so the queue is held. |
| 5 | bridge | `sessions.changed` |  |
| 6 | client | `session.stop` request 72 | Stop is safe to repeat. |
| 7 | bridge | response 72 |  |
| 8 | client | `queue.update` request 73 |  |
| 9 | bridge | `session.event` rev 2252 -> 2253: turn, item, session |  |
| 10 | bridge | response 73 |  |

`scenario.crash.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `agents.changed` | The codex process exited while turn T2 was running. |
| 2 | bridge | `session.event` rev 2251 -> 2252: item, item, turn, session | Open tool items end as interrupted, the turn fails once, open requests expire. The row says why in lastTurn.errorCode. |
| 3 | bridge | `sessions.changed` |  |
| 4 | client | `session.send` request 81 | The next send starts the process again and attaches the chat. |
| 5 | bridge | `agents.changed` |  |
| 6 | bridge | `agents.changed` |  |
| 7 | bridge | `session.event` rev 2252 -> 2253: turn, item, session |  |
| 8 | bridge | response 81 |  |

`scenario.terminal-session.json`

| # | From | Frame | Note |
|---|---|---|---|
| 1 | bridge | `sessions.changed` | Found by the list refresh. The bridge did not create it. |
| 2 | client | `session.open` request 91 |  |
| 3 | bridge | response 91 | Read without taking the agent's writer lock. |
| 4 | bridge | `session.event` rev 1 -> 2: turn, item, item, session | Someone continued in the terminal. The bridge polls while a client has the chat open and adds finished items. |
| 5 | client | `session.send` request 92 |  |
| 6 | bridge | `session.event` rev 2 -> 3: session | The refusal taught the bridge that another program holds the chat. lock is a summary field, so the open chat gets a session event. |
| 7 | bridge | error 92: `session_open_elsewhere` | Codex lets one process write. Nothing was queued; the client keeps the message and may retry with the same messageId, or fork. |
| 8 | bridge | `sessions.changed` |  |
| 9 | client | `session.send` request 93 | A minute after the terminal released the chat. |
| 10 | bridge | `session.event` rev 3 -> 4: turn, item, session |  |
| 11 | bridge | response 93 |  |

`scenario.create.json`: a new session with its first message. The response is the cut; the first event continues from its `rev`.

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.create` request 111 | The new-session screen showed the mode read-only (agents.options, start). The client sends it back. |
| 2 | bridge | response 111 | The shape of a snapshot at rev 2, with the turn and the user item. The socket is subscribed. No event of this session was written before this response. |
| 3 | bridge | `sessions.changed` | Every socket learns about the new row. |
| 4 | bridge | `session.event` rev 2 -> 3: turn | The first event continues from the rev of the response. |
| 5 | bridge | `session.event` rev 3 -> 4: item |  |
| 6 | bridge | `session.event` rev 4 -> 5: delta:text |  |

`scenario.stop-then-send.json`: the person stops a turn and says what to do instead. The message arrives while the turn is still ending and is not held back.

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.stop` request 121 | A command is running. Nothing is queued. |
| 2 | bridge | `session.event` rev 2250 -> 2251: turn |  |
| 3 | bridge | response 121 |  |
| 4 | client | `session.send` request 122 | Sent 300 ms after the stop. The turn has not ended yet. |
| 5 | bridge | `session.event` rev 2251 -> 2252: session |  |
| 6 | bridge | response 122 | Queued, because a turn is still active. |
| 7 | bridge | `session.event` rev 2252 -> 2254: item, turn, turn, item, session | The agent confirmed the stop. The message was accepted after the stop, so this ending does not hold the queue: the message starts the next turn at once. |
| 8 | bridge | `sessions.changed` |  |

`scenario.folder-trust.json`: a send to a chat whose folder has settings of its own that nobody has decided about. The app asks, records the decision and sends again.

| # | From | Frame | Note |
|---|---|---|---|
| 1 | client | `session.send` request 151 | The chat is open on the phone and not attached to the agent. Its folder got settings of its own since the last turn. |
| 2 | bridge | error 151: `folder_untrusted` | Nothing was handed to the agent and nothing is recorded. The app shows data.files and asks the person. |
| 3 | client | `agents.trustFolder` request 152 | The person agreed. |
| 4 | bridge | response 152 |  |
| 5 | client | `session.send` request 153 | The same message with the same messageId: the refused send recorded nothing. |
| 6 | bridge | `session.event` rev 2231 -> 2232: turn, item, session |  |
| 7 | bridge | response 153 |  |

### What has no example

The example files do not hold every value that this document names. A test for one of these is written from the text. Field by field:

| Field | Values without an example |
|---|---|
| `Agent.state` | `unsupportedVersion`, `disabled`, `stopped`, `unresponsive` |
| `Agent.iconKey` | `generic` |
| `Agent.auth.methods[].kind` | `browser`, `other` |
| `Session.held.reason` | `failed`, `declined`, `agent_exited`, `open_elsewhere` |
| `Turn.endReason` | `declined`, `refusal`, `max_tokens`, `max_turn_requests`, `error` |
| `Turn.origin` | `agent` |
| `Turn.error.code` | `refused`, `output_limit`, `request_limit`, `provider_error`, `agent_unresponsive`, `agent_signed_out`, `agent_error`, `quota_exceeded`, `session_open_elsewhere`, `option_rejected`, `folder_untrusted` |
| `Item.status` | `declined` |
| `Item.tool.kind` | `search`, `fetch`, `think`, `mcp`, `other` |
| `files[].change` | `add`, `delete`, `rename` |
| `Item.notice.level` | `info` |
| `Item.notice.code` | `compacted`, `agent_notice`, `mode_not_applied`, `stop_forced` |
| `Item.plan.entries[].status` | `pending`, `in_progress`, `completed` |
| `Item.tool.review.status` | `approved`, `denied`, `pending` |
| `Request.options[].kind` | `reject_always` |
| `Request.fields[].type` | `number`, `boolean` |
| `Request.resolution.by` | `agent` |
| `Option.type` | `switch` |
| `reset reason` | `lagged` |
| `session.send delivery` | `queue` |
| `item.read part` | `input` |
| `push.register detail` | `minimal` |
| `hello client.platform` | `android`, `macos`, `web`, `test` |
| `bridge.status installKind` | `sourceCheckout`, `unknown` |
| `bridge.status update.state` | `failed` |
| `agents.options start.source` | `default`, `lastSession` |
| `upload kind` | `audio`, `file` |
| `protocol_unsupported data.side` | `app_too_old` |
| `not_found data.what` | `item`, `request`, `agent`, `part` |
| `git.restore action` | `deleted` |
| `request.resolve action` | `decline` |

These names have no example either: `HEAD`, `clawdex/bridge-pair`, `clawdex/bridge-token`, `oldPath`, `noDiff`, `rationale`, `group`.

## Appendix A. What this protocol leaves out

| Not offered | Why, and what to do instead |
|---|---|
| A minimum app version in the refusal "app too old" | The bridge does not know app release numbers. `protocol_unsupported` carries the bridge's range and `side`; the app maps protocol numbers to its own versions. |
| A copy of every conversation in the bridge, with arrival times, surviving restarts | The bridge keeps per turn its id, start, end, ending, error and message id on disk. Content comes from the agent after a restart, and item times of old turns come from the agent's ids where those carry a time. A second copy would need reconciling with the agent's own. |
| Sub-agent sessions as rows of the list | Their work appears inside the parent session as items with `parentItemId`. |
| A note with a declined request, or a message attached to `request.resolve` | Resolve, then `session.send`: the effect is the same, and rule 5 of `session.send` keeps the message from waiting behind a held queue. |
| A label for what steering does on an agent | Each send reports what happened (`steered` or `queued`). |
| Typing credentials (API keys) on the phone | A secret typed on the phone would pass through the bridge into the agent's own store. Methods of kind `apiKey` carry the command to run on the computer. |
| Changes against a base branch | It needs a rule for what the base is. It can be added later without breaking anything. |
| A "busy" error | A busy session queues the message; there is nothing to refuse. |
| ISO-8601 timestamps | Times are integers in milliseconds. Numbers sort and subtract without parsing and have one form. |
| Changing a queued message in place | Remove it and send the new text (6.7). An op that edits in place would need its own rules for a message that starts while it is being edited. |
| A separate call to force a stop | The bridge ends the turn itself after 10 s (`session.stop`). |

## Appendix B. Fixture index

| File | Direction | Kind |
|---|---|---|
| `hello.request.json` | client | request |
| `hello.response.json` | bridge | response |
| `hello.resume.request.json` | client | request |
| `hello.resume.response.json` | bridge | response |
| `hello.starting.request.json` | client | request |
| `hello.starting.response.json` | bridge | response |
| `bridge.status.request.json` | client | request |
| `bridge.status.response.json` | bridge | response |
| `bridge.update.request.json` | client | request |
| `bridge.update.response.json` | bridge | response |
| `bridge.restart.request.json` | client | request |
| `bridge.restart.response.json` | bridge | response |
| `client.setState.request.json` | client | request |
| `client.setState.response.json` | bridge | response |
| `client.setState.calm.request.json` | client | request |
| `client.setState.calm.response.json` | bridge | response |
| `agents.list.request.json` | client | request |
| `agents.list.response.json` | bridge | response |
| `agents.options.request.json` | client | request |
| `agents.options.response.json` | bridge | response |
| `agents.options.unknown.request.json` | client | request |
| `agents.options.unknown.response.json` | bridge | response |
| `agents.trustFolder.request.json` | client | request |
| `agents.trustFolder.response.json` | bridge | response |
| `agents.signIn.request.json` | client | request |
| `agents.signIn.response.json` | bridge | response |
| `agents.signOut.request.json` | client | request |
| `agents.signOut.response.json` | bridge | response |
| `agents.set.request.json` | client | request |
| `agents.set.response.json` | bridge | response |
| `agents.restart.request.json` | client | request |
| `agents.restart.response.json` | bridge | response |
| `sessions.list.request.json` | client | request |
| `sessions.list.response.json` | bridge | response |
| `session.create.request.json` | client | request |
| `session.create.response.json` | bridge | response |
| `session.open.request.json` | client | request |
| `session.open.response.json` | bridge | response |
| `session.open.delta.request.json` | client | request |
| `session.open.delta.response.json` | bridge | response |
| `session.open.short.request.json` | client | request |
| `session.open.short.response.json` | bridge | response |
| `session.open.unavailable.request.json` | client | request |
| `session.open.unavailable.response.json` | bridge | response |
| `session.leave.request.json` | client | request |
| `session.leave.response.json` | bridge | response |
| `session.history.request.json` | client | request |
| `session.history.response.json` | bridge | response |
| `session.send.request.json` | client | request |
| `session.send.response.json` | bridge | response |
| `session.send.force.request.json` | client | request |
| `session.send.force.response.json` | bridge | response |
| `session.send.removed.request.json` | client | request |
| `session.send.removed.response.json` | bridge | response |
| `session.stop.request.json` | client | request |
| `session.stop.response.json` | bridge | response |
| `session.setOption.request.json` | client | request |
| `session.setOption.response.json` | bridge | response |
| `session.rename.request.json` | client | request |
| `session.rename.response.json` | bridge | response |
| `session.archive.request.json` | client | request |
| `session.archive.response.json` | bridge | response |
| `session.delete.request.json` | client | request |
| `session.delete.response.json` | bridge | response |
| `session.fork.request.json` | client | request |
| `session.fork.response.json` | bridge | response |
| `session.release.request.json` | client | request |
| `session.release.response.json` | bridge | response |
| `session.seen.request.json` | client | request |
| `session.seen.response.json` | bridge | response |
| `queue.update.request.json` | client | request |
| `queue.update.response.json` | bridge | response |
| `queue.update.steer.request.json` | client | request |
| `queue.update.steer.response.json` | bridge | response |
| `queue.update.clear.request.json` | client | request |
| `queue.update.clear.response.json` | bridge | response |
| `request.resolve.request.json` | client | request |
| `request.resolve.response.json` | bridge | response |
| `request.resolve.repeat.request.json` | client | request |
| `request.resolve.repeat.response.json` | bridge | response |
| `request.resolve.answers.request.json` | client | request |
| `request.resolve.answers.response.json` | bridge | response |
| `request.resolve.other.request.json` | client | request |
| `request.resolve.other.response.json` | bridge | response |
| `request.resolve.plan.request.json` | client | request |
| `request.resolve.plan.response.json` | bridge | response |
| `request.resolve.cancel.request.json` | client | request |
| `request.resolve.cancel.response.json` | bridge | response |
| `item.read.request.json` | client | request |
| `item.read.response.json` | bridge | response |
| `item.read.diff.request.json` | client | request |
| `item.read.diff.response.json` | bridge | response |
| `item.read.text.request.json` | client | request |
| `item.read.text.response.json` | bridge | response |
| `item.read.dropped.request.json` | client | request |
| `item.read.dropped.response.json` | bridge | response |
| `session.event.notification.json` | bridge | notification |
| `session.event.patch.notification.json` | bridge | notification |
| `session.event.delta.notification.json` | bridge | notification |
| `session.event.reset.notification.json` | bridge | notification |
| `session.event.plan.notification.json` | bridge | notification |
| `session.event.subagent.notification.json` | bridge | notification |
| `session.event.made.notification.json` | bridge | notification |
| `session.event.retrying.notification.json` | bridge | notification |
| `sessions.changed.notification.json` | bridge | notification |
| `request.changed.notification.json` | bridge | notification |
| `request.changed.edit.notification.json` | bridge | notification |
| `request.changed.question.notification.json` | bridge | notification |
| `request.changed.legacy.notification.json` | bridge | notification |
| `request.changed.expired.notification.json` | bridge | notification |
| `agents.changed.notification.json` | bridge | notification |
| `bridge.changed.notification.json` | bridge | notification |
| `git.changed.notification.json` | bridge | notification |
| `workspaces.list.request.json` | client | request |
| `workspaces.list.response.json` | bridge | response |
| `fs.list.request.json` | client | request |
| `fs.list.response.json` | bridge | response |
| `fs.search.request.json` | client | request |
| `fs.search.response.json` | bridge | response |
| `git.status.request.json` | client | request |
| `git.status.response.json` | bridge | response |
| `git.diff.request.json` | client | request |
| `git.diff.response.json` | bridge | response |
| `git.history.request.json` | client | request |
| `git.history.response.json` | bridge | response |
| `git.branches.request.json` | client | request |
| `git.branches.response.json` | bridge | response |
| `git.stage.request.json` | client | request |
| `git.stage.response.json` | bridge | response |
| `git.unstage.request.json` | client | request |
| `git.unstage.response.json` | bridge | response |
| `git.stageAll.request.json` | client | request |
| `git.stageAll.response.json` | bridge | response |
| `git.unstageAll.request.json` | client | request |
| `git.unstageAll.response.json` | bridge | response |
| `git.restore.request.json` | client | request |
| `git.restore.response.json` | bridge | response |
| `git.commit.request.json` | client | request |
| `git.commit.response.json` | bridge | response |
| `git.switch.request.json` | client | request |
| `git.switch.response.json` | bridge | response |
| `git.push.request.json` | client | request |
| `git.push.response.json` | bridge | response |
| `git.pull.request.json` | client | request |
| `git.pull.response.json` | bridge | response |
| `git.fetch.request.json` | client | request |
| `git.fetch.response.json` | bridge | response |
| `git.clone.request.json` | client | request |
| `git.clone.response.json` | bridge | response |
| `terminal.exec.request.json` | client | request |
| `terminal.exec.response.json` | bridge | response |
| `voice.transcribe.request.json` | client | request |
| `voice.transcribe.response.json` | bridge | response |
| `push.register.request.json` | client | request |
| `push.register.response.json` | bridge | response |
| `push.unregister.request.json` | client | request |
| `push.unregister.response.json` | bridge | response |
| `preview.create.request.json` | client | request |
| `preview.create.response.json` | bridge | response |
| `preview.close.request.json` | client | request |
| `preview.close.response.json` | bridge | response |
| `preview.discover.request.json` | client | request |
| `preview.discover.response.json` | bridge | response |
| `push.payload.approval.json` | bridge | http |
| `push.payload.finished.json` | bridge | http |
| `push.payload.planReview.json` | bridge | http |
| `error.method_not_found.json` | bridge | error |
| `error.invalid_params.json` | bridge | error |
| `error.invalid_request.json` | bridge | error |
| `error.hello_required.json` | bridge | error |
| `error.protocol_unsupported.json` | bridge | error |
| `error.not_found.json` | bridge | error |
| `error.folder_untrusted.json` | bridge | error |
| `error.cursor_expired.json` | bridge | error |
| `error.turn_running.json` | bridge | error |
| `error.session_gone.json` | bridge | error |
| `error.agent_not_installed.json` | bridge | error |
| `error.agent_unsupported_version.json` | bridge | error |
| `error.agent_adapter_missing.json` | bridge | error |
| `error.agent_disabled.json` | bridge | error |
| `error.agent_signed_out.json` | bridge | error |
| `error.agent_crashed.json` | bridge | error |
| `error.agent_unresponsive.json` | bridge | error |
| `error.agent_error.json` | bridge | error |
| `error.quota_exceeded.json` | bridge | error |
| `error.session_open_elsewhere.json` | bridge | error |
| `error.session_active_elsewhere.json` | bridge | error |
| `error.option_rejected.json` | bridge | error |
| `error.option_unknown.json` | bridge | error |
| `error.invalid_answer.json` | bridge | error |
| `error.not_supported.json` | bridge | error |
| `error.cwd_invalid.json` | bridge | error |
| `error.path_outside_root.json` | bridge | error |
| `error.path_not_found.json` | bridge | error |
| `error.terminal_disabled.json` | bridge | error |
| `error.command_not_allowed.json` | bridge | error |
| `error.not_a_git_repo.json` | bridge | error |
| `error.too_large.json` | bridge | error |
| `error.timeout.json` | bridge | error |
| `error.upload_not_found.json` | bridge | error |
| `error.transcription_unavailable.json` | bridge | error |
| `error.bridge_shutting_down.json` | bridge | error |
| `error.internal.json` | bridge | error |
| `http.health.json` | client | http |
| `pairing.qr.full.json` | bridge | pairing |
| `pairing.qr.token.json` | bridge | pairing |
| `http.upload.json` | client | http |
| `http.upload.too_large.json` | client | http |
| `http.file.json` | client | http |
| `http.file.preview.json` | client | http |
| `http.file.range.json` | client | http |
| `http.file.not_modified.json` | client | http |
| `http.file.outside_root.json` | client | http |
| `http.unauthorized.json` | client | http |
| `http.old_bridge.json` | client | http |
| `scenario.text-turn-command-diff.json` | both | scenario, 21 frames |
| `scenario.approval.json` | both | scenario, 15 frames |
| `scenario.question.json` | both | scenario, 7 frames |
| `scenario.steer.json` | both | scenario, 6 frames |
| `scenario.queue.json` | both | scenario, 13 frames |
| `scenario.cancel.json` | both | scenario, 10 frames |
| `scenario.crash.json` | both | scenario, 8 frames |
| `scenario.resume-after-gap.json` | both | scenario, 7 frames |
| `scenario.resume-after-bridge-restart.json` | both | scenario, 4 frames |
| `scenario.terminal-session.json` | both | scenario, 11 frames |
| `scenario.upload-and-send.json` | both | scenario, 4 frames |
| `scenario.create.json` | both | scenario, 6 frames |
| `scenario.stop-then-send.json` | both | scenario, 8 frames |
| `scenario.history-loading.json` | both | scenario, 5 frames |
| `scenario.bridge-starting.json` | both | scenario, 8 frames |
| `scenario.folder-trust.json` | both | scenario, 7 frames |
