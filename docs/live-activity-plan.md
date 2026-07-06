# Live Activity / Dynamic Island — implementation plan

Status: **groundwork only.** This document is the implementation plan for adding
an iOS Live Activity (and its Dynamic Island presentation) that shows the live
state of an agent turn — engine, running/approval/done status, elapsed time, and
project. None of it is wired into the build yet, because it requires a **native
ActivityKit widget-extension target plus an Xcode/EAS build that cannot be
created or verified in this environment.** Scaffold reference files live in
[`apps/mobile/live-activity/`](../apps/mobile/live-activity/).

The goal: when an agent turn starts, the app starts a Live Activity. While the
app is backgrounded or closed, the **Rust bridge** keeps it current by pushing
ActivityKit updates (status changes, approvals, completion) the same way it
already pushes notifications today. When the turn finishes, the Activity ends.

---

## 1. What the user sees

- **Dynamic Island (iPhone 14 Pro+)** — compact pill while a turn runs: engine
  glyph on the left, live elapsed timer on the right; flips to an
  approval/completion glyph when blocked or done. Long-press expands to show
  engine + project + status badge + reply summary.
- **Lock screen / banner** — a card with engine, project, status badge, elapsed
  timer, and (on completion) the short reply preview.
- **Tap** deep-links into the exact conversation via
  `clawdex://thread/<engine-qualified-id>`.

---

## 2. The data model (ActivityAttributes)

See [`ClawdexTurnAttributes.swift`](../apps/mobile/live-activity/ClawdexTurnAttributes.swift)
for the scaffold. ActivityKit splits attributes into a fixed part (set once) and
a pushable `ContentState`.

**Static (set at `Activity.request`, never changes for one turn):**

| Field | Source |
|-------|--------|
| `engineLabel` | mirrors `BridgeRuntimeEngine::display_label()` — "Codex" / "OpenCode" / "Cursor" / "pi" / "Claude Code" (`services/rust-bridge/src/main.rs:18713`). |
| `engineKey` | the engine-qualified id prefix — "codex" / "opencode" / "cursor" / "pi" / "claude" (derived via `parse_engine_qualified_id`, `main.rs:18973`). Drives the glyph/tint. |
| `project` | the bridge's `project_label` — the working directory's folder name (`main.rs:1343`). |
| `threadId` | engine-qualified thread id (e.g. `claude:abc123`) for deep linking. |
| `startedAt` | turn start time; seeds the OS-animated elapsed timer so we don't push once per second. |

**Dynamic `ContentState` (pushed by the bridge):**

| Field | Meaning |
|-------|---------|
| `status` | `"running"` / `"approval"` / `"input"` / `"done"` / `"error"`. Kept as a `String` so the APNs `content-state` JSON the bridge emits maps 1:1 with no custom decoder. |
| `summary` | optional one-line reply preview — reuse `PushService::take_reply_preview` (`main.rs:1511`), already capped at 140 chars. |
| `pendingApprovals` | count of blocking approvals (badge in compact/minimal). |
| `elapsedSeconds` | optional frozen final duration stamped on the terminal update. |

### Mapping bridge events → status

The bridge already broadcasts everything we need on its notification hub
(`ClientHub`, `main.rs:3784`; subscribe via `subscribe_notifications`,
`main.rs:3876`). The relevant methods and their payloads (all carry
engine-qualified `threadId`):

| Bridge notification | Payload fields | New Live-Activity status |
|---------------------|----------------|--------------------------|
| `turn/started` | `threadId`, `turnId` (`main.rs:5980`, `7599`, etc.) | start Activity → `running` |
| `thread/status/changed` | `threadId`, `status` ∈ running/pending/queued/completed/interrupted/idle (`main.rs:5961`) | running → `running`; terminal → `done` |
| `bridge/approval.requested` | `threadId`, `id` (`main.rs:4592`, `5365`) | `approval` (++`pendingApprovals`) |
| `bridge/approval.resolved` | `threadId`, `id` (`main.rs:4607`, `5180`) | back to `running` (--`pendingApprovals`) |
| `bridge/userInput.requested` | `threadId`, `id` (`main.rs:4628`) | `input` |
| `turn/completed` | `threadId`, `turnId`, `status` (`main.rs:5993`) | `done` / `error` → end Activity |

