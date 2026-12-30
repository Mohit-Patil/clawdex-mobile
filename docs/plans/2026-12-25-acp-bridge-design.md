# Clawdex bridge on ACP: design

Status: decided. This is the document the bridge engineers build from. The two contracts are separate documents and are normative for their side:

- [`docs/bridge-protocol.md`](../bridge-protocol.md): the wire contract for the native app (`/v2`). Its JSON examples are the files in `contracts/v2/`.
- [`docs/legacy-contract.md`](../legacy-contract.md): what shipped Expo clients get on `/rpc`. Its JSON examples are the files in `contracts/legacy/`.

Words. **Bridge**: the Rust program `services/rust-bridge`. **Agent**: a coding agent the bridge runs through ACP (Codex, OpenCode, Claude, Cursor). **Adapter**: the program that speaks ACP for an agent, when the agent does not speak it itself. **Core**: the part of the bridge that owns sessions, turns, items and requests. **Edge**: a wire protocol in front of the core (`v2` or `legacy`). **Lab**: the real agents, run with an empty home folder against a mock model server. What they wrote is kept as recordings in `contracts/acp/*.jsonl`; recorded behaviour beats documentation.

Places in today's code are named by module and function of the split crate (`services/rust-bridge/src/<module>.rs`, function name). Where only the old single file can be cited, the line is a line of `services/rust-bridge/src/main.rs` as released in 5.2.3 (17,678 lines) and says so. Lines of the Expo app are lines of the shipped app, release 5.2.3.

Marks. "(tested)" means it was run against the real agent in the lab. "(recorded)" means a recording shows it. "(assumption)" means nobody checked it; section 18 lists them all.

## 1. Intent, goals, non-goals

### 1.1 Intent

Today the bridge has three backends, each with its own wire format and its own failure modes: a client for `codex app-server` plus a tailer that reads Codex's private session files, an HTTP/SSE client for OpenCode, and a Node sidecar for Cursor. The app talks to them through one WebSocket dialect that leaks all three.

After this change the bridge talks to every agent through one protocol, ACP v1 over stdio, and keeps one model of what is going on. Two edges sit in front of that model: a new contract for the native iOS app, and the old contract, served as a projection, for the Expo clients that are already installed.

### 1.2 Goals

| # | Goal | How we know it is met |
|---|---|---|
| G1 | One client for all agents, driven by what each agent says it can do. | No agent name outside `acp/profile.rs`, `agents/catalog.rs` and `legacy/`. A new agent is a row of data: Cursor was added that way (9.1). |
| G2 | Shipped apps keep working after `npm i -g clawdex-mobile@6`. | The legacy golden tests of `legacy-contract.md` section 12 pass; the Expo app's own Jest suite runs unchanged against recorded frames. |
| G3 | The native app can always draw a correct screen. | State-based sync: after any disconnect, `hello` + `session.open` give the truth without replaying events. |
| G4 | Failure is a state. | Every way an agent, a process, a turn or a request can fail has a state, an error code and a next action in section 5. No failure is only a log line. |
| G5 | No reading of agents' private session files. | The rollout tailer is deleted. The core and both edges learn about sessions only through ACP. (One old exception is kept as it is and listed in section 11: voice transcription may reuse the Codex sign-in file.) |
| G6 | The package still installs with no compile on six targets. | No new native dependency; the Codex adapter is one JavaScript file inside the binary. |
| G7 | Four or five engineers can work at once. | Section 15: tracks with file ownership, frozen seams, shared fixtures. |

### 1.3 Non-goals

- A message store in the bridge. Conversation content lives in the agent. The bridge keeps small facts only (section 8).
- ACP v2. The client refuses it cleanly and can learn it later (section 6.3).
- Serving ACP `fs/*` and `terminal/*` to agents. Both capabilities are declared false.
- Exposure to the public internet. The bridge stays a private-network tool behind one token.
- Schedules, a streaming terminal, "open pull request", a Live Activity relay, MCP and skills listings. Later (decision B9).
- An agent registry, in-app agent install, more than the four built-in agents. Custom agents come only from a file on the host.
- Several users or several tokens per bridge.

## 2. Architecture on one page

```
 native iOS app               shipped Expo apps (iOS, Android)        macOS menu app
   WS  /v2/rpc                  WS  /rpc      GET /local-image          GET /status
   HTTP /v2/uploads /v2/files
        |                            |                                      |
+-------+----------------------------+--------------------------------------+------+
| server/      http.rs (routes, auth)      ws_v2.rs            ws_legacy.rs        |
+-------+----------------------------+--------------------------------------+------+
        |                            |
   v2/methods.rs  v2/sync.rs    legacy/methods.rs  project.rs  replay.rs  approvals.rs
        \____________  ______________/        (legacy is a second reader of the same core)
                     \/
+-----------------------------------------------------------------------------------+
| core/   registry.rs   one index of sessions, the facade both edges call           |
|         session.rs    one actor per loaded session: timeline, turn, queue,        |
|                       requests, binding to the agent                              |
|         normalize.rs  ACP session/update  ->  changes to items (pure)             |
|         timeline.rs   items and turns of one session, rev counter, byte caps      |
|         ledger.rs     turn facts on disk      hub.rs   fan-out of committed changes|
+-----------------------------------------------------------------------------------+
        |                                             |
+-------+---------------------------+      +----------+---------------------------+
| agents/  catalog.rs  detect.rs    |      | services/  git, terminal, fs, uploads,|
|          supervisor.rs install.rs |      |   files, voice, push, preview, update |
+-------+---------------------------+      +--------------------------------------+
        |
+-------+---------------------------+
| acp/   agent.rs conn.rs process.rs|   JSON-RPC 2.0, one JSON object per line, stdio
|        profile.rs (per-agent data)|
+-------+---------------------------+
        |                    |                         |                     |
  node codex-acp.mjs     opencode acp          node claude-agent-acp    cursor-agent acp
  -> the user's codex    (the user's binary)   -> the user's claude     (the user's binary)
```

Rules that hold everywhere:

1. **Calls go down, changes go up.** `server -> v2|legacy -> core -> agents -> acp`. A lower layer never calls a higher one; it publishes a `Change` on the hub or answers a call.
2. **One writer per fact.** A session's timeline, turn, queue and requests are changed only by that session's actor. The agent list is changed only by the supervisor. The session index is changed only by the registry: a session hands it the facts of its row with a direct call before every commit (7.14).
3. **Every change is committed with its number.** A session actor applies a batch, raises `rev`, and hands the batch to subscribers in the same step. Nothing is sent that was not committed, nothing is committed without being sent.
4. **Edges hold no state about agents.** `v2/*` encodes core objects. `legacy/*` projects them. Neither reads ACP JSON.
5. **`_meta` stops at the normaliser.** Vendor keys are read only in `core/normalize.rs`, using paths listed in `acp/profile.rs`, and in `acp/handshake.rs` (what the agent says it can do).
6. **Nothing an agent sends can crash or block the bridge.** Unknown methods, kinds, enum values and fields are skipped; every wait on an agent has a timeout except a running prompt, which has Stop.
7. **Start-up never waits for an agent.** The listener binds first. Agents are detected in the background and started on first use.

## 3. Decisions

One answer per decision. "Would change if" names the evidence that would reverse the call. Details are in the sections named.

### B1. ACP client

**Call.** Our own client, about 700 lines, in `acp/conn.rs`; what the rest of the bridge sees of it is the trait `AgentConn` in `acp/agent.rs`. It carries `serde_json::Value`, not typed ACP structs. It sends `protocolVersion: 1` and treats any other answer as a designed failure (`agent_unsupported_version`). It sends **one** capability object to every agent (section 6.4, tested against the real Codex adapter and OpenCode 2). Per-agent differences are rows of `AgentProfile` (section 6.8).

**Why.** The agents deviate from the ACP documents in ways a typed crate rejects: vendor `sessionUpdate` kinds, ids that are sometimes strings, results that arrive before late updates, extra top-level notifications. A closed enum turns an unknown kind into a decode error and loses the frame. With `Value` an unknown kind is skipped by one `match` arm. The client handles the hard parts, each with a test: ordered delivery of a prompt result after the updates written before it, an agent that exits while a grandchild holds stdout, a stubborn agent that ignores stdin close.

**Rejected.** The official Rust crate and the TypeScript SDK (wrong runtime model, closed enums, a second JSON layer to keep in step). A capability set per agent (three things to test instead of one; both real adapters accepted the single set). Declaring `terminal` or `fs` (the bridge would become a remote file and exec service for an agent). Declaring the JetBrains client profile to get richer Codex data (a private contract).

**Would change if.** The official crate keeps unknown variants and runs on tokio; or ACP v2 becomes the stable baseline, and then the second decoder of 6.3 is written.

### B2. Agent processes

**Call.** One process per agent, shared by all its sessions. Started on first need, never at bridge start; a client that connects is a need for every agent that was found, so that the list of chats fills (A7). A generation number per start. At most 3 starts in 60 s, then the agent is `crashed` and the next need after a 60 s cool-down starts it again. Idle sessions are closed after 120 s where the agent has `session/close`, the process after 10 minutes without an attached session and without a connected client (for an agent without `close`: 10 minutes after its last session went idle). Shutdown is a ladder that ends within 8 s. A pid ledger on disk lets the next bridge start remove orphans. Children get the bridge's environment minus the bridge's own secrets.

**Why.** One process per agent is what both real adapters are built for (two sessions in one process run in parallel, recorded) and costs one start (about 0.4 s Codex, 0.6 s OpenCode, tested) instead of one per chat. Lazy start keeps the bridge usable when an agent is broken. The start budget stops a crash loop from burning the battery of a laptop.

**Rejected.** A process per session (memory, and Codex's session lock makes a second process useless for the same session). Eager start (blocks or slows start-up, starts agents nobody uses). Automatic restart loops with back-off (a restart with nobody waiting hides the failure; we restart on the next need). An environment allow-list (agents need the user's provider keys, proxies and PATH; we cannot know the list).

**Would change if.** People with several running Codex chats are hurt by one stuck process often enough to notice (risk 3 of section 18). Then Codex gets a process per session; that is a catalog flag.

### B3. Agent catalog, install, sign-in

**Call.** Four built-in agents: `codex`, `opencode`, `claude`, `cursor`.

| Agent | Agent program | Adapter | Who installs what |
|---|---|---|---|
| Codex | the user's `codex` (>= 0.166.0) | `codex-acp` single-file bundle, checked into the repo and embedded in the bridge binary | Nothing to install beyond Codex itself and Node 18.17 or newer (not 19.0 to 20.2; 9.1 says what was tested). |
| OpenCode | the user's `opencode` | none (`opencode acp`) | Nothing. |
| Claude | the user's `claude` | `claude-agent-acp`, pinned version | The user runs `clawdex agents install claude` once (Node >= 22). Marked experimental. |
| Cursor | the user's `cursor-agent` | none (`cursor-agent acp`) | Nothing. Marked experimental: nobody has run a signed-in Cursor session in the lab (9.1, 18.3). Shipped apps see it only on installs that had Cursor on (9.5). |

No `npx` at run time, no network access at bridge start, no install through an RPC. A missing piece is an agent state with the exact command to run (`problem.action.command`). Custom agents are read from `~/.clawdex/agents.json` on the host only. Sign-in state comes from the agent: from `auth/status` where the agent has it, otherwise from what its session calls answer (9.6). The Codex device code flow works from the phone; every other method is shown as a command for the computer.

Existing installs: `BRIDGE_ENABLED_ENGINES` stays authoritative when set, `BRIDGE_ACTIVE_ENGINE` names the default agent (section 9.5).

**Why.** The Codex adapter is one 2.4 MB JavaScript file with no dependencies (checked: it runs from a folder without `node_modules`, `initialize` in 335 ms). Embedding it means a `clawdex-mobile` update needs no second download, works offline, and the adapter version is the one we tested. Node is already required by the launcher. The Claude adapter is 5 MB with a 266-file `dist` and its own SDK dependency tree, needs Node >= 22, and could not be prompted in the lab, so it is installed on request and labelled.