Note: `turn/started` does **not** carry engine/project/elapsed. Engine is
derived from the `threadId` prefix; project is the bridge's single
`project_label`; elapsed is computed from `startedAt`. So the static attributes
are fully derivable at start time.

---

## 3. Lifecycle: start / update / end

ActivityKit can be driven two ways. Plan: **start + end from the app (JS),
update from the bridge (push)** — see §6 for the tradeoff.

### Start (in the app, on `turn/started`)
The app already receives hub notifications over its authed WebSocket while
foregrounded. On `turn/started` it requests an Activity, registers for the
Activity's *push-to-start / update token*, and hands that token to the bridge
(see §5). In Swift this is `Activity.request(attributes:content:pushType:.token)`;
on iOS 17.2+ also enable push-to-start so an Activity can begin even when the app
is not running.

### Update (from the bridge, via APNs)
Each mapped event (§2) the bridge translates into an APNs `liveactivity` push to
the per-Activity update token, with `event: "update"` and a `content-state`
matching `ContentState`. The OS renders it with the app suspended/killed.

### End (on `turn/completed`)
The bridge sends a final push with `event: "end"`, a terminal `content-state`
(`status: "done"|"error"`, `elapsedSeconds` frozen), and a `dismissal-date` so
the card lingers briefly then clears. If the app happens to be foregrounded it
can also call `activity.end(...)` directly; either path is idempotent.

A bridge-side **TTL / stale sweep** is required: if no terminal event arrives
(crash, lost connection) the bridge should end the Activity after a max lifetime
so it doesn't pin on the lock screen. ActivityKit also hard-caps Activity
lifetime (~8h active, ~12h total) — treat those as a backstop, not the plan.

---

## 4. Expo config-plugin approach (adding the native target)

Expo cannot describe an extra Xcode target in `app.json` alone, so a **custom
config plugin** generates the widget-extension target during prebuild. This
follows the existing local-plugin pattern in
[`apps/mobile/plugins/withAndroidCleartextTraffic.js`](../apps/mobile/plugins/withAndroidCleartextTraffic.js)
(a `@expo/config-plugins` module referenced from the `plugins` array in
[`app.json`](../apps/mobile/app.json) at lines 52-78).

A new `apps/mobile/plugins/withLiveActivity.js` must, via `@expo/config-plugins`:

1. **`withInfoPlist`** — set `NSSupportsLiveActivities = true` (and
   `NSSupportsLiveActivitiesFrequentUpdates = true` if we want unthrottled
   updates) on the **main app** target.
2. **`withXcodeProject`** — create a new app-extension target
   (e.g. `ClawdexLiveActivity`) of type "App Extension" with the WidgetKit
   extension point, add the two Swift files
   (`ClawdexTurnActivity.swift`, `ClawdexTurnAttributes.swift`) and an
   `Info.plist` (`NSExtensionPointIdentifier = com.apple.widgetkit-extension`),
   set the deployment target to iOS 16.2+, and add it to the app's
   "Embed App Extensions" build phase. (In practice teams use a helper such as
   `@bacons/apple-targets`, or the lower-level `xcode` API, to avoid hand-writing
   `pbxproj` mutations. Either is acceptable; the helper is faster and less
   error-prone.)
3. **`withEntitlements`** (both targets) — Push Notifications
   (`aps-environment`) so APNs Live Activity updates work; App Groups
   (`group.com.mohitpatil973.clawdexmobile`) so the app and extension can share
   any state if needed. The bundle id stays `com.mohitpatil973.clawdexmobile`
   with the extension as `…clawdexmobile.LiveActivity`.

The scaffold Swift files are then **copied into / referenced by** that generated
target. They must NOT be imported by the React Native app — they only compile
inside the widget extension.

### JS bridge to ActivityKit
React Native has no built-in Live Activity API. Either:
- adopt a maintained module (`react-native-live-activity` /
  `expo-live-activity`-style packages), or