**Rejected.** `npx` on every start (network at start-up, unpinned code execution, slow). Installing adapters from the bridge at start (same, and it fails behind proxies with no one watching). Bundling agent programs (licence, size, and the user's login lives with their own install). Install by RPC from the phone (a remote code-execution endpoint; the repo rule asks for a review of every new execution endpoint).

**Would change if.** Codex and its adapter drift apart faster than bridge releases can follow. Then the Codex adapter is installed on request like Claude's, pinned, instead of embedded.

### B4. Sessions

**Call.** Session id is `<agentId>:<agent session id>`; ids known to shipped apps stay valid. The agent is the source of truth for content. The bridge keeps timelines in memory only and re-reads them from the agent. Small durable facts are JSON files in a state folder (section 8): a turn ledger, marks (archived, seen, title override), settings, push registrations. Viewing a session never takes the agent's writer lock: `_session/read` where the agent has it (Codex, Claude), `session/load` otherwise (OpenCode, which has no lock). The bridge attaches (`session/resume`, or `session/load` when the agent has no resume) only when someone sends. Sessions started in a terminal appear through `session/list` and are followed by polling. A session held by another program answers `session_open_elsewhere` with "try again" and "continue in a copy".

**Why.** A bridge-side copy of conversations is a second source of truth that drifts whenever the user also works in a terminal, which is the product's main use. Reading from the agent was measured: 16 to 47 ms for a Codex session, ids equal to the live ids (tested), so a re-read merges without duplicates. What the agent cannot give back are the facts only the bridge knew: which turn id it handed to a client, when a turn started and how it ended. Those go in the ledger, a few hundred bytes per turn.

**Rejected.** SQLite or an event journal with reconcile: a native dependency on six targets or a hand-written store, plus merge logic for every way the two copies can differ. Nothing durable at all: turn ids and "failed" endings would change after a restart, and `messageId` de-duplication would not survive one. `session/load` to view Codex sessions (takes the lock for 60 s after close, recorded, and blocks the user's terminal). Reading session files (goal G5).

**Not shipped now.** Live two-way sharing of a Codex session with the terminal through Codex's background daemon worked in the lab and is left out on purpose (section 18.2).

**Would change if.** Agents lose history people need, or opening long sessions cold is too slow on real machines. Then a per-session cache on disk, keyed by the agent's ids and replaced as a whole, still without merge logic.

### B5. Turns, queue, requests, approval defaults

**Call.** The bridge mints the turn id before it touches the agent. States: `starting -> running -> stopping -> completed | interrupted | failed` (section 5.3). One prompt at a time per session; further messages wait in a bridge-owned queue that only a `completed` turn drains (any other ending, and every ending after a Stop, holds it until the person sends again or resumes it; a message accepted after the Stop or after the rejecting answer that caused the ending is not held by it). Steering uses `_session/steering` and is offered only when the agent has it. Stop always ends: after 10 s without an answer the bridge closes the agent's session, or stops the agent's process when the agent has no `session/close`. Requests carry the agent's options verbatim; the first answer wins; kinds are `approval`, `planReview`, `question`, `signIn`. Work the agent starts outside a prompt becomes an `agent`-origin turn. Subagent work is nested under one tool item. A background command keeps its item `running` across turns.

Approval defaults: a new session starts in the agent's own default mode unless the client names one or the user stored a per-agent default. The native app can show the mode a new session will get before the first message (`agents.options`, field `start`), and the bridge does not send a first message into a session whose mode differs from the one the client named (section 10, rule 7). The shipped apps' `approvalPolicy: "never"` keeps meaning full access, because that is what those users have today (section 10).

**Why.** A turn id that exists before the agent answers gives idempotent sends, a row the phone can show at once, and one id in every event, response and history page (the shipped app depends on that, `legacy-contract.md` section 6). A queue that keeps running after a failure or a Stop sends messages into a state the person did not see. Options verbatim are the only honest way to show agents with different meanings for "always".

**Rejected.** `queued` as a turn state (a queued message is not a turn yet; mixing them puts unstarted work in history). `interrupt` as a delivery mode (Stop then send is two clear acts; one racing call is not). Mapping options to a fixed allow/deny/always triple (Codex's "always" is permanent and global, OpenCode's is per session; recorded). Full access as the default for the new app (the agent's own default asks or reviews; the owner can still pick full access per agent).

**Would change if.** People want native-app sessions to start with full access as the Expo app's do. That is one stored default per agent (`agents.set`), no code.

### B6. The new wire protocol

**Call.** A separate socket `GET /v2/rpc`, JSON-RPC 2.0, bearer header only, first request `hello`. State-based sync: whole-object upserts, one counter per session (`rev`) and one for the list (`listRev`), text deltas with byte offsets, no event log and no replay. Frames at most 256 KiB. File bytes go over HTTP: `POST /v2/uploads`, `GET /v2/files`. All of it is in `bridge-protocol.md`; 54 methods, 6 notifications, 224 fixture files.

**Why.** A phone loses its socket many times an hour. With upserts and counters, resume is "tell me what changed since N" and a client bug cannot corrupt state: the next whole object repairs it. A separate path keeps the legacy dialect frozen and lets the two be tested and reasoned about apart. HTTP for files gives ranges, caching, progress and background transfer for free, and keeps a 20 MB photo out of a queue shared with live events; plain HTTP to Tailscale addresses was measured to work on iOS with the exception keys.

**Rejected.** The same socket with an opt-in `bridge/hello` and the legacy `eventId` replay: one counter for everything means a slow chat delays the list, and replay needs an unbounded log to be correct. Uploads as base64 on the socket: 33 % larger, one frame of megabytes blocks every notification behind it, no resume.

**Would change if.** Whole-object upserts cost too much mobile data on a device (not measured here). Then field patches inside the same `session.event`, which is an additive change.

### B7. The legacy contract

**Call.** `/rpc` stays and becomes a pure projection of the core (`legacy/*`). Only `codex`, `opencode` and `cursor` are visible there, the three engines shipped apps know. The frames are the flat dialect the app already reads for OpenCode, with both spellings of the turn fields. `turn/start` answers at once with the pre-minted turn id and that turn is in `thread/read` before the answer is written. Approvals map to the option the person tapped and never to a broader one. What cannot be served answers `-32601` with a sentence. Everything is in `legacy-contract.md`.

Eight details were decided by reading the shipped app's code, by running its main screen against scripted frames, and from the recordings.

| Topic | Call | Evidence |
|---|---|---|
| Checklists (agent to-do lists) | Never sent as `turn/plan/updated`. Shown as a tool row. | The app switches the composer to plan mode on that event (`MainScreen.tsx:6995`), so a checklist written in default mode turns the person's next message into a plan request. Nothing visible is lost: Codex's checklist tool is off by default since 0.180 and OpenCode 2 sends no plan updates (recorded). |
| A turn the agent ended because the person declined a request | `turn/completed` with status `completed`. | The app shows `interrupted` as a red "Turn failed" unless this device pressed Stop (`MainScreen.tsx:7160`). Codex offers only "cancel", which ends the turn, in the common case (recorded). |
| Codex plan review | Shown as an ordinary approval; the plan text is an assistant message; no legacy `plan` item. | A `plan` item in the last completed turn makes the app offer its own "implement plan" button (`mainScreenHelpers.ts:2045`), which would appear after the plan was already implemented. |
| Event ids | Start at the bridge's start time in milliseconds times 1,000 and only grow. | The app drops every id that is not above the last one it saw and resets only on the id 1 (`api/ws.ts:484`, `494`, `572`). Ids that restart at 1 are dropped, or silently lost when the new bridge has passed the old cursor. |
| `thread/status/changed` | Carries only `running`, `completed`, `failed`, `interrupted`. Never `idle`. | The app shows "Working" for any word it does not know (`MainScreen.tsx:7395` to `7408`). |
| The user's message in `thread/read` | Text and paths are returned exactly as sent, in the turn whose id `turn/start` returned, before `turn/start` answers. | The app looks for exactly that and otherwise adds a second copy of the message (`api/client.ts:1991`, `2676`). |
| Open requests | Sent again to every legacy socket that connects, with a new event id each and in the order of their ids, to that socket only: after its replay answer, or 2 s after it opened when it asked for no replay, never before. A question that is still open when a `turn/completed` of its thread is written is sent again right after it, with a new event id. When a request closes and another of its kind is still open in that thread, the oldest of them is sent again. | The app keeps one approval and one question per chat, and a new one replaces the old one (`MainScreen.tsx:7249`, `7272`). It has no call that lists open questions; a question asked while the app was closed is lost today and blocks the chat. The app drops a live frame whose id is not above the last one it saw (`api/ws.ts:488` to `501`), so a repeat needs a new id, and what a replay answer holds can clear a question that was shown before it. It also clears the open question on every `turn/completed` (`MainScreen.tsx:7131`, `7171`), and questions can outlive their prompt (recorded). |
| Fast mode | Mapped to the agent's option (`fast-mode` for Codex). | Codex offers the service tier as a session option (recorded), and setting it works (tested, 1 to 3 ms). |

**Why.** One core with two readers means a fix in normalisation fixes both clients, and the old dialect cannot grow new behaviour by accident.

**Rejected.** Keeping the old backends for legacy clients (two systems forever). Showing Claude or custom agents to shipped apps (they map every unknown engine to Codex, `chatMapping.ts:488`, and would send Codex settings to them).

**Would change if.** A shipped build turns out to need a shape that is not in the contract. It gets a row in the projection and a fixture, never the old backend.

### B8. Security

**Call.** One token. Everything under `/v2/` needs it in the `Authorization` header; a bridge without a token refuses `/v2/` with 403. A folder that carries its own settings for an agent (`.codex/`, `opencode.json`, `.opencode/`, `.claude/settings*.json`) is handed to that agent only after the person said so, because Codex and OpenCode would otherwise run what those settings name without asking (tested, 11.1). The query token survives only on the legacy socket and `/local-image`, behind today's switch. Children never receive the token. One rule, `PathRules::check` in `paths.rs`, decides every path question for cwd, git, terminal, file listing, file download and `local-image`, and honours `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD` as today. Terminal gates are unchanged. No endpoint installs software, defines agents or stores API keys. Section 11.

**Rejected.** Per-device tokens and pairing changes (not asked for, and they break shipped clients). Letting an unauthenticated bridge serve `/v2/` on loopback (one more mode to get wrong).

**Would change if.** The bridge has to be reachable beyond a private network. That needs TLS and per-device tokens and is its own project.

### B9. Carry-over from the unmerged work

| Now | Later |
|---|---|
| `git pull`, `git fetch`, `git restore` with the fixes of section 12.6 | Open a pull request |
| Push text that names the agent, a "failed" kind, pushes for questions, registration by device id, sending off the request path | Schedules |
| `bridge/git/updated` and `git.changed` after a turn that changed files | Streaming terminal (PTY) |
| Diffs on tool items | Live Activity relay |
| `bridge/userInput/list` | MCP and skills lists, agent registry |

**Why.** The left column is what both clients need on day one and is small. The right column needs design work of its own (auth for a PTY, a scheduler's store, GitHub scopes) and none of it blocks the move to ACP.

**Rejected.** The unmerged streaming terminal (its timeout does not work and four stuck commands block every Git call). The unmerged custom backends for two more agents (ACP replaces them).

**Would change if.** The first native release needs schedules. They only need `session.send` and a durable store.

### B10. Modules, order of work, tests

**Call.** Split `main.rs` first (39 files, the tests stay green), make the crate a library plus a thin binary, then build in four parallel tracks against frozen seams and the fixture files, with at most five engineers at a time, then integrate and delete. Sections 12, 15, 16.

**Why.** The normaliser, the timeline and both projections are pure functions; they can be built and tested from recordings before the session actor exists. The three seams (the agent connection, the core's two handles, the projection functions) can each be faked, so no track waits for another.

**Rejected.** Keeping today's 10-function backend seam as the main abstraction (it has the shape of the Codex app-server and would make every agent imitate it). Adding to `main.rs` without splitting it (17,678 lines). A trait with one implementation per agent (the differences are data, section 6.8).

**Would change if.** The core track runs late. Then the legacy edge ships on the new core first (15.3).

### B11. Deletions

**Call.** Delete the rollout tailer, the Codex app-server client and its method allowlist, the OpenCode HTTP/SSE client, and `services/cursor-app-server` with its package entries (`@cursor/sdk`). Keep `apps/macos`. `services/mac-bridge` is **not** deleted in this change: its folder, its scripts and its CI entry stay as they are, and removing it is a suggested follow-up (18.2). The same holds for anything else this work does not replace. Root `ios/` and `apps/telegram-miniapp`, which `AGENTS.md` still describes, **are not in the repository** (checked: no tracked files); only the stale text in `AGENTS.md` goes. Section 13.

**Why.** One live path per agent. A kept fallback is a second system that has to stay correct; the previous npm version is the fallback.

**Rejected.** The old engines behind a switch for shipped clients.

**Would change if.** A shipped client proves to depend on one of the removed forwarded methods. It then gets a row in the legacy contract.

### B12. Migration and versions

**Call.** Version 6.0.0 for the npm package and the crate (lockfile synced). Pre-releases `6.0.0-next.N` on the `next` dist-tag through the existing workflow, then `latest`. No data migration except copying the push registry. Rollback is `npm i -g clawdex-mobile@5.2.3`. Section 14.

**Why.** The agents own the conversations, so there is nothing to convert and the way back is one command. The gate before `latest` exists because shipped apps install `latest` without asking.

**Rejected.** New environment names or a new config file (the phone-triggered update reuses the old env file). Renaming the binary (scripts and the macOS app start it by name).

**Would change if.** The pre-release shows a break for shipped clients that cannot be fixed quickly. Then 5.x stays on `latest` until the native app ships.

## 4. Data model

The wire objects of `bridge-protocol.md` section 6 are the core's objects. `core/model/` declares them once as plain Rust data with `serde` (camelCase); the v2 edge serialises them as they are, the legacy edge projects them. Field meanings are defined in the protocol document only; this section adds what is internal. A block of Rust in this document shows the shape, not every field: for names and signatures the file it names is the reference. What a call does and what goes over the wire is decided here and by the examples in `contracts/`.

```rust
// core/model/  (data only, no behaviour)
pub type Rev = u64;          // counter, only grows within a bridge instance
pub type Ms  = i64;          // milliseconds since the Unix epoch
pub struct SessionId(pub String);   // "<agentId>:<agent session id>"
pub struct AgentId(pub String);     // "codex" | "opencode" | "claude" | "cursor" | custom id

pub struct AgentView   { /* protocol 6.1 */ }
pub struct SessionRow  { /* protocol 6.2 */ }
pub struct SessionDetail { pub row: SessionRow, pub options: Vec<OptionDesc>, pub commands: Vec<SlashCommand>,
                           pub queue: QueueView, pub can: SessionCan, pub usage: Option<Usage>, pub history: History }
pub struct Turn    { /* protocol 6.4 */ }
pub struct Item    { /* protocol 6.5: common fields */ pub body: ItemBody }
pub enum   ItemBody { User { user }, Assistant, Thought, Tool { tool }, Plan { plan }, Request { request }, Notice { notice } }
pub struct Request { /* protocol 6.6 */ }
pub struct QueueItem { pub id: String, pub turn_id: String, pub message_id: Option<String> /* none for a legacy send */,
                       pub content: Vec<ShownBlock>, pub created_at: Ms }

/// What a session actor commits. One value = one `rev` step = the params of one `session.event`.
pub struct SessionEvents { pub session_id: SessionId, pub prev: Rev, pub rev: Rev, pub events: Vec<SessionEvent> }
pub enum SessionEvent { Session { session: Box<SessionDetail> }, Turn { turn: Turn }, Item { item: Item },
                        Delta { item_id: String, field: DeltaField, offset: u64, text: String },
                        Reset { reason: String } }

// core/hub.rs: what travels on the hub
pub enum Change {
    Session { events: SessionEvents, content: Vec<ItemContent> },      // content: what the whole items in `events` leave out (12.4)
    Rows    { changed: SessionsChanged, first_list: Option<AgentId> }, // first_list: these rows are an agent's first complete list
    Request (Request),
    Agents  (Vec<AgentView>),
    Bridge  (BridgeView),
    Git     { cwd: std::path::PathBuf },                               // the working tree of this folder may have changed
    GitStatus(GitChanged),                                             // what Git says after one or more `Git` with this folder (12.4)
}

// core/error.rs
pub struct CoreError { pub message: String, pub data: Box<ErrorData> }
// `data.code` is a word of protocol section 14. `CoreError::new(code, message)` sets `data.retryable` from the word;
// `.with(|data| ..)` adds the facts that go with it.

// core/model/request.rs
pub struct ResolvingClient { pub name: String, pub device_id: Option<String> }
// A legacy socket has no device id; its name is "Clawdex" (protocol 6.6, `resolution.client`).
```

Internal state that never reaches a wire:

| Where | Field | Use |
|---|---|---|
| `Timeline` | `rev`, `turns`, `items` (ordered), `index: id -> position` | The session's content in memory. |
| `Timeline` | `next_seq: u64` | Every item gets `seq` when it enters the timeline; `seq` grows in timeline order (protocol 6.5). An item is never put between two existing ones without a `reset`. |
| `Timeline` | `cursor: Option<String>` | Last `_session/read` cursor, for follow polling. |
| `Timeline` | `from_start: bool`, `before: Option<String>` | Whether the oldest loaded item is the first of the session; paging cursor. |
| item slot | `text_full` (up to 1 MiB), `output` (ring, last `outputKeepBytes`), `output_bytes` (total seen), `patches: Vec<FilePatch>`, `input_json` | What `item.read` serves. The wire item carries only the inline part. |
| item slot | `source` (`Live` or `Replay`) | A replayed item never opens an agent turn and never causes a push. |
| actor | `binding`, `prompted: bool`, `subscribers` | Section 5.2. `prompted` is true for every session that came from `session/list` or has a ledger record; it is false only for a session made by `session/new` in this process that was not prompted yet. |
| actor | `own_activity_at: Ms` | Set to now whenever a frame of this session arrives on our connection (update, request, call answer) and whenever we write a call for it. Tells our own changes from activity elsewhere (S11). |
| actor | queue items and user items | Hold the whole message for the dispatch. On the wire, each text block of `QueueItem.content` and of `user.content` is cut to `blockTextBytes` (4,096) and marked `truncated`, so a session detail stays small however long the queued messages are (protocol 6.8). `Item.text` of a user item is the whole text, with the inline limit of 7.2. Each waiting message keeps the option changes that came with it (`Vec<OptionChange>`, section 10); they are applied before its prompt (T0, T2). |
| actor | `removed_ids` | The `messageId`s taken out of the queue (Q7, Q10), kept until the bridge stops. A repeat of such a send answers `removed` (5.5). |
| actor | `pending_send: Option<{message_id, waiters}>` | A send that waits for the attach (T0). Counts as an active turn for the queue rules and for de-duplication. |
| actor | `agent_turn: Option<String>` | The agent's own id of the running turn, when the profile has a turn marker (7.10). Written to the ledger as the turn's anchor. |
| actor | `person_ended_at: Option<Ms>` | When a person pressed Stop or gave the rejecting answer that ends the active turn (Q4). |
| actor | `stale_frames: u64` | Frames dropped because the binding was not `attached` (T22). The bridge's log says how many; no command shows the number, because a person can do nothing with it. |
| registry | `rows: HashMap<SessionId, SessionRow>`, `list_rev`, `by_agent_session: (AgentId, String) -> SessionId` | The index. |
| registry | `session_rev: Rev` | The highest `rev` that any session had. A timeline that is loaded starts above it, also when its session was loaded before (S17) or was gone for a while, so a client's older `have.rev` gets a snapshot and never a wrong difference. |
| ledger | one record per turn | Section 8.3. |

### 4.1 Ids

| Object | Id | Made by |
|---|---|---|
| Session | `<agentId>:<agent session id>` | agent |
| Turn run by the bridge | `t_<ULID>` | bridge, before the agent is touched |
| Turn found in history and not in the ledger | `h_<16 hex>` = SHA-256 of `<session id>\n<anchor>`. `anchor` is the first of these that the replay gives: the agent's own turn id (profile turn marker, 7.10), the `messageId` of the user chunk that starts the turn, the id of the first agent-made item of the turn, `#<n>` (the turn's position). A turn keeps the id it first got for as long as its timeline lives: a re-read never renames a turn, the anchor is only used to find it again. | bridge, stable across re-reads |
| Tool item | the agent's `toolCallId` | agent |
| Assistant or thought item | the agent's `messageId`; when absent `<turnId>:a<n>` or `<turnId>:th<n>`, `n` counting segments of that kind in the turn | agent or bridge |
| User item | `<turnId>:user`; a steered message `<turnId>:steer:<n>` | bridge |
| Plan item | `<turnId>:plan:<planId>`, or `<turnId>:plan` without a plan id. For the plan of a sub-agent the id of its tool item comes in between: `<turnId>:plan:<parentItemId>:<planId>` | bridge |
| Notice item | `<turnId>:x<n>`; `x_<ULID>` for a notice outside any turn | bridge |
| Request and its item | `r_<ULID>` (the item id is the request id) | bridge |
| Queue item | `q_<ULID>` | bridge |

Agent-made ids are opaque. They are compared only within one session.

### 4.2 Times

`createdAt` of an item is the bridge's clock when it first saw the item live. For replayed items it is taken from the id when the profile says how (profile `time_from_id`: Codex ids are UUIDv7, whose first 12 hex digits are epoch milliseconds; OpenCode `msg_` and `ses_` ids carry a time of their own), else it is missing (the wire field is optional). Turn times come from the ledger. Replay order is kept whatever the times say.

## 5. State machines

Each table reads: in this state, when this event happens and the guard holds, do the effect and move to the next state. Events not listed for a state are ignored and logged at debug level. Every effect that changes a wire object ends with "commit": raise the counter and publish.

Four rules hold for every session actor. The tables rely on them.

1. **Wire order.** Everything an agent sends for a session reaches that session's mailbox in the order it was written: updates, requests, and the answers to the session's own calls (`AgentMsg::CallDone`, 12.3). A prompt result is therefore handled after every update written before it, and the answer of a history read after the replay it produced.
2. **No inline wait.** The actor never awaits an agent call. It writes the call, remembers what it is waiting for and returns to its mailbox; the answer or a timeout comes back as a message. A slow `session/close` cannot stop a session from serving `open`.
3. **Bounded mailbox.** 1,024 messages of the agent (`AgentMsg`). The agent's reader awaits when a mailbox is full, so pressure reaches the agent's stdout and not the bridge's memory. Calls of clients come on a second channel of the actor that has no bound: a call is in line the moment it is made and never waits behind a flood of updates. What a client can have in flight is limited where it comes in: a socket reads no further while 64 of its requests are unanswered.
4. **Settle rule.** Whenever the binding leaves `attached` (S12, S13, S14, T16, T24, `gone`), every tool item of the session that is `pending`, `running` or `background` becomes `interrupted` in the same commit, and open requests about them close (R12). One exception: for an agent whose profile says `close_stops_work: false` (OpenCode: background commands and sub-agents go on after `session/close`, tested), a mere close leaves `background` items as they are; they are settled when the agent's process exits.

### 5.1 Agent process (`agents/supervisor.rs`, one machine per agent)

States are the values of `Agent.state`.

| # | State | Event | Guard | Effect | Next |
|---|---|---|---|---|---|
| A1 | (none) | bridge start | agent not in the enabled set | | `disabled` |
| A2 | (none) | bridge start | enabled | start `detect` in the background | `checking` |
| A3 | `checking` | detect done | program and adapter found, versions ok | store launch command, `version`, `adapterVersion` | `stopped` |
| A4 | `checking` | detect done | program missing | `problem` `agent_not_installed` with the install hint as `action.command` | `notInstalled` |
| A5 | `checking` | detect done | version below `min_version` | `problem` `agent_unsupported_version` (found, needed) | `unsupportedVersion` |
| A6 | `checking` | detect done | adapter missing, or the Node it needs is missing or too old (9.2) | `problem` `agent_adapter_missing` with the sentence of 9.2 and, where one exists, `action.command` (e.g. `clawdex agents install claude`) | `adapterMissing` |
| A7 | `stopped`, `crashed` | need: a call wants the connection, or a client connects while no other is connected. The second is a need for every agent that was found: each is started and asked for its sessions, and `listedAt` is set when its first list is in (A9) | start budget not used up | spawn; record in `children.json`; `initialize` (90 s) | `starting` |
| A8 | `crashed` | need | 3 starts in the last 60 s | answer `agent_crashed` with `retryAfterMs`; nothing is started | `crashed` |
| A9 | `starting` | `initialize` result | `protocolVersion == 1` and no top-level `info` | store capabilities and auth methods; ask `auth/status` when advertised; run the profile's login step when it has one (9.6); first `session/list`. When that list is complete: publish its rows (`Change::Rows`), then set `listedAt` and publish the agents, in that order, so a client that sees `listedAt` holds every row | `ready` or `signedOut` |
| A10 | `starting` | `initialize` result | another version, or `info` at the top level (ACP v2) | kill; `problem` `agent_unsupported_version` "speaks a newer protocol" | `unsupportedVersion` |
| A11 | `starting` | error, timeout or exit | | kill; `problem` `agent_crashed` with the first line of stderr; counts against the budget | `crashed` |
| A12 | `ready` | the agent has `auth/status`: it or `auth/status_update` says unauthenticated. The agent has none: the login step fails, or `session/new` or `session/list` answers the profile's auth error | | `problem` `agent_signed_out`, `action.kind` `signIn` when a phone method exists, else `command` | `signedOut` |
| A13 | `signedOut` | auth update says authenticated, or `authenticate` returns; without `auth/status`: the next `session/new` or `session/list` succeeds | | clear problem; refresh list and quota | `ready` |
| A14 | `ready`, `signedOut` | process exits or stdout closes | | generation + 1; tell every session actor of the agent (T14, S14, S15); expire requests; `problem` `agent_crashed` if a turn was running or the exit was not asked for | `crashed`, or `stopped` when asked for |
| A15 | `ready`, `signedOut` | 10 min with no attached session and no connected client; or, for an agent without `session/close`, 10 min in which every attached session met the guard of S12 | | `Stopping` to the actors, then the shutdown ladder (section 6.7) | `stopped` |
| A16 | `ready` | one timeout of `session/close` or of the cancel escalation (T16); or three call timeouts in a row with no frame received from the process in between | | state shown for the moment it takes to kill; kill the process tree; then as A14 | `unresponsive` then `crashed` |
| A17 | any but `disabled` | `agents.restart` or legacy `bridge/codex/app-server/restart` | | `Stopping { AgentStop }` to the actors; shutdown ladder; clear the start budget; detect again; spawn | `starting` |
| A18 | `notInstalled`, `unsupportedVersion`, `adapterMissing` | `agents.list {refresh:true}`, `agents.restart`, or 60 s timer while a client is connected | | detect again | `checking` |
| A19 | any | bridge shutdown | | `Stopping { BridgeExit }` to every actor, wait up to 2 s for them (T23), then the shutdown ladder for all agents in parallel | (exit) |

Every transition publishes `Change::Agents` with the whole list. A need that arrives during `starting` waits for A9 to A11, at most 90 s.

Sign-in without `auth/status` (OpenCode, Cursor, most custom agents). A `session/prompt` that answers the auth error fails its turn with `agent_signed_out` and leaves the agent `ready`: OpenCode answers that error when one provider rejects a key while the others work (recorded). Only `session/new` and `session/list` move the agent to `signedOut`. While it is `signedOut` and a client is connected, the supervisor repeats the login step, if any, and `session/list` on `agents.list {refresh:true}` and every 60 s; the first success is A13.

### 5.2 Session binding (`core/session.rs`, per session)

How a session of the index relates to the agent process. `history.state` on the wire follows it.

| # | State | Event | Guard | Effect | Next |
|---|---|---|---|---|---|
| S1 | `unloaded` (row only, no actor) | `open`, legacy `thread/read`, `send`, any call that needs content | for an agent without `_session/read` the folder passes the trust check (11.1), else the call fails `folder_untrusted` and nothing is started. `_session/read` runs nothing of the folder | start the actor; `history.state = loading`; read history (section 7.10). A v2 `open` waits at most 5 s for the read and is then answered with what is in memory and `history.state: loading`; a legacy `thread/read` and a `send` wait for the read to end | `loading` |
| S2 | `loading` | history read finished | agent has `_session/read` | timeline built; cursor stored; `history.state = ready`; commit. If an `open` was answered in the meantime with `history.state: loading` (it waits at most 5 s, 12.3), the commit is a `Reset` with reason `loaded`, so that subscriber opens again | `viewing` |
| S3 | `loading` | history read finished | agent has no `_session/read` (history by `session/load`) | same; the agent now holds the session open on our connection; `lock = here` | `attached` |
| S4 | `loading`, `attaching` | agent answers "unknown session" (profile `unknown_session`) | | remove the row; waiting calls get `session_gone` | `gone` |
| S4b | `attached` | a prompt answers "unknown session" (the agent dropped the session on our connection: its own child restarted, or a close we did not see; recorded for Codex after a close) | first time for this turn | binding to `viewing`; S6 with its guards (a folder that no longer passes the trust check ends the turn by T3); write the prompt again. A second "unknown session" is S4. | `attaching` |
| S5 | `loading` | any other failure, or the agent is not usable | | `history.state = unavailable`, `history.message`; commit (a `session` event for subscribers); calls that read get what is in memory, and the edges tell a client that holds a copy to keep it (protocol 8.3; legacy `thread/read` answers the sentence when nothing is in memory); calls that write get the agent's error | `viewing` |
| S6 | `viewing` | `send`, `setOption`, legacy `turn/start`; or a turn enters `starting` (T1) | no history read is in flight (else wait for it); the folder passes the trust check (11.1), else the waiting call fails `folder_untrusted`, nothing is sent to the agent and the binding stays `viewing` | `session/resume {sessionId,cwd,mcpServers:[]}` when the agent has `resume`, else `session/load` with its updates treated as replay | `attaching` |
| S7 | `attaching` | success | | `lock = here`; take `configOptions` from the result; go on with the waiting call | `attached` |
| S8 | `attaching` | lock refusal (profile `lock_error`, either of its shapes) | | `lock = elsewhere`; waiting call fails `session_open_elsewhere` with `retryAfterMs: 60000` | `viewing` |
| S9 | `attaching` | other error or 90 s timeout | | waiting call fails with the mapped error | `viewing` |
| S10 | `viewing` | follow tick, every 2 s; or a legacy `thread/read` of the session (then at most once a second) | a subscriber exists or the read asked; agent has `_session/read`; no read in flight | `_session/read` from the cursor; upsert what comes (7.10); `elsewhereAt = now` only if the read added an item whose id the timeline did not hold | `viewing` |
| S11 | `viewing`, `attached` | list refresh shows `updatedAt` more than 2 s after `own_activity_at` | agent has no `_session/read`; no turn of any origin is active and no tool item is `running` or `background` (else the check is repeated at the next list refresh after that ends); a subscriber exists; the folder passes the trust check (else the read is skipped) | read history again and merge by id (section 7.10); `elsewhereAt = now` only if the merge added an item whose id the timeline did not hold | `attached` with `lock = here` (the read is a `session/load`, which leaves the session open at the agent) |
| S12 | `attached` | 120 s idle | agent has `session/close`; no turn, no pending send, queue empty or held, no open request, no `running` or `background` tool item, `prompted` | `session/close` (10 s); `lock = none`; settle rule | `viewing` |
| S13 | `attached` | `release` | agent has `session/close` (else `can.release` is false and the call answers `not_supported`); no active turn (else the call answers `turn_running`; `can.release` is false then) | `session/close`; settle rule; if no other session of this agent is attached, stop the agent process (an exit frees Codex's lock at once; a close alone keeps it for about 60 s, recorded) | `viewing` |
| S14 | `attached`, `attaching` | agent process closed (A14) | | T14 for an active turn; `lock = none`; settle rule | `viewing` |
| S15 | `attached` (never prompted) | agent process stops | | the agent never stored it: remove the row | `gone` |
| S16 | any | `delete` | agent has `delete` | `session/delete`. On success remove the row, marks and ledger file. On an error keep everything and answer the mapped error (`session_open_elsewhere` for a lock shape). | `gone`, or unchanged |
| S17 | `viewing` | memory pressure (more than 40 loaded sessions or 256 MiB of timelines) | no subscriber, least recently used | drop the actor and its timeline; a timeline that is loaded later starts above every `rev` that was given (`session_rev`, section 4) | `unloaded` |

A copy does not attach the original. The registry sends `session/fork` on the agent's connection, also while another program holds the session (recorded for Codex: `contracts/acp/codex-writers-2.jsonl`). The copy is a new session with `lock: none`.

New sessions do not pass through `loading`: `session.create` calls `session/new` and the actor starts in `attached` with an empty timeline and `prompted = false`. A session that was never prompted is not closed on idle (the agent would lose it) and is forgotten when its process stops (S15). Both clients create a session at the first send, so this is rare.

An agent without `resume` and without `close` (Cursor, some custom agents) works through the whole table: it attaches by `session/load` (S6), is never closed on idle (S12 guard), offers no release (S13 guard), and its process is stopped by A15 when all its sessions have been idle for 10 minutes. A forced stop ends in A16 (T16).

No history read (`session/load` or `_session/read` from the start) is started while a turn of any origin is active or a tool item is `running` or `background`: live chunks can arrive between the read request and its answer and cannot be told from replay (recorded for both agents). The actor tells replay from live by `AgentMsg::CallDone`: every update between writing a read and its `CallDone` is replay.

### 5.3 Turn (`core/session.rs`, at most one active turn per session)

| # | State | Event | Guard | Effect | Next |
|---|---|---|---|---|---|
| T0 | no active turn; binding `loading`, `viewing`, `attaching` or `attached` | `send` accepted as a new turn (rule Q1) | | Set `pending_send` with the `messageId` first. If the binding is `loading` or `attaching`, wait until it settles (S2, S3, S5; S7, S8, S9). If it is then not `attached`: S6. Then apply the option changes the send carries (section 10). Wait up to 10 s for all of it. A second call with the same `messageId` in that time joins the wait and gets the same answer. A refusal in that time is the call's error: `pending_send` is cleared and nothing else is recorded. If the queue is not empty then, it is held with the reason `failed` and the sentence of the error. One exception, for a message that a shipped app sent through its queue call (`Outgoing.keep`): when the refusal is S8, the message is not lost. It becomes the head of the queue, the queue is held with the reason `open_elsewhere` and the sentence of the error, and the call answers `queued`. | (none), or T1 |
| T0b | a send is pending (T0) | `stop` | | T1 at once, so the send answers `started`; then T4. Nothing is sent to the agent. The stop answers `stopping`, `stopped: true`. | `interrupted` (`stopped`) |
| T1 | no active turn | attach done or 10 s passed; or the queue dispatches its head | | clear `pending_send`; mint the turn id (a queue item already has one); add the `user` item; ledger `start`; commit turn, item, session; answer the caller `started`. If the binding is `viewing`: S6, as in T0. | `starting` |
| T2 | `starting` | binding is `attached` | every option change that section 10 does not allow to be skipped was applied | write `session/prompt` as an ordered call; `prompted = true` | `running` |
| T3 | `starting` | binding failed (S4, S8, S9), the trust check of S6 failed (`folder_untrusted`), the agent is unusable, or a mode change that must not be skipped was refused (`option_rejected`) | | `Turn.error` with that code; notice item; hold the queue (`failed`) | `failed` (`error`) |
| T4 | `starting` | `stop` | | the prompt is never written | `interrupted` (`stopped`) |
| T5 | `running`, `stopping` | `session/update` | | normalise (section 7); a turn marker (7.10) sets `agent_turn` and the ledger `anchor`; commit | same |
| T6 | `running`, `stopping` | agent request | | `running`: R1 or R2. `stopping`: answer `cancelled` at once, no request item (the person has stopped the turn; an unanswered request would keep the prompt open until T16) | same |
| T7 | `running`, `stopping` | prompt result `end_turn` | | close streaming items; `finalItemId` = last root-level assistant item of the turn | `completed` (`end_turn`) |
| T8 | `stopping` | prompt result `cancelled` | | | `interrupted` (`stopped`) |
| T9 | `running` | prompt result `cancelled` | a request of this turn was answered with an option flagged `endsTurn`, a rejecting option, or `decline`/`cancel` | | `interrupted` (`declined`) |
| T10 | `running` | prompt result `cancelled` | none of the above | wait up to 3 s: an agent that is going down often answers `cancelled` first. If its process closes in that time, T14 applies instead. | `interrupted` (`stopped`) |
| T11 | `running`, `stopping` | prompt result `refusal`, `max_tokens`, `max_turn_requests` | | `Turn.error.code` = `refused`, `output_limit`, `request_limit` | `failed` (same word as the stop reason) |
| T12 | `running`, `stopping` | prompt result with an unknown stop reason | | log it | `completed` (`unknown`) |
| T13 | `running`, `stopping` | the prompt is answered with a JSON-RPC error | the error is not "connection closed" (that is T14) and not "unknown session" the first time (that is S4b) | map it (section 7.13); notice item with the message. The profile's auth error gives `agent_signed_out` and changes the agent's state only as A12 says. | `failed` (`error`) |
| T14 | `starting`, `running`, `stopping` | agent process closed, or the prompt call fails because the connection closed | | settle rule; open requests `expired`; notice `agent_crashed` | `failed` (`agent_exited`) |
| T15 | `running` | `stop` | | `person_ended_at = now`; withdraw open requests (R11); send `session/cancel`; start a 10 s timer | `stopping` |
| T15b | `stopping`, origin `agent` | the agent says the turn is over: activity marker `idle`, the turn marker's end, or the quiet rule (7.11). There is no prompt of ours whose result could say it (recorded: the marker comes 12 ms after the cancel). | | | `interrupted` (`stopped`) |
| T16 | `stopping` | 10 s timer | | Agent has `session/close`: `session/close` (10 s limit); binding to `viewing`; settle rule; notice `stop_forced`. If the close times out too, or the agent has no `close`: A16, which ends the turn through T14 with the notice `stop_forced` instead of `agent_crashed`. | `interrupted` (`stopped`) |
| T17 | ended | an update for an item of this turn | binding `attached` | upsert the item; the turn keeps its state (section 7.11) | ended |
| T18 | no active turn | the normaliser answers `Applied::NeedsTurn` (12.3), which means new work: a work update outside a prompt, the activity marker `active`, a turn marker's start, or an agent request (section 7.11) | binding `attached`; no prompt of ours is in flight | open a turn with origin `agent`; `agent_turn` from the marker when there is one; then handle the frame as T5 or T6 | `running` |
| T19 | `running`, origin `agent` | activity marker `idle`, the turn marker's end, or the quiet rule (section 7.11) | | | `completed` (`end_turn`) |
| T20 | `running`, origin `agent` | `send` from a person | | No special case: rule Q2. The message waits in the queue and is dispatched when the agent's turn ends (T19, Q3). The prompt is not written while the agent's own turn runs: Codex queues it behind that turn and the two turns' updates could not be told apart (recorded). | `running` |
| T21 | (bridge start) | the ledger holds a turn without an end record | | append the end record | `failed` (`bridge_restarted`) |
| T22 | any; binding not `attached` | a live update, an agent request or a prompt result arrives for the session | | drop it and say so in the bridge's log (`stale_frames + 1`); an agent request is answered `cancelled` | same |
| T23 | `starting`, `running`, `stopping` | `Stopping` (A15, A17, A19) | | send `session/cancel`; close open requests (R12); settle rule; ledger `end`. No notice and no push. `AgentStop` is what a person asked for, so it ends the turn as Stop does, and the queue is held as `stopped`. | `BridgeExit`: `failed` (`bridge_restarted`). `AgentStop`: `interrupted` (`stopped`) |
| T24 | no active turn | `stop` | a tool item is `running` or `background` (work that outlived its turn), the agent has `session/close` and its profile says `close_stops_work` (Codex: nothing else stops a background command, `session/cancel` and `_session/async_task/stop` do not; recorded) | `session/close` (10 s); binding to `viewing`; settle rule; result `stopped: true` | (none) |
| T25 | no active turn | `stop` | otherwise | nothing; result `stopped: false`. With background work that the agent cannot stop (OpenCode, tested) `can.stop` is false and the way to stop it is `agents.restart`. | (none) |

At every ending: set `endedAt`, write the ledger `end` record, fix `Turn.files` and `Turn.steps` (the number of the turn's tool items without a parent; while the turn runs the field is brought up to date whenever the turn is committed for another reason), and settle the turn's tool items that are still `pending` or `running`. After `completed`: a `running` item is background work and gets `background: true`; a `pending` item that an open request is about stays `pending`; any other `pending` item becomes `interrupted`. After any other ending they become `interrupted`, except items already marked `background`. Then apply rule Q3 or Q4 to the queue, clear `agent_turn` and `person_ended_at`, and commit.

### 5.4 Request (`core/session.rs`; sign-in requests in `agents/supervisor.rs`)

States are the values of `Request.state`. A request never returns to `open`. The session actor is the only writer of its requests. It tells the registry with a direct call before it publishes; the registry's index of open requests has no other writer for a session's requests (sign-in requests: the supervisor). A hub reader can fall behind, so the index is never fed from the hub.

| # | State | Event | Guard | Effect | Next |
|---|---|---|---|---|---|
| R1 | (none) | `session/request_permission` | | with no active turn: T18 first. Build the Request (section 7.6); if it names a tool call the timeline does not have, create that tool item first; add the request item; commit; publish `Change::Request` | `open` |
| R2 | (none) | `elicitation/create`, mode `form`, with a session id | | with no active turn: T18 first. Kind `question`; fields from the schema (section 7.7) | `open` |
| R3 | (none) | `elicitation/create`, mode `url`, with a `requestId` of a running `authenticate` | | kind `signIn`, no session; answer the agent `{action:"accept"}` at once (it means "shown"); url, code, message | `open` |
| R4 | `open` | `resolve` with `optionId` | the option was offered | answer `{outcome:{outcome:"selected",optionId}}`; `resolution.by = client`; a rejecting option sets `person_ended_at` | `answered` |
| R5 | `open` | `resolve` with `answers` | valid for the fields | answer `{action:"accept",content}` (section 7.7); ledger `answer` record | `answered` |
| R6 | `open` | `resolve` with `action` `decline` or `cancel` | | permission: `{outcome:{outcome:"cancelled"}}`; question: `{action:"decline"}` or `{action:"cancel"}`; sign-in: `$/cancel_request` for the `authenticate` call; sets `person_ended_at` | `answered` |
| R7 | `open` | `resolve` with an option that was not offered, or with invalid answers | | error `option_unknown` for the option, `invalid_answer` for the answers; nothing changes | `open` |
| R8 | not `open` | `resolve` | | result `applied: false` with the request as it is | same |
| R9 | `open` | the agent cancels it (`$/cancel_request` with its id, or `elicitation/complete`) | | `resolution.by = agent` | `withdrawn` |
| R10 | `open`, permission | the tool item it is about reaches a final status | | answer `cancelled`; `resolution.by = agent` | `withdrawn` |
| R11 | `open` | `stop` of the session (T15) | | answer `cancelled` / `cancel`; `resolution.by = bridge` | `withdrawn` |
| R12 | `open` | agent process closed, the binding left `attached`, or `Stopping` | | answer the agent if it can still hear it; `resolution.by = bridge` | `expired` |
| R13 | `open`, sign-in | 15 min | | `$/cancel_request` for `authenticate` | `expired` |
| R14 | `open`, sign-in | `authenticate` returns | success | `resolution.by = agent`; A13 | `answered` |
| R15 | `open`, sign-in | `authenticate` fails | | `resolution.by = agent`; the error text becomes the agent's `problem.message` | `withdrawn` |

The end of a prompt does **not** close its requests. A sub-agent's permission request can stay open after the parent prompt was answered, and a question may stay open after its prompt ended (both recorded). Answering later starts agent work outside a prompt, which is T18. Every agent request gets exactly one JSON-RPC answer: `AgentRequest` answers with an internal error if it is dropped unanswered (tested).

### 5.5 Queue (`core/session.rs`)

State: the waiting messages in order, each a `QueueItem` with its option changes, and `held: Option<{reason, message}>`. In memory only.

| # | Event | Guard | Effect |
|---|---|---|---|
| Q1 | `send`, delivery `auto` | no active turn of any origin, no pending send, and the queue is empty | start a turn (T0). One refusal comes first: a v2 call without `force`, for an agent without a lock, while `elsewhereAt` is younger than 60 s, answers `session_active_elsewhere` (7.11) and nothing is recorded |
| Q2 | `send`, delivery `auto` or `queue` | a turn of any origin is active, a send is pending, or the queue is not empty | append; result `queued` with the pre-minted `turnId`; if `held`, clear the hold and dispatch the head when idle |
| Q3 | a turn ends | `completed` and the turn was not `stopping`; queue not empty, not held | dispatch the head (T1) |
| Q4 | a turn ends | any other ending, or any ending of a turn that was `stopping`; queue not empty | If the person ended the turn (it was `stopping`, or it ended `declined`) and a queue item was accepted after `person_ended_at` (the person stopped or declined and then sent): no hold, dispatch the head. Otherwise `held = {reason, message}`; `reason` is `stopped` for a turn that was `stopping`, else `failed`, `declined` or `agent_exited` by the ending; nothing is dispatched. |
| Q5 | `send`, delivery `steer` | a turn is `running` and the agent can steer | `_session/steering` with `idleBehavior: "promptRequired"`; ledger `steer` record; on `injected` add a `user` item with intent `steer`; result `steered`. On `promptRequired` or an error: if no turn is active by then, start a turn with the message (Q1); else put it at the head of the queue, result `queued`. One exception: the person ended the turn in the meantime and sent nothing after that. Then the message waits at the head of the held queue, as in Q4, and starts nothing |
| Q6 | `send`, delivery `steer` | otherwise | as Q1 or Q2, but at the head of the queue |
| Q7 | `queue.update remove` | | The item exists: remove it, remember its `messageId` as removed, result `removed: true`. It does not (already sent, or removed before): nothing, `removed: false`. |
| Q8 | `queue.update steer` | as Q5 | remove it from the queue and steer it, with the same fallback as Q5 |
| Q9 | `queue.update resume` | held | clear the hold; dispatch the head when idle |
| Q10 | `queue.update clear` | | drop all items and the hold; remember their `messageId`s as removed |

A hold with the reason `open_elsewhere` (T0) is cleared by attaching first: `resume`, or a send that clears the hold, starts S6, and the head is dispatched when the binding is `attached` (S7). On S8 the hold stays with its sentence, and no turn is made of the message.

`messageId` de-duplication runs before these rules: a `messageId` found in the pending send, in the queue, in a turn or steered item of the timeline, in the ledger or among the removed ones answers with `duplicate: true` and the message's state **now**: `started` with its turn, `steered`, `queued` with its queue item, or `removed`. A repeat never sends anything to the agent. The removed ids are kept in memory until the bridge restarts; after a restart such a repeat is a new message, which the client avoids by dropping a message from its outbox when `queue.update` answered `removed: true` (protocol section 10, step 19). A turn that failed keeps its `messageId`: sending the same text again needs a new id.

## 6. The ACP client

### 6.1 Framing and ids (`acp/conn.rs`)

| Topic | Rule |
|---|---|
| Transport | The child's stdin and stdout. One JSON object per line, UTF-8, `\n` ends a line. No batches. stderr is drained into a 64 KiB ring for diagnostics. |
| Our request ids | `i64`, counting up from 1 per connection. |
| Their request ids | Number or string. Echoed back exactly as received. |
| Matching answers | By id. A numeric string that equals one of our open ids is accepted as that id. An answer for an id that is not open is noise. |
| Line limit | 32 MiB. A longer line is skipped up to the next `\n` and reported as noise. |
| Write order | One writer task; frames leave in the order the callers queued them. |
| Read order | One reader task calls the handler for every frame in wire order. The handler must not block; it posts to a mailbox. |
| Ordered calls | Every call a session actor makes (`session/prompt`, `session/load`, `_session/read`, `session/resume`, `session/close` and the rest) is sent with `request_ordered`: its result is handed to the handler from the reader task, after every update the agent wrote before it, and reaches the session's mailbox as `AgentMsg::CallDone`. This is what makes "the turn ended" arrive after the turn's last update (tested) and what tells replay from live after a history read (5.2). |
| Session of a frame | `params.sessionId`, after the profile's `child_separator` rule: Codex writes a sub-agent's updates and requests under `<root>:subagent:<thread>` (recorded), and the reader sends them to the root session's mailbox with the child id kept beside them. |

### 6.2 Leniency

| What arrives | What we do |
|---|---|
| A line that is not JSON, or JSON that is not an object (log text on stdout, an array) | Skip it, `on_noise`. After 100 noise lines in a row the connection is closed with reason `garbage` (A11/A14). |
| A notification with an unknown method | Passed up; the core ignores what it does not know. |
| A request with an unknown method | Answered `-32601`. This includes every `fs/*` and `terminal/*` request. |
| An answer with both `result` and `error`, or neither | `error` wins; neither is an internal error for the caller. |
| A missing `jsonrpc` field | Accepted. |
| Unknown fields anywhere | Ignored. Never `deny_unknown_fields`. |
| An unknown `sessionUpdate` kind, tool kind, status, stop reason, content block type | Section 7 gives the fallback for each. None is an error. |
| A `session/update` for a session that nobody routes (after `child_separator`) | Dropped and counted. One exception: a session that an answer to `session/new` or `session/fork` has just named. The agents describe it right behind that answer (Codex: `available_commands_update`, recorded), before anybody can route it, so up to 64 of its frames are kept and its first `route` gets them. |
| stdout closes while the process still runs, or the process exits while a grandchild holds stdout | The connection is closed either way (tested). |

### 6.3 Version policy

The bridge sends `protocolVersion: 1`. The agent must answer `1`. Any other number, or an `info` object at the top level of the answer (the mark of an ACP v2 agent), ends the start with state `unsupportedVersion` and the message "`<name>` speaks a newer protocol than this bridge. Update the bridge." For Claude the bridge also sets `CLAUDE_AGENT_ACP_PROTOCOL=v1`.

Adding v2 later means: a second value in `AgentProfile.protocol`, a second decoder in front of `core/normalize.rs`, and nothing above the core. No v2 code is written now.

### 6.4 `initialize`

Sent once per process start. The same object goes to every agent. It was sent to the real Codex adapter 2.18.0 and to OpenCode 2.6.7 in the lab; both accepted it and behaved as section 7 says (tested). Claude was read in source only.

```json
{
  "protocolVersion": 1,
  "clientInfo": {"name": "clawdex-bridge", "title": "Clawdex", "version": "6.0.0"},
  "clientCapabilities": {
    "fs": {"readTextFile": false, "writeTextFile": false},
    "terminal": false,
    "auth": {"terminal": true},
    "elicitation": {"form": {}, "url": {}},
    "plan": {},
    "session": {"configOptions": {"boolean": {}}, "compaction": {}, "notices": {}, "cursors": {}},
    "subagents": {},
    "_meta": {"opencode/child-session-updates": true, "terminal_output": true}
  }
}
```

| Capability | Why it is declared |
|---|---|
| `fs` false, `terminal` false | The agent works on its own machine with its own tools. |
| `auth.terminal` | Makes agents list their terminal sign-in methods, which the phone shows as a command for the computer. |
| `elicitation.form`, `.url` | Questions and the device-code sign-in arrive as `elicitation/create`. Without `form`, OpenCode's question tool fails (recorded). |
| `plan` | Codex then sends `plan_update` with a plan id and a type instead of the legacy `plan`. |
| `session.configOptions.boolean` | Agents may send switch options (Claude has one). |
| `session.compaction`, `.notices` | Compaction and warnings arrive as updates instead of being dropped. |
| `session.cursors` | `_session/read` returns a cursor to continue from. Codex then also sends `cursor_update` with `before:<turn id>` when a turn starts and `after:<turn id>` when it ends, live and in replays (recorded); this is the turn marker of 7.10. |
| `subagents` | Sub-agent work arrives as updates (`subagent_update`, child session updates). |
| `_meta["opencode/child-session-updates"]` | OpenCode forwards child session updates. |
| `_meta.terminal_output` | Codex streams command output in `_meta.terminal_output.data` and reports the exit code in `_meta.terminal_exit`. Claude's source sends the same family with this flag; without it Claude gives no exit code (assumption until Claude is run). |

Not declared, on purpose: `_meta.terminal_output_delta` (a second spelling of the same data; the combination of both flags was never recorded), the JetBrains client profile, `auth._meta.gateway`.

What is read from the answer:

| Field | Use |
|---|---|
| `protocolVersion` | Section 6.3. |
| `agentInfo.name`, `.title`, `.version` | `Agent.adapterVersion`, logs. The catalog name is shown, not this one. The whole object may be missing (Cursor sends none, recorded); nothing depends on it. |
| `agentCapabilities.loadSession` | History by `session/load` is possible. |
| `agentCapabilities.sessionCapabilities.{list,resume,fork,close,delete,title,options}` | `Agent.can.list`, `fork`, `delete`; whether attach uses `session/resume` or `session/load`; whether idle close, release and a forced close exist (5.2, T16); whether `session/set_title` and `session/options` are called. Presence of the key is what counts. `rename` is offered for every agent: without `title` the bridge keeps the title itself. |
| `agentCapabilities.promptCapabilities.image` | `Agent.can.images`. |
| `agentCapabilities.auth.status`, `.logout`; `_meta.authStatus` | Whether `auth/status` and `logout` exist (`can.signOut`). |
| `agentCapabilities.quota` | Whether `quota/status` exists. |
| `_meta.steering.supported` | `Agent.can.steer`. |
| `_meta.sessionRead.supported` | History and follow polling by `_session/read`. `Agent.can.follow` is true with it, and also for an agent with `loadSession` and no lock in its profile (OpenCode: a reload disturbs nobody). |
| `authMethods[]` | `Agent.auth.methods` (section 9.4). |

### 6.5 Methods the bridge calls

| Method | When | Limit | Notes |
|---|---|---|---|
| `initialize` | process start | 90 s | |
| `auth/status` | after `initialize`, after sign-in, on `agents.list {refresh}` | 60 s | Only if advertised. `unknown` is followed by `auth/status_update`. |
| `authenticate {methodId}` | `agents.signIn` | none; cancelled after 15 min | Device code only (section 9.4). |
| `authenticate {methodId}` | the profile's login step, once per process start and on a sign-in re-check (A9, A13) | 60 s | Cursor only today (9.6). |
| `logout` | `agents.signOut` | 60 s | |
| `quota/status` | after `ready`, after each turn, on refresh | 60 s | Also read from `quota/status_update`. |
| `session/list {cursor?}` | after `ready`; every 20 s while a client is connected; after each turn of ours; on refresh | 60 s | All pages, at most 2,000 rows per agent. The list ends as the profile says, and at the latest at an empty page or when there is no cursor. OpenCode 1: see below the table. |
| `session/options {cwd}` | `agents.options` | 60 s | Only for agents that advertise it (Codex; Claude from source). It does not run the folder's own settings (tested). Else a throw-away `session/new` is **not** made: options then come from the last session this bridge created with that agent, and the answer says so, or they are unknown (section 10, rule 7). |
| `session/new {cwd, mcpServers: []}` | `session.create`, legacy `thread/start` | 90 s | `mcpServers` is required. The options that the client asked for are set right after it, before anything is prompted (section 10). |
| `_session/read {sessionId, replayFrom}` | open, follow | 60 s | `replayFrom` is `{type:"start"}` or `{type:"cursor",cursorId}`. |
| `session/load {sessionId, cwd, mcpServers: []}` | history for agents without `_session/read`; attach without `resume` | 90 s | Updates until the answer are replay. |
| `session/resume {sessionId, cwd, mcpServers: []}` | attach | 90 s | |
| `session/set_config_option {sessionId, configId, value}` | `session.setOption` (at once, also while a turn runs; the agent may refuse), the option changes that come with a message (before its prompt), legacy policy and model | 60 s | The answer holds all options; it replaces the stored list. |
| `session/prompt {sessionId, prompt}` | T2 | none | Ordered result. |
| `session/cancel {sessionId}` | T15 | notification | |
| `_session/steering {sessionId, prompt, _meta:{steering:{idleBehavior:"promptRequired"}}}` | Q5 | 60 s | Outcomes `injected`, `promptRequired`; anything else is treated as `promptRequired`. |
| `session/set_title {sessionId, title}` | `session.rename` | 60 s | When the agent has no title capability the bridge keeps the title in `marks.json`. |
| `session/fork {sessionId, cwd, mcpServers: []}` | `session.fork` | 90 s | Sent without attaching the original, also while another program holds it (5.2). |
| `session/close {sessionId}` | S12, S13, T16, T24 | 10 s | Only for agents that advertise it. |
| `session/delete {sessionId}` | `session.delete` | 60 s | |
| `$/cancel_request {requestId}` | a caller gave up, a limit passed | notification | Sent by `conn.rs` itself. |

Requests the agent sends and the bridge answers: `session/request_permission`, `elicitation/create` (and its older name `session/elicitation`). Notifications it reads: `session/update`, `auth/status_update` (and the legacy `_auth/status_update`), `quota/status_update`, `elicitation/complete`, `$/cancel_request`, `opencode/session/child_update`. Everything else is skipped.

On a limit: `conn.rs` sends `$/cancel_request`, the caller gets `AcpError::Timeout`, which maps to `agent_unresponsive` (retryable). A16 says when timeouts make the process `unresponsive`.

The trust check of 11.1 comes before a session is loaded to be read (S1), before `session/options`, and before every `session/new`, `session/load`, `session/resume` and `session/fork`. These four make the agent run the folder's settings (tested), so one function makes their params (`Registry::folder_params`), and it calls `folder_ok` first. No other code writes these four calls. A follow read (S10) runs nothing and is not checked again.

**The session list of OpenCode 1.** Over ACP version 1 lists only the project that it was started in. So for a version below 2, as detection found it, the bridge starts `opencode acp --hostname 127.0.0.1 --port <free port>` with a password in `OPENCODE_SERVER_PASSWORD`, and reads the list with the profile's `web_list` from that port (Basic authentication). The rows then go the same way as those of `session/list`. Opening, prompts and everything else stay ACP. When the call fails, the bridge uses the list over ACP and writes one line to its log; the person sees no error. Version 2 gets no port and no password.

### 6.6 Content sent in a prompt

| Client block | ACP block |
|---|---|
| `text` | `{"type":"text","text":...}` |
| `file {path, name}` | `{"type":"resource_link","uri":"file://<abs path>","name":<name>}` |
| `image {path}`, `upload` of kind image | `{"type":"image","mimeType":...,"data":<base64>}` when the agent has `promptCapabilities.image`; else a `resource_link`. Read from disk at dispatch time, at most 20 MiB. |
| `upload` of another kind | `resource_link` to the stored file |

A path is checked with `PathRules::check` before it is sent. A slash command is plain text (`/review`), as the agents expect.

### 6.7 Processes (`acp/process.rs`, `agents/supervisor.rs`)

**Start.** `tokio::process::Command` with piped stdio, `kill_on_drop`, in its own process group on Unix (`setsid`) and its own job object on Windows (the program starts suspended and runs once it belongs to the job, so it starts nothing outside). The working directory is the bridge's workdir when that folder passes the check of 11.1 for this agent, and the bridge's state folder otherwise: an agent can run what lies in the folder it is started in.

**Environment.** The bridge's environment, minus every variable whose name starts with `BRIDGE_` or `CLAWDEX_`, minus `EXPO_ACCESS_TOKEN`, minus the names section 9.5 lists as ignored or as belonging to one agent (`CURSOR_*`, `OPENCODE_SERVER_*`). Other `EXPO_*` variables pass: they are the user's, not the bridge's. Plus:

| Variable | Agent | Value |
|---|---|---|
| `CODEX_PATH` | codex | the detected `codex` |
| `NO_BROWSER` | codex, claude | `1` (a browser on the host is useless to a phone) |
| `CLAUDE_AGENT_ACP_PROTOCOL` | claude | `v1` |
| `CLAUDE_CODE_EXECUTABLE` | claude | the detected `claude` |
| `OPENCODE_DISABLE_AUTOUPDATE` | opencode | `1` (no self-replacement under a running bridge) |
| `OPENCODE_SERVER_PASSWORD` | opencode before version 2 | random, new for every start (6.5) |
| `CURSOR_API_KEY` | cursor | the bridge's own value, when set. It goes to this agent only (profile `pass_env`). |
| `NO_OPEN_BROWSER` | cursor | `1` (profile `login.env`) |
| `PATH` | all | the host PATH found by detection (section 9.2), so agents find the tools the user's shell has |

Provider keys, proxies and the agent's own home variables pass through untouched: the agent runs as the user and must see the user's setup.

**Shutdown ladder** (bridge exit, restart, idle stop, `release`), all agents in parallel, done within 8 s:

| At | Step |
|---|---|
| 0 s | The supervisor stops accepting calls for the agent and sends `AgentMsg::Stopping` to the agent's session actors. Each actor cancels its turn, answers its open requests and ends the turn (T23). `acp/process.rs` knows nothing about turns. |
| up to 2 s | Wait for the actors (they wait up to 1.5 s for prompt results). |
| 2 s | Close stdin. A well-behaved agent exits. |
| 3 s | `SIGTERM` to the process group. Cursor ignores a closed stdin and exits on this step in about 20 ms (recorded). Windows has no such step: a program without a window gets no polite signal there. |
| 4 s | `SIGKILL` to the group (Windows: the job is ended, and everything in it). The signal is sent again while somebody is left in the group: macOS misses a program that is being started at that moment (6 of 150 rounds in a measurement on macOS, none with a second signal). Git and the terminal's commands are ended the same way (`process_group.rs`). |
| 8 s | Give up waiting; the ledger keeps the pid for the next start. |

A second `INT` or `TERM` to the bridge while the ladder runs skips to the kill step at once. So from the first signal on `GET /health` no longer answers 200: the launcher in the foreground takes a bridge that is still healthy half a second after Ctrl+C for one that missed the signal, and signals it again. `clawdex stop` waits 9 s before it escalates (section 13).

**Orphans.** On Unix `children.json` in the state folder holds `{pid, startedAt, agentId}` for every child (8.2). A record is added after spawn and removed after the exit is seen. At bridge start, each recorded pid that still runs **and** whose process start time matches (within 2 s: the time Linux tells moves a little when the clock is set) is killed as a group; pids `<= 1` and mismatches are only removed from the file. This is what makes a `kill -9` of the bridge safe. On Windows the system ends a job when the bridge that held it is gone, so nothing is recorded there.

**Program lookup** (detection): the override variable, then `PATH`, then these folders: `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, npm and bun global bins, `~/.codex/bin`, `~/.opencode/bin`; then the PATH of the user's login shell (5 s limit; asked once per bridge start and again at a refresh, 9.2). An override without a path separator is a program name, not a path: it replaces the default name and is searched the same way (5.x env files hold `CODEX_CLI_BIN=codex` and `OPENCODE_CLI_BIN=opencode`, written by `scripts/setup-secure-dev.sh`). The login shell is asked to print PATH between two marker lines (`printf '\n__CLAWDEX_PATH_BEGIN__\n%s\n__CLAWDEX_PATH_END__\n' "$PATH"`) and only the text between them is used: shell start files that print a banner broke the unmarked form (tested). A service started by `launchd` or `systemd` has a short PATH; this is what finds `codex` there.

### 6.8 Per-agent differences as data (`acp/profile.rs`)

The core never asks "is this Codex". It reads a field of the profile. A custom agent gets the `generic` row.

```rust
pub struct AgentProfile {
    pub history: HistorySource,                    // Read | Load: how a session's past is fetched
    pub list_end: ListEnd,                         // NullCursor | EmptyPage
    pub list_skip: &'static [ListSkip],            // IdContains(..) | MetaKey(..) | UntouchedTitle(prefix): rows to hide
    pub unknown_session: &'static [(i64, &'static str)],   // (code, text the message must contain; "" = any)
    pub lock_error: &'static [LockShape],          // { code, reason: Option<&str> /* data.reason */, details_contain: Option<&str> /* data.details */ }
    pub child_separator: Option<&'static str>,     // a child session's id is the root's id, this text, and more
    pub turn_marker: Option<TurnMarker>,           // { start, end }: a `cursor_update` that names the agent's own turn (7.10)
    pub not_replayed: &'static [NotReplayed],      // what the agent leaves out of a replay (7.10)
    pub own_messages: &'static [&'static str],     // user messages in a history that the agent wrote itself; not shown
    pub close_stops_work: bool,                    // does session/close end background commands and sub-agents?
    pub activity_marker: Option<&'static str>,     // JSON pointer inside session_info_update
    pub exit_code_paths: &'static [&'static str],  // JSON pointers on a tool update, first hit wins
    pub strip_exit_code_block: bool,
    pub command_paths: &'static [&'static str],    // where the command line is
    pub ends_turn: EndsTurn,                       // Options(&[..]) | EveryReject | Never
    pub session_scope_options: &'static [&'static str],
    pub rule_options: &'static [&'static str],     // options that store a lasting rule
    pub question_other_suffix: Option<&'static str>,
    pub question_decline_ends_turn: Option<bool>,  // None = not known
    pub secret_path: Option<&'static str>,         // JSON pointer on a question field that marks a secret
    pub review: Option<ReviewShape>,               // { id_prefix, target_paths, verdict_paths }: reviewer tool calls (7.3)
    pub plan_review_prefix: Option<&'static str>,  // tool call ids of a plan review (7.8)
    pub retry_path: Option<&'static str>,          // JSON pointers inside session_info_update (7.12)
    pub goal_path: Option<&'static str>,
    pub child_update_method: Option<&'static str>, // an own notification for child sessions (7.9)
    pub subagent_tool: Option<&'static str>,       // tool name of the call that starts a child session (7.9)
    pub mode_option: Option<&'static str>,
    pub mode_access: &'static [(&'static str, Access)],  // Ask | Auto | Full | Plan
    pub legacy_policy_mode: &'static [(&'static str, &'static str)],
    pub collaboration: Option<LegacySwitch>,       // { option, on, off }: the shipped app's Plan switch (legacy-contract.md 9.2)
    pub service_tier: Option<LegacySwitch>,        // the shipped app's Fast switch
    pub slash: &'static [(&'static str, &'static str)],  // legacy method -> slash command
    pub device_code_suffix: Option<&'static str>,
    pub sign_in_command: &'static str,
    pub time_from_id: TimeFromId,                  // UuidV7 | OpenCode | None
    pub errors: &'static [ErrorRule],              // { code, text, means }: section 7.13
    pub login: Option<LoginStep>,                  // { method_id, env, unless_env }: authenticate after initialize (9.6)
    pub pass_env: &'static [&'static str],         // bridge variables that go to this agent only (6.7)
    pub model_env: Option<&'static str>,           // a variable that names the default model (9.5)
    pub web_list: Option<WebList>,                 // { before, password_env, user, path }: the session list of OpenCode 1 (6.5)
    pub trust: Option<TrustRule>,                  // the folder check of 11.1: the names of a folder's own settings, how far up they count, where a decision is recorded
}
```

| Field | codex | opencode | claude (from source) | generic |
|---|---|---|---|---|
| `history` | Read | Load | Read | Load if `loadSession`, else none |
| `list_end` | NullCursor | EmptyPage | NullCursor | NullCursor |
| `list_skip` | IdContains `:subagent:` | MetaKey `opencode/child-session` (children); UntouchedTitle `New session - ` (never prompted): the title is the prefix plus an ISO time, `updatedAt` is within 100 ms of that time, and the ledger has no turn for the session. A prompted session keeps that title when no title was generated, with `updatedAt` 0.9 s or more later (recorded), so the prefix alone must not hide a row; its title is passed on as empty, and the start of the first message takes its place. | | |
| `unknown_session` | (-32002, "") | (-32602, `session not found`); (-32603, `OpenCode service failure`) for OpenCode 1, which counts only for a call that opens a session (7.13) | (-32002, "") | (-32002, "") |
| `lock_error` | code -32600 with reason `thread_active_writer`; code -32603 with details containing `active writer` (seen on `session/delete`, recorded) | none | none (assumption) | none |
| `child_separator` | `:subagent:` | none (children arrive under the root id) | none | none |
| `turn_marker` | start `before:`, end `after:` | none | none (assumption) | none |
| `not_replayed` | checklist plans | none | none (assumption) | none |
| `own_messages` | none | none | `[Request interrupted by user]` and the same with ` for tool use` (seen after a stop) | none |
| `close_stops_work` | yes (recorded) | no (tested: a sub-agent's command went on after cancel and close) | yes (assumption) | no |
| `activity_marker` | `/_meta/codex/threadStatus/type` | none | none | none |
| `exit_code_paths` | `/_meta/terminal_exit/exit_code`, `/rawOutput/exit_code` | `/rawOutput/metadata/exit` | `/_meta/terminal_exit/exit_code` | the three paths in this order |
| `strip_exit_code_block` | no | yes | no | no |
| `command_paths` | `/rawInput/command` (strip the `bash -lc '...'` wrapper) | `/rawInput/command` | `/rawInput/command` | `/rawInput/command` |
| `ends_turn` | Options: `cancel`, `revise_plan` | EveryReject | Never | Never |
| `session_scope_options` | `allow_for_session`, `allow_session`, `allow_permissions_session` | none (`always` is stored for the project and later sessions, recorded) | none (assumption) | none |
| `rule_options` | `accept_execpolicy_amendment` (a rule for all projects, recorded) | none | none (assumption) | none |
| `question_other_suffix` | `_note` | `_custom` | `_custom` (from source) | none |
| `question_decline_ends_turn` | no (recorded) | yes (recorded) | not known | not known |
| `secret_path` | `/_meta/codex/isSecret` | none | none | none |
| `review` | ids `guardian_assessment:`; target `/rawInput/targetItemId` then `/rawOutput/targetItemId`; verdict `/rawOutput/review/status` then `/rawInput/review/status` | none | none | none |
| `plan_review_prefix` | `plan-review:` | none | none | none |
| `retry_path`, `goal_path` | `/_meta/codex/error` (tested), no goal path | `/_meta/opencode~1retry`, `/_meta/opencode~1goal` | none | none |
| `child_update_method`, `subagent_tool` | none | `opencode/session/child_update`, `subagent` | none | none |
| `mode_option` | `mode` | `mode` | `mode` | the first option of category `mode` |
| `mode_access` | `read-only` Ask, `workspace-write` Ask, `agent` Auto, `agent-full-access` Full | `plan` Plan | `default` Ask, `acceptEdits` Ask, `plan` Plan, `auto` Auto, `bypassPermissions` Full | none (`unknown` on the wire) |
| `legacy_policy_mode` | `never` -> `agent-full-access`; `untrusted`, `on-request`, `on-failure` -> `read-only` | none | not on legacy | none |
| `collaboration` | (`collaboration_mode`, `plan`, `default`) | none: the legacy edge ignores the app's Plan switch for OpenCode, as 5.x did (the app turns Plan on by itself after every question) | none | none |
| `service_tier` | (`fast-mode`, `fast`, `off`) (tested: set and unset in 1 to 3 ms) | none | none | none |
| `device_code_suffix` | `device-code` | none | none | none |
| `sign_in_command` | `codex login` | `opencode auth login` | `claude` then `/login` | from `agents.json` |
| `time_from_id` | UuidV7 | OpenCode | None | None |
| `slash` | `review/start` -> `/review`, `thread/compact/start` -> `/compact` | `thread/compact/start` -> `/compact` (only if advertised) | | |
| `login`, `pass_env`, `model_env` | none | none | none | none |
| `web_list` | none | before version 2: `GET /experimental/session?roots=true&limit=2000`, user `opencode`, password in `OPENCODE_SERVER_PASSWORD` (6.5) | none | none |
| `trust` | settings `.codex`; up to the project root; recorded decisions read from Codex's own config (11.1) | settings `opencode.json`, `opencode.jsonc`, `.opencode`; up to the top of the file system; OpenCode keeps no record, so its own sessions count (11.1) | settings `.claude/settings.json`, `.claude/settings.local.json`, `.mcp.json`; up to the project root; no recorded decisions are read (assumption, from source) | none |

**Cursor** is the `generic` row with these differences. Everything not in this list is unrecorded, because no signed-in Cursor session was ever run: it falls back to `generic` and is an assumption of 18.3.

| Field | cursor | Source |
|---|---|---|
| `history` | Load | `loadSession: true` (recorded) |
| capabilities | `list` only: no `resume`, `close`, `fork`, `delete`, `title`, `options`; no `agentInfo`; images yes; no `auth/status`; no steering | recorded |
| `errors` | code -32000 "Authentication required" maps to `agent_signed_out` | recorded on `session/new` and `session/list` |
| `login` | method `cursor_login`; child environment `NO_OPEN_BROWSER=1`; skipped when `CURSOR_API_KEY` is set | 9.6; signed out it fails in 10 ms with -32602 (recorded) |
| `pass_env` | `CURSOR_API_KEY` | 9.5 |
| `model_env` | `CURSOR_MODEL` | 9.5 |
| `sign_in_command` | `cursor-agent login` | recorded |
| `mode_option`, `mode_access` | as `generic` | assumption |
| `collaboration` | none yet. `legacy-contract.md` 9.2 says what a Cursor session does with the app's words: `plan` and `ask` go by name to the mode option, and `default` restores the mode the session had before. A switch with one `on` and one `off` value cannot say that; the profile gets its entry, and `LegacySwitch` what it lacks for it, when a signed-in session is recorded | assumption: Cursor's mode values over ACP are not recorded |

A value marked "(assumption)" is corrected in the profile, in one place, when the agent is run for real.

## 7. Normalisation: from `session/update` to items

`core/normalize.rs` does no I/O and reads no clock, so every rule below is tested by feeding recorded transcripts (section 16). `Normalizer::apply_update` writes one update into the session's timeline. Its context (`Ctx`) names the profile, the time, the active turn, whether that turn is being stopped, and the session's folder. What needs I/O comes back for the actor to run: the images to store (`StoreBlob`). What the agent says about its own work comes back as a `Marker` (a turn starts or ends, the agent is active or idle), and the actor acts on it. An update that is new work while no turn is active changes nothing and answers `Applied::NeedsTurn`: the actor opens the turn (T18) and applies the update again. A history is written by `Normalizer::replay`, and a history that was read again is merged by `merge_replay` (7.10).

### 7.1 Dispatch

| `sessionUpdate` | Becomes | Section |
|---|---|---|
| `agent_message_chunk` | `assistant` item | 7.2 |
| `agent_thought_chunk` | `thought` item | 7.2 |
| `user_message_chunk` | `user` item (history, or typed in another client) | 7.2, 7.10 |
| `tool_call`, `tool_call_update` | `tool` item | 7.3 to 7.5 |
| `plan`, `plan_update` | `plan` item | 7.8 |
| `subagent_update`, `session_message` | `tool` item of kind `agent` and its children | 7.9 |
| `compaction_update`, `compaction_summary_chunk` | `notice` item | 7.12 |
| `notice` | `notice` item | 7.12 |
| `session_info_update` | title, activity marker, retry notice | 7.11, 7.12 |
| `config_option_update`, `current_mode_update` | `Session.options` | 7.12 |
| `available_commands_update` | `Session.commands` | 7.12 |
| `usage_update` | `Session.usage` | 7.12 |
| `cursor_update` | the turn marker, for a profile that has one; otherwise skipped | 7.10, 7.11 |
| anything else | skipped (`Applied::Unknown`), counted per kind in the log | |

An update whose `params.sessionId` is a child session reaches the root session's actor, with the child id beside it: the reader applies the profile's `child_separator` before it looks up the mailbox (6.1, 7.9).

### 7.2 Text

| Rule | Detail |
|---|---|
| Which item | A chunk with a `messageId` belongs to the item with that id. A chunk without one continues the last item with the same `parentItemId` in the turn if that is an open item of the same kind, else it starts `<turnId>:a<n>` (`th<n>` for thoughts). A chunk for an item that is already `done` reopens it (`running`) and appends (OpenCode goes back to a message after a steered one, recorded). If the `messageId` already names an item of another turn, the new item's id is `<turnId>:<messageId>`. |
| After a retry | OpenCode streams the text again under a new `messageId` on every retry (recorded). When a retry notice arrives (7.12), the turn's open assistant and thought items are marked. The next chunk of that kind with a new `messageId` takes over the marked item: the item keeps its id, its text starts again, the new `messageId` maps to it, and the change is committed as a whole `item` event. The rule is the same for every agent with a `retry_path`. Codex was recorded only with a failure before any text; what it streams when a connection breaks in the middle of an answer is not recorded (assumption: either the same `messageId`, where chunks simply append, or a new one, where this rule applies). |
| Appending | Text is appended; the event is a `delta` with `field: "text"` and `offset` = bytes held before. The first chunk creates the item (an `item` event), so a delta never precedes its item. |
| Closing | An open text item becomes `done` when another item starts in the turn or the turn ends. |
| Inline limit | The wire `text` holds at most `inlineTextBytes`; beyond it `truncated` is true and deltas keep flowing. The actor keeps up to 1 MiB per item for `item.read`; `textBytes` counts everything. |
| Replay | One full chunk per message: the item is created `done` with its whole text. |
| Other blocks | `resource_link` in agent text is appended as `[name](uri)`. An `image` block becomes a `StoreBlob` (the actor writes it to the attachment folder) and is appended as `![image](<absolute path>)` (assumption: no agent sent one in the lab). Unknown block types are skipped. |
| Provider error text | After Codex's activity marker reads `systemError`, chunks without a `messageId` are collected into a `notice` item (level `error`, code `provider_error`), not an assistant item. Codex says the error twice, once as text and once as the prompt error (recorded); T13 then reuses that notice instead of adding a second one. |
| `finalItemId` | The last `assistant` item of the turn without a `parentItemId` when it completes. A sub-agent's text is never the turn's answer. |
| `preview` (row) | The last 200 characters of the last assistant item, whitespace collapsed to single spaces. It changes when an assistant item is `done`, not with every chunk. |

### 7.3 Tool items

Created by the first `tool_call`, by a `tool_call_update` for an unknown id, or by a permission request that names an unknown id. Updates merge field by field: a field that is present replaces the stored one (`content`, `locations`, `rawInput`, `rawOutput` as wholes); a field that is absent changes nothing. One exception: diff blocks are kept per path. A later `content` that has no diff block for a path keeps the blocks stored for it (OpenCode's `write` shows its diff only in the permission request and ends with a line of text, recorded).

A `tool_call` or `tool_call_update` whose id starts with the profile's `plan_review_prefix` is not a tool item: it belongs to the plan item of that plan id (7.8), and its `rawOutput` is the outcome of the review.

| Our field | Source |
|---|---|
| `id` | `toolCallId` |
| `tool.kind` | ACP `kind`: `execute`, `read`, `search`, `fetch`, `think` map to themselves; `edit`, `delete`, `move` -> `edit`; `switch_mode`, `other`, missing, unknown -> `other`. Then: `mcp` when `rawInput` holds `server` and `tool` strings or the request carried `_meta.is_mcp_tool_approval` (assumption for the first test); `agent` for sub-agent calls (7.9). |
| `tool.name` | `name` (it may arrive only with the final update) |
| `title` | For `execute`: the command's first line, at most 200 characters. Else `title`. Else `name`. Else "Tool". Never empty. |
| `tool.command` | First hit of the profile's `command_paths`, with a shell wrapper removed (`/bin/bash -lc '...'`, `bash -lc "..."`, `sh -c ...`). For Codex read and search calls there is none. |
| `tool.cwd` | `rawInput.cwd`, else `_meta.terminal_info.cwd` |
| `tool.locations` | `locations[].path`, `.line` |
| `tool.input` | `rawInput` as compact JSON, first 8 KiB inline, the rest by `item.read` |
| `status` | `pending` -> `pending`; `in_progress` -> `running`; `completed` -> `done`; `failed` -> `failed`; missing or unknown -> unchanged. Then three overrides, in this order. An item whose request a person answered with a rejecting option, `decline` or `cancel` is `declined` and stays so (Codex never sends a final update for a rejected edit, recorded). A final status that arrives while the item's turn is `stopping` is stored as `interrupted` (after a cancel Codex reports the command `failed` with exit -1 and OpenCode 1 reports it `completed`, recorded). A non-zero exit code makes it `failed` (OpenCode reports exit 3 as completed, recorded). |
| `tool.startedAt`, `endedAt` | Bridge clock at the first `running` and at the first final status |
| `tool.review` | Codex's reviewer arrives as a second tool call whose id starts with the profile's `review.id_prefix` (`guardian_assessment:`). It is **not** an item: it sets `review` on its target. The target id and the verdict are read with the profile's paths: the first `tool_call` has them in `rawInput`, the updates only in `rawOutput` (recorded), so the verdict is the last `rawOutput.review.status` seen (`inProgress` -> `pending`, `approved`, `denied`, plus `rationale`). If the target is unknown the call is shown as a `think` item. |

### 7.4 Command output and exit codes

Agents deliver output in four ways. One buffer per tool item, these rules in this order, keyed on the shape of the update and not on the agent:

1. `_meta.terminal_output.data` or `_meta.terminal_output_delta.data`: **append**. Event: `delta`, `field: "output"`.
2. `content` with text blocks (`{"type":"content","content":{"type":"text","text":...}}`): their concatenation **replaces** the buffer. It is either cumulative (OpenCode 1) or the final truth (Codex sends the full text at the end, and the first chunk of a stream is often missing from the deltas, tested). If the new text starts with the old buffer only the rest is sent as a `delta`; otherwise the `item` event carries the new tail, and clients replace their copy on every `item` event.
3. `content` with a `terminal` block: a marker only. The bridge never calls `terminal/*`.
4. A final update without text content: what was appended stands.
5. With `strip_exit_code_block`, a last text block that is exactly `Exit code: <n>` is removed from the output and used as the exit code if no path gives one.
6. Exit code: the first hit of the profile's `exit_code_paths`. A `null` at a path is not a hit (Codex sends `exit_code: null` for a command that never ran, recorded): the field stays absent.
7. The buffer keeps the last `outputKeepBytes` (1 MiB). `output.bytes` counts all bytes seen, `output.tail` is the last `outputTailBytes` cut on a character boundary, `output.truncated` says the tail is not everything.
8. Pacing: at most one `delta` per item and field every 50 ms and at most 8,192 output bytes per delta. When more arrived, the next delta starts later in the stream (its `offset` jumps); step 13 of the protocol's section 10 tells the client what to do.

Checked against the real adapters with the capability set of section 6.4: Codex long command (two streamed chunks, first one missing, full text and exit code on the final update), Codex failing command (`failed`, exit 3, no `content`), Codex read-kind command (text in `content`, exit code in `rawOutput`), Codex replay (final status, then one update with the whole output), OpenCode commands (no output while running, exit code in `rawOutput.metadata`, `Exit code: 3` block).

### 7.5 Edits and diffs

Input: `content` blocks `{"type":"diff","path","oldText","newText","_meta":{"kind"}}`.

| Rule | Detail |
|---|---|
| Group | Blocks are grouped by `path`, keeping first-seen order. Codex sends one block per hunk, so a path can repeat (recorded). |
| `change` | `add` when every block of the file has `oldText: null` or kind `add`; `delete` when kind is `delete`; `rename` only when the stored patch says so: the `---` line of `rawOutput.metadata.files[].patch` names another path than the block (OpenCode, recorded), and that path becomes `oldPath`; else `modify`. Codex does not mark renames and lists both the old and the new path in `locations` (recorded), so the bridge does not guess: the new path is `modify` and the old path is listed by the "Missing diffs" rule. |
| Patch text | If `rawOutput.metadata.files[]` has a `patch` for the file (OpenCode), use it as it is: `lineNumbers: true`. Otherwise build one unified patch per file, one hunk per block, from a line diff of `oldText` and `newText`, with `@@ @@` headers: `lineNumbers: false`. |
| Counts | `added`, `removed`: lines starting with `+` and `-` in the patch, headers excluded. |
| Size | A file whose patch exceeds `diffBytes`, or whose old plus new text exceeds 1 MiB, gets `tooLarge: true`; `item.read` returns the first `diffBytes`. |
| Paths | Relative to the session's `cwd` when inside it, else absolute. |
| Missing diffs | Codex leaves out files above 1 MB and OpenCode's `write` tool sends none (recorded). For a tool of kind `edit` with no diff block for a path: if `rawInput` holds the new text (`content`) and the path (`path`, `filePath` or `file_path`), the patch adds every line of that text and `change` is `modify` (the old text is not known). Otherwise a path that is in `locations` but has no block is listed with `change: "modify"`, zero counts and `noDiff: true`. `tooLarge` is used for size only. |
| `Turn.files` | Union of the turn's edit items by path; counts are summed, `change` is the last one. |
| After the turn | If `Turn.files` is not empty the actor publishes `Change::Git {cwd}`. Both edges send their git notification for it (12.4). |

The line diff uses the `similar` crate (pure Rust, no build script).

### 7.6 Permission requests

`session/request_permission {sessionId, toolCall, options}` becomes a Request (R1).

| Our field | Source |
|---|---|
| `kind` | `planReview` when `toolCall.kind` is `switch_mode`; else `approval` |
| `aboutItemId` | `toolCall.toolCallId`. For a plan review: the plan item `<turnId>:plan:<planId>`, `planId` being the part after `plan-review:`; no tool item is created for it. |
| `title` | The command for `execute`; else `toolCall.title`; else the first path |
| `detail` | `toolKind`, `command`, `cwd`, `paths` (from `locations` and diff blocks) |
| `options` | Verbatim and in order: `optionId`, `name`, `kind`. `endsTurn` from the profile: listed ids for Codex (`cancel`, `revise_plan`), every `reject_*` option for OpenCode. |
| item | Kind `request`, id = request id, `pending` while open, `done` afterwards; the outcome is in `request.state`. |

Further rules:

- A `content` diff inside `toolCall` is merged into the tool item first, so the person sees the change they are asked about (OpenCode sends it only here; Codex only in the earlier `tool_call`; both recorded).
- A request never lowers an item's status. `toolCall.status` is used only when the request creates the item: both agents send `pending` there for a tool that is already `running` (recorded).
- No reason text is invented. Codex does not send the model's reason to a plain client (recorded).
- The option list is never empty on the wire. If an agent sends none, the request is answered `cancelled` at once and a notice is added.
- When a person answers a request with a rejecting option, `decline` or `cancel`, the tool item becomes `declined` (7.3). A request withdrawn by Stop leaves the item to the stopping rule of 7.3.

### 7.7 Questions

`elicitation/create {mode: "form", sessionId, message, requestedSchema}` becomes a Request of kind `question` (R2). `serde_json` is built with `preserve_order`, so fields keep the agent's order.

| Schema property | Field |
|---|---|
| `type: "string"` with `oneOf` or `enum` | `choice`; options from `oneOf[].const/title/description` or `enum` |
| `type: "array"` with `items.anyOf`, `items.oneOf` or `items.enum` | `multi` |
| `type: "string"` | `text` |
| `type: "number"`, `"integer"` | `number` |
| `type: "boolean"` | `boolean` |
| anything else | `text` |

`label` = `title`, else the property name. `description` = `description`. `required` = listed in `required` (Codex sends no list and OpenCode an empty one, recorded: nothing is required then). `default` = `default`. `secret` = the profile's `secret_path` or `format: "password"`. `otherFieldId`: if a property named `<id><suffix>` exists (suffix from the profile: `_note` for Codex, `_custom` for OpenCode and Claude), the base field points at it; the companion is listed as its own `text` field right after, and a client draws it as the base field's own-answer input, not as a question of its own. The bridge removes no option: Codex's last choice "None of the above" stays in the list (recorded).

`aboutItemId`: the elicitation's `toolCallId` when it has one and the timeline holds that item (OpenCode's `question` tool call, Codex in plan mode); no tool item is created for a question. `declineEndsTurn` comes from the profile's `question_decline_ends_turn` and is left out when that is not known.

Answer: `{action: "accept", content: {<fieldId>: <value>, ...}}` with only the fields that were answered, typed as the schema says. A field with a companion is answered in one of three ways, all accepted by Codex (tested): the companion alone (an own answer), the choice alone, or both (a choice plus a remark). Validation before sending: every required field has a value, where a value in the companion counts for its base field; a `choice` value is one of the options unless its companion field is filled. A violation is `invalid_answer` with `data.field`. `decline` and `cancel` map to the ACP actions of the same name. OpenCode ends the turn `cancelled` after either, Codex goes on after `decline` (both recorded): the first is T9.

`mode: "url"` outside a sign-in is answered `{action: "decline"}` and logged (no agent did this in the lab).

### 7.8 Plans

| Update | Item |
|---|---|
| `plan_update {plan: {type: "items", planId, entries}}`, legacy `plan {entries}` | One `plan` item per turn and plan id, replaced as a whole on every update. `plan.entries[] = {text: content, status}`; `text` is the same list as lines `[x] ...`, `[~] ...`, `[ ] ...`. `status` is `running` until every entry is `completed` or the turn ends, then `done`. |
| `plan_update {plan: {type: "markdown", planId, content}}` | A `plan` item with `plan.markdown` and `text` = the content. It is followed by a plan review request (7.6). |
| `tool_call`, `tool_call_update` with id `<plan_review_prefix><planId>` | No tool item. A final status closes the plan item (`done`); nothing else is read from it. |

Choosing Codex's `implement_plan` runs the implementation inside the same prompt (recorded): it stays one turn. `revise_plan` ends the prompt with `end_turn`.

### 7.9 Sub-agents

One `tool` item of kind `agent` stands for a sub-agent in the parent timeline. Everything the child does carries `parentItemId` = that item's id. Items of children are stored in the root session's timeline, later than the parent item, in arrival order.

| Agent | What arrives | Rule |
|---|---|---|
| Codex | `subagent_update {sessionId: "<root>:subagent:<thread>", title?, state?}` on the parent; the child's own updates with `params.sessionId` = the child id; `session_message` | The first `subagent_update` creates the `agent` item with id = the child session id; later ones merge (they are partial patches). `state.state`: none yet, `running`, `requires_action` -> `running`; `idle` -> `done`; `idle` with `stopReason: "cancelled"` -> `interrupted`; `stopReason` of an error -> `failed`. Child updates are normalised as usual and tagged with `parentItemId`. `session_message` is skipped. |
| OpenCode | notification `opencode/session/child_update {rootSessionId, childSessionId, type, ...}`, `type` being `status` or `update` | `status` creates or updates the `agent` item with id = `childSessionId` (`created`, `running` -> `running`; `completed` -> `done`; `interrupted` -> `interrupted`; `failed` -> `failed`). `update` holds a normal session update: normalise it with `parentItemId`. The tool call that started the child (profile `subagent_tool`; it completes at once) is already committed when the first status arrives, and a committed item is never taken back: the newest such tool item of the turn without a child **becomes** the child item. It keeps its id, takes kind `agent`, and the child's status and children attach to it. Only when no such item exists is the `agent` item created with id = `childSessionId`. |
| any | a permission request whose session is a child, or whose tool id is `<childId>:<callId>` | Filed under the root session; `aboutItemId` is the child's tool item; `session/cancel` for a child id stops only that child on Codex (recorded), does nothing on OpenCode (tested), and is not exposed. |

Of a child session's updates the bridge takes content only: text, thoughts, tool calls, plans and notices, tagged with `parentItemId`. `config_option_update`, `current_mode_update`, `available_commands_update`, `usage_update`, `session_info_update` and `cursor_update` with a child's session id are dropped: they describe the child, and the root session's options, usage, title and markers must not follow them (Codex sends its children's options and usage under the child's id, recorded). The same holds for the `update` of `opencode/session/child_update`.

Nesting is one level on the wire: a grandchild's items point at their direct parent item, and clients that do not nest twice still show them in order.

### 7.10 History, replay and re-reads

**Reading.** `_session/read {replayFrom: {type: "start"}}` or `session/load`. The agent replays the session as ordinary updates, then answers. Updates that arrive between the request and its answer are replay.

**Turn boundaries.** User chunks with one `messageId` are one message. Which messages start a turn:

| Agent | Rule |
|---|---|
| With a turn marker (Codex) | A user message starts a turn when it is the first of the replay, or when the start marker follows it (`cursor_update` with `before:<turn id>`, recorded). Any other user message joins the current turn: a steered message, or an answer given inside the turn. The id in the marker is the agent's turn id. Live, the same marker arrives when a turn starts (not for the first turn of a session) and the end marker (`after:<turn id>`) when any turn ends; the actor keeps the id in `agent_turn` and writes it to the ledger. |
| Without one (OpenCode, others) | Every user message starts a turn, unless the ledger says otherwise (rule 3 below). Two messages in a row are two turns. |

In a read from the start, content before the first user message forms a turn of its own. In a read from a cursor (S10) it is the rest of the last turn of the timeline and joins it: otherwise every poll of a turn that runs in a terminal would make a new turn.

**Matching the ledger.** For each replayed turn, in order:

1. Take its anchors: the agent's turn id when a marker gave one, and the id of its first agent-made item (assistant, thought or tool).
2. If a ledger record has one of these anchors, the turn gets the record's id, origin, times, ending and `messageId`.
3. Else take the next ledger record, in ledger order, that is not matched yet and whose user-text hash equals the turn's, and use it if its own anchors are absent from this replay. This covers a turn that failed before the agent produced anything, and a stopped turn whose text Codex does not replay (recorded).
4. Else the turn is `h_<hash>` (section 4.1): origin `elsewhere`, state `completed`, `endReason: "unknown"`, no times.
5. A ledger turn that the replay does not contain is kept as a turn with its user item and a notice "The agent has no record of this turn.", at its place in ledger order.

Inside a turn matched to the ledger, a further user message is not a new turn when the ledger explains it: a message whose text hash equals a `steer` record of that turn is the steered item `<turnId>:steer:<n>`; when the turn has `answer` records and the message matches neither a `steer` record nor the user hash of the next ledger turn, it is the agent's echo of an answer and is dropped (the request item already shows the answer). A turn the ledger knows with origin `agent` shows no user item: Codex replays the late answer that started it as a user message (recorded), and it is dropped the same way.

**User items in replay.** Text chunks are joined. Codex replays an attached file as `[@name](file:///path)` inside the text and embedded text as a link plus a `<context ref="...">` block (recorded): the link becomes a `file` content block and the context block is removed from the text. Images become `image` blocks stored in the attachment folder. `user.origin` is `client` for turns matched in the ledger, else `elsewhere`.

**Replayed tool items.** They arrive with their final status and one update holding the whole output. A replayed tool item that is still `pending` or `running`, in a turn that is not the active turn, is `interrupted` (after a kill OpenCode replays such a command as running for ever, recorded).

**Not replayed.** Checklists are not replayed by Codex (profile `not_replayed`); usage and title may be missing in OpenCode's replay. The row keeps what the list gave.

**Merging a re-read into a loaded timeline** (follow polling, reload, attach by `session/load`): upsert by item id. Agent-made ids are the same live and in replay (tested for Codex: a read from the start returned the live ids). An item that exists and is `done` is not touched unless the replay has more text. New items are appended to the turn they belong to; an item that would have to go between two existing items is a reason for a `reset` (4, `seq`). A turn that is already in the timeline keeps its id (4.1).

The timeline is rebuilt, and one `reset` event with the reason `rebuilt` committed, only when a full re-read lacks an item that the bridge holds, that the agent made, that is of a kind the agent replays (assistant, thought, tool; not the profile's `not_replayed` kinds) and that belongs to a turn that ended `completed`. Items the bridge made are never a reason: user items of ledger turns, steered items, request items, notices. They stay attached to their turn. A turn that did not end `completed` may lose text in the agent's record (rule 5): its items stay as the bridge has them.

A re-read is never started while a turn of any origin is active or a tool item is `running` or `background` (5.2).

**Following without the lock.** `_session/read` with the stored cursor returns only finished items; an empty answer changes nothing. `-32602 invalid_cursor` means history was rewritten: read from the start. `-32600 session_already_open` means our own connection holds the session: stop polling. `-32603`: try again with the same cursor at the next tick.

### 7.11 Work outside prompts, late updates, the quiet rule

A turn is not a prompt. Both real agents produce updates with no prompt open: answers to late questions, goals, finished background commands and sub-agents (recorded).

| Situation | Rule |
|---|---|
| Update for an item of an ended turn | Late update: merge into the item, raise its `rev`, commit an `item` event. The turn stays ended. A background command finishing is this case. |
| While no turn is active, no prompt of ours is in flight and the binding is `attached`: a new assistant, thought, tool or plan item; the activity marker reads `active`; a turn marker's start; an agent request | T18: open a turn with origin `agent`, state `running`, no user item. Codex reports `active` 1.5 s before the first text of a late answer (recorded), so the turn opens on the marker and not on the text. |
| End of an `agent` turn, agent with a turn marker (Codex) | The end marker (`after:<turn id>`) of that turn. It follows the activity marker `idle` within a millisecond (recorded). |
| End of an `agent` turn, agent with an activity marker only | The marker read `idle` for 3 s without going back to `active`. |
| End of an `agent` turn, agent without a marker (OpenCode): the quiet rule | 5 s without any update, no tool item of the turn `running`, no sub-agent item of the turn `running`, no goal active (profile `goal_path`), no request open (assumption: the number is a first guess and is one constant). |
| A person sends during an `agent` turn | Q2: the message waits and is dispatched when the turn ends. |
| Updates for the session while it is only `viewing` | They come from our own read or load: replay rules. |
| Activity marker during a user turn | Ignored for turn state. `waitingOnApproval` and similar flags are not used: requests are the truth. |

`own_activity_at` is set whenever a frame of the session arrives on our connection and whenever the bridge writes a call for it (section 4). The agent's `updatedAt` follows the end of our own turn, not its start (recorded for both agents), so a rule that looks only at what the bridge sent sees its own turn as activity elsewhere. A list refresh that shows `updatedAt` more than 2 s after `own_activity_at` (Codex's `updatedAt` has 1 s resolution) starts a re-read (S11). `elsewhereAt` is set only when a read or merge brought an item whose id the timeline did not hold; for agents without a lock that arms the `session_active_elsewhere` check for 60 s.

### 7.12 Session facts

| Update | Effect |
|---|---|
| `session_info_update {title}` | `title`, unless `marks.json` holds an override for the session. |
| `session_info_update` with a value at the profile's `retry_path`. OpenCode: `_meta["opencode/retry"] = {attempt, nextRetryAt, error}` (recorded). Codex: `_meta.codex.error = {message, willRetry, codexErrorInfo, additionalDetails}`, sent each time it tries again to reach the model (tested without a network: "Reconnecting... waiting for network" after 0, 5, 15, 35, 75 and 135 s, and the prompt was still open after 175 s) | A `notice` item, level `warning`, code `retrying`; one item per turn, updated in place. `attempt` is the value's `attempt`, else the number of such updates in this turn. `retryAt` is `nextRetryAt` when the value has one. The text is `message`, else `error.message`. A value with `willRetry: false` is not a retry and adds nothing: the failure comes as the prompt's error (7.13). `null` clears nothing (the item stays as history). |
| `session_info_update._meta["opencode/goal"]`, Codex goal state | Not shown. The work itself appears as `agent` turns. |
| `config_option_update {configOptions}` and the `configOptions` of any result | Replace `Session.options` as a whole. Each option: `id`, `label` = `name`, `description`, `category` (`mode`, `model`, `thought_level` -> `effort`, else `other`), `type` (`select`, `boolean` -> `switch`), `value` = `currentValue`, `choices` from `options` (flat or grouped; a group name becomes `choices[].group`), `choices[].access` for the mode option from the profile. When two updates arrive back to back, the last one wins (OpenCode sends a stale one first, recorded). |
| `current_mode_update {currentModeId}` | Sets the value of the mode option. |
| An agent without `configOptions` that returns the older `modes {availableModes, currentModeId}` and `models {availableModels, currentModelId}` | Each becomes one option (`mode`, category `mode`; `model`, category `model`). They are set with `session/set_mode {modeId}` and `session/set_model {modelId}`. When `configOptions` is present the older fields are ignored. |
| `available_commands_update` | `Session.commands`: `name`, `description`, `hint` = `input.hint`. |
| `usage_update {used, size, cost}` | `Session.usage`; `cost.amount` as `cost`, `cost.currency` as `currency`. |
| `compaction_update {status}`, `compaction_summary_chunk` | A `notice` item, code `compacted`, `running` while in progress; the summary text, if any, is its `text`. Without the capability Codex sends a `think` tool call named "Compact conversation": it is shown as that. |
| `notice {severity, message?, title?}` | A `notice` item with that level; code `agent_notice`; text = `message`, else `title` (Codex sends only a title for some, recorded). |
| `quota/status`, `quota/status_update` | `Agent.quota`: one entry per meter that has `usedPercent`: `id` = `meterId` (prefixed `<poolId>.` only when two pools use the same meter id), `label`, `usedPercent`, `window`, `resetsAt` (converted to milliseconds). Meters without a percentage (credit balances) are left out. An entry whose `resetsAt` has passed is dropped when the agent list is next written, until the agent reports again: the wire never shows a reset time in the past. |
| `auth/status`, `auth/status_update` | `Agent.auth.state` (`authenticated`, `not_required` -> `signedIn`; `unauthenticated` -> `signedOut`; else `unknown`); `auth.account` = the active account's `label`. Email addresses are never copied. |
Notice items, all of them. `title` is always filled (the protocol promises it for every item) and `text` is what a client shows under it. `<Agent>` is the agent's name.

| `code` | `level` | `title` | `text` | Written by |
|---|---|---|---|---|
| `retrying` | `warning` | "Trying again" | The agent's message ("Reconnecting... waiting for network"; for OpenCode `error.message`) | the retry row above |
| `compacted` | `info` | "Context compacted" | The summary, else empty | the compaction row above |
| `agent_notice` | The agent's `severity` | The agent's `title`, else the first line of its `message` | `message`, else `title` | the `notice` row above |
| `mode_not_applied` | `warning` | "Mode not applied" | `<Agent> did not accept mode "<value>". This turn runs in mode "<current value>".` | section 10, rule 2 (full access only) |
| The error word of a failed turn (`provider_error`, `quota_exceeded`, `agent_signed_out`, ...) | `error` | "Turn failed" | The error's sentence | T3, T13, and 7.2 for Codex's own error text |
| `agent_crashed` | `error` | "`<Agent>` stopped" | "`<Agent>` stopped unexpectedly. Send again to restart it." | T14 |
| `stop_forced` | `warning` | "Stop forced" | "`<Agent>` did not confirm the stop. The bridge ended the turn." | T16 |
| `not_recorded` | `info` | "Not recorded" | "The agent has no record of this turn." | A turn that the ledger knows and the agent's history does not hold |

The legacy edge shows the `warning` ones and `mode_not_applied` as a `Note:` message, `compacted` as its own item type, and none of the others (`legacy-contract.md` 5.3).

### 7.13 Errors from agents

One function reads an agent's error: `classify` in `acp/profile.rs`. It gets the error and a `FailedCall { agent, profile, method, now }`: what the bridge knows about the agent (its name, its sign-in, its usage limits), the agent's profile, the method that failed and the time. The rows are applied in order; the first match wins. Messages are cut to their first sentence, stripped of ANSI codes and local paths, at most 300 characters (Codex appends raw stderr to one of them, recorded).

| Match | Code | Retryable |
|---|---|---|
| a rule of the profile's `errors` (code and text) | the rule's word | as the word says |
| profile `unknown_session`. A pair with the code `-32603` counts only in the answer to `session/load`, `session/resume` or `session/fork`: OpenCode 1 has this one error for everything that goes wrong | `session_gone` | no |
| profile `lock_error` | `session_open_elsewhere` (`retryAfterMs: 60000`, `actions: ["retry","fork"]`) | yes |
| `-32000` with "Authentication required", or `-32000` while the agent is signed out | `agent_signed_out` | no |
| `-32003` | `quota_exceeded` (`retryAt` from `data.retryAfterMs` or the quota meter's `resetsAt` when known) | yes |
| `-32603` with `data.codexErrorInfo` or `data.errorName` starting with `provider.` | `provider_error`; `retryAt` from `data.retryAfterMs` | yes, except context-window and invalid-request errors |
| `1001` (Codex's inner server died), connection closed | `agent_crashed` | yes |
| `-32601` | `not_supported` | no |
| `-32602` on `session/set_config_option` | `option_rejected` | no |
| a timeout of the connection | `agent_unresponsive` | yes |
| anything else | `agent_error` with `data.agentCode` | no |

`retryable` follows from the word (`ErrorData::new` in `core/error.rs` sets it). The one exception is the `provider_error` row: the normaliser sets it to `false` for a context-window or invalid-request error.

### 7.14 Row facts

The registry writes the rows. A session hands it the facts that it owns (`phase`, `open`, `queued`, `preview`, `lastTurn`, `activeTurnStartedAt`, `lock`) with a direct call before every commit. The call does not wait: it updates the row, raises `listRev` when something changed, publishes `Change::Rows` and returns the row, which the session puts into its detail. When the registry changes a row itself (archive, seen, rename, a new list), it sends the row to the session if that is loaded, and the session commits it. So the row in a session's detail and the row in the list carry the same `listRev`.

| Field | Rule |
|---|---|
| `phase` | First match: an approval or plan review open -> `needsApproval`; a question open -> `needsAnswer`; a turn not ended -> `working`; last turn `failed` -> `failed`; else `idle`. For a session that is not loaded: `idle`, or `working` when the agent's list says so (it does not today). |
| `unread` | Computed from times: true when a turn ended `completed` or `failed`, or a request opened, later than `seenAt`. A turn the person stopped or declined does not count. Never set by replay. |
| `seenAt` | Raised by `session.seen` (its `at` is cut to the bridge's clock) and by every action a client takes in the session: a send, a create, an answer to a request, a queue change. Stop is not one of them. Kept in `marks.json`. |
| `lastTurn` | The newest ended turn, when it ran through this bridge: `id`, `state`, `endReason`, `endedAt`, and `errorCode` = `error.code` for a failed turn. `null` when the session has no ended turn, or when its newest ended turn ran in another program. For a session that is not loaded the ledger's last record gives it (`bridge_restarted` for a turn that was running, 8.3). |
| `activeTurnStartedAt` | `startedAt` of the active turn; absent when there is none. |
| `origin` | `bridge` when the session's `createId` or any of its turns is in the ledger; else `elsewhere`. |
| `updatedAt` | The larger of the agent's list value and the bridge's own time for the session: the last time a turn started or ended or a request opened or closed. Streamed text does not move it, so a running turn does not rewrite its row with every commit. |
| `title` | Override from `marks.json`, else the agent's title, else the first 60 characters of the first user message, else empty. |
| Hidden rows | Rows matching the profile's `list_skip`; sessions the bridge created and never prompted are shown only while their process lives. |

## 8. Store and persistence

### 8.1 What is kept where

| Fact | Lives in | Survives a bridge restart |
|---|---|---|
| Conversation content | the agent | yes (it is the agent's) |
| Session list | the agent's `session/list`, cached in memory | re-read |
| Timelines, requests, queue, counters (`rev`, `listRev`) | memory | no: a new `instanceId` tells clients |
| Turn ids, origins, times, endings, `messageId`, `createId` | turn ledger on disk | yes |
| Archived, seen, title override | `marks.json` | yes |
| Per-agent default mode | `settings.json` | yes |
| Folder trust decisions (11.1) | `trust.json` | yes |
| Options and models last seen per agent (section 10 rule 7, legacy `model/list`) | `agent-options.json` | yes |
| Push registrations, uploads index, child pids, bridge id | files below | yes |

Memory limits: at most 40 loaded timelines or 256 MiB in total (S17); per item 1 MiB of text and 1 MiB of command output; per session at most 20,000 items in memory: older ones are dropped from the front and not read again, so `session.history` ends at the oldest item that is held.

### 8.2 State folder

`~/.clawdex/bridge-<port>/` (Windows: under `%USERPROFILE%`). Override: `BRIDGE_STATE_DIR`. Created with mode 0700. One folder per port, so two bridges on one computer do not share state. `state_dir.rs` is the only module that knows file names (`StateDir::for_port`, `StateFile`).

| File | Content | Written when |
|---|---|---|
| `bridge-id` | `b_<ULID>`, one line | first start |
| `settings.json` | `{"v":1,"agentDefaults":{"<agentId>":{"mode":"<value>"}}}` | `agents.set` |
| `marks.json` | `{"v":1,"sessions":{"<sessionId>":{"archived":true,"seenAt":1798190398000,"title":"..."}}}`; absent keys mean default | `session.archive`; `session.seen` and the client actions that count as seen (7.14), at most every 2 s; `session.rename` for agents without titles |
| `trust.json` | `{"v":1,"folders":{"<agentId>":{"<project root>":{"at":1798190398000,"by":"client"}}}}`; `by` is `client`, `cli` or `sessions` | `agents.trustFolder`, `clawdex trust`, the agent's own sessions in the project (11.1) |
| `agent-options.json` | `{"v":1,"agents":{"<agentId>":{"at":1798190398000,"options":[...]}}}`: the option list of the newest session this bridge created or attached | after `session/new`, `session/resume`, `session/load` and option updates, at most every 10 s |
| `creates.jsonl` | `{"createId","sessionId","at"}` per line. No line is dropped for its age: the protocol promises 24 h, and a line stays until the file is cut (rules below) | `session.create`, `session.fork` |
| `turns/<first 32 hex of SHA-256(sessionId)>.jsonl` | the ledger, 8.3 | turn start, first agent item, agent turn id, steer, answer, turn end |
| `children.json` | `{"v":1,"children":[{"pid":4711,"startedAt":1798190000000,"agentId":"codex"}]}` (Unix only, 6.7) | spawn and exit |
| `push.json` | push registrations, mode 0600. One per v2 device id; a legacy registration has no device id and is keyed by its token. `push.register` removes every other registration that holds the same token, legacy ones included (12.6) | `push.register`, `push.unregister`, the legacy calls, a token the push service reports as dead |
| `uploads.json` | `{"v":1,"uploads":{"<uploadId>":{"path","name","mime","bytes","kind","width","height","createdAt"}}}` | upload; a daily sweep deletes files and entries older than 30 days. `<uploadId>` is `u_` and the UUID of the upload's `X-Upload-Id` header in lower case, so a repeated upload is recognised after a restart too |

Shared by all bridges of a user, outside the per-port folder: `~/.clawdex/agents/` (the extracted Codex adapter and installed adapters, section 9) and `~/.clawdex/agents.json` (custom agents).

Rules for the `.json` files: written to a temporary file in the same folder, synced, renamed over the old one. Each is one JSON object with `"v": 1`. A file that cannot be parsed, or has another `v`, is renamed to `<name>.bad-<epoch>` and its reader starts empty, with one log line.

Rules for the `.jsonl` files (`creates.jsonl`, the ledger): append only, one `write` call per record, which is one whole line. A line that cannot be parsed is skipped and the rest of the file is used: a crash can tear the last line, and that must not cost the ledger. A file that grows above 1 MiB loses its older half, through a temporary file and a rename. What is left of a line at the new start cannot be parsed and is skipped, like a torn one.

A broken state file never stops the bridge from starting.

### 8.3 Turn ledger

One JSON object per line, appended. Records:

```json
{"v":1,"k":"start","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","origin":"user","messageId":"3a7c5e91-2b4d-4c6f-9e8a-1f0b2d3c4e5a","userHash":"9f2c61d0a4b7e835","at":1798190400012}
{"v":1,"k":"anchor","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","anchor":"exec-9a3f77d1"}
{"v":1,"k":"anchor","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","agentTurn":"01a2ab93-c5e3-7ca2-8bff-e9a5cea96202"}
{"v":1,"k":"steer","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","messageId":"7d1e0c52-9a3b-4f6d-8c2e-5b4a3f2e1d0c","hash":"4be1a07c93d25f68","at":1798190405000}
{"v":1,"k":"answer","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","requestId":"r_01KDA7PC0QW3E5R7T9Y1U3I5O7","at":1798190407000}
{"v":1,"k":"end","turnId":"t_01KDA7P8H2M5Q9T3V6X1Z4B7C0","state":"completed","endReason":"end_turn","at":1798190411000}
{"v":1,"k":"end","turnId":"t_01KDA7Q0A1B2C3D4E5F6G7H8J9","state":"failed","endReason":"error","error":{"code":"provider_error","message":"The model provider failed.","retryable":true},"at":1798190500000}
```

| Field | Meaning |
|---|---|
| `anchor` | Id of the turn's first agent-made item. Written once, when that item appears. It is how a replayed turn finds its record (7.10). |
| `agentTurn` | The agent's own id of the turn, from the profile's turn marker (Codex). Written once, when the marker gives it: at the start of a turn, or at its end for the first turn of a session. Matched before `anchor`. |
| `userHash`, `hash` | First 16 hex digits of SHA-256 over the message's text blocks only, in order, joined by `\n`. Fallback match for turns whose anchors the replay does not have, and how a steered message is found again. |
| `steer` | A message steered into the turn (Q5). It makes the `messageId` a duplicate after a restart and keeps the replayed message inside its turn. |
| `answer` | A question of the turn was answered (R5). The agent's echo of the answer in a replay is then not a new turn (7.10). |
| `origin` | `user` or `agent`. |

No message text is stored. A file that grows above 1 MiB loses its older half (8.2). At start, a turn with `start` and no `end` gets an `end` record with `failed` / `bridge_restarted` (T21). The file of a session that is deleted through the bridge goes with it. At start the 5,000 last written files are kept and the others are removed: nobody tells the bridge when a session is deleted in the agent's own program.

`messageId` de-duplication reads the session's ledger (its `start` and `steer` records, however old: the protocol promises 24 h) plus the pending send and the in-memory queue. This is why a repeat after a bridge restart is still answered `duplicate: true` for a message that started a turn or was steered, and why a message that was only queued is not (the queue is gone; the protocol tells clients what to do then: `session.send` in its section 8.4 and step 3 of its section 10). The ids of messages that were taken out of a queue are kept in memory only (5.5).

### 8.4 Migration of stored data

Nothing moves. `<BRIDGE_WORKDIR>/.clawdex-push-registry.json` is not read: it can come with a cloned project, and its device would then get what the agents say. The shipped apps register again whenever they connect, so a phone misses pushes only until its app is opened once after the update. The file stays for a rollback to 5.2.3. Legacy registrations have no device id: they are keyed by token and keep their old event names (`legacy-contract.md` section 10). The voice sign-in cache `~/.clawdex/chatgpt-auth.json` stays where it is.

## 9. Agent catalog, detection, install, sign-in

### 9.1 Built-in agents (`agents/catalog.rs`)

| | codex | opencode | claude | cursor |
|---|---|---|---|---|
| `name`, `iconKey` | Codex, `codex` | OpenCode, `opencode` | Claude, `claude` | Cursor, `cursor` |
| Agent program | `codex`; override `CODEX_CLI_BIN` | `opencode`; override `OPENCODE_CLI_BIN` | `claude`; override `CLAUDE_CLI_BIN` | `cursor-agent`; override `CURSOR_CLI_BIN`. The installer also makes a program named `agent`; that name is too common to look for. |
| Minimum version | 0.166.0 (`codex --version`) | none; 2.6.7 tested, 1.19.6 recorded (no steering, questions or delete there: capabilities say so) | 2.1.327 (`claude --version`; needed by the adapter) | none; 2026.12.23 recorded, signed out only |
| Adapter | `codex-acp` 2.18.0, embedded | none | `claude-agent-acp` 0.119.2, installed on request | none |
| Launch | `<node> ~/.clawdex/agents/codex-acp-2.18.0.mjs` with `CODEX_PATH` | `opencode acp` | `<node> ~/.clawdex/agents/claude-agent-acp-0.119.2/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js` with `CLAUDE_CODE_EXECUTABLE` | `cursor-agent acp` |
| Node | 18.17 or newer, and not 19.0 to 20.2: the bundle calls `AbortSignal.any` (tested on 18.12.0: the session opens and the first prompt fails with "AbortSignal.any is not a function"; 18.19.1 and 22 work; the range 19.0 to 20.2 is from Node's release notes and was not run) | not needed | 22 or newer | not needed |
| Adapter override | `CLAWDEX_CODEX_ACP` (path) | | `CLAWDEX_CLAUDE_ACP` (path) | |
| `experimental` | false | false | true | true |
| Install hint, sign-in command | `npm i -g @openai/codex`, `codex login` | `curl -fsSL https://opencode.ai/install \| bash`, `opencode auth login` | `npm i -g @anthropic-ai/claude-code`, `claude` then `/login` | `curl https://cursor.com/install -fsS \| bash`, `cursor-agent login` |
| Profile | `codex` | `opencode` | `claude` | `cursor` (6.8) |

The install hints are data of the catalog ((assumption) they are the public install commands). Nothing in the bridge runs them.

Old chats of the Cursor sidecar are a known loss: `services/cursor-app-server` kept them in its own store, `cursor-agent acp` does not list them, and nothing migrates them.

`<node>` is `CLAWDEX_NODE_BIN` when it is set and that file still exists (the launcher `scripts/start-bridge-secure.js` sets it to its own `process.execPath`, and an update of Node can remove that file while the bridge runs), else `node` from the host PATH.

**The embedded Codex adapter.** `services/rust-bridge/vendor/acp/codex-acp.mjs` is the published single-file bundle (Apache-2.0, 2,452,749 bytes, ESM, no dependencies), stored with its `LICENSE` and described by `agents.lock.json`:

```json
{"v":1,
 "codex-acp":{"package":"@agentclientprotocol/codex-acp","version":"2.18.0","file":"codex-acp.mjs","bytes":2452749,"sha512":"<base64>","license":"Apache-2.0","minAgentVersion":"0.166.0"},
 "claude-agent-acp":{"package":"@agentclientprotocol/claude-agent-acp","version":"0.119.2","node":">=22","integrity":"sha512-<base64 of the tarball>","lock":"claude/package-lock.json"}}
```

The Claude adapter is pinned with its whole dependency tree, not by version alone: `vendor/acp/claude/` holds a `package.json` and the `package-lock.json` that `scripts/update-acp-adapters.js` wrote for it.

The binary embeds the file with `include_bytes!`. On first use it is written to `~/.clawdex/agents/codex-acp-<version>.mjs` if no file with the right size and SHA-512 is there. `scripts/update-acp-adapters.js` is the only way the vendored file changes: it downloads the pinned tarball, replaces the file and the lock entry. CI checks that the file matches the lock (`node scripts/update-acp-adapters.js --check`, on Linux). The file must keep the `.mjs` extension: it is an ES module and lives outside any `package.json`. `.gitattributes` holds `services/rust-bridge/vendor/acp/*.mjs -text -diff linguist-vendored`, so that no checkout on Windows rewrites its line ends, and a unit test compares the size and SHA-512 of the embedded bytes with the lock, so that every job of the CI and release matrix checks the bytes it really embeds. The folder, the lock entry, `THIRD-PARTY-NOTICES.txt` and the CI check are in the repository.

### 9.2 Detection (`agents/detect.rs`)

Runs in the background at start, on `agents.list {refresh: true}`, on `agents.restart`, and every 60 s for agents that are not usable while a client is connected. It never blocks a request.

| Step | Detail |
|---|---|
| 1. Host PATH | Once per bridge start, and again on `agents.list {refresh: true}`, so that a login shell that was too slow at the start is asked once more: the bridge's `PATH`, plus the folders of section 6.7, plus the `PATH` of the user's login shell, printed between two marker lines (6.7; 5 s limit, Unix only). |
| 2. Program | The override variable when it holds a path. Else the first match on the host PATH for the override's value (when it is a bare name) or the catalog's name. Missing: `notInstalled` with the catalog's install hint as `action.command`. |
| 3. Version | `<program> --version`, 5 s limit, first `x.y.z` in the output. Below the minimum: `unsupportedVersion` with `found` and `needed`. Unparseable: accepted, logged. |
| 4. Adapter | `<node> --version` is run once (5 s limit). Codex: extract and verify the embedded file; Node missing is `adapterMissing` with "Node.js was not found on this computer."; a Node the bundle cannot run on is `adapterMissing` with "Node.js 18.12.0 is too old for Codex. Version 18.17 or newer is needed." (for 19.0 to 20.2: "Version 20.3 or newer is needed."). Claude: the installed folder exists, or the override; else `adapterMissing` with `clawdex agents install claude`; Node below 22 is `adapterMissing` with that sentence. People who start the bridge from the macOS menu app read "Set the Node path in the Clawdex menu app" instead of a shell command (section 13). |
| 5. Result | The launch command, `version`, `adapterVersion`; state `stopped`. |

### 9.3 Install and the CLI

`bin/clawdex.js` gains one command group, implemented in `scripts/agents.js`:

| Command | Does |
|---|---|
| `clawdex agents list` | Runs the bridge binary with `agents --json` (catalog plus detection, no server) and prints one line per agent: state, versions, what to do. |
| `clawdex agents install claude` | Copies `vendor/acp/claude/package.json` and `package-lock.json` into `~/.clawdex/agents/claude-agent-acp-<version>/` and runs `npm ci --omit=dev --no-audit --no-fund` there, so every package is the one the lock names; checks that `dist/index.js` exists; prints "restart not needed". Refuses on Node below 22. |
| `clawdex agents doctor` | `list`, plus: Node version against each adapter's need, token present, `GET /health` on the configured port, state folder writable, vendored adapter matches the lock. Exit code 1 when something is wrong. |
| `clawdex trust <folder> [--agent <id>]` | Records that the folder's own agent settings may be used (11.1); default agent `codex`, also `opencode` and `claude`. `clawdex trust --list` prints the decisions and how each was made (on a phone, on the command line, or "used before" for `by: "sessions"`), `clawdex trust --remove <folder>` deletes one. It writes `trust.json` of the bridge on the configured port; the bridge reads the file at each check, so no restart is needed. |

The bridge never installs anything by itself and no RPC does. `clawdex init` prints the `agents list` table at its end.

### 9.4 Custom agents

`~/.clawdex/agents.json`, read at bridge start:

```json
{"v":1,"agents":[{"id":"my-agent","name":"My Agent","command":"/usr/local/bin/my-agent","args":["acp"],"env":{"MY_FLAG":"1"}}]}
```

`id` matches `[a-z0-9-]{1,32}` and is not a built-in id. The agent gets the `generic` profile, `iconKey: "generic"`, `experimental: true`. On Unix the file must belong to the bridge's user and must not be writable by group or others, else it is ignored with one log line. Custom agents are not shown to legacy clients. This file is also how the scripted test agent is plugged in.

### 9.5 Which agents are on

| Setting | Effect |
|---|---|
| `BRIDGE_ENABLED_ENGINES` unset | Every built-in agent and every custom agent is enabled. (5.x enabled two: the active engine and one other, `config.rs` `legacy_default_enabled_engines`.) |
| `BRIDGE_ENABLED_ENGINES=a,b` | Only the listed agents. `claude-code` is read as `claude`. `cursor` is valid, as in 5.x. `pi` and unknown names are skipped with one log line each. If nothing valid is left, the list was still meant as a limit: only `codex` is enabled, and the log and `clawdex agents list` say so. Agents not listed are `disabled`. |
| `BRIDGE_ACTIVE_ENGINE=x` | `x` is `defaultAgentId` (and the legacy `activeEngine`) if it is enabled; else the first enabled agent in the order codex, opencode, claude, cursor. |
| What shipped apps see | The enabled agents among `codex`, `opencode`, `cursor`. `cursor` is shown to them only when `BRIDGE_ENABLED_ENGINES` or `BRIDGE_ACTIVE_ENGINE` names it, which is when 5.x showed it. |
| `CURSOR_API_KEY` | Goes to the Cursor child and to no other (6.7). With it the login step is skipped (9.6). An install whose `.env.secure` has the key and `cursor` in its engine list keeps Cursor enabled and signed in. |
| `CURSOR_MODEL` | The default model for new Cursor sessions: when the session's model option offers exactly that value, it is set at creation like a stored default; otherwise it is ignored with one log line. The sidecar needed this variable, so those installs have it. (assumption: Cursor offers a model option over ACP with these ids; not recorded.) |
| `CURSOR_APP_SERVER_BIN` | Ignored, with a log line that names it: the sidecar is gone. |
| `clawdex init --engines`, `--engine` | Still accepted. The wizard no longer writes `BRIDGE_ENABLED_ENGINES` for new installs (so a new agent in a later release shows up); it writes `BRIDGE_ACTIVE_ENGINE` only when the user chose one. |
| `BRIDGE_OPENCODE_*`, `OPENCODE_SERVER_*`, `CODEX_CLI_TIMEOUT_MS` | Ignored. One log line at start lists the ones that are set. |

Consequence for existing installs: an env file written by an older wizard has `BRIDGE_ENABLED_ENGINES=codex,opencode` (or similar), so Claude and Cursor stay `disabled` there until the user removes or edits the line. `clawdex agents list` says so. An env file whose list is only `cursor` works: Cursor is the one enabled agent and the default.

### 9.6 Sign-in

`Agent.auth.methods` is built from the agent's `authMethods`:

| Method | `kind` | `fromPhone` | What the phone does |
|---|---|---|---|
| id ends with the profile's `device_code_suffix` | `deviceCode` | true | `agents.signIn`: the bridge calls `authenticate {methodId}`; the agent sends `elicitation/create {mode: "url", requestId, url, message}`; that is a Request of kind `signIn` with `url` (must be `https`, else the request is refused), `code` = the text after the last `": "` of `message` if it looks like a code (`[A-Z0-9-]{6,}`), and the whole `message` always. The request ends when `authenticate` returns (R14). |
| `type: "terminal"`, or a login that opens a browser on the computer | `terminal` or `browser` | false | Shows `command` (the profile's `sign_in_command`). |
| id `api-key` or a method with `_meta["api-key"]` | `apiKey` | false | Shows a command for the computer (`codex login --with-api-key`). API keys are never typed on the phone and never pass through the bridge. |
| anything else | `other` | false | Shows the method's `description`. |

`agents.signOut` calls `logout` when the agent has it, then re-reads `auth/status`.

Agents without `auth/status` (OpenCode, Cursor, most custom agents) have `auth.state: "unknown"` until the bridge learns more. `session/new` or `session/list` answering the profile's auth error moves them to `signedOut`; the next of those calls that succeeds moves them back and sets `signedIn` (A12, A13). A prompt that fails with the auth error fails its turn and changes nothing else: OpenCode answers so when one provider rejects a key while others work (recorded).

**Login step** (profile `login`; Cursor). Signed out, Cursor answers `session/new` and `session/list` with `-32000` and asks the client to call `authenticate` with `cursor_login` (recorded). So after `initialize` the bridge calls `authenticate {methodId: "cursor_login"}` once per process start, with `NO_OPEN_BROWSER=1` in the child's environment, unless `CURSOR_API_KEY` is set. Success: `signedIn`. Failure (signed out it fails in 10 ms with `-32602`, recorded): `signedOut`, `problem.action.kind: "command"`, `command: "cursor-agent login"`. A sign-in re-check (5.1) runs the step again. It is data of the profile: the supervisor has no branch for Cursor. (assumption: with a stored login the call returns at once and opens nothing; nobody ran it signed in.)

Never assume a fresh home folder means "signed out": in the lab an isolated home did not hide the machine's Claude login.

## 10. Approval defaults

| Who creates the session | Mode it gets |
|---|---|
| Native app, `options.mode` given | That value. |
| Native app, no mode, `Agent.defaults.mode` set (`agents.set`) | The stored default. |
| Native app, no mode, no stored default | The agent's own default: nothing is sent. Codex then runs "Auto review" (a reviewer model decides, the person is not asked, recorded); OpenCode follows the user's `opencode.json`; Claude starts in its own start mode. |
| Shipped app, `approvalPolicy: "never"` (its default, "YOLO") | The profile's mapping: Codex `agent-full-access`. This is what those users have today: no sandbox and no questions. |
| Shipped app, `approvalPolicy: "untrusted"` ("Normal") | Codex `read-only`: commands run in a read-only sandbox and edits, network and writes ask. |
| Shipped app, OpenCode | No mapping exists. The policy is ignored, as today; OpenCode asks according to the user's configuration. The app's Plan switch is ignored too, as in 5.x (`legacy-contract.md` 9.2). |
| Shipped app, Cursor | No mapping exists for the approval policy (Cursor's modes over ACP are not recorded): it is ignored. The app's composer modes "plan" and "ask" set Cursor's mode option to the value of that name, as the 5.x sidecar honoured both; when Cursor does not offer the value the send fails by rule 2 (`legacy-contract.md` 9.2; assumption). |

Rules:

1. The mode is set with `session/set_config_option`: for a new session right after `session/new` and before anything is prompted, for an existing session before the prompt. Nothing is set inside `session/new`: Codex takes `configOptions` there but skips an unknown value silently (recorded), while the separate call answers an error and is the same for every agent.
2. The bridge compares what the agent returned with what was asked (an invalid value on `session/set_config_option` answers `-32602`, tested). The person must never get less control than they asked for:

| What was asked and not applied | `session.create` (native app) | `thread/start` (shipped app) | Before a prompt of an existing session |
|---|---|---|---|
| A mode or a plan mode other than the agent's full-access mode | Fails with `option_rejected`; the new, never-prompted session is closed. | The same, as a sentence. | The prompt is not written. The send fails with `option_rejected`; if attaching took longer than 10 s the turn is already recorded and ends `failed` with that code (T3). |
| The agent's full-access mode | Fails with `option_rejected`. | The session is created in the agent's current mode and the first turn gets a `notice` item with code `mode_not_applied`. The shipped app asks for full access on every call and must not be locked out by a managed setup. | The turn runs in the current mode and gets the notice. |
| Model, effort, speed | Fails with `option_rejected`. | The session is created; the first turn gets the notice. | The turn runs and gets the notice. |

`session.setOption` is an explicit call and simply returns the agent's refusal.

3. `session.setOption` goes to the agent at once, also during a turn; the agent may refuse it, and Codex applies a mode from the next turn. The option changes that come with a message (`session.send`, legacy `turn/start`) are kept with that message, also while it waits in the queue, and are applied before its prompt.
4. The native app shows each mode with the agent's own name and description, plus `access` (`ask`, `auto`, `full`, `plan`, `unknown`) from the profile so it can colour and warn. Nothing is renamed.
5. Options that are permanent are labelled by the agent, and the bridge does not soften them. Codex's `accept_execpolicy_amendment` writes a rule for all projects (recorded); the request shows the agent's text, and the legacy edge offers it only through the button that already means that (section 8 of `legacy-contract.md`).
6. The bridge never answers a request by itself, except to cancel it on Stop, on process death, or when the agent sent no options.
7. **The mode of a new session is visible before the first message.** `agents.options {agentId, cwd}` answers without creating a session and carries `start`: the mode a new session in that folder gets when the client names none, and how the bridge knows it.

| `start.source` | Meaning | How sure |
|---|---|---|
| `default` | The stored per-agent default (`agents.set`). The bridge sets it at creation. | certain |
| `agent` | The agent answered `session/options` for the folder (Codex; Claude from source). | certain when the app sends it back |
| `lastSession` | The agent cannot say without creating a session (OpenCode, Cursor, custom agents). This is the mode of the newest session this bridge created or attached with that agent (`agent-options.json`). | certain when the app sends it back |
| `unknown` | Nothing is known yet. `start.mode` is null. The app shows "<agent name> chooses when the session starts". | nothing is promised, and the app says so |

The native app shows `start.mode` (the agent's own name for it, and `access`) on the new-session screen. Whenever `start.mode` is not null it sends that value as `options.mode` in `session.create`; rule 2 then holds: the session has that mode before the first prompt is written, or `session.create` fails with `option_rejected`. So a native-app session never starts with less protection than the person saw. A stored default always wins over the other sources. `session.create` returns the session with its real options, so even after `unknown` the mode is on screen with the first answer.

## 11. Security

The bridge is a private-network tool. Nothing here makes it safe on the public internet.

| Surface | Rule |
|---|---|
| Token | One: `BRIDGE_AUTH_TOKEN`. Compared in constant time. |
| `/v2/rpc`, `/v2/uploads`, `/v2/files` | `Authorization: Bearer` only. No query token. 401 on a wrong token. 403 on every `/v2/` path when the bridge runs with `BRIDGE_ALLOW_INSECURE_NO_AUTH=true` and no token: the new surface gives nothing to a peer without the token. |
| `/rpc`, `/local-image` | As today: bearer, or `?token=` when `BRIDGE_ALLOW_QUERY_TOKEN_AUTH` allows it, or nothing in insecure mode. |
| `/health` | No auth. Adds `bridge` and `protocols`. No version, no agent names, no paths: the exact version is in `hello`, behind the token. |
| `/status` | As today (it is polled by the macOS app on loopback). Gains `agents: [{id, name, state, message}]` (`message` is the agent's `problem.message`, or `null`) and `clients: {legacy, v2}`. No session data. |
| Agents' ACP capabilities | `fs` and `terminal` false. An agent can never use the bridge to read, write or run. |
| Child environment | No variable named `BRIDGE_*` or `CLAWDEX_*`, no `EXPO_ACCESS_TOKEN`, and an agent's own key only for that agent (6.7). So no bridge token, no push token, no transcription token, and no Cursor key in a Codex process. |
| Paths | `PathRules::check(path, purpose, in_session) -> Result<PathBuf, CoreError>` in `paths.rs` is the only check, used by session `cwd`, git, terminal, `fs.list`, `fs.search`, `/v2/files`, `/local-image`, and file blocks in messages. It follows links and answers the real path, which is the one that is used afterwards. The path passes when it is inside `BRIDGE_WORKDIR`, or `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD` is true (today's default), or (for reading, searching and mentions) inside the folder of a known session or the attachment folder. The check says first whether a path is allowed (`path_outside_root`), then whether it fits: a folder where a file is wanted is `invalid_params` with `field: "path"`. A mention may name a file or a folder. |
| `/v2/files` | Regular files only, 64 MiB at most. Never serves anything under `~/.clawdex`, the bridge's env file, or the state folder, whatever the setting. `X-Content-Type-Options: nosniff`. |
| `/v2/uploads` | 25 MiB at most. The name is reduced to a safe base name. Stored in the attachment folder `<BRIDGE_WORKDIR>/.clawdex-mobile-attachments/`, where the legacy upload already writes. |
| Terminal | Same gates as today: `BRIDGE_DISABLE_TERMINAL_EXEC`, `BRIDGE_TERMINAL_ALLOWED_COMMANDS`, cwd through `PathRules::check`. The result goes to the caller only; the legacy broadcast `bridge/terminal/completed` stays for legacy sockets. |
| Git mutations | Same gates as today plus the fixes of section 12.6. |
| OpenCode 1's web server | The bridge starts it to read the session list (6.5). It listens on `127.0.0.1` only and answers nothing without the password, which is random, new for every start and in no argument, log or frame. |
| New execution surfaces | None. No RPC installs software, defines an agent, sets an environment variable or stores an API key. Agent definitions come from a file only the host user can write. |
| Sign-in | Device code only from the phone; the URL must be `https`. API keys stay on the computer. |
| Preview tokens | From the operating system's random source (they are derived from time today); the proxy accepts `[::1]` as loopback. |
| Pairing QR | Unchanged. Its payload is written down in `bridge-protocol.md` section 2.1. |
| Push | Notification text leaves the private network through the push service. `detail: "minimal"` sends no content. The title of a v2 push (folder name and computer name) and its subtitle (what happened, in fixed words) hold no content and are sent in both modes. Legacy registrations keep `full` and get what they get today. |
| Logs | No tokens, no message text at info level. ACP frames are logged only with `BRIDGE_LOG_ACP=1`, to a file in the state folder with mode 0600. |
| Voice | Unchanged, and the one place that still reads a file of an agent: without `OPENAI_API_KEY` or the bridge's own cached sign-in it reads the Codex login file to reuse the user's sign-in. It reads no session data. The interception of the app-server login that filled the bridge's cache is gone with the app-server client. |
| Folder trust | A folder with its own agent settings is handed to that agent only after a decision of the person: 11.1. |

### 11.1 Folders that carry their own agent settings

Over ACP an agent runs what the settings in a session's folder say as soon as a session is created or opened there: before any prompt, in every mode, and without a question (tested, below). A cloned repository could so start a program on the computer when someone opens it from the phone. The rule of this section closes that. It is data of the profile (`trust`, 6.8), not code about one agent.

**Codex**, adapter 2.18.0, isolated home, no login. The folder's `.codex/config.toml` names a shell command as an MCP server.

| Codex's own record for the folder | Call | The folder's command ran |
|---|---|---|
| none | `session/options`, `_session/read`, `session/set_config_option`, a second `session/prompt`, `session/close` | no |
| none | `session/new`, mode `read-only` | **yes**, and nobody was asked |
| none; the settings were added after the session was made | `session/resume` | **yes** |
| none; the settings are in the repository root, the session is opened in a subfolder | `session/new` | no |
| `trust_level = "untrusted"` | `session/new`, `session/options` | no |
| `trust_level = "trusted"` | `session/new` | yes |

The 5.x bridge does not run it: `codex app-server` leaves the settings of an undecided folder off. The adapter turns them on for every folder without a recorded decision, in every mode (its `sessionWorkspaceConfig`). `session/load` and `session/fork` take the same path in the adapter (read in source).

**OpenCode**, 1.19.6 and 2.6.7, `session/new`, no login, no prompt. The settings name a shell command as an MCP server.

| Where the settings lie | 1.19.6 | 2.6.7 |
|---|---|---|
| in the folder: `opencode.json`, `opencode.jsonc`, `.opencode/opencode.json` | runs | runs |
| in a parent, inside a Git repository | runs | runs |
| in a parent, no Git repository anywhere | runs | runs |
| above the root of the Git repository, also above a submodule | does not run | runs |
| in the main checkout, the session is in a linked worktree beside it | does not run | does not run |
| `config.json` | does not run | does not run |

A chat made in a clean folder, the settings added afterwards, a new agent process, then only `session/load`: the command ran. A file in `.opencode/plugin/` is loaded and run by `session/new` (2.6.7). `session/list` runs nothing. While OpenCode 2 runs it watches every folder that it had open, and runs settings that appear there by itself, without a call of the bridge (tested with 2.6.7, also after `session/close`). The bridge refuses the next call that opens the session, but it cannot stop this; only the end of the agent's process does. OpenCode keeps no record of a decision: its own terminal program runs these settings without a question, and the 5.x bridge ran them at the first message.

OpenCode 1 also opens the folder its process is started in, before any session exists, and runs the plugins of `.opencode/plugin` there (tested with 1.19.6: the plugin ran although no session was opened in that folder; an MCP command in its `opencode.json`, a preload in `bunfig.toml` and its `.env` did not). So an agent is started in the bridge's workdir only when that folder passes the rule below for this agent, and in the bridge's state folder otherwise (6.7).

The rule:

1. Before the bridge hands a folder to an agent (6.5), it looks for the profile's settings names in the folder and in its parents: up to the project root for Codex (`.codex`) and Claude, up to the top of the file system for OpenCode (`opencode.json`, `opencode.jsonc`, `.opencode`). How far up is a value of the profile, as the names are. The project root is the nearest parent that holds `.git`, or the folder itself when there is none. The person's home folder is skipped on the way: what lies there (`~/.codex`, `~/.claude`, `~/.opencode`) is the person's own setup for every project, and Codex does not read it as project settings (tested). Nothing found: go on.
2. Something found: the folder passes when one of these three holds a decision for it.
   - **`trust.json`**: a decision for this agent and the project root. A linked worktree counts as the checkout it was made from, when that checkout's own record of the worktree points back.
   - **The agent's own record** (Codex): `[projects."<path>"]` with a `trust_level`, either value, in `$CODEX_HOME/config.toml` (default `~/.codex`). With `untrusted` the adapter leaves the settings off (tested). A record counts only when its key, exactly as written, equals the real path of the session's folder, of the project root or, for a linked worktree, of the main checkout. Keys are not resolved and not trimmed. Codex itself writes the real path of the project root, without a slash at the end, however the folder was named when it asked. It does not apply a key with a slash at the end, with a space around it, or one that reaches the folder through a link while the session's folder is named by its real path (tested with Codex 0.180.0), and the bridge always hands an agent real paths (`PathRules::check`). A config file that cannot be read counts as no record.
   - **The agent's own sessions** (OpenCode, which keeps no record): the list of the agent's sessions holds one whose folder lies in this project and whose `origin` is `elsewhere` (7.14). Hidden rows do not count, so a session that nobody ever prompted is no witness (6.8, `list_skip`). Such a session says that the person has worked in this project with OpenCode's own program, where these settings ran without a question. The pass is written to `trust.json` with `by: "sessions"`, so that the answer does not change later. The registry makes this step, because it holds the list: it asks `folder_ok`, and on a refusal for such an agent it looks for the session and records the pass with `trust_by_sessions` (12.3). A new session that is asked for before the agent's first list is in waits for that list and asks once more before it is refused.
3. Otherwise the call fails with `folder_untrusted` (`data.agentId`, `data.root`, `data.files`). `data.files` names at most 20 files, relative to the root; one that lies above the root starts with `../`. No agent call is made.
4. The native app shows the files and asks. "Trust" calls `agents.trustFolder {agentId, cwd}`, which writes `trust.json` (`by: "client"`); the app then repeats its call. From the computer: `clawdex trust <folder>` for Codex, `clawdex trust --agent opencode <folder>`, `clawdex trust --agent claude <folder>` (`by: "cli"`).
5. Shipped apps cannot ask. They get `-32000` with a sentence built from the agent's name, the files found and the whole command: "This folder has its own Codex settings (.codex/config.toml) and is not marked as trusted. On the computer run `clawdex trust <folder>`, or open the folder once with `codex`, then try again." For OpenCode: "This folder has its own OpenCode settings (opencode.json) and is not marked as trusted. On the computer run `clawdex trust --agent opencode <folder>`, then try again." For Codex this is new: 5.x opened such a folder with its settings off (`legacy-contract.md` section 11).
6. A decision is for one agent and one project root and does not expire.
7. The check reads files of the computer at every call, because decisions are also made outside the bridge. A session may keep the answer for a few seconds, so that a slow disk does not stop it.

What the rule gives a person who uses OpenCode today, each with a test (A5):

| Case | Outcome |
|---|---|
| A project in which OpenCode was used on the computer before | It passes, and the pass is recorded. Nothing changes for the person. |
| A repository that was just cloned, with settings of its own | No session of OpenCode's own is there: the person is asked. |
| A chat that was made from the phone in a clean folder; settings appear in it later (a branch is pulled) | The session is the bridge's own (`origin: "bridge"`), so it is no witness: the next call that opens the session is refused with `folder_untrusted`. |

Not built: opening such a folder with its settings switched off, as 5.x did for Codex. The adapter takes that only from Codex's own config file or from `CODEX_CONFIG` at process start, so it would need a write to the person's Codex config or a restart of the agent process per folder (18.2).

Claude: the adapter runs the hooks of the folder's `.claude/settings.json` without the trust dialog (read in source, never run). The same rule applies with the names of 6.8. Claude's own record is not read, so the bridge asks once per project (assumption).

Cursor checks the folder itself: in ACP mode `session/new` and `session/load` answer "Workspace Trust Required" unless the folder or a parent was trusted in Cursor's own program, and project settings are loaded for trusted folders only (read in the program, not run: it needs an account; assumption). The catalog never starts it with `--trust`, `--yolo` or `-f`. So a folder must have been opened once with `cursor-agent` on the computer (17, 14.1).

## 12. Module layout

Everything is in the crate `services/rust-bridge` (binary name `codex-rust-bridge`, unchanged). The crate is a library plus a thin binary: `src/lib.rs` (library name `codex_rust_bridge`) declares the modules and holds `run()`, and `src/main.rs` only calls it. New modules are `pub`, so that the tests under `tests/` and the scripted agent can link them; modules of today's code are `pub(crate)` until step J3 deletes them. Sizes are targets, not limits. "Track" is the owner in section 15.

### 12.1 Tree

```
services/rust-bridge/
  vendor/acp/codex-acp.mjs  LICENSE  agents.lock.json     the embedded Codex adapter (section 9.1)
  vendor/acp/claude/package.json  package-lock.json       the pinned tree of the Claude adapter (9.1)
  src/
    lib.rs             module list, pub fn run(): start-up order, wiring, signals         D
    main.rs            calls codex_rust_bridge::run()                                     D
    config.rs          environment -> BridgeConfig (old names kept)                       D
    clock.rs  id.rs    the one clock and the one reader of written times; the bridge's ids  B
    paths.rs           PathRules, the one path rule                                       D
    state_dir.rs       StateDir and StateFile: names and safe writing of the state files   B
    process_group.rs   a program with all that it started: agents, Git, terminal (6.7)    seam
    json_util.rs       small Value helpers                                                kept
    server/
      http.rs          router, auth, /health /status /local-image /v2/uploads /v2/files   D
      ws_v2.rs         /v2/rpc: carries the frames of one app, bounded writer, close codes D
      ws_legacy.rs     /rpc: envelope, first frame, 32 MiB frames, dispatch               D
    v2/
      client.rs        one connected app: its calls in order, and the frames it gets      D
      frames.rs        the envelope of bridge-protocol.md section 4                       D
      methods.rs       one handler per method of bridge-protocol.md                       D
      sync.rs          hello and open answers (snapshot or delta), subscriptions, catch-up D
      list.rs          sessions.changed, joined per socket                                D
    legacy/
      methods.rs       one handler per method of legacy-contract.md                       D
      project.rs       core objects and changes -> legacy JSON; no I/O                    C
      replay.rs        eventId counter and the ring of the last notifications             D
      approvals.rs     decision <-> option, question <-> fields; no I/O                   C
    core/
      api.rs           the doors of the core: CoreApi, SessionApi, AgentsApi (12.3)       seam
      error.rs         CoreError                                                          seam
      model/           the data of section 4 (serde = v2 wire shapes)                     seam
      registry.rs      session index, list, create, fork, marks, request routing          B
      session.rs       the session actor: binding, turn, queue, requests                  B
      normalize.rs     ACP update or request -> timeline; no I/O, no clock                C
      timeline.rs      items and turns of one session, rev, caps, paging                  B
      ledger.rs        turn ledger and creates.jsonl                                      B
      hub.rs           fan-out of committed Change values                                 seam
    agents/
      catalog.rs  custom.rs   built-in agents, agents.json, agents.lock.json              A
      detect.rs  host.rs      host PATH, program, version, adapter                        A
      install.rs       writes and verifies the embedded adapter; finds installed adapters A
      supervisor.rs    one state machine per agent (5.1); sign-in; quota; list polling    A
      trust.rs         the folder check of 11.1                                           A
    acp/
      agent.rs         what the rest of the bridge sees of an agent: AgentConn, AgentMsg  seam
      conn.rs  lines.rs       JSON-RPC over a child's stdio (6.1, 6.2)                    A
      client.rs  handshake.rs the AgentConn of a real process: routes, initialize (6.3)   A
      process.rs       spawn, environment, process group or job, shutdown ladder (6.7)    A
      profile.rs       AgentProfile rows (6.8) and the error mapping of 7.13              seam, A
      sentence.rs      an agent's error text as one sentence for a phone (7.13)           A
    services/
      git.rs terminal.rs update.rs                         kept files, fixes of 12.6      D
      fs.rs            fs.list (from workspace.rs), fs.search                             D
      uploads.rs       upload store (from attachments.rs) for both edges                  D
      files.rs  content.rs    GET /v2/files, /local-image; what a file holds, by its bytes D
      front.rs         which device has which session in front (for push)                 D
      voice.rs push.rs pairing.rs github_auth.rs ui_surface.rs process_ctl.rs   kept, edited D
      preview/         session.rs shell.rs rewrite.rs discovery.rs proxy.rs      kept     D
    testing/           stand-ins for tests: one agent, all agents, the core; the examples seam
  tests/
    scripted_agent/    a small binary that plays an ACP script (section 16.3)             A
    v2_model.rs        every example frame is read and written back as it was             seam
    transcripts.rs  actor.rs  v2_contract.rs  legacy_contract.rs  drills.rs
contracts/
  v2/*.json            the example frames of bridge-protocol.md
  legacy/*.json        the example frames of legacy-contract.md
  acp/*.jsonl          recordings of the agents, scrubbed (the lines an agent wrote)
```

`contracts/` sits at the repository root because three test suites load it: Rust, the Expo app's Jest suite, and the Swift package. `contracts/v2` and `contracts/legacy` are the example frames of the two protocol documents, file for file.

### 12.2 Who may call whom

| Module | May call | Must not |
|---|---|---|
| `server/*` | `v2/*`, `legacy/*`, `services/*`, `config` | touch `core`, `agents` or `acp` directly |
| `v2/*`, `legacy/*` | `core::api` (`CoreApi`, `SessionApi`, `AgentsApi`), `core::hub` (subscribe), `core::model`, `services/*`, `paths` | read ACP JSON; call `acp/*`; hold agent state |
| `core/registry`, `core/session` | `core::api::AgentsApi`, `acp::agent::AgentConn` (the trait), `core/*`, `state_dir`, `paths` | call an edge; call `services/*` (they publish `Change::Git`, and a task of the Git service asks Git, 12.4) |
| `core/normalize`, `core/timeline` | `core/model`, `acp::profile` | do I/O, read the clock (time is a parameter), spawn |
| `agents/*` | `acp/*`, `core::hub` (publish), `core::model`, `state_dir`, `config` | call `core/session` (sessions learn about a closed process through their `AgentMsg` channel) |
| `acp/*` | `tokio`, `serde_json`, `state_dir` (`children.json`), `process_group` | know sessions, turns or wire protocols |
| `services/push` | `core::hub` (subscribe), `core::api::CoreApi` (rows), `services/front`, `state_dir` | read ACP or edge frames |
| other `services/*` | `paths`, `config`, `state_dir`, `process_group`, the types of `core::model` and `core::error`; `services/git` also `core::hub` (12.4, step 7) | call `core::api`, `core/registry`, `core/session`, `agents`, `acp` |

`services/front.rs` is the one fact that the sockets own and push needs: per device id, whether one of its sockets is in front and which sessions that socket follows. The v2 sockets write it, push reads it (protocol section 16).

Checks only the v2 edge can make, because the types allow more than the contract (`v2/methods.rs`): exactly one of `optionId`, `answers`, `action` in `request.resolve`; `queueItemId` for the ops `remove` and `steer`; `path` for `part: "diff"`; at least one content block in a message; no unknown block type. Each violation is `invalid_params` with `data.field`.

Two checks a reviewer runs with `grep`: the strings `codex`, `opencode`, `claude`, `cursor` appear only in `acp/profile.rs`, `agents/catalog.rs`, `agents/trust.rs` (the reader of Codex's own record), `legacy/*`, `config.rs` (old variable names) and tests; `_meta` appears only in `core/normalize.rs`, `acp/profile.rs` and `acp/handshake.rs` (what the agent says it can do).

### 12.3 Seams

A seam is a set of functions between parts that are built and tested apart. Each seam is a file, and tests put a stand-in behind it (`testing/`: a scripted `AgentConn`, `FakeAgents`, `FakeCore`, which answer what the examples in `contracts/v2` say). For names and signatures the file is the reference. This section says what each seam is and what its callers may rely on. `Result<T>` means `Result<T, CoreError>`.

| Seam | File | Content |
|---|---|---|
| What the rest of the bridge sees of an agent | `acp/agent.rs` | `AgentConn`, `AgentMsg`, `AgentRequest`, `InitInfo`, `AcpError` |
| What differs between agents | `acp/profile.rs` | `AgentProfile` (6.8); `profile(name)`; `classify` with `FailedCall` (`agent`, `profile`, `method`, `now`), the only reading of an agent's error (7.13) |
| The doors of the core | `core/api.rs` | `CoreApi`, `SessionApi`, `AgentsApi`, and the data of their calls |
| Errors | `core/error.rs` | `CoreError::new(code, message)` sets `retryable` from the word; `.with(\|data\| ..)` fills `data` |
| Changes | `core/hub.rs` | `Hub::publish`, `Hub::subscribe` (capacity 4,096); `Change`; `ItemContent` |
| Normaliser | `core/normalize.rs` | `Normalizer` (`apply_update`, `permission_request`, `question_request`, `replay`) and its answer `Applied` (`Done`, `NeedsTurn`, `Unknown`); `end_request`, `end_turn`, `settle`, `merge_replay`, `answer_to_acp`, `options_from`, `prompt_blocks`, `text_hash` (section 7) |
| Shipped apps | `legacy/project.rs`, `legacy/approvals.rs`, `legacy/replay.rs` | `Projector`, the answers of the old calls, `Replay` |
| Paths | `paths.rs` | `PathRules::check(path, purpose, in_session)` (section 11) |
| State folder | `state_dir.rs` | `StateDir`, `StateFile` (8.2) |

```rust
// ---------- acp/agent.rs ----------
#[async_trait]
pub trait AgentConn: Send + Sync {           // one running agent process; a new process is a new AgentConn with a higher generation
    fn agent_id(&self) -> &AgentId;
    fn generation(&self) -> u32;             // messages carry it, so that a session can drop what an earlier process sent
    fn init(&self) -> &InitInfo;             // what 6.4 reads from the initialize answer
    fn profile(&self) -> &'static AgentProfile;
    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, AcpError>;   // for callers that are not a session
    fn call_ordered(&self, session: &str, method: &str, params: Value, limit: Option<Duration>) -> CallId;
        // for sessions: returns at once. The answer or the timeout arrives as CallDone in the mailbox of `session`,
        // after every update that the agent wrote before it. No limit: as long as the process lives (session/prompt).
    fn notify(&self, method: &str, params: Value);
    fn route(&self, session: &str, mailbox: mpsc::Sender<AgentMsg>);   // everything for the session and its child sessions, in the
        // order it was written; a full mailbox makes the agent wait. The first route also gets what came for the session before (6.2).
    fn unroute(&self, session: &str, mailbox: &mpsc::Sender<AgentMsg>);   // only when the route is still this mailbox: the late end of an
        // old task never takes the mailbox of a new one
}
pub enum AgentMsg {
    Update { generation: u32, agent_session: String, update: Value },          // params.update of session/update; agent_session is the child's id for a child
    Request { generation: u32, agent_session: String, request: AgentRequest }, // session/request_permission, elicitation/create
    Withdrawn { generation: u32, request_id: Value },                          // the agent no longer wants the answer
    CallDone { generation: u32, call: CallId, result: Result<Value, AcpError> },
    Stopping { generation: u32, reason: StopReason },                          // BridgeExit | AgentStop, before the ladder (T23)
    Closed { generation: u32, reason: String },                                // the process is gone; nothing follows
}

// ---------- core/api.rs ----------
pub type Reply<T> = BoxFuture<'static, Result<T>>;   // the call is in line when the function returns; the future only waits for the answer

pub trait CoreApi: Send + Sync {             // implemented by the registry; what returns no Reply answers from memory at once
    fn list(&self, query: &ListQuery) -> Result<SessionsPage>;                 // the error is an unknown cursor (cursor_expired)
    fn rows_since(&self, rev: Rev, max: usize) -> Option<SessionsChanged>;     // None: more than max changed, or what went away since is forgotten
    fn row(&self, id: &SessionId) -> Option<SessionRow>;
    fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace>;
    fn in_session_folder(&self, path: &Path) -> bool;                          // what PathRules::check asks
    fn session(&self, id: &SessionId) -> Arc<dyn SessionApi>;                  // never fails; the calls on the handle do
    fn create(&self, new: CreateSession) -> Reply<NewSession>;                 // { id, send, duplicate }
    fn fork(&self, id: &SessionId, create_id: &str) -> Reply<NewSession>;
    fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()>;
    fn set_seen(&self, id: &SessionId, at: Option<Ms>) -> Result<SeenResult>;
    fn open_requests(&self, max: usize) -> Vec<Request>;                       // oldest first
    fn request(&self, id: &str) -> Option<Request>;
    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved>;   // to the session, or to the agents for a sign-in
}
pub trait SessionApi: Send + Sync {          // every call is one message to the session actor
    fn open(&self, have: Option<Rev>, limit: usize) -> Reply<(Opened, Guard)>; // S1; dropping the guard leaves
    fn detail(&self) -> Reply<SessionDetail>;                                  // the session without its content
    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>>;                // everything, for thread/read; None: nothing changed since `have`
    fn history(&self, before: &str, limit: usize) -> Reply<HistoryPage>;
    fn part(&self, item_id: &str, part: Part, path: Option<&str>, offset: u64, limit: u64) -> Reply<PartChunk>;
    fn send(&self, message: Outgoing) -> Reply<SendResult>;                    // { message, delivery, force, options, keep }
    fn stop(&self) -> Reply<StopResult>;                                       // { state, turn_id, stopped }
    fn queue(&self, change: QueueChange) -> Reply<QueueResult>;                // { queue, removed }: only the session knows whether this call took the item out
    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue>;
    fn rename(&self, title: &str) -> Reply<String>;
    fn release(&self) -> Reply<Lock>;
    fn delete(&self) -> Reply<()>;
}
#[async_trait]
pub trait AgentsApi: Send + Sync {           // implemented by the supervisor; the views never wait and never start a program
    fn views(&self) -> Vec<AgentView>;
    fn view(&self, id: &AgentId) -> Option<AgentView>;
    fn default_agent(&self) -> AgentId;
    fn legacy_agents(&self) -> Vec<AgentId>;                                   // what shipped apps see, first the one they mean when they name none
    fn profile(&self, id: &AgentId) -> Option<&'static AgentProfile>;
    async fn refresh(&self, id: Option<&AgentId>);                             // A18, and auth, quota, list
    async fn restart(&self, id: &AgentId) -> Result<AgentView>;                // A17
    async fn options(&self, id: &AgentId, cwd: &Path) -> Result<AgentOptionsResult>;   // { options, commands, start } (section 10, rule 7)
    fn last_options(&self, id: &AgentId) -> Option<AgentOptions>;              // { options, commands } from agent-options.json
    async fn sign_in(&self, id: &AgentId, method_id: &str) -> Result<Request>;
    async fn sign_out(&self, id: &AgentId) -> Result<AgentView>;
    fn set_default_mode(&self, id: &AgentId, mode: Option<String>) -> Result<AgentView>;
    fn trust_folder(&self, id: &AgentId, cwd: &Path) -> Result<TrustFolderResult>;   // agents.trustFolder: writes trust.json, by "client"
    fn client_connected(&self) -> Guard;                                       // each edge holds one per connected client (A7)
    // The rest is for the core.
    async fn conn(&self, id: &AgentId) -> Result<Arc<dyn AgentConn>>;          // A7: starts on first need, waits at most 90 s
    fn folder_ok(&self, id: &AgentId, cwd: &Path) -> Result<()>;               // 11.1; the error is folder_untrusted
    fn trust_by_sessions(&self, id: &AgentId, cwd: &Path) -> Result<()>;       // 11.1 step 2: writes trust.json, by "sessions"
    fn saw_options(&self, id: &AgentId, seen: AgentOptions);                   // sessions report what they offer
    fn in_use(&self, id: &AgentId) -> Guard;                                   // held by an attached session, for the idle rule A15
    async fn stop_if_unused(&self, id: &AgentId);                              // S13
    fn unresponsive(&self, id: &AgentId, generation: u32);                     // T16: the process is killed, its sessions get Closed
    fn sign_in_requests(&self) -> Vec<Request>;
    fn resolve_sign_in(&self, request_id: &str, answer: &Answer, by: ResolvingClient) -> Result<Resolved>;
}
```

What a caller may rely on:

1. **Order.** Calls for one session take effect in the order in which the functions were called. That is why they return a `Reply` and are no `async fn`: an `async fn` starts when it is first polled, and two calls of one socket could change places (protocol section 5, rule 2).
2. **Commit before answer.** When a call answers, its effect can be read and its `Change` is published. Whether a socket writes the answer or the change first does not matter (protocol section 5, rule 8).
3. **Errors** carry the words of protocol section 14. A call that fails did not do what it was asked.
4. **`session(id)` never fails.** Right after a start the list is not there yet, and a stored chat would be "not found". The calls on the handle wait for the first list of the session's agent and then answer `not_found` or `session_gone`. `open` does not wait: its caller opens again when the agent's `listedAt` appears.
5. **`open`** answers a state and a `Guard`. The caller gets every later event of the session; dropping the guard leaves. A first history read is awaited for at most 5 s; then the answer has `history.state: "loading"` and the read ends with a `Reset` of reason `loaded` (S2, S3).
6. **`create` and `fork`** run in a task of their own, so the session comes to be although its caller is gone. A repeat of the same `create_id` that arrives while the first call runs joins it and gets the same answer with `duplicate: true`. The v2 edge then calls `open` and builds the answer of `session.create` from both.
7. **`whole`** is for the shipped apps, which draw a chat from nothing else. It holds turns, items and beside them `ItemContent` (the text, the start of an output, the patches), because an `Item` has only the tail of an output and no patch. For a session that is not attached it first reads what is new from the agent, at most once a second (S10).
8. **The core takes checked content.** `Outgoing.message.content` is a list of `ShownBlock`: paths checked, uploads resolved, images with name, type, size and pixels. One function next to the uploads service makes it for both edges: `services::uploads::shown(content, uploads, rules, in_session) -> Result<Vec<ShownBlock>>`. The legacy edge turns its `input` into content blocks first. Paths stay as the client wrote them.
9. **Option changes** travel with the message: `Outgoing.options` is a list of `OptionChange { option: Id | First(category), value, only_if: Now(value) | Offered, required }`. With these four fields both edges say what section 10 and `legacy-contract.md` 9.2 ask for: "set the mode, and fail if the agent refuses", "set the model if the agent offers it", "leave plan mode only if it is on". `Outgoing.keep` is set only for the shipped apps' queue call (T0).
10. **The registry is the one place that hands a folder to an agent.** `Registry::folder_params` makes the params of `session/new`, `session/load`, `session/resume` and `session/fork`, and it asks `folder_ok` first (6.5, 11.1).
11. **`Projector`** (`legacy/project.rs`) turns changes into the notifications of the shipped apps and remembers what the apps were told, so that they hear each thing once. Only a request comes again: an app shows one approval and one question of a thread, so when one closes, the oldest that is left is sent again. `Change::Git` and `Change::GitStatus` give no notification there: the edge sends `bridge/git/updated`, because it can ask Git for `raw` (12.4). `thread_with_turns(whole, open)` leaves out a tool that waits for an approval. `decision_to_answer` never makes a broader grant than the button means.
12. **`Replay`** (`legacy/replay.rs`): `append(method, params)` gives the notification its `eventId`, keeps it and returns the frame; one task calls it and writes the frames, which keeps them in the order of their ids. `after(id)` answers every kept notification after `id` in one answer.

### 12.4 How a change reaches a socket

1. The owner of a fact commits and calls `Hub::publish` once (section 2, rules 2 and 3). The session actor paces text before it commits: chunks of one item and field are joined for up to 50 ms, and flushed earlier when any other event of the session is committed, so order is kept and both edges get the same paced deltas (7.4 rule 8).
2. A v2 socket task holds one `broadcast::Receiver`. For `Change::Session` it forwards only sessions it is subscribed to and only when `rev` is above the `rev` of its last answer or frame for that session. `session.open` first marks the session as subscribed on this socket and holds its events back, then reads the state at `rev = R`, writes the response, and releases the held events whose `rev` is above `R`. Nothing falls between the answer and the first event (protocol section 5, rule 5).
3. `Change::Rows` is joined per socket: one `sessions.changed` every 300 ms. Before a socket writes `agents.changed`, it writes its waiting `sessions.changed`: the rows of an agent's first list must reach the app before the `listedAt` that tells it to drop what the list did not confirm (A9).
4. If the receiver reports that it lagged, the socket task runs catch-up instead of guessing: `CoreApi::rows_since(last listRev sent)` for the list, the open requests again as `request.changed`, the agent list again, and for each subscribed session `SessionApi::open(Some(last rev sent))`. The socket remembers the ids of the requests that it wrote as open. Those that `open_requests` no longer holds it reads with `CoreApi::request(id)` and writes too, so a request that closed in the gap closes on the phone. A delta answer is written as one `session.event` whose events are the changed objects, with `prev` = the last `rev` sent and `rev` = the answer's. A snapshot answer is written as a `reset` event with the reason `lagged`, and the client opens the session again. (The three reasons: `rebuilt` from 7.10, `loaded` from S2 and S3, `lagged` from here.) The client sees ordinary frames.
5. A socket whose writer holds more than 4 MiB is closed with code 4008. So is a socket that fell further behind than the core remembers (the last 1,000 sessions that went away, the last 2,000 requests that ended): `rows_since` or `request` then answers nothing in step 4, and only a new `hello` gives the app a state that is right.
6. **When a turn ends.** A turn that has ended is committed again when it changes: a background command ends later, a history is merged. So for push and for the shipped apps' `turn/completed` a turn ends when a turn that this reader saw as not ended is not running any more, and at no other time.
7. **Git.** `Change::Git` names only a folder. One task of the Git service reads it, waits 300 ms for more changes of the same folder, asks Git once for the status, which names the top folder of the repository, and publishes it as `Change::GitStatus`. Git is asked about one folder at a time. A socket compares the folders of its sessions with that top folder.
8. **Shipped apps.** One task serves all legacy sockets. It reads the same receiver, gives each change to `Projector::notifications`, gives each result to `Replay::append` (which assigns the `eventId` and keeps the frame) and writes the frame to every legacy socket. A full legacy socket misses the frame and recovers through `bridge/events/replay`, as today. A history read or a re-read writes no frame at all, except the one `thread/status/changed` of a follow read that found a finished turn (`legacy-contract.md` 7.2 rule 4).
9. **Requests that come again** (`legacy-contract.md` 3.2). The task keeps the `requested` frame of every open request. It writes a kept frame again, each time with a new `eventId` from `Replay::append`:
   - to a socket that connected, for every open request, the oldest first: after each `bridge/events/replay` answer (`legacy/methods.rs`), or 2 s after the socket opened when no replay call has come (`server/ws_legacy.rs`). Never before the replay answer: the app would then clear the question again. These frames are written to that socket only;
   - to every socket, when a request of a thread closes and another of its kind is still open in that thread: the oldest of them (the `Projector` does this);
   - to every socket, right after a `turn/completed` of a thread that has an open question: that question.

   A `bridge/approval.requested` frame of a thread is written at the earliest one second after a `bridge/approvals/resolve` call for that thread was answered, and never before the response and the `resolved` frame of that call. The task also keeps the last `turn/completed` frame of every thread, and writes it once more when a thread without a running turn loses its last open request (`legacy-contract.md` 7.2 rule 10).
10. If the legacy task lags (`Lagged`), it does not guess: it gives the `Projector` every row, every agent and every open request again as changes, and with them the requests that it wrote as open and that are gone. The projector writes what differs from what the apps were told.

### 12.5 Where today's code goes

The 5.x bridge was one file, `main.rs`. It is split into 39 files under `src/`, `src/backend/`, `src/preview/`, `src/server/` and `src/services/` without a change of behaviour. This table says what happens to each afterwards.

| Split module | Fate |
|---|---|
| `config.rs` | Kept. Engine fields become the agent settings of 9.5; dead fields are removed. |
| `tests.rs` | Its tests move with their subjects: next to the kept module they test, or rewritten against the actor and the projections. |
| `json_util.rs`, `error.rs`, `pairing.rs`, `github_auth.rs`, `ui_surface.rs`, `preview/*`, `services/update.rs` | Kept as they are, moved under `services/` where the tree says so. |
| `paths.rs` | Kept helpers plus the new `PathRules`. |
| `process_ctl.rs` | Kept for the preview and update children; agent children use `acp/process.rs`. |
| `protocol.rs` | Split: legacy request and response structs go to `legacy/methods.rs`; the rest is replaced by `core/model/`. |
| `state.rs` | `AppState` becomes `{cfg, core, agents, hub, replay, services}`. `BridgeCapabilities` moves to `legacy/project.rs`. |
| `hub.rs` | Client bookkeeping moves to `server/ws_legacy.rs`; the event id and ring move to `legacy/replay.rs`. |
| `server/http.rs`, `server/ws.rs`, `server/dispatch.rs` | `http.rs` kept and extended; `ws.rs` becomes `ws_legacy.rs`; `dispatch.rs` becomes `legacy/methods.rs`. |
| `push.rs` | Kept. Its two triggers now come from `Change` (turn ended, request opened) instead of notification names. |
| `queue.rs` | Deleted. The queue is part of the session actor (5.5). Its three tests are rewritten against the actor. |
| `approvals.rs` | Deleted. Requests are core objects; the legacy shapes are built in `legacy/approvals.rs`. Its tests move there. |
| `thread_list_stream.rs` | Kept inside `legacy/methods.rs`, reading `CoreApi::list`. |
| `workspace.rs` | `services/fs.rs` (listing) and `CoreApi::workspaces`. |
| `attachments.rs` | `services/uploads.rs`. |
| `voice.rs` | Kept. The cache written by the app-server login interception is no longer filled; the read order is unchanged. |
| `engine.rs` | Deleted. Ids are `<agentId>:<id>` strings parsed by `SessionId::parse`, which rejects an unknown agent instead of sending it to the default one. |
| `backend/*` (`codex.rs`, `codex_login.rs`, `opencode.rs`, `cursor.rs`, `runtime.rs`) | Deleted (section 13). |

### 12.6 Fixes in kept services

| Area | Change |
|---|---|
| Start-up | Bind the listeners first, then start detection in the background. Signal handlers are installed before anything is spawned. |
| Git | Every call: `git --literal-pathspecs -C <top level>`, where the top level comes from `rev-parse --show-toplevel` and is checked again with `PathRules::check`. `GIT_TERMINAL_PROMPT=0`. Local calls 30 s; `push`, `pull`, `fetch`, `clone` and `commit` (its hooks can run linters and tests) 120 s. Results carry `timedOut`. |
| Git restore | `path` must match exactly one entry of `status`; folders are refused; a renamed file restores `originalPath` too; the result says `restored` or `deleted`. |
| Git status | Adds `ahead`, `behind` (0 without an upstream), `detached`, `upstream`, `hasRemote`, `topLevel`, `counts`, per-file `added` and `removed`, a 500-entry cap. Files are named from the top level, and the calls that take a `path` take these names. Legacy callers get the old fields plus these. `git.commit` commits what is staged, as today (`services/git.rs`, `commit`). |
| Update | `services/update.rs`, `BridgeUpdater::new`: `.env.secure` is looked for in `CLAWDEX_WORKSPACE_ROOT` first (where the wizard writes it), then in the package folder, and the updater is started with `CLAWDEX_NODE_BIN`. Today only the package folder is checked, so `is_safe_restart_supported` is false and the phone's Update button is missing on ordinary installs. |
| Git events | `git.changed` and `bridge/git/updated` after every changing call and after a turn that changed files (`Change::Git`, 12.4). The results of the changing calls name the folder (`cwd`). |
| Terminal | A variable that is set but empty now means the default list `pwd,ls,cat,git`; `*` means every command. On timeout the whole process group is killed. Output goes to the caller; only legacy sockets still get `bridge/terminal/completed`, and only the socket that asked. |
| WebSocket | `/rpc` accepts frames up to 32 MiB so a 20 MiB attachment fits after base64. `/v2/rpc` accepts 1 MiB. |
| Preview | Session id and token: 32 bytes from the operating system's random source. `[::1]` targets are accepted. |
| Push | Sending runs in its own task with a 10 s HTTP limit and a queue of 256 messages; `Retry-After` is capped at 60 s; text and kinds follow protocol section 16; the preview is the end of the reply. `push.register` removes every other registration with the same token, legacy ones included, so no event arrives twice after a phone moved to the native app. Every v2 push has the title "<folder> · <computer>" and a subtitle that says what happened: two pushes of one app are stacked on a lock screen, and of the covered one only the title stays readable. In front (`services/front.rs`): a socket counts as in front from `hello` until `client.setState {foreground: false}`, until it closes, or until a pong is more than 5 s late. The pushes held back for a socket in its last 25 s (at most 20) are remembered and sent when the socket then misses a pong or closes without saying it went to the background, if they still matter (the request is still open; the turn ended). A plan review is its own kind (`planReview`, event group `approval`, no quick actions); legacy registrations get it without a category, as "Plan ready" (`legacy-contract.md` 10). |
| `/local-image`, `fs.list`, file blocks | All go through `PathRules::check`. Behaviour with the default setting is unchanged. |
| `command/exec` and the other 22 unused forwarded methods | Gone with the allowlist. |
| Preview text cut | Every cut of text is on a character boundary (one helper, `json_util::cut_utf8`). |

### 12.7 Dependencies

| Crate | Change |
|---|---|
| `similar` | Added: line diff for edit items (pure Rust). |
| `sha2` | Added if not present: SHA-512 of the embedded adapter, SHA-256 for ids. |
| `ulid` | Added: ids. A 30-line local function is acceptable instead. |
| `getrandom` | Already in the lockfile; used directly for preview tokens. |
| `async-trait` | Added: the `AgentConn` and `AgentsApi` traits. |
| `toml` | Added: reads `[projects]` of Codex's config for the folder check (11.1). Read only. |
| `agent-client-protocol-schema` | Not used, not even in tests: transcripts are the conformance source. |
| `serde_json` | Feature `preserve_order` turned on (question fields keep the agent's order). |

No C code is added, so the six release targets build as today. `Cargo.lock` must be committed with the version bump (`cargo check --locked` in CI).

## 13. What is deleted

Everything that talks to an agent outside ACP goes in the change that turns ACP on (step J3 of section 15). Git history is the reference for removed code.

| Removed | Size | Replaced by |
|---|---|---|
| The session-file tailer and the MCP image enrichment that reads session files | 1,272 lines, 14 tests | `_session/read` polling (S10); images come from ACP content blocks |
| `backend/runtime.rs`, `backend/codex.rs`, `backend/codex_login.rs`: the `codex app-server` client, the ChatGPT token store, the login callback forwarder | 1,738 lines | `acp/*`, `agents/*`; the user's own Codex sign-in |
| `backend/opencode.rs`: the `opencode serve` HTTP and SSE client | 2,645 lines | `opencode acp` |
| `backend/cursor.rs` and the package `services/cursor-app-server` (with `@cursor/sdk`) | 151 lines and the package | the catalog row `cursor` (9.1): `cursor-agent acp`. The sidecar's own chats are not carried over (9.1). |
| `engine.rs`, `queue.rs`, `approvals.rs` | 1,459 lines | `core/registry.rs`, `core/session.rs`, `legacy/approvals.rs` |
| The forward allowlist: 23 app-server methods no shipped app calls, including `command/exec` | | `-32601` with a sentence (`legacy-contract.md` section 4.9) |
| Root `package.json`: the `cursor-app-server` bin entry, `@cursor/sdk`, the `prepack` build of the Cursor package, the `cursor-app-server` entry of `test`, the Cursor entries of `files`. `zod` stays: `services/mac-bridge` imports it. | | `files` gains `services/rust-bridge/vendor/acp`, `scripts/agents.js` and `scripts/trust.js`; `scripts/update-acp-adapters.js` is not shipped. `engines.node` is set to `>=18.17.0` (npm then warns at install; the check that stops a person is the wizard's and the bridge's, 9.2). `package-lock.json` is made again in the same commit, so that `npm ci` passes in CI and in the release workflow. |
| Environment variables: `BRIDGE_OPENCODE_HOST`, `BRIDGE_OPENCODE_PORT`, `BRIDGE_OPENCODE_SERVER_USERNAME`, `BRIDGE_OPENCODE_SERVER_PASSWORD`, `OPENCODE_SERVER_*`, `CURSOR_APP_SERVER_BIN`, `CODEX_CLI_TIMEOUT_MS` | | ignored with one log line when set (9.5). `CURSOR_API_KEY` and `CURSOR_MODEL` keep a meaning (9.5). |
| `experimentalRawEvents`, `codex/event/*`, `rawResponseItem/completed` and the other 80 pass-through Codex notifications | 79 % of today's notification bytes | the notifications of `legacy-contract.md` section 7 |
| `.github/workflows/ci.yml`: the `@clawdex/cursor-app-server` matrix entry | | a job that runs `cargo test` with the scripted agent, and the contract tests |
| `docs/codex-app-server-cli-gap-tracker.md` | | `docs/agents.md` |
| `AGENTS.md`: the paragraphs about root `ios/`, `apps/mobile/ios`, `apps/telegram-miniapp` | | corrected text |

Root `ios/` and `apps/telegram-miniapp` are **not in the repository** (`git ls-files ios apps/telegram-miniapp` is empty), so there is nothing to delete but the stale text about them in `AGENTS.md`.

Kept, with small edits:

| Kept | Edit |
|---|---|
| `services/mac-bridge` | Not touched by this change: the folder, the `bridge:ts` script, its entry in `test` and its CI matrix entry stay. Removing it is a suggested follow-up (18.2). The same holds for everything else this work does not replace. |
| `apps/macos` (menu app) | It starts the bridge binary itself (`BridgeController.swift`, `bridgeEnvironment`): no launcher, no `clawdex` command, and it always sends `BRIDGE_ENABLED_ENGINES` from its own toggles. It keeps working unchanged for Codex, OpenCode and Cursor when the bridge finds Node itself (9.2 step 1). Three small edits belong to this change, because without them its users cannot fix a missing Node or turn Claude on: a "Node path" field, passed as `CLAWDEX_NODE_BIN`; a Claude toggle next to the other three; the agent sentence of `/status` (`agents[].message`) under each toggle. Sentences for people who use only the menu app name the app, not `clawdex` (9.2). |
| `apps/mobile` (Expo) | None. It is the Android client and the source of the legacy contract tests. |
| `bin/clawdex.js` | New command groups `agents` and `trust` (9.3) and `dev-bridge` (16.7). `init`, `stop`, `upgrade` unchanged. `--engine` and `--engines` accept `claude`, and `cursor` as before. |
| `scripts/setup-wizard.sh`, `scripts/setup-secure-dev.sh` | Rules for a run over a 5.x `.env.secure`, which is what `clawdex upgrade` leads to (14.1): (1) lines the script does not write itself are kept as they are (today the file is rewritten from a template and only the token survives; `CLAWDEX_NODE_BIN` or `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD=false` added by hand were lost). (2) The engine menu lists the catalog. Its first selection is the file's `BRIDGE_ENABLED_ENGINES` line when there is one, else every built-in agent. (3) `BRIDGE_ENABLED_ENGINES` is written only when the selection is not every built-in agent, so new installs do not get the line (9.5). `--engine` and `--engines` set the selection as today, so `--engines codex` still limits the bridge to Codex. (4) The Cursor step checks for `cursor-agent` and prints `cursor-agent login` when the file has no `CURSOR_API_KEY`. It no longer looks for `cursor-app-server`, asks for no key, and drops the `CURSOR_APP_SERVER_BIN` line. Existing `CURSOR_API_KEY` and `CURSOR_MODEL` lines stay. (5) The OpenCode port questions go. (6) `CODEX_CLI_BIN` and `OPENCODE_CLI_BIN` are written only when they hold a path. (7) The wizard ends with `clawdex agents list`. (8) Before it writes anything, the wizard reads `node --version` and prints the sentence of 9.2 step 4 when that Node cannot run the Codex adapter (below 18.17, or 19.0 to 20.2); it goes on, because OpenCode and Cursor need no Node. `clawdex upgrade` of 6.0 and later prints the same sentence; an upgrade from 5.x is run by the old CLI, so there the wizard's check is the one that counts. |
| `scripts/start-bridge-secure.js` | Sets `CLAWDEX_NODE_BIN` to its own `process.execPath`. Sets `CLAWDEX_ENV_FILE_KEYS` to the names it read from `.env.secure`, and at start first removes from its inherited environment every name the inherited `CLAWDEX_ENV_FILE_KEYS` lists. Reason: a restart or update from the phone starts the new launcher with the old bridge's environment, so a line removed from the file would otherwise stay in force. Variables a person exported in a shell are not touched. |
| `scripts/bridge-self-update.js` | Reads `.env.secure` from `CLAWDEX_WORKSPACE_ROOT` first, runs under `CLAWDEX_NODE_BIN`, loses the block that finds and kills `opencode serve`. |
| `scripts/stop-services.sh`, `scripts/teardown.sh` | Lose the blocks that find and kill `opencode serve`. The wait changes from INT, 1 s, TERM, 1 s, KILL to: INT, then up to 9 s for the process to go, then TERM, 1 s, KILL. The bridge needs up to 8 s for its ladder (6.7), and a second signal makes it kill the agent groups at once. Each agent runs in its own process group, so nothing signals it when the bridge is killed: it then ends because its stdin closes (seen: OpenCode after 2 s, the Codex adapter and its `codex app-server` child after 4 s), and what is left is reaped at the next bridge start (`children.json`). The stop script finds the bridge by its program name (`codex-rust-bridge`), its working folder and `BRIDGE_PORT` in its environment, so the bridge keeps these three. |
| `scripts/sync-versions.js` | Also checks that `Cargo.lock` holds the crate version. |

## 14. Migration of existing installs

### 14.1 What an update does

There are two ways in. The first is the common one.

| Way | Who has it | What runs |
|---|---|---|
| `clawdex upgrade [--restart]` on the computer | everyone | The **old** CLI: `stop-services.sh`, `npm install -g clawdex-mobile@<version>`, then `clawdex init` (with `--restart`), else the sentence "Run 'clawdex init'". So the **new** wizard runs over the 5.x `.env.secure` (rules in section 13) and starts the new bridge. From a version before 5.2 that file lies in the package folder, which npm replaces: the wizard makes a new token and the phone is paired again. |
| "Update service" in a shipped app (`bridge/update/start`) | Only installs whose `.env.secure` lies in the package folder: 5.x offers the button only then (`services/update.rs`, `BridgeUpdater::new`), and the wizard writes the file into the folder where `clawdex init` was run. From 6.0 on the button works on every install (12.6). | The **old** updater script: installs the package, stops the old bridge after 10 s, starts the new launcher with the old `.env.secure`, waits 45 s for `/health`. |

| Step | What happens | Why it is safe |
|---|---|---|
| 1 | The new launcher or wizard starts the new bridge with the old `.env.secure`. | The new bridge binds before it looks at any agent, so `/health` answers within a second on every machine. The old bridge's children die with it; anything left over is not ours to reap (the old bridge wrote no pid ledger). The new `opencode acp` does not need the old `opencode serve` port. |
| 2 | The new bridge reads the old variables (9.5), creates `~/.clawdex/bridge-<port>/`, copies the push registry (8.4), writes the embedded Codex adapter to `~/.clawdex/agents/`, detects agents in the background. | Nothing existing is rewritten or moved. |
| 3 | The shipped app reconnects to `/rpc`. Its event cursor is below the new event ids, so nothing is dropped (`legacy-contract.md` section 3). | |
| 4 | The chat list fills from the agents' own lists. Codex and OpenCode chats keep their ids, so pins, drafts and cached chats in the app still match. | Ids are `<engine>:<agent session id>` before and after (tested for Codex: the ACP session id is the thread id). |

What a person may have to do, each one announced in words by the bridge and by `clawdex agents list`:

| Situation | Sentence | Action |
|---|---|---|
| Codex older than 0.166.0 | "Codex 0.150.0 is too old. Version 0.166.0 or newer is needed." | `npm i -g @openai/codex@latest` |
| OpenCode 1.x | Works with fewer features (no steering, no questions, no delete). `clawdex agents list` says "OpenCode 1.19.6: update to 2.x for all features." | Update OpenCode. Note for the docs: OpenCode 2 converts the 1.x database one way. |
| Node is not on the PATH of a bridge started by a service manager or by the menu app | "Node.js was not found on this computer." (`agent_adapter_missing` for Codex) | Start through `clawdex`, or set `CLAWDEX_NODE_BIN`; in the menu app, set the Node path |
| Node older than 18.17, or 19.0 to 20.2 | "Node.js 18.12.0 is too old for Codex. Version 18.17 or newer is needed." | Update Node. New for Codex users: 5.x needed no Node for Codex when the bridge was started without the launcher. |
| Cursor was an engine | Cursor needs the `cursor-agent` program now: "Cursor is not installed on this computer." with the install command, then "Sign in on the computer: `cursor-agent login`" unless the env file holds `CURSOR_API_KEY`. Chats made through the old Cursor integration are not listed. A folder must have been opened once with `cursor-agent` on the computer: Cursor checks the trust of a folder itself (11.1). | Install `cursor-agent`; sign in; open the folder once |
| A folder has its own Codex settings and Codex has no trust decision for it | "This folder has its own Codex settings (.codex/config.toml) and is not marked as trusted. ..." (11.1) | `clawdex trust <folder>`, or open the folder once with `codex` |
| A folder has its own OpenCode settings and OpenCode was never used in that project on the computer | "This folder has its own OpenCode settings (opencode.json) and is not marked as trusted. ..." (11.1). A project in which OpenCode was used before passes by itself. | `clawdex trust --agent opencode <folder>` |
| `BRIDGE_TERMINAL_ALLOWED_COMMANDS=` (set, empty) | The phone's terminal now runs only `pwd`, `ls`, `cat`, `git`; before, an empty value allowed every command (12.6). | Set the value to `*` to allow everything again |
| No `BRIDGE_ENABLED_ENGINES` line | Every installed agent is on, custom agents too. 5.x enabled two (9.5). | Add the line to limit the bridge |
| Claude wanted | "Run `clawdex agents install claude` on the computer." | That command; then `clawdex init` and select Claude, or edit the `BRIDGE_ENABLED_ENGINES` line and start again from a terminal (`clawdex stop`, `clawdex init`); in the menu app, the Claude toggle |

### 14.2 Versions and release

| Topic | Rule |
|---|---|
| Version | 6.0.0 for the root package, `services/rust-bridge/package.json`, `Cargo.toml` and `Cargo.lock` (`npm run version:sync`, then `cargo check --locked`). `package-lock.json` is made again whenever a workspace or a dependency goes; `npm ci` must pass. The Expo app's version is not touched. |
| Pre-releases | `6.0.0-next.N`, published by the existing workflow, which already infers the `next` dist-tag from a pre-release version. A tester installs with `clawdex upgrade --version next`. |
| Promotion to `latest` | Only after: the operator drills (16.6) pass on Linux CI; the Mac list (16.9) was run once on a Mac; the shipped iOS and Android builds pass the smoke list of `docs/setup-and-operations.md` against the pre-release; one week of the owner's own use. The reason for the gate: `clawdex upgrade` and the Update button install `latest` without asking. |
| Rollback | `npm i -g clawdex-mobile@5.2.3` (or `clawdex upgrade --version 5.2.3`), then restart. 5.x ignores `~/.clawdex/bridge-<port>/` and `~/.clawdex/agents/`; the push registry in the workdir was copied, not moved. A 5.2.3 bridge stops at start when its settings name `claude` as the active or only engine: name `codex` or `opencode` there first. |
| Protocol promise, written into the docs | `/rpc` is frozen from 6.0 on: nothing that `legacy-contract.md` lists is removed. `/v2/rpc` grows inside a protocol number; a retired number is served for 12 more months. |
| Telemetry for a later decision | `/status` gains `agents: [{id, name, state, message}]` and `clients: {legacy, v2}`. The bridge logs one line a day with the peak of each. Retiring `/rpc` one day is then decided on numbers. Nothing leaves the machine. |
| Merge rule | Merging to `main` publishes when the version changed. All of this work stays on a branch until the pre-release gate; the version bump is its own last commit. |

### 14.3 Documents to change

| File | Change |
|---|---|
| `docs/bridge-protocol.md`, `docs/legacy-contract.md` | New: the two contract documents. `contracts/` holds their example frames. |
| `docs/agents.md` | New: catalog, versions, what each agent can do, sign-in, `agents.json`, folder trust and `clawdex trust`, known differences. Replaces the gap tracker. |
| `docs/macos-desktop-app.md` | The Node path field, the Claude toggle, what the app shows when an agent is not ready. |
| `docs/realtime-streaming-limitations.md` | Rewritten: no file tailing; state-based sync; a chat that runs in a terminal shows finished items every 2 s; the lock and the 60 s wait; Release. |
| `docs/setup-and-operations.md` | Agents and `clawdex agents`; the state folder; the smoke list gains: approval, question, stop, terminal hand-over, bridge restart during a turn. |
| `docs/troubleshooting.md` | One entry per row of section 17. |
| `docs/push-notifications.md` | Kinds, `detail`, what leaves the network. |
| `docs/voice-transcription.md` | The ChatGPT token cache is no longer filled by the bridge; the read order is unchanged. |
| `docs/open-source-license-requirements.md` | The vendored Apache-2.0 adapter and its `LICENSE`. |
| `docs/privacy-policy.md`, `site/privacy/index.html` | Push text passes through the push service (missing today). |
| `README.md`, `AGENTS.md`, `services/rust-bridge/.env.example`, `CHANGELOG.md` | Repo map, env names, removed knobs, what shipped apps lose (`legacy-contract.md` section 11). |

## 15. Order of work

Four tracks build Rust in parallel after one short serial step. A fifth engineer can work beside them on files that need no Rust build (scripts, the Jest contract test, the menu app, documents).

A track owns files; nobody edits a file of another track without asking its owner. The seams of 12.3 and the fixture files are the contract between tracks: they are written at step 0 and changed only by agreement of the tracks on both sides. A track is one chain of steps for one engineer; a step is a piece that can be reviewed and merged alone.

### 15.1 Step 0: what the tracks start from

One person does step 0 before the tracks start. `main.rs` is split into modules without a change of behaviour, and the reader of Codex's session files is removed. The crate is a library (`codex_rust_bridge`) with a thin binary, so that files under `tests/` can use its modules. `contracts/` holds the example frames of both protocol documents and the recordings of 16.2, with paths rewritten to `/work/project`, home folders to `/home/dev` and model ids to `model-a`, `model-b`. `core/model/` holds the data of section 4, and `tests/v2_model.rs` reads every file of `contracts/v2/` into it and writes it back to equal JSON. The seams of 12.3 are code, and `testing::FakeCore`, `testing::FakeConn` and `testing::FakeAgents` stand in for the core, for an agent's connection and for the supervisor. The Codex adapter is vendored with its lock file and a CI check (9.1).

The old engines keep compiling and running on the branch until step J3. Nothing is released from the branch before step J4.

### 15.2 Tracks

| Track | Owns | Steps, in order | Builds against |
|---|---|---|---|
| **A. Agent side** | `acp/*`, `agents/*`, `tests/scripted_agent/` | A1 to A5 | the scripted agent, fake programs on a temporary PATH |
| **B. Core** | `core/registry.rs`, `core/session.rs`, `core/timeline.rs`, `core/ledger.rs`, `core/hub.rs`, `state_dir.rs`, `clock.rs`, `id.rs`, `tests/actor.rs` | B1 to B5 | `FakeConn`, `FakeAgents`; the normaliser steps named in 15.3 |
| **C. Normaliser, then the legacy projection** | `core/normalize.rs` (a folder of files if it grows), `tests/transcripts.rs`, `contracts/acp/`, `legacy/project.rs`, `legacy/approvals.rs` | C1 to C5 | recorded transcripts; the fixture files |
| **D. Server and both edges** | `lib.rs`, `main.rs`, `config.rs`, `paths.rs`, `server/*`, `v2/*`, `services/*`, `legacy/methods.rs`, `legacy/replay.rs`, `tests/v2_contract.rs`, `tests/legacy_contract.rs`, `tests/drills.rs` | D1 to D6 | `FakeCore` |
| **E. Scripts and apps (no Rust build)** | `bin/clawdex.js`, `scripts/*`, `vendor/acp/claude/`, `apps/macos/*`, one new Jest file under `apps/mobile/src/api/__tests__/`, `docs/*`, `.github/workflows/*` | E1 to E5 | a stub `/status`, temporary folders, `contracts/legacy/` |

`core/model/`, the seam files of 12.3, `contracts/v2/` and `contracts/legacy/` belong to step 0. After it a shape changes only by rule 4 of 15.5, and a seam only by agreement of the tracks on both sides.

### 15.3 Steps

Steps of different tracks run at the same time. Inside a track they run in the order given. "Needs" names what must be merged before a step starts, beyond step 0 and the step before it in its own track.

| Step | Work | Files | Needs | Done when |
|---|---|---|---|---|
| A1 | The connection and the child process: ordered calls (`call_ordered`, answered in the mailbox as `CallDone`), the awaited handler, routing by session with `child_separator`, generations; environment filter, process group or job object, shutdown ladder, `children.json`. | `acp/client.rs`, `acp/conn.rs`, `acp/lines.rs`, `acp/handshake.rs`, `acp/process.rs` | | The scripted agent's `hostile` script does no harm: it holds the 18 oddities that a client of ACP must live with (6.2). An update written before a call's answer reaches the mailbox before its `CallDone`. A full mailbox makes the reader wait and loses nothing. The environment filter passes the table of 6.7. A child that ignores a closed stdin is gone within 8 s; a recorded orphan is reaped at start. |
| A2 | The scripted agent and its scripts (16.3). | `tests/scripted_agent/` | | Every script named in 16.3 exists and plays to its end against the connection of a real process (`acp/client.rs`). |
| A3 | Profiles, catalog, detection, the embedded adapter. | `acp/profile.rs`, `acp/sentence.rs`, `agents/catalog.rs`, `agents/custom.rs`, `agents/detect.rs`, `agents/host.rs`, `agents/install.rs` | | Each column of 6.8 is data with a test; `classify` passes the table of 7.13. Sample env files from 5.x (unset, `codex,opencode`, `opencode,codex`, `cursor,codex`, `cursor`, a list with no valid name) give the catalog of 9.5. Fake `codex`, `opencode`, `claude`, `cursor-agent` and `node` scripts reach `notInstalled`, `unsupportedVersion`, `adapterMissing` (also "Node.js 18.12.0 is too old for Codex") and ready. The PATH capture reads only what is between its markers when a shell start file prints a greeting. A bare name in `CODEX_CLI_BIN` is searched on the host PATH. |
| A4 | The supervisor: the machine of 5.1, sign-in, the login step, quota, list polling, the options cache and `start` (section 10 rule 7). | `agents/supervisor.rs` | A1, A2, A3 | Every row A1 to A19 has a test named after its number. Crash loop: three failing starts, then `crashed` with `retryAfterMs`, then a start after the cool-down. The login step succeeds, fails into `signedOut` with the command, and is skipped with `CURSOR_API_KEY`. `options()` answers each `start.source` of section 10. With no agent installed the views show four `notInstalled` rows with commands. The rows of an agent's first list are published before the agent list that carries its `listedAt` (`scenario.bridge-starting`). A quota entry whose `resetsAt` has passed is not in the views. |
| A5 | The folder check. | `agents/trust.rs` | A3 | The rows of the table in 11.1 as tests with temporary folders, a `trust.json` and a fake Codex config: settings in the folder, in a parent below the project root, above it; `trusted`, `untrusted` and no record; a config file that cannot be read; a linked worktree whose main checkout has the decision; a folder reached through a link; the home folder (never refused for what lies in `~/.codex`); a Codex record whose key ends with a slash or leads through a link (no record); settings that appear after the first open. OpenCode: the walk to the top of the file system, and the three outcomes of the last table of 11.1. An agent whose check fails for the bridge's workdir is started in the state folder. |
| B1 | State folder, ledger, timeline, hub. | `state_dir.rs`, `core/ledger.rs`, `core/timeline.rs`, `core/hub.rs` | | A broken `.json` file is set aside and replaced; a torn last line of a `.jsonl` file is skipped. The ledger keeps `start`, `anchor`, `agentTurn`, `steer`, `answer`, `end`, and closes unfinished turns at open. `rev` grows by one per commit; `seq` never changes; `snapshot`, `changed_since`, `page_before` and `part` keep every frame under 262,144 bytes with a 5 MiB item and a 10,000-item session. |
| B2 | The registry: index, list rows (7.14), create and fork, marks, the request index. | `core/registry.rs` | | Rows from scripted `session/list` pages equal the row fixtures, with the hide rules of 6.8. `createId` repeats answer the first session before and after a simulated restart; a repeat during the first call sends one `session/new`. A fork of a session whose `session/resume` is refused with the profile's lock error answers a new session. One writer owns the request index. A deleted or corrupt state folder still gives a working registry. |
| B3 | The session actor: turns and requests (5.3, 5.4). | `core/session.rs` | C1, C2 | Every row T0 to T25 (T0b too) and R1 to R15 has a test named after its number. Two faults of the 5.x queue each have a regression test: two prompts open at once, and a turn that ends before its start was acknowledged and then blocks the queue. The notices of T3, T13, T14 and T16 have the code, title and text of the table in 7.12. |
| B4 | The queue (5.5) and the properties. | `core/session.rs`, `tests/actor.rs` | | Every row Q1 to Q10 has a test. The properties of 16.4 hold under random event orders. A third fault of the 5.x queue has a regression test: an item dispatched twice. Stop, then the agent's `end_turn`: the turn is `completed` and the queue is held. The agent dies with two queued messages; after `queue.update` with `resume` the head is prompted after a new attach. `messageId` repeats are answered `duplicate` with the message's state now (`started` for one that was queued and has run, `removed` for one taken out of the queue), before and after a simulated restart for messages that started a turn or were steered. A send, an answer and a queue change raise `seenAt`; Stop does not. |
| B5 | The binding (5.2): attach, history, follow reads, release, delete, idle. | `core/session.rs` | C3 | Every row S1 to S17 has a test, each also with an agent that has no `resume` and no `close`. A history read that races live chunks gives the timeline of the same events in order. An `open` whose history read takes longer than 5 s answers `loading` and is followed by a `reset` with reason `loaded` (`scenario.history-loading`); an `open` answers the session's open requests whatever the page holds. Settings that appear in the folder after the first turn: after the idle close a send answers `folder_untrusted`, and nothing is sent to the agent. |
| C1 | Live updates: text, thoughts, tools, output, `Applied::NeedsTurn` (7.1 to 7.4, 7.11). | `core/normalize.rs`, `tests/transcripts.rs` | | Each row of those tables has a named test. `codex-first`, `codex-tools`, `opencode2-tools`, `codex-background` run with no unknown frame and equal their goldens. |
| C2 | Edits, permission requests, questions, plans, `answer_to_acp` (7.5 to 7.8). | `core/normalize.rs` | | Each row has a named test. The recorded forms of `codex-questions`, `opencode2-question` and `codex-q-other` give the Request fixtures of the protocol. The approval and patch transcripts equal their goldens. |
| C3 | Replays: `Normalizer::replay`, `merge_replay`, ledger matching, turn markers (7.10). | `core/normalize.rs` | | `codex-persist-2` and `opencode2-persist-2` replayed give the item ids of their live runs. `codex-core1` replayed gives the turns its markers name. A user message alone, then its first agent item: one turn, same id. A full re-read that lacks a bridge-made item does not reset. |
| C4 | Sub-agents, goal, usage, notices, retry (7.9, 7.12). | `core/normalize.rs` | | Every transcript in `contracts/acp/` runs with no unknown frame and equals its golden. A person has read each golden against section 7. In the golden of `codex-subagent-approval-full` the frames of the child session leave the session's options and usage unchanged (7.9). `codex-no-network` gives one `retrying` notice whose `attempt` ends at 6, and `opencode2-retry` one with `retryAt`. Every notice has the code, title and text of the table in 7.12. |
| C5 | The legacy projection. | `legacy/project.rs`, `legacy/approvals.rs` | | Every single-frame fixture of `contracts/legacy/` that shows a thread, a turn, an item, an approval or a question is produced from the matching core object. No decision maps to a broader grant (table test over every option kind). The 7 approval tests of today pass with the same assertions about the wire. |
| D1 | Start-up, settings, paths, HTTP. | `lib.rs`, `main.rs`, `config.rs`, `paths.rs`, `server/http.rs`, `services/uploads.rs`, `services/files.rs` | | `config` reads the env files of step A3 the same way. `PathRules::check` passes its table. `/health` answers before detection ends and carries no version. `POST /v2/uploads` and `GET /v2/files` match their fixtures, with range, 304, 403 and 413. `/v2/*` answers 403 without a token and 401 with a wrong one; `GET /v2/files` without `path` answers 400 with a good token; `/rpc` behaves as before. |
| D2 | The v2 socket and sync. | `server/ws_v2.rs`, `v2/sync.rs` | | The `hello` and `session.open` fixtures are produced from `FakeCore` in each of their forms. Cutting the socket at a random frame of a scenario and resuming ends in the state of the uncut run. A lagged receiver ends in the same state, and a request that closed in the gap is closed on the socket. A first list of 300 rows, then the agent list with `listedAt`: the rows are written first. Close codes 4001, 4008, 1003, 1009 each have a test. A frame that is not JSON is answered with `invalid_request` and the id `null`. A socket whose pong is more than 5 s late no longer counts as in front. |
| D3 | The v2 methods. | `v2/methods.rs`, `tests/v2_contract.rs` | | Every single-frame fixture is produced (equal after JSON normalisation) from the matching core object. Every scenario fixture replays: client frames in; the bridge's notifications out in order, each answer compared by its id (protocol section 18 says which `sessions.changed` frames a scenario leaves out). Every error word of protocol section 14 is produced by a test. |
| D4 | The fixes of 12.6. | `services/git.rs`, `services/terminal.rs`, `services/fs.rs`, `services/push.rs`, `services/update.rs`, `services/preview/*` | | One test per row of 12.6. `fs.search` answers within 200 ms on a 20,000-file tree. The push payload fixtures are produced from a `Change`, with title and subtitle; a plan review gives the kind `planReview` without quick actions. A slow push server does not delay events. A second registration with the same token removes the first, a legacy one included. A push held back for a socket in front is sent when that socket misses a pong or closes without saying goodbye, and not when the request was answered meanwhile. |
| D5 | The legacy socket, the ring, and the legacy methods that sit on services. | `server/ws_legacy.rs`, `legacy/replay.rs`, `legacy/methods.rs` | | The envelope and first-frame fixtures are produced. A 20 MiB attachment passes. Event ids grow and the ring answers `bridge/events/replay` as the fixtures say. Of the 84 kept tests of 5.x whose behaviour must not change, the 74 that do not touch queue or approvals pass as they are. |
| D6 | The legacy thread and turn methods and the legacy task (12.4 steps 8 to 10). | `legacy/methods.rs`, `tests/legacy_contract.rs` | C5 | The golden tests of `legacy-contract.md` section 12 pass. The invariants of its section 6.4 hold for every scenario. A `thread/read` of a scripted 3,000-item history writes no frame and leaves the ring unchanged. A socket that connects gets the `requested` frame of every open request with a new event id, the oldest first: after its replay answer, or 2 s after it opened when it asked for no replay, never before the replay answer. When a request closes, the oldest open one of its kind in the thread is written again. A `bridge/approval.requested` frame leaves at the earliest one second after a `resolve` call of its thread was answered. An open question is written again right after every `turn/completed` of its thread (`legacy.scenario.question`). After a forced `Lagged` every open request has its `requested` frame. The 3 queue tests and the 22 tests whose assertions change with the wire pass in their new form. |
| E1 | The CLI groups and the Claude lock. | `scripts/agents.js`, `scripts/trust.js`, `bin/clawdex.js`, `scripts/update-acp-adapters.js`, `vendor/acp/claude/` | | `clawdex agents list`, `install claude` (dry run against a local tarball, with `npm ci`), `doctor` and `clawdex trust` (also with `--agent opencode` and `--list`) print the documented lines against a temporary state folder and a stub `/status`. |
| E2 | Wizard, launcher, updater, stop script (section 13). | `scripts/setup-wizard.sh`, `scripts/setup-secure-dev.sh`, `scripts/start-bridge-secure.js`, `scripts/bridge-self-update.js`, `scripts/stop-services.sh`, `scripts/teardown.sh`, `package.json` | | A shell test in a temporary folder: the eight wizard rules over five 5.x env files; a hand-added line survives; a fake `node` that reports 18.12.0 makes the wizard print the sentence of 9.2; `--engines codex,opencode,cursor` is accepted; a key removed from the file is gone after a restart through the updater; the stop script waits for a slow process and stops waiting when it is gone. |
| E3 | The Jest contract test. | `apps/mobile/src/api/__tests__/legacyContract.test.ts` | | It feeds `contracts/legacy/*.json` through the app's own `ws.ts` and `chatMapping.ts` and gets the expected chat state. The app's other tests pass unchanged. |
| E4 | The menu app edits (section 13). | `apps/macos/*` | | `swift build --package-path apps/macos` passes on a hosted macOS runner. The rest is on the Mac list (16.9). |
| E5 | Documents (14.3), CI jobs, `.env.example`. | `docs/*`, `README.md`, `AGENTS.md`, `CHANGELOG.md`, `.github/workflows/*`, `services/rust-bridge/.env.example` | J3 | Every row of 14.3 is done. CI runs `cargo test`, the contract tests and the drills. |

A sensible start with four Rust engineers: A1, B1, C1 and D1 together; then A2, B2, C2, D2; then A3, B3, C3, D3; and so on. Track E fills the fifth place whenever its engineer is free.

### 15.4 Joining

| Step | Work | Needs | Done when |
|---|---|---|---|
| J1 | Core on real connections: `Registry` and `Supervisor` with `acp/*`. | A5, B5, C4 | The scripted agent passes the actor scenarios through the real process path. Real `codex` (adapter 2.18.0) and OpenCode 2.6.7 with the mock model pass the list of 16.5. |
| J2 | Both edges on the real core. | J1, D6, C5 | The scenario fixtures replay through `/v2/rpc` and their legacy twins through `/rpc`, with the scripted agent underneath. The Expo app's Jest suite passes unchanged. `clawdex dev-bridge` (16.7) starts. |
| J3 | Switch `run()` to the new wiring and delete the old engines (section 13) **in the same change**. | J2, D4, E2 | No reference to `app-server`, `opencode serve`, `cursor-app-server` or `rollout` is left in `src`. `package-lock.json` is made again and `npm ci` passes. `cargo fmt --check`, `cargo check --locked`, `cargo test` and the root `npm run lint`, `typecheck`, `test` pass. |
| J4 | Version bump, pre-release on `next`. | J3, E1, E3, E4, E5 | The operator drills (16.6) pass. A fresh install on each of the six targets starts, lists agents and prints the pairing code (the release workflow builds them; start-up is checked on the three hosted runner systems). |
| J5 | Promotion to `latest` (14.2). | J4 | The gate of 14.2, with the Mac list (16.9). |

If track B runs late, the fallback is to ship step J2 for the legacy edge first: the legacy contract on the new core is what existing users need, and the v2 edge is only needed when the native app ships.

### 15.5 Rules for all tracks

1. A new behaviour starts as a row in a table of this document or of a contract, then a fixture or a test, then code.
2. An agent name in code outside the files of 12.2 fails review.
3. A new environment variable needs a row in `.env.example` and in `docs/setup-and-operations.md`.
4. A wire shape changes only together with its fixture, in one commit, and the commit message names the contract section.
5. Nobody restarts a bridge that somebody is using. Tests start their own on a free port with a temporary state folder (`BRIDGE_STATE_DIR`) and a temporary home.
6. No test waits by sleeping. Time is paused or scripted.
7. Nothing in the work depends on a Mac being at hand. Hosted runners decide what compiles and passes; the Mac only settles the list of 16.9.

## 16. Test plan

### 16.1 Layers

| Layer | What it proves | Needs | Runs |
|---|---|---|---|
| Pure functions | `normalize`, `timeline`, `legacy::project`, `legacy::approvals`, `PathRules::check`, `agents::trust` against tables and goldens | nothing | `cargo test`, every push |
| Transcripts | Recorded output of the real agents normalises without loss | `contracts/acp/*.jsonl` | `cargo test` |
| Actor | The state machines of section 5 under scripted and random event orders | `FakeConn`, `FakeAgents` | `cargo test` |
| Scripted agent | The whole bridge with a real child process: start, timeouts, crash, hang, garbage | `tests/scripted_agent` (Rust, no Node) | `cargo test` |
| Contracts | Both wire dialects equal their fixtures; the two apps decode the same files | `contracts/v2`, `contracts/legacy` | `cargo test`, Jest, Swift package tests |
| Real agents, mock model | The assumptions about Codex and OpenCode still hold with the versions we pin and with the newest ones | Node, the agents, the mock model server of the lab (copied to `tests/mock-model/`) | CI job on Linux: before each release and nightly |
| Operator drills | Start-up, shutdown, update, orphans, folder trust | a built binary | CI on Linux |
| Mac list | What only macOS can show (16.9) | a Mac, no agent login | by hand or by a session on that Mac, before `latest` |
| Shipped apps | The real Expo builds against a pre-release | devices | by hand before `latest` |

No test uses real credentials. Claude and Cursor are never prompted in a test: Claude's adapter and `cursor-agent acp` are started and asked `initialize` only.

CI runs the Rust tests on Linux, macOS and Windows. Helper programs in tests are shell scripts only on Unix.

### 16.2 Fixtures

| Folder | Content | Loaded by |
|---|---|---|
| `contracts/v2/` | The 208 single frames and 16 scenarios of `bridge-protocol.md`. | Rust (`v2_contract.rs`, model round trip), the Swift package |
| `contracts/legacy/` | The 74 example files of `legacy-contract.md` (70 single frames and 4 scenarios: a turn, an approval, a question that outlives its turn, two approvals at once), plus the 5.2.3 recordings that test L1 of `legacy-contract.md` section 12 asks for. | Rust (`legacy_contract.rs`), Jest |
| `contracts/acp/` | Agent-to-client lines of these lab transcripts, scrubbed: `codex-first`, `codex-tools`, `codex-caps-cursors`, `codex-approval-*`, `codex-patch-multi`, `codex-patch-ask`, `codex-planmode-*`, `codex-questions`, `codex-late-answer`, `codex-subagent-approval-full`, `codex-cancel`, `codex-steering`, `codex-background`, `codex-goal`, `codex-persist-1`, `codex-persist-2`, `codex-pages`, `codex-auth-device`, `codex-errors`, `codex-kill-child`, `codex-cli`, `codex-follow-b`, `opencode2-tools`, `opencode2-permission-*`, `opencode2-patch-multi`, `opencode2-patch-ask`, `opencode2-question`, `opencode2-subagent-meta`, `opencode2-background`, `opencode2-goal`, `opencode2-retry`, `opencode2-errors`, `opencode2-persist-1`, `opencode2-persist-2`, `opencode1-persist-2`, plus the two capability runs (`codex-chiefcaps`, `opencode2-chiefcaps`). | Rust (`transcripts.rs`) |
| `contracts/acp/`, further recordings | `codex-core1` (turn markers in a replay, cancel of work without a prompt), `codex-core5-codex` and `opencode2-core5-opencode2` (the list while the bridge itself works), `codex-core6` (a prompt written during work without a prompt), `codex-core7`, `opencode2-core2` (a steered message in a replay), `opencode2-core3`, `opencode2-core4` (cancel and close with a background sub-agent), `codex-decline-steer` (send after a rejecting answer), `codex-q-other` (the answer forms of a question), `codex-no-network` (a prompt while the model cannot be reached: six reconnect updates, no answer). | Rust (`transcripts.rs`) |

Each transcript has a golden file next to it: the timeline (turns and items as wire JSON) the normaliser must produce. Goldens are generated once, read by a person against the rules of section 7, and then only change with a rule.

### 16.3 The scripted agent

`tests/scripted_agent` is a small Rust binary that speaks ACP v1 on stdio from a JSON script, so tests need neither Node nor a network. It is also what `clawdex dev-bridge` runs (16.7).

```json
{"name":"approval",
 "initialize":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{},"resume":{},"close":{}}},"_meta":{"steering":{"supported":true}}},
 "steps":[
  {"expect":"session/new","reply":{"sessionId":"s1","configOptions":[]}},
  {"expect":"session/prompt","hold":true},
  {"send":{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t1","kind":"execute","status":"pending","title":"npm test"}}}},
  {"request":{"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"t1"},"options":[{"optionId":"ok","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}},"expectResult":{"outcome":{"outcome":"selected","optionId":"ok"}}},
  {"sleepMs":50},
  {"release":"session/prompt","reply":{"stopReason":"end_turn"}}
 ]}
```

Step kinds: `expect` (a request from the bridge, with a `reply`, an `error`, or `hold`), `release` (answer a held request), `send` (a notification), `request` (a request to the bridge and the result it must get), `sleepMs`, `garbage` (raw text on stdout), `stderr`, `exit` (with a code), `hang` (stop reading and writing), `ignore` (a method to leave unanswered for ever).

Scripts that must exist:

| Area | Scripts |
|---|---|
| Turns | text turn; slow stream; second prompt refused; cancel confirmed; cancel never confirmed; crash in a turn; a prompt that fails with the auth error while `session/new` works |
| Tools | command with output in each of the four delivery forms of 7.4; edit with two files and a rename; a `write` whose diff comes only with its permission request; 5 MiB of command output; a retry that streams the answer again |
| Requests | approval allow, reject and "ends the turn"; plan review; a question in the recorded Codex form and one in the recorded OpenCode form; a question declined, with an agent that goes on and one that ends the turn; late answer after the prompt ended; a permission request for an unknown tool; one with no options; one that names a child session; a request withdrawn by the agent |
| Work without a prompt | with turn markers; with an activity marker only; with neither (quiet rule); a prompt written while it runs; stop while it runs |
| Stop with no turn | an agent whose `session/close` stops background work; one where nothing stops it |
| Steering | `injected`; `promptRequired`; steer right after a rejecting answer |
| Sessions | replay with and without a cursor; replay with turn markers; a history read that races live chunks; `invalid_cursor`; lock error on resume in both recorded shapes; unknown session at attach and at a prompt while attached; a child session's updates under `<root>:subagent:<id>` |
| An agent with little | no `resume`, no `close`, no `agentInfo`, no `auth/status`: attach by `session/load`, release, idle, stop |
| Sign-in | sign-in required and device code; the login step succeeding and failing; quota error; provider error said twice |
| Process | crash loop; hang on `initialize`; hang on `session/close`; an `initialize` answer of protocol version 2; 100 garbage lines; a 40 MiB line |

### 16.4 Actor properties

Checked by `tests/actor.rs` with random interleavings of client calls, agent messages and timer ticks:

1. A turn gets exactly one start and one end; `rev` grows by one per commit; no `delta` precedes its item.
2. At most one prompt is open per agent session at any time, whatever the clients do.
3. The queue dispatches its head only (a) after a `completed` turn that was not `stopping`, (b) after a turn the person ended, when a queue item was accepted later than that, (c) when a hold is cleared by `resume` or by a send. While the queue is held nothing is dispatched. No item is dispatched twice. A turn that ends before its start was acknowledged does not block the queue.
4. Every request the agent sent gets exactly one answer; after Stop, process death or shutdown no request is `open`.
5. Whenever the binding is not `attached`, no tool item of the session is `pending` or `running`, and none is `background` unless the profile says `close_stops_work: false` and the process lives (settle rule).
6. `open(have)` followed by the events after it equals a fresh snapshot, for every cut point.
7. A repeat of `send` with the same `messageId` never produces a second prompt, a second steer or a second queue item, also when the message was taken out of the queue in between (the answer is then `removed`).
8. Replaying an agent's history into a loaded timeline changes nothing when nothing happened elsewhere.
9. The actor handles an agent's updates, requests and call answers of one session in the order the agent wrote them.
10. With an agent that never answers one call, every client call that needs no agent answer (`open` of a loaded session, `queue`, `history`) still answers.
11. An item's `seq` never changes, and a snapshot lists items in `seq` order.
12. A turn leaves `starting` within 100 s, by T2, T3 or T4.

### 16.5 Real agents with the mock model

A script, `scripts/e2e-agents.sh`, starts the mock model, writes agent configuration into an empty home, starts the bridge with that home, and drives it through `/v2/rpc` and `/rpc`. Cases: text; command (output and exit code); failing command; edit with a diff; approval allow and reject in Codex mode `read-only`; OpenCode permission with rules from a temporary config; question, answered and declined; plan mode and plan review; steer; queue of three; stop; stop with a background command and no turn; kill the agent in a turn; restart the bridge in a turn; read a session, close, read with a cursor; a second process holding a Codex session (lock, then release); signed-out Codex; device-code sign-in against the mock issuer; two sessions prompting at once; a folder whose `.codex/config.toml` names a command that writes a marker file (the session is refused and the marker is absent; after `agents.trustFolder` it opens); the same in a linked worktree, through a link, in the home folder, with a Codex record whose key ends with a slash, and with settings that are added after the first turn; the three outcomes of 11.1 for OpenCode with an `opencode.json` that names such a command.

Version matrix: the vendored adapter with Codex 0.166.0 (the minimum) and with the newest release; OpenCode 2.6.7, the newest 2.x and 1.19.6; Node 18.17, 20.3 and 22 for the adapter. The nightly run against the newest releases is the early warning for the risk that an agent updates under a pinned adapter.

The approval cases and the folder case are release blockers. A change in how a child is spawned once made an agent skip its prompts silently; the lab runs started the adapters as session leaders and approvals arrived (tested), and this job keeps that true.

### 16.6 Operator drills (`tests/drills.rs` and a checklist)

| Drill | Pass |
|---|---|
| No agent installed, empty state folder | `/health` 200 in under 1 s; `hello` answers with four `notInstalled` agents |
| Env file written by a 5.x wizard, unchanged | The bridge starts; the catalog matches 9.5 |
| `SIGTERM` 200 ms after start, while detection runs | Exit within 8 s; no child process left |
| `SIGINT` during a turn, and `GET /health` half a second later, when the launcher asks | `/health` does not answer 200; the bridge got one signal and its agents went down the ladder of 6.7 |
| `clawdex stop` during a turn with a running command | The stop script returns after the bridge is gone; no agent process and no command of the agent is left 5 s later |
| `kill -9` of the bridge during a turn, then start | The orphaned agent group is gone within 2 s of the new start; the turn is `failed` / `bridge_restarted`; the queue is empty |
| 5.2.3 installed in a temporary prefix with `.env.secure` in another folder, then `clawdex upgrade --restart` (the common layout) | The 6.0 wizard keeps the token and unknown lines; `/health` of 6.0 answers within 15 s; a legacy socket lists threads |
| The same with `cursor` in the engine lists and a `CURSOR_API_KEY` line | The wizard does not fail; Cursor is enabled; without `cursor-agent` it is `notInstalled` with the install command |
| Update from the published 5.2.3 package through its own updater (`.env.secure` in the package folder) | `/health` of 6.0 answers within 15 s; a legacy socket lists threads |
| A line removed from `.env.secure`, then a restart from the phone | The removed variable is not in the new bridge's environment |
| `SIGSTOP` the bridge for 60 s, then `SIGCONT` (a sleeping laptop) | Sockets reconnect; no turn is lost; no restart storm of agents |
| Agent binary replaced by one that exits at once | Three starts, then `crashed`; other agents unaffected; `/health` unaffected |
| State folder made read-only | The bridge runs; one log line per failed write; `duplicate` detection works within the instance |
| Port taken | Exit code 1 with one sentence; no child started |
| A repository with `.codex/config.toml` that names a command, no trust record | `thread/start` and `session.create` fail with the sentence of 11.1; the command did not run. After `clawdex trust` both work. Second step, in a clean folder: after the first turn the settings are added and the session is closed for idleness; the next send answers `folder_untrusted` and the marker file is absent. |
| The same repository with an `opencode.json` that names the command, for OpenCode | Refused in a fresh clone; `clawdex trust --agent opencode` opens it. A project that holds a session of OpenCode's own program passes without a question, and `clawdex trust --list` shows it as used before. |
| No network: a network namespace with only the loopback interface (outside addresses fail at once), and the same with a proxy that accepts and never answers (outside requests hang) | `initialize`, `session/new`, `session/list`, two prompts against the local mock model and `session/close` answer as fast as with a network, and no process is left behind. With the model address unreachable the turn stays open and carries one `retrying` notice. (Tested for the Codex adapter on Linux, 18.4. The adapter starts `git ls-remote` on a public repository right after `session/new`; no call waits for it.) |
| Node 18.12 as the only Node | Codex is `adapterMissing` with the sentence of 9.2; no session opens and fails later |

### 16.7 `clawdex dev-bridge`

One command for the iOS track and for CI on macOS runners: `clawdex dev-bridge [--port 0] [--script <name>]`.

It starts the bridge on `127.0.0.1` with a random token, a temporary state folder and a temporary workdir holding a small Git repository; the only agent is the scripted agent (through a generated `agents.json`), with the script set named by `--script` (default: all scripts, selected by the first word of the prompt, as the mock model does). It prints one JSON line, `{"url":"http://127.0.0.1:<port>","token":"...","pid":...}`, and exits when its stdin closes. No Node agent, no network, no credentials. The app's UI tests read the line and pair with it.

### 16.8 Budgets

Measured in a nightly job with the scripted agent; a regression of more than 20 % fails it. The last row is a limit of the protocol (its section 9.1): any excess fails, in the normal test run.

| Measure | Budget |
|---|---|
| `/health` while an agent replays 10,000 updates | under 50 ms |
| `hello` with 2,000 sessions in the index | under 100 ms, one frame, no agent call |
| `session.open` of a loaded 2,000-item session | under 30 ms |
| Legacy `thread/read` of the same session, second call at the same `rev` | under 5 ms (cached projection) |
| 500 turns with random stops and kills | memory and file descriptors flat |
| Bridge idle with no agent started | no timer faster than 20 s |
| A scripted turn that streams text and nothing else for 10 s, one subscribed socket | at most 20 `session.event` frames a second, each with one `delta` and at most 400 bytes beside its text; no `session` event and no `sessions.changed` frame between the frames that start and end the turn |

### 16.9 The Mac list

These are the checks that only macOS can settle. They are one list, to be run by hand or by a session on a Mac, with a temporary home, the scripted agent and the mock model. None of them needs an agent login; items 8 to 10 need the agent programs installed and nothing else. Every agent in the list is configured for the mock model in the temporary home, so no prompt can reach a real model even if the Mac's keychain holds a login. Nothing else in the work waits for this list (15.5 rule 7).

| # | Check | Pass |
|---|---|---|
| 1 | Process groups: start the bridge, start a turn with a command that sleeps, `kill -9` the bridge. | The agent ends within 5 s because its stdin closed; the next bridge start reaps what is left (`children.json`); `ps` shows no process of the agent's group. |
| 2 | The shutdown ladder with `SIGINT`, and with a second `SIGINT` one second later. | Exit within 8 s, and within 1 s after the second signal; no child left. |
| 3 | PATH under `launchd`: start the bridge from a `launchd` job with the default environment. Node and the agent programs come only from a version manager set up in the shell start file, which also prints a greeting. | Node and the programs are found (the marker lines of 6.7); a scripted prompt completes. |
| 4 | The menu app starts the bridge (section 13 edits). | The Node path field reaches the bridge as `CLAWDEX_NODE_BIN`; with a wrong path the app shows "Node.js was not found on this computer."; the Claude toggle enables Claude. |
| 5 | The drills of 16.6 that signal or kill processes, on macOS. | As on Linux. |
| 6 | `SIGSTOP` and `SIGCONT` replaced by closing the lid for a minute, with a phone connected. | Sockets reconnect; no turn is lost; no agent restarted. |
| 7 | The folder-trust drill of 16.6 on macOS, where `/tmp` and `/var` are links. | The project root is compared after resolving links; the check holds. |
| 8 | Hand a session from the Codex terminal to the phone and back: open a session in `codex`, follow it on the phone, send from the phone after the terminal closed it, open it in the terminal again. Against the mock model. | The phone shows finished items within 2 s; the lock is shown while the terminal holds the session; after Release the terminal can write. |
| 9 | `cursor-agent acp` signed out: start, `initialize`, the login step. | `signedOut` with `cursor-agent login`; no browser opens (`NO_OPEN_BROWSER=1`). |
| 10 | Keychain: the Codex adapter and OpenCode, started by the bridge under `launchd`. (assumption: an agent may ask the login keychain for its credentials; not recorded.) | No keychain dialog appears during items 3 and 8, and no start waits for one. |

## 17. Failure catalogue

Every row is a state or an error code of this design, with what each client shows and how it ends. Shipped apps print `RPC <code>: <message>`, so every legacy sentence is complete on its own. `docs/troubleshooting.md` gets one entry per row.

| # | Failure | State or code | Shipped app (legacy) | Native app (v2) | Ends when |
|---|---|---|---|---|---|
| 1 | Agent program not installed | agent `notInstalled`, `agent_not_installed` | The agent's chats are not listed; others are. `thread/start`: "Codex is not installed on this computer. Run `npm i -g @openai/codex` on the computer." | Agent card with the command | Installed. Detection runs again every 60 s while a client is connected, and on refresh |
| 2 | Agent program too old | `unsupportedVersion`, `agent_unsupported_version` | "Codex 0.150.0 is too old. Version 0.166.0 or newer is needed." | Card with found and needed | Agent updated |
| 3 | Adapter or Node missing, or Node too old | `adapterMissing`, `agent_adapter_missing` | "Node.js was not found on this computer.", "Node.js 18.12.0 is too old for Codex. Version 18.17 or newer is needed." or "Run `clawdex agents install claude` on the computer." | Card with the sentence and the command | Installed or updated |
| 4 | Agent speaks a newer protocol | `unsupportedVersion` | "Codex speaks a newer protocol than this bridge. Update the bridge." | Same sentence | Bridge updated |
| 5 | Agent signed out | `signedOut`, `agent_signed_out` | On send: "Codex is signed out on this computer. Run `codex login` on the computer." (Cursor: `cursor-agent login`.) Listed chats stay while the bridge runs | Sign-in sheet: device code from the phone, or the command | `auth/status_update` says signed in; for agents without it, the next `session/new` or `session/list` that works, or the login step on a re-check (9.6); no restart |
| 6 | Usage limit reached | turn `failed`, `quota_exceeded`, `retryAt` | "Turn failed" with the agent's sentence and the reset time | "Limited until ..." on the turn; queue held | The limit resets; the person sends again |
| 7 | Model provider error | turn `failed`, `provider_error` | "Turn failed" with one sentence (said once, not twice) | Failed turn with Retry when `retryable` | Send again |
| 8 | Agent process dies in a turn | turn `failed` / `agent_exited`; requests `expired`; agent `crashed` | `turn/completed` failed: "Codex stopped unexpectedly. Send again to restart it."; pending approval cards are cleared by `resolved` events | Failed turn, notice, queue held | The next send starts the process |
| 9 | Agent crashes at every start | `crashed`, `agent_crashed` with `retryAfterMs` | "Codex keeps stopping. Try again in a minute." plus the first line of its error output | Card with the line and Restart | The cause is fixed; `agents.restart` clears the budget |
| 10 | Agent does not answer | `agent_unresponsive` after 10 to 90 s; three in a row kill the process | The sentence, in at most 90 s instead of the app's 180 s timeout | The sentence with Restart | Process restarted on next need |
| 11 | Stop is ignored by the agent | turn `stopping`, then forced (T16): `session/close`, or a stop of the agent's process when it has no `close` or the close hangs | The turn ends as stopped within 20 s | Same, plus a notice "The agent did not confirm the stop." | Automatic. After a process stop the agent's other running turns fail as in row 8 |
| 11a | Work goes on although no turn runs, and the agent offers no way to stop it (OpenCode: a background command of a sub-agent) | `session.stop` answers `stopped: false`; the session's `can.stop` is false | Stop does nothing; the items stay `running` | Stop is not offered; the sheet offers "Restart OpenCode" (`agents.restart`) with the warning that it ends every running turn of that agent | The work ends by itself, or the agent is restarted |
| 12 | Session held by another program | `session_open_elsewhere`, `lock: elsewhere` | Chat is readable and refreshes about every 5 s. The message is kept in the queue, which is held, and the app shows: "This chat is open in another Codex client. Close it there, wait a minute, then send again." | Readable; the send fails with "Try again" and "Continue in a copy" | The other program lets go (about 60 s after it closes the chat), or a fork |
| 13 | Session was active in another client a moment ago (agents without a lock) | `session_active_elsewhere` | Not raised: legacy sends go through, as today | Confirmation, then `force: true` | Confirmed |
| 14 | The agent no longer has the session | `session_gone` | "The agent no longer has this chat. You can still read what is cached here." | Cached history readable, composer off | New chat |
| 15 | Bridge restarted in a turn | turn `failed` / `bridge_restarted`; new `instanceId`; queue empty | "The bridge restarted during this turn. Send again." | Same; queued messages shown as not sent | Send again |
| 16 | Phone lost its connection | none on the bridge | Reconnect, replay, then the 2 s re-read | Reconnect, `hello` and `session.open` with what it holds | Automatic |
| 17 | Wrong token | HTTP 401 | Connection error, as today | "Scan the QR code again." | Paired again |
| 18 | New app, old bridge | HTTP 404 on `/v2/rpc` | not applicable | "Update the bridge: run `clawdex update` on the computer." | Bridge updated |
| 19 | App and bridge share no protocol number | `protocol_unsupported` | not applicable | The sentence; `data.side` names which to update | Updated |
| 20 | The agent did not apply a requested mode | `option_rejected`; notice `mode_not_applied` when the mode asked for was full access | "Normal" or plan mode: "Codex did not accept mode "read-only". Nothing was sent." Full access: the turn runs in the agent's mode and a `Note:` says so | Creation fails with the sentence; a change that waited for the next turn ends that turn as failed before anything is sent | The person picks another mode |
| 21 | Garbage or a newer message kind from an agent | skipped and counted; 100 garbage lines in a row close the connection | Nothing, or row 8 | Nothing, or row 8 | Agent or bridge updated |
| 22 | State folder missing, read-only or corrupt | one log line per file | Slower first list; old turns lose their times | Same | None needed |
| 23 | Agent processes left by a killed bridge | `children.json` | Nothing | Nothing | Reaped at the next start |
| 24 | Client reads too slowly | close code 4008 (v2); dropped frames (legacy) | Recovers by replay and re-read | Reconnects and resumes by state | Automatic |
| 25 | Push service slow or down | none | No notification; everything else unaffected | Same | Automatic |
| 26 | The folder has its own agent settings and no trust decision (11.1) | `folder_untrusted` | "This folder has its own Codex settings (.codex/config.toml) and is not marked as trusted. On the computer run `clawdex trust <folder>`, or open the folder once with `codex`, then try again." For OpenCode the sentence names `clawdex trust --agent opencode <folder>` | A sheet that names the files, with Trust (`agents.trustFolder`) and Cancel | A decision is recorded |
| 26a | Cursor refuses a folder that was never trusted in its own program (11.1; assumption) | `agent_error` with Cursor's sentence | The same sentence as `-32000` | The sentence | The folder is opened once with `cursor-agent` on the computer |
| 27 | A chat of the 5.x Cursor integration is opened from the app's cache | `not_found` | "This chat is not on the computer any more." Old Cursor chats are not listed (9.1) | not applicable | New chat |
| 28 | The mode of a new session is not known before it exists (section 10 rule 7) | `start.source: "unknown"` | not applicable (shipped apps send their own policy, section 10) | "OpenCode chooses when the session starts", then the real mode with the first answer | The first session of that agent on this bridge |
| 29 | A chat's history cannot be read now (the agent does not start, Node is missing) | `history.state: "unavailable"` with `history.message` (S5) | `thread/read` answers what is in memory; with nothing in memory it fails with the sentence, and the app keeps its own copy | The cached copy stays on screen, marked as not current, with the sentence | The agent is usable again and the chat is opened again |
| 30 | A history read takes longer than 5 s | `history.state: "loading"`, then a `reset` with reason `loaded` (S2) | `thread/read` waits for the read to end, at most the call limit of 6.5 (60 s or 90 s), which is below the app's own 180 s | The cached copy stays; the app opens the session again on the `reset` | The read ends |
| 31 | An approval has no option a shipped app can send (no `allow_once`; not seen with Codex or OpenCode) | request open; no legacy approval frame, no legacy push | "Note: This request cannot be answered from this app. Press Stop to end the turn." | The card with the agent's own options | Answered in the native app, or the turn is stopped |
| 32 | The computer has no network, or the model cannot be reached | Agents start and sessions open as usual (tested for Codex). A turn stays `running` with one `notice` of code `retrying`; Codex tries again after 5, 10, 20, 40 and then every 60 s and did not give up within 175 s (tested). When the outside swallows packets instead of refusing them, Codex reports nothing (tested for 50 s) | "Note: Reconnecting... waiting for network" as a message in the chat, while the turn shows as working | The notice row in the running turn | The network is back and the agent's next try works, or the person presses Stop |

## 18. Risks, assumptions, what was checked

### 18.1 Risks, most serious first

| # | Risk | Why it remains | What limits it |
|---|---|---|---|
| 1 | A bad 6.0.0 reaches every shipped user at once: `clawdex upgrade` and the Update button install `latest` without asking. | The apps are already installed. | The `next` gate of 14.2; rollback is one command; nothing stored needs converting. |
| 2 | The pinned Codex adapter meets a newer Codex that the user's machine updated by itself. | Codex updates on its own schedule. | Nightly run against the newest releases (16.5); `CLAWDEX_CODEX_ACP` override; the profile is data, so a fix is small; errors carry the agent's own text. |
| 3 | One process per agent: one hang or forced restart fails every running turn of that agent. | It is the price of one process. | Timeouts on every control call; a forced close is tried before a kill; turns end as `failed` with a clear reason and a held queue. If this bites in practice, a process per session for Codex is a catalog flag, not a redesign. |
| 4 | Legacy fidelity. `MainScreen.tsx` is 10,427 lines and reads many shapes; goldens cover what was read, not what was missed. | No device run was possible here. | The legacy Jest test runs the app's own parser on our frames; the by-hand pass on real builds before `latest`; the list of deliberate differences in `legacy-contract.md` section 11. |
| 5 | After the phone sends, Codex's lock keeps the terminal out for up to about 3 minutes (120 s idle close plus Codex's own 60 s). | The lock belongs to Codex. | `session.release` frees it in about 2 s when no other session of the agent is attached; documented. |
| 6 | Following a terminal session shows finished items only, about 2 s late; a waiting approval in the terminal is invisible on the phone. | `_session/read` returns finished items; attaching is refused by the lock. | Stated in the docs. The shared-daemon shim (below) would remove it and is deliberately not shipped now. |
| 7 | Claude support rests on source reading. Turn shapes, mode ids, lock behaviour, exit codes are unverified. | Prompting it was not allowed in the lab. | Marked `experimental`; installed on request only; hidden from shipped apps; a by-hand checklist with a real sign-in before the label is removed. The approval check of 16.5 must be done by hand for Claude. |
| 7a | Cursor support rests on one signed-out recording: `initialize`, the auth error, the login step. Everything after a successful `session/new` is unverified: options and modes, tool and approval shapes, replay by `session/load`, cancel, whether the login step works without a browser. It replaces an integration that works today for people who use it. | No Cursor account in the lab. | Marked `experimental`; every unrecorded field falls back to `generic`, which follows the ACP v1 text; errors carry Cursor's own words; one by-hand pass with a real sign-in before `latest` (the Claude checklist, for Cursor). If that pass fails, a decision is needed: wait, or ship with Cursor shown as not ready. The sidecar is gone after step J3 either way. |
| 8 | macOS and Windows process handling (process groups, job objects, PATH discovery under a service manager) was not run with a real agent. Everything measured ran on Linux. | No such machines in the lab. | The Mac list (16.9), run once before `latest`; CI runs the Rust tests on all three systems (16.1). |
| 9 | Heuristics: the quiet rules that end work nobody prompted when the agent sends no marker (3 s with an activity marker, 5 s without), turn boundaries in an OpenCode replay, the ledger match by hash. A miss splits or merges turns, or loses the times of an old turn. Codex is not affected: it marks its turns (7.10). | OpenCode does not mark these things. | Cosmetic; one constant each; covered by transcript goldens. |
| 9a | The folder check reads Codex's own config file. If Codex changes where it records trust, every folder with settings asks once more. | The record belongs to Codex. | It fails safe: the answer is a question, never a silent run. `trust.json` holds the answer afterwards. |
| 9b | All sessions of one agent share one reader. A session actor that stops taking messages would hold up the others once its mailbox of 1,024 is full. | It is how pressure reaches the agent instead of the bridge's memory. | The actor never waits for an agent call (section 5 rule 2), so only a bug can stop it; property 10 of 16.4 tests it; the symptom is `agent_unresponsive`, and A16 restarts the process. |
| 9c | A `session` event carries the whole detail, options included. In the recordings an option list is 1.5 to 3.7 KB. An OpenCode install with many providers lists every model of each and can be far larger (assumption: up to about 100 KB). Such an agent costs a phone that much with every request, queue change and usage report of an open chat. | The protocol replaces whole objects, which keeps clients simple. | Streamed text writes no such event (protocol section 9.1, with a test in 16.8). If it bites, an event that leaves out `options` and `commands` when they did not change is a change of the v2 edge alone, made with the next protocol number; the core keeps publishing the whole detail. |
| 10 | `serde_json` with `preserve_order` changes the key order of every object the bridge writes. | The feature is crate-wide. | The 126 kept tests show any dependence; legacy clients parse by key. |
| 11 | Legacy "Normal" mode maps to Codex `read-only`, which is close to, not equal to, today's `untrusted`. People may see more or fewer prompts. | The modes are Codex's. | The app's default is "YOLO", which maps exactly; the difference is listed in the release notes. |
| 12 | Nothing supervises the bridge process itself. | Out of scope. | A clean next start (orphans, ledger). A service unit is a separate decision. |

### 18.2 Deliberately not shipped now

| Thing | Why not now | What would bring it in |
|---|---|---|
| Live two-way sharing of a Codex session with the terminal (a shim behind `CODEX_PATH` that joins Codex's background daemon; it worked in the lab) | It depends on a private, self-updating part of Codex marked experimental; it was not run on macOS, with a real sign-in, or through a daemon crash. A failure there would hit the main use of the product. | A macOS pass with a real sign-in. Then it becomes a catalog flag for Codex with the plain path as fallback; nothing above `agents/` changes. |
| A message store in the bridge | Section 3, B4. | Evidence that agents lose history people need. |
| Opening a folder that has its own agent settings with those settings switched off, as 5.x did | The Codex adapter takes "untrusted" only from Codex's own config file or from `CODEX_CONFIG` at process start (11.1). It would need a write to the person's Codex config, or one agent process per folder. | An adapter that takes the decision per session. Then `folder_untrusted` gets a second answer, "open without its settings". |
| Removing `services/mac-bridge` | It is the old TypeScript bridge and not on the path of this change. | A follow-up change of its own: the folder, the `bridge:ts` script, its entries in `test` and CI, and `zod` in the root package. |
| A check of what Cursor loads from a folder | Cursor checks a folder itself (11.1), which was read in its program and not run. | A recording with a folder that carries Cursor rules and an MCP entry. The check is profile data, so it is one row. |
| Schedules, PTY terminal, open pull request, Live Activity relay, MCP and skills lists | Section 3, B9. | Their own designs. |

### 18.3 Assumptions

Each is marked "(assumption)" where it is used.

| # | Assumption | Where | How to check |
|---|---|---|---|
| 1 | Claude: `_meta.terminal_output` gives exit codes; it has no session lock; its mode ids are those of the profile; `always` options are not session-scoped. | 6.4, 6.8 | The by-hand Claude checklist. Fix the profile row. |
| 2 | Windows: ending the job object stops an adapter and all its children, also those that the adapter started detached. Not run with a real agent. | 6.7 | Drill on a Windows runner. |
| 3 | The Codex bundle fails on Node 19.0 to 20.2 as it does on 18.12. Run: 18.12.0 (the first prompt fails, `AbortSignal.any is not a function`), 18.19.1 and 22 (work). The gap is from Node's release notes. | 9.1 | The Node matrix of 16.5. |
| 4 | Install hints are the agents' public install commands. | 9.2 | Read once before release; they are catalog data. |
| 5 | No agent sends an `image` block in assistant text today; the rule for it is unexercised. | 7.2 | Transcript when one does. |
| 6 | MCP tool calls are recognisable by `rawInput.server` and `rawInput.tool`. | 7.3 | A transcript with an MCP server configured. |
| 7 | 5 s of silence ends an agent-started turn on OpenCode. | 7.11 | Tune against `opencode2-goal` and real use. |
| 8 | Every Codex model that the app's Fast switch is used with offers `fast-mode`. Where one does not, the turn runs without it and a `Note:` says so. | `legacy-contract.md` 9 | The real-agent job. |
| 9 | `/review` and `/compact` are accepted as plain prompt text when the agent advertises them. Recorded for the advertisement, not for the effect of `/review`. | `legacy-contract.md` 4.4 | Real-agent job. |
| 10 | The real device-code page and code format match the mock issuer's. | 9.6 | One real sign-in. The whole message is always shown, so a wrong parse is harmless. |
| 11 | The host clock does not go backwards across a bridge restart by more than the time the bridge was down (legacy event ids are seeded from it). | `legacy-contract.md` 3 | If it does, shipped apps recover at their next reconnect, as they do today after any restart. |
| 12 | The Expo push service accepts the same request shape from a native app's token. | protocol 16 | The iOS track's first push. |
| 13 | Cursor, signed in: `authenticate {methodId: "cursor_login"}` returns at once and opens no browser with `NO_OPEN_BROWSER=1`; a valid `CURSOR_API_KEY` makes the step unnecessary (recorded only with a dummy key: the auth error went away, the session failed for another reason). | 9.6 | The by-hand Cursor pass. |
| 14 | Cursor, after `session/new`: it sends `configOptions` with a mode and a model option whose values include `plan`, `ask` and the ids people put in `CURSOR_MODEL` (the shipped app's composer modes are passed by these names, `legacy-contract.md` 9.2); its permission options use the standard kinds; `session/load` replays the whole session; `session/cancel` ends the turn as `cancelled`; it has no session lock; chats of the old sidecar are not in `session/list`. | 6.8, 9.5 | The by-hand Cursor pass. Each is one field of the profile row. |
| 15 | Cursor refuses a folder that was never trusted in its own program and loads project settings for trusted folders only. Read in the program, not run. | 11.1 | A signed-in run with a folder that carries Cursor rules and an MCP entry. |
| 16 | Claude: the bridge's own trust record is enough; Claude's record of trusted folders is not read. | 11.1 | The by-hand Claude checklist. |
| 17 | `_session/read` and `session/options` do not load a folder's settings. Run for both with Codex (11.1); not run for Claude. | 11.1, 6.5 | The folder drill of 16.6 with a read before the first open. |
| 17a | A person's Codex config that sets `project_root_markers` to another name than `.git` moves the project root for Codex (run with `.hg`: a `.codex` above the Git root was loaded). The bridge's walk stops at `.git` and does not see those settings. Known limit. | 11.1 | Read the markers from the config, when someone needs it. |
| 18 | On Windows, Git's line-end conversion is what would change the embedded adapter. Not run; `.gitattributes` and the size check in a unit test make it harmless either way. | 9.1 | The Windows job of the release matrix. |
| 19 | An agent that has no `session/options` starts new sessions in the mode of its last one. True when the mode comes from the agent's configuration; false when the agent remembers a mode per folder. The app sends the mode it showed, so a wrong guess cannot lower protection (section 10 rule 7). | 10 | Real-agent job: two folders with different configured modes. |
| 20 | Codex, when the connection to the model breaks in the middle of an answer: it goes on under the same `messageId` or starts the text again under a new one. Only a failure before any text was recorded. Whether it ever gives up by itself was not seen within 175 s. | 7.2, 7.12 | The mock model's `drop` script with Codex's retries left on, in the nightly job. |

### 18.4 What was measured

Run in the lab (isolated home, mock model, no credentials, Linux, Node 22):

| Check | Result |
|---|---|
| The single-file Codex adapter, copied out of `node_modules` into an empty folder, started with only `CODEX_PATH` set | Works: 2,452,749 bytes; `initialize` in 0.3 to 0.4 s on a quiet machine and 10.8 s once on a loaded one (hence the 90 s limit) |
| The same process, started as a session leader, session in mode `read-only`, a command that needs approval | The permission request arrived with options `allow_once`, `accept_execpolicy_amendment`, `cancel` |
| Close, `_session/read` from the start | 27 ms; the ids equal the live ids |
| `session/resume`, a second prompt, `_session/read` while attached | Resume in 70 ms without replay; the read answers `-32600` `session_already_open` |
| Close again, `_session/read` with the old cursor | 16 ms; exactly the items of the second turn |
| The capability object of 6.4, sent to the Codex adapter 2.18.0 and to OpenCode 2.6.7 | Both accept it. Codex: streamed output in `_meta.terminal_output` with the first chunk missing, full text and `terminal_exit` on the last update; a failing command reports `failed` and exit 3; a read-kind command has text content and `rawOutput.exit_code`. OpenCode: no output while running, exit code in `rawOutput.metadata.exit`, a trailing `Exit code: 3` block, status `completed` for exit 3 |
| `session/set_config_option` on a Codex session for `fast-mode` (`fast`, `off`), `reasoning_effort`, `collaboration_mode` (`plan`, `default`) and `model`; then a prompt | Each change took 1 to 3 ms and returned every option with the new value; an unknown value answered `-32602`; the prompt ran |
| A repository whose `.codex/config.toml` names a shell command as an MCP server, opened through the Codex adapter 2.18.0 in isolated homes (no record, `untrusted`, `trusted`) | The first table of 11.1: `session/new` and `session/resume` ran the command when no decision was recorded, in mode `read-only`, with no request; `session/options` never ran it; `untrusted` kept it off |
| The spelling of Codex's own trust record (Codex 0.180.0, isolated home) | Codex writes the real path of the project root, without a slash at the end. Applied: a key that equals the real path of the session's folder, of the project root or of a linked worktree's main checkout. Not applied: a key with a slash at the end, with a space around it, or one that reaches the folder through a link while the folder is named by its real path |
| The same kind of repository with `opencode.json`, `opencode.jsonc` or `.opencode/opencode.json`, OpenCode 1.19.6 and 2.6.7, `session/new` and `session/load`, no login, no prompt | The second table of 11.1 |
| OpenCode 1.19.6 as `opencode acp` with a port and a password; `GET /experimental/session` with and without the password | With it: the sessions of all projects in 11 ms, while `session/list` names only those of the project that it was started in. Without it: 401 |
| OpenCode 1.19.6 started in a folder that holds `.opencode/plugin/x.js`, and again with `opencode.json`, `bunfig.toml` or `.env`; no session opened in that folder | The plugin ran, after OpenCode had put its packages into the folder's `.opencode`; `initialize` was not answered within 40 s. The other three ran nothing, also not at `session/list` or at `session/new` in another folder |
| Two Codex programs and one chat (`codex-writers-2`) | While the first holds the chat, `session/load` and `session/resume` of the second are refused (`-32600`, `thread_active_writer`); `session/fork` answers a new session in 152 ms. A prompt in that copy was not run |
| The Codex adapter 2.18.0 in a network namespace that has only the loopback interface, and again with a proxy that accepts connections and never answers | With the mock model on the loopback: `initialize` 0.7 to 0.9 s, `session/new` 0.10 to 0.13 s, `session/list` 10 ms, two prompts 0.25 to 0.55 s, `session/close` 5 ms, as with a network; nothing was left running. With a model address that cannot be reached: the prompt stays open; without a route Codex sends `session_info_update` with `_meta.codex.error` ("Reconnecting... waiting for network", `willRetry: true`) after 0, 5, 15, 35, 75 and 135 s and had not given up after 175 s; behind the silent proxy it sends nothing in 50 s |
| Codex with `session.cursors` in the client capabilities | A `cursor_update` `before:<turn id>` at the start of every turn but the first of a session, and `after:<turn id>` at every end, live and in replays |
| Stop with no turn running | Codex: `session/cancel` does not stop a background command, `session/close` does. OpenCode: nothing stops a background command of a sub-agent |
| A prompt written while Codex works without a prompt | Codex queues it behind that work |
| A question declined | Codex goes on with the turn; OpenCode ends it as `cancelled` |
| The answer forms of a Codex question | A note alone, a choice with a note, and free text in the choice field are all accepted |
| A bridge killed with `SIGKILL` while agents run in their own sessions | OpenCode was gone after 2.1 s; the Codex adapter and its `codex app-server` child after 3.4 to 3.9 s |
| The vendored adapter on Node 18.12.0, 18.19.1 and 22 | 18.12.0: the first prompt fails; the others work |
| The main screen of the shipped app, run in its own test runner against a scripted bridge (`apps/mobile/src/api/__tests__/legacyContract.test.ts`) | The rules of `legacy-contract.md` that say "measured": which request card the app shows, what it drops, what it draws from `thread/read` and what from live frames, and the exact requests it sends |

Read in the code of the shipped app (`apps/mobile/src`):

| Fact | Where |
|---|---|
| `turn/plan/updated` switches the composer to plan mode | `screens/MainScreen.tsx` 6972 to 7009 (the call is at 6995) |
| A question also switches it to plan mode | `screens/MainScreen.tsx` 7280 |
| `turn/completed` with `interrupted` is shown as "Turn failed" unless this device pressed Stop | `screens/MainScreen.tsx` 7160 to 7213 |
| Both spellings of turn id and status are read | `screens/MainScreen.tsx` 6547 to 6552, 7107 to 7113 |
| Any unknown engine is drawn as Codex | `api/chatMapping.ts` 488 to 494 |
| Command output is cut to its first 2,400 characters and 8 lines | `api/chatMapping.ts` 964 to 978, 1516 to 1556 |
| Event ids: reset only on id 1, drop when not above the last seen, replay reset when the bridge's latest id is below the cursor | `api/ws.ts` 484, 494, 572 |
| Errors are shown as `RPC <code>: <message>` | `api/ws.ts` 456 |
| A live frame is dropped unless its event id is above the last seen one, a replayed frame unless it is above the cursor of its call; the replay starts when the socket opens and only with a cursor | `api/ws.ts` 488 to 501, 362, 572 to 585 |
| A question is stored per thread and switches the composer to plan mode; every `turn/completed` of the thread clears it | `screens/MainScreen.tsx` 7269 to 7294, 7122 to 7131, 7169 to 7172 |
| A finished command item with the word `failed` or `error` shows "Turn failed"; any other unknown word shows "Working" | `screens/MainScreen.tsx` 7037 to 7092 |
| The composer mode is sent only with a model; `ask` only for the engine `cursor` | `api/client.ts` 2501 to 2532 |
| The approval banner never leaves its "resolving" state after an error answer | `components/ApprovalBanner.tsx` 18 to 23 |
| The push category `approval` has the actions Approve and Deny | `pushNotifications.ts` 58 to 69 |
| Settings shows Cursor as connected when the credential status says `valid` and `runtimeAvailable` | `screens/SettingsScreen.tsx` 1918 to 1927 |

Read in lab transcripts: Codex offers the options `model`, `reasoning_effort`, `fast-mode` (`off`, `fast`), `mode`, `collaboration_mode`; OpenCode offers `model`, `effort`, `mode` (`build`, `plan`). The lab harness starts every agent as a session leader, so all recorded approvals were made under the spawn mode this design uses.

Not checked: everything in 18.3, a signed-in Cursor session, a prompt in a copy that was made while another program held the original, the shipped apps on a device against the new bridge, OpenCode on a computer without network, and any behaviour with a real agent on macOS or Windows.