- ship a tiny local native module exposing
  `startActivity(attributes)`, `getPushToken(activityId)`, and `endActivity(id)`
  to JS.

Whichever is chosen, it is added as an Expo module/plugin and must be reflected
in `app.json` + `package.json` **as part of the feature PR** (not in this
groundwork phase, which must not touch build-referenced files).

---

## 5. How the bridge pushes updates

The bridge already has the entire push pipeline; Live Activities slot in beside
it. Today (`main.rs`):

- `PushService` (`main.rs:1340`) loads a device registry, subscribes to the hub
  in `spawn_event_loop` (`main.rs:1372`), and in `handle_notification`
  (`main.rs:1528`) maps **only** `turn/completed` → `PushEvent::TurnCompleted`
  and `bridge/approval.requested` → `PushEvent::ApprovalRequested`
  (`main.rs:1532-1535`). The `PushEvent` enum itself
  (`main.rs:1791-1794`) has only those two variants.
- Devices register an Expo push token via `bridge/push/register`
  (`main.rs:14750`); preview text is computed in `take_reply_preview`
  (`main.rs:1511`).

To drive Live Activities, the bridge needs:

1. **A per-Activity registry.** When the app starts an Activity it sends the
   bridge the Activity's APNs **update token** (and the engine-qualified
   `threadId`). Add an RPC alongside the push ones — e.g.
   `bridge/liveActivity/register { threadId, updateToken }` and
   `…/unregister` — storing `{ threadId -> updateToken }`, mirroring the
   `PushDeviceRegistration` registry (`main.rs:1321`) and its handlers
   (`main.rs:14750-14779`). Persist it like the push registry
   (`PUSH_REGISTRY_FILE_NAME`, `main.rs:1284`).

2. **More events than `PushEvent` currently carries.** The Live-Activity sender
   must react to `turn/started`, `thread/status/changed`, `bridge/userInput.*`,
   `bridge/approval.resolved`, and `turn/completed` — a superset of the two
   `PushEvent` variants. Either extend `PushEvent`
   (`main.rs:1791`) with `TurnStarted` / `StatusChanged` / `ApprovalResolved` /
   `UserInputRequested` and broaden the match in `handle_notification`
   (`main.rs:1532`), **or** add a parallel `LiveActivityService` with its own
   `spawn_event_loop`/`handle_notification` subscribing to the same hub. A
   separate service is cleaner: Live Activities need *every* transition (not just
   the two notification-worthy ones) and have different throttling needs.

3. **An APNs sender for Live Activities.** Unlike notifications, Live Activity
   updates go to **APNs directly** with `apns-push-type: liveactivity`,
   `apns-topic: <bundleId>.push-type.liveactivity`, and a payload:
   ```json
   { "aps": {
       "timestamp": 1733270400,
       "event": "update",            // or "start" / "end"
       "content-state": { "status": "approval", "pendingApprovals": 1, "summary": null, "elapsedSeconds": null },
       "alert": { "title": "Approval needed", "body": "Claude Code is waiting…" }
   } }
   ```
   This requires APNs auth (token-based `.p8` key recommended). The existing
   `post_with_retry` (`main.rs:1698`) backoff helper is a good template for the
   HTTP/2 POST. Note this is a **new transport** — the current path goes through
   the Expo push service (`EXPO_PUSH_SEND_ENDPOINT`, `main.rs:1285`), which does
   **not** support the `liveactivity` push type, so the bridge must talk to APNs
   itself (or to a relay that supports it).

---

## 6. Local vs. APNs Live Activity updates — tradeoff

| | Local (`activity.update` in-app) | Remote (APNs `liveactivity` push) |
|---|---|---|
| Works when app is **backgrounded/killed** | ❌ no — RN/JS stops on background, the WS closes (same reason the bridge sends notifications at all — see `docs/push-notifications.md`) | ✅ yes — OS renders updates with the app suspended |
| Latency | instant while foregrounded | seconds; APNs throttles frequent updates unless `NSSupportsLiveActivitiesFrequentUpdates` |
| Infra | none | needs APNs `.p8`/cert + the new sender in §5 |
| Best for | starting the Activity, instant in-app refresh | the whole point — keeping it live while the phone is locked |

**Decision:** start (and optionally end) the Activity locally from the app, but
do all **mid-turn updates via APNs from the bridge**, because the entire value of
this feature is staying current while the app is *not* foreground — exactly the
constraint that already justifies push notifications. Use local `update` only as
an instant-refresh optimization when the app is open. Drive elapsed time with a
local OS timer seeded from `startedAt` (no per-second push); push only on real
state transitions to stay under APNs throttling.

---

## 7. Step-by-step

1. **Pick the JS↔ActivityKit module** (existing package or tiny local native
   module) exposing `start`/`getPushToken`/`end`. Add to `package.json`.
2. **Write `apps/mobile/plugins/withLiveActivity.js`** (§4): Info.plist flag,
   widget-extension target, entitlements (APNs + App Group). Reference it from
   `app.json` `plugins`.
3. **Move the scaffold Swift files** from `apps/mobile/live-activity/` into the
   generated extension target (or have the plugin copy them).
4. **APNs credentials**: create an APNs `.p8` key, supply it to the bridge via
   env (mirror `EXPO_ACCESS_TOKEN`, `main.rs:1358`). Configure
   `apns-topic`/`apns-push-type` for the `liveactivity` type.
5. **Bridge: Live-Activity registry + RPC** — `bridge/liveActivity/register` /
   `…/unregister` storing `{threadId -> updateToken}`, persisted like the push
   registry (`main.rs:1284`, `1321`, `14750`).
6. **Bridge: event handling** — add a `LiveActivityService` (or extend
   `PushEvent`, `main.rs:1791`) subscribing to the hub and translating
   `turn/started`, `thread/status/changed`, `bridge/approval.requested|resolved`,
   `bridge/userInput.requested`, `turn/completed` into APNs `start`/`update`/`end`
   pushes to the matching update token. Reuse `take_reply_preview`
   (`main.rs:1511`) for `summary`, `parse_engine_qualified_id` (`main.rs:18973`)
   for engine, and `project_label` (`main.rs:1343`) for project.
7. **Bridge: stale sweep** — TTL-end Activities with no terminal event (§3).
8. **App wiring** — on `turn/started` request the Activity + push token and call
   `bridge/liveActivity/register`; deep-link the `clawdex://thread/<id>` URL into
   the existing thread router.
9. **EAS build** — `eas build` (config plugin runs at prebuild). The widget
   extension and entitlements only exist after this native build; **this is the
   step that cannot run in the current environment.**
10. **Verify on device** — Live Activities require a real iPhone with Live
    Activities enabled (lock screen + Dynamic Island on Pro models). Test:
    turn starts → Activity appears; approval requested → status flips while app
    backgrounded; turn completes → Activity ends with the reply summary.

---

## 8. Files referenced

- Push pipeline / events: `services/rust-bridge/src/main.rs`
  - `PushService` and event loop: 1340, 1372, 1528
  - `PushEvent` enum (only TurnCompleted/ApprovalRequested today): 1791-1794, 1532-1535
  - reply preview: 1511; project label: 1343; Expo endpoint: 1285; access token: 1358
  - hub + subscribe: 3784, 3876; `HubNotification`: 3850
  - event broadcasts: `turn/started` 5980; `turn/completed` 5993;
    `thread/status/changed` 5961; `bridge/approval.requested` 4592/5365;
    `bridge/approval.resolved` 4607/5180; `bridge/userInput.requested` 4628
  - push RPC handlers: 14750-14779
  - engine helpers: `display_label` 18713; `parse_engine_qualified_id` 18973
- Existing config plugin pattern: `apps/mobile/plugins/withAndroidCleartextTraffic.js`
- Expo config: `apps/mobile/app.json` (plugins 52-78; iOS bundle id / team id 15-27)
- Background-push rationale: `docs/push-notifications.md`
- Scaffold: `apps/mobile/live-activity/ClawdexTurnAttributes.swift`,
  `apps/mobile/live-activity/ClawdexTurnActivity.swift`,
  `apps/mobile/live-activity/README.md`
