# Clawdex for iPhone and iPad: app design

Status: the design of the first native version (6.0.0).
Companions: `docs/ios-ui-spec.md` (what every screen looks like and says), `docs/bridge-protocol.md` with its frames in `contracts/v2/` (the wire contract, owned by the bridge), `docs/ios-release.md` (how a build reaches TestFlight). The code is `apps/ios`.

How to read this. "Measured" says where something was measured. "(assumption)" marks what nobody checked. A name followed by "(new)" is not in `apps/ios` yet. Section 15 lists what was checked on Linux, on a Mac and on simulators, and what still needs a real phone.

Words. **Computer**: a paired bridge. **Session**: one conversation with one agent. **Agent**: the program doing the work. **Run**: one stretch of agent work (the contract calls it a turn). **Step**: one tool call of a run. **Request**: something an agent waits on a person for. **Link**: one live connection to one computer. **The contract**: `docs/bridge-protocol.md`.

## 1. Intent, goals, non-goals

**Intent.** Replace the Expo app with a native app, as an update to the same App Store record. A developer glances at what their agents are doing, answers an approval in five seconds, reads a diff, sends a follow-up, starts something new. The look is the UI spec's: dense, quiet and made for one glance, with Clawdex's own mark, colours and words.

**Goals**

1. Nobody who updates loses something they rely on: paired computers, drafts, prompts, pins, notifications and every daily action of today's app still work (section 10).
2. Text streams. The Expo app shows nothing until a run ends.
3. Every failure is a screen state with one next action (section 9).
4. The phone never guesses. Status, run boundaries, failure and unread come from the bridge. The phone computes only what is its own: drafts, the outbox, pins, which rows are folded.
5. Everything with a rule is a pure function in the package, tested on Linux. The app target is views and thin Apple-only adapters.
6. The wire contract touches one module. A contract change edits `ClawdexWire` and nothing else.
7. Linux is the first gate. What can fail there fails there; a Mac compiles the app, runs the simulators and takes the pictures (section 11).

**Non-goals for 6.0.0** (each is "later" unless marked "dropped"; reasons in section 10)

- iOS 18 and earlier. Those phones keep the Expo build, which keeps working against the bridge's legacy contract.
- More than one window on iPad. One window; the scene manifest says so.
- Live Activity, widgets, share extension, App Intents, Home Screen quick actions, answering a notification without opening the app.
- Interactive terminal. Desktop viewport sizes for the web preview. Opening a pull request. Changes against a base branch.
- On-device speech recognition. Voice works as today: the computer transcribes.
- Localisation. English only; every string is in one place per screen so a String Catalog can be added later.
- Themes and fonts of the old app (dropped). Bridge-defined cards (dropped). The legacy contract in the app, except three calls that update an old bridge.

## 2. Decisions

Each row: the call, why, what was rejected, what would change it.

### 2.1 I1 to I14

| # | Call | Why | Rejected | Would change it |
|---|---|---|---|---|
| I1 Project | `apps/ios`: hand-written `project.pbxproj` (format 77, synchronized folders), targets `Clawdex`, `ClawdexTests` (hosted), `ClawdexUITests`, one local package `ClawdexKit` with six library targets and one product. Minimum iOS and iPadOS 26.0. Swift 6 mode. One third-party dependency: swift-markdown 0.9.0, exact pin. No extension targets. One window. | The project builds and launches with Xcode 26.6 and 27.3 (measured). New files and new package targets need no project edit. One visual path. | XcodeGen, Tuist (one more tool between the source and the project). iOS 18 floor (a second look to design and test). RevenueCat, highlight libraries, SwiftTerm, image libraries. | App Store Connect shows more than 10% of active devices below iOS 26. |
| I2 State | `@MainActor @Observable` stores; rules as pure value functions in the package. Frames are decoded off the main actor inside the link. Everything after that runs on the main actor: applying events, deriving rows, parsing the Markdown tail. No engine actor, no coalescer, no reducer framework, no Combine. | The work is small: deriving 3,000 items took 0.4 ms, a tail parse 0.03 ms, a 300-item page decode 2.2 ms (measured on Linux x86). The bridge already paces deltas (one per item and field per 50 ms), so the phone has nothing to coalesce. One actor means no ordering problems to design. | An engine actor per computer with frame-gated patches: three more moving parts for under a millisecond of work. A phone-side coalescer: duplicates the bridge's pacing. | Profiling on a real phone shows `apply` plus `derive` above 4 ms at the 95th percentile. Then the deriver, which is pure, moves to a background task per session; nothing else changes. |
| I3 Transport | `URLSessionWebSocketTask` behind `BridgeSocket`. One socket per paired computer, all connected while the app is in front, at most 8 computers. Bearer header, never a query token. HTTP through `URLSession` for uploads, files and the health check. The app speaks only the contract, plus three legacy calls to update an old bridge. | Measured on iOS 26.5 and 27.2: plain `ws://` works for every address kind; plain HTTP works with the ATS keys already in the skeleton. The same type exists on Linux, so the socket code is tested on Linux. Home shows every computer at once. | `NWConnection` (not on Linux). One active computer: home merges computers. Speaking the legacy contract (ports its bugs). | A paired computer count above 8 in practice, or battery reports that name the sockets. |
| I4 Persistence | JSON files, written atomically. What the person would miss in Application Support; what the bridge can give again in Caches. Tokens in the Keychain. No database. Caps in section 7. | Lookups are by key only. Foundation alone, so it is tested on Linux. A 300-item page reads in 1.9 ms (measured). | SwiftData, Core Data (not on Linux). SQLite, GRDB (a dependency without a query to justify it). | Full-text search over history while offline. |
| I5 Timeline | A `UICollectionView` with a column layout of our own and SwiftUI cells (`UIHostingConfiguration`), inside one view, `TimelineList(feed:)`; the newest 300 rows, one row per Markdown block. The arithmetic (heights, the place that is kept, pinned or not) is a pure value in the package, `TimelineColumn` (2.2). Markdown: swift-markdown to our own blocks, streamed by re-parsing only the open tail. Prose is SwiftUI `Text` per block. Selection through a "Select text" sheet. Own small lexer. Changes is a `List` with wrapped lines. | Reading must never jump. With heights that are guessed until a row is seen, only a list that corrects its own offset in the same layout pass keeps the line that is read where it is. Measured on iOS 26 and 27 with 100 rows inserted above a reader: 0 pt; 0.3 ms on the main thread per word that arrives. A file with 5,000 changed lines draws its first rows in 0.6 s in a `List` (section 15). | `ScrollView` with `LazyVStack`, and a `List`: on iOS 26 both lose the place when rows above are made for the first time, and neither says when. A compositional layout: its estimates move the content as well. TextKit views: SwiftUI cells are fast enough. | A SwiftUI container that keeps a named row in place while estimated heights change. Everything outside sees only `TimelineList(feed:)`, so nothing else would change. |
| I6 Navigation | One `Router`. `ShellLayout.resolve` picks the arrangement from the window's size alone: under 700 pt wide (or under 500 high) one column with the custom glass dock; 700 to 1099 sidebar and main pane; 1100 and up a third pane for Changes. Panes are our own `HStack`, not `NavigationSplitView`. The three tabs are a `TabView` with a hidden bar: under the dock on a phone, as the main pane on an iPad, so Computers and Settings are never sheets. Sheets are one stack (2.2). | One route state at every width, so rotating, resizing and folding only re-arrange. Our own panes behave exactly as written. A `TabView` with a hidden bar keeps every tab's stack and scroll position and takes the other tabs out of the accessibility tree (measured). | The system tab bar (iOS 26 has no action tab; the separate button exists only as the search role). One `NavigationSplitView` for all widths: no place for the Computers tab, and collapse rules outside our control. Three stacks in a `ZStack` (the hidden tabs stay in the accessibility tree). Hinge API (iOS 27.1 only). | The dock fights the keyboard or the home indicator on a device: system tab bar with the same three tabs, New session in the top bar. |
| I7 Visual system | `docs/ios-ui-spec.md`. Tokens are code in the package (`Palette`, `Space`, `Radius`, `Motion`), so contrast is a Linux test. System fonts through text styles. Glass only on things that float. | Colours in code are tested and are not one asset catalogue that every screen's author edits. | Asset-catalogue colours (not testable on Linux). Fixed point sizes. | none |
| I8 Parity | Every P0 row, and of the P1 rows everything people use today: voice, prompt library, pinned folders and sessions, web preview (reduced), clone, fork, context and quota, bridge update, agents and sign-in, Git pull, fetch and discard. Table in section 10. | The update replaces the old app on the phone. What works today and is cheap must not vanish. | Shipping only P0: voice, prompts and preview would disappear on update day. | Usage numbers that show a P1 feature is unused. |
| I9 System surfaces | Notification category `approval` with two actions that open the app. `clawdex://` pairing links. Nothing else. | Parity with today, no extension target, no UIKit beyond the app delegate that push needs anyway. | Live Activity (needs a relay), widgets, share extension, intents, quick actions (not in today's app, not asked for). Background answering (cannot be tested in CI). | A push relay exists: Live Activity first. |
| I10 Push | Keep the Expo relay, called from Swift. Reuse the old installation id as the device id. Register with every computer after each handshake. Ask for permission after the first message is sent. | No server to build; notifications keep arriving across the update; the contract's `push.register` takes provider `expo`. | An own relay now. Dropping push. | The token exchange fails on the first TestFlight build (nobody has called it from a native binary). |
| I11 Purchases | StoreKit 2 directly. Product ids in one constant. The tip row is hidden while the store returns no product. Review prompt once. | Tips unlock nothing. | RevenueCat (101,000 lines for five buttons). | Its dashboard is needed. |
| I12 Upgrade | Same bundle id, team, URL scheme. Version 6.0.0. A one-time import that reads and never deletes. One question on the Import screen for people who ran without approvals. An old bridge is a designed state with a one-tap update. Section 12. | A missed import means everybody pairs again. | Deleting old data. Changing the approval default silently, in either direction. | none |
| I13 Tests | Linux: the package's tests with Swift 6.3 and 6.4 and the source rules (`Tools/check-sources.sh`) on every change. Mac: build with both Xcodes, hosted tests, UI tests over demo scenes with named pictures. The wire module is tested against the contract's own frames in `contracts/v2/`. Section 11. | Everything that can fail must fail on Linux first. The same frames test the bridge, so neither side can change a shape alone. | Pixel comparison (two Xcodes render differently). Real agents in CI (credentials). | none |
| I14 Work | Seams first: every interface between two parts of the app is in `apps/ios` and compiles before the parts are written. Each part owns its folders and is built against demo scenes. | Synchronized folders and fixed seams mean no file has two editors. | Layer-first folders. | none |

### 2.2 Further decisions

| Point | Call | Reason | Would change it |
|---|---|---|---|
| Shell | Custom dock on one column; our own panes above 700 pt; widths by measurement (I6). | See I6. | See I6. |
| Timeline container | `TimelineList` (SwiftUI, `Clawdex/Thread`) wraps the collection view of `Clawdex/Platform/TimelineCollection.swift`, the one file of it that knows UIKit; without UIKit that file shows a plain stack. Three parts: the collection view with a diffable data source over row ids; a `UICollectionViewLayout` that places one column; and `TimelineColumn` in the engine, a value without UIKit that the layout asks for everything. Rows bring the space above them, so the column adds none. A row that was not measured yet has a guessed height. | The rules of reading are arithmetic, so they are tested on Linux; the UIKit part only carries them out. | See I5. |
| Staying at the end while text streams | `TimelineColumn` knows whether the list is *pinned*: its end at most 24 pt below the visible end. What covers the list (bars, the bottom stack, the keyboard) is the collection view's content inset and counts as not visible. Pinned: after every layout pass the offset is the end, in that same pass and without an animation; growing text, the keyboard, a request card and a turn of the device all go through this one rule. The person's own moves (a drag, a tap on the status bar, a page of VoiceOver) unpin as soon as the end is more than 24 pt away. "Scroll to latest" and a sent message stop a list that still moves, pin it and lay it out again: it stands at its end at once, from any distance, and heights measured there correct it in the same pass. | Measured: the end stays at the end to 0 pt while text grows, also while the list is moving. A tap on the status bar is told to the list (`scrollViewShouldScrollToTop`) before anything moves, so it unpins; else a word that arrives would pull the list back. | A device shows a case the rule misses. It is one pure function with one test per case. |
| Keeping a row in place | Not pinned, the first row in view that has been measured keeps its distance from the top of the visible area, whatever changes: text that grows below, a guessed height above that turns out other, "Show earlier messages", a row that closes, another width, another text size. The correction is made in the pass that caused it (the layout's invalidation context carries content size and offset together), so no frame shows the old place. Another width or text size makes every height a guess again. "Show earlier messages" itself is never the row that is kept. In panes, `ThreadScreen` carries `.id(feed.ref)`, so another session is a new list with its own end. | Measured: 0 pt with 100 rows inserted above, still and with growing text, on iOS 26 and 27. A turn of the device keeps the row; on iOS 27.3 to 0.3 pt, on iOS 26 it stood 2 to 31 pt off. Without the id on `ThreadScreen` the second session never loads and opens where the first one was scrolled to. | See the three open points of section 15. |
| What a cell gets | A cell is a hosting configuration without margins. The surroundings of the list do not reach it by themselves, so `TimelineList` hands them in one value to every cell: `cx` (colours for the appearance and the contrast), the pane layout, the text size, reduced motion, the model. A change of one of them configures the visible cells again; a change of text size also makes the heights guesses again. | A hosting configuration starts from the system's environment, not from the view around the list. A missing value shows as the wrong colours on an iPad pane, so a hosted test compares them. | SwiftUI passes the environment on by itself. |
| What a row remembers | Nothing in `@State`. A cell is given to another row as soon as its own is out of view, so what a person opened is in the feed: folds in `SessionFeed.folds`, "Show more" and wrapped code in `SessionFeed.openRows`, by row id. | Else an opened message is closed after scrolling, or another one is open. | none |
| VoiceOver, text size, bars in the list | The cells are read in the order of the rows; the data source's order is the visual order, and a cell is one container whose parts are read inside it. VoiceOver's page scroll counts as the person's move. The bars get the system's edge effect: the collection view is the content scroll view of its screen at the top and bottom edge, and the bottom stack is a scroll edge container over it. A tap on the status bar goes to the top. | A list of our own must give back what a system list has for nothing. | none |
| How prose is drawn | One row and one cell per Markdown block (`p:<item>:<n>`), each one SwiftUI `Text` built from `InlineRun`s as an `AttributedString`, a list, a table or a code block. Blocks before `StreamingMarkdown.finalCount` are final and carry their value; only a block that can still change reads the live text (`SessionFeed.block(of:)`). A new block is a new row, so rows are derived when a block begins or ends, not per word. Copy, Select text and Share act on the whole message from any block (`SessionFeed.messageText`). | An answer can be many screens long: as one cell every word would lay out all of it, and there would be no line in it to hold on to. A block is also the natural unit for VoiceOver. | Measured layout cost of long answers on a device. |
| How text is selected | Long press on a message: Copy, Copy as Markdown, Select text, Share. "Select text" opens a sheet with a read-only `UITextView` (range handles, Look Up, Translate). Code blocks and commands have their own Copy. | `Text.textSelection` on iOS copies everything and has no handles. One 30-line UIKit file with a SwiftUI fallback. | SwiftUI gains range selection for `Text`. |
| Changes for very large diffs | A `List` (it recycles rows) with one section per file and sticky headers. Lines wrap. A file's patch is fetched when its header first appears and only if the file is unfolded. Files with more than 400 changed lines, and generated files, start folded. A file with more than 5,000 changed lines shows counts only. The bridge cuts a patch at 192 KiB and says so; the cut is shown. | Bounded by construction: at most 192 KiB per file on screen, nothing fetched for folded files. Wrapping makes every line its own lazy row; a file that scrolls sideways as one block would be one non-lazy view per file. Measured: from building the model to the first rows of a 5,000-line file 0.6 s, against 0.37 s for home. | `DiffProbeTests` (one open file with 5,000 changed lines, the most the view draws, compared with a small diff on the same machine) shows blank rows, hitches or a slow first frame: a collection view host. |
| Where reduction and derivation run | On the main actor (I2). | Measured cost under a millisecond. | Device profiling. |
| How often the screen updates | Once per received frame. A frame's events are applied together; rows are derived once, and only if the frame changed structure. A text delta touches one `LiveText`, so one row redraws; when it begins or ends a Markdown block, the rows are derived once more. The bridge sends at most 20 deltas a second per item. A long open block (tail above 8 KiB) is parsed at most 5 times a second (`LiveText`). | Measured: 2,000 deltas, zero invalidations of the row list. | none |
| How many sockets | One per paired computer, all at once while in front (I3). | Home shows all computers. | See I3. |
| Module cut | Six targets: `ClawdexDomain`, `ClawdexText`, `ClawdexWire`, `ClawdexEngine`, `ClawdexDemo`, `ClawdexKit` (section 3). The engine cannot import the wire module; the compiler enforces it. | Wire names live in one module and the compiler proves it. With fewer targets that would be left to discipline. | none |
| Voice | First version, as today: the microphone button records, the computer transcribes, the text lands in the draft. The button shows only when the bridge offers transcription. Cancel is new. On-device recognition later. | Server transcription exists although the keyboard's dictation key was always there, so the two are not equal to the people who use it. Keeping it costs one 60-line recorder file; the rest is a pure state machine. Rejected: the keyboard's dictation key alone; on-device recognition now, which cannot be tested without a device. | On-device recognition does better in a trial on a phone. |
| Prompt library | First version: list, search, add, edit, delete, reorder; the first three are "Start with" in New session. Imported. | People have prompts. Plain SwiftUI. | none |
| Pinned folders, pinned sessions | First version. Pinned folders lead the project chips of New session. Pinned sessions form a "Pinned" section on home. Both imported. | People pin today. Phone-only state, one rule in `HomeSections`. | none |
| Web preview | First version, reduced: a sheet lists the web servers the bridge finds, a field takes a port, the preview opens in Safari. A `localhost` link in a message does the same. Desktop viewport sizes later. | Keeps "see my dev server from the phone" for three calls and one sheet, with no web view. | Owners of the feature ask for the desktop sizes. |
| Terminal | Later. | Not reachable in today's app. | none |
| Approval default, new installs | The phone names no mode unless the person chose a kind under Settings. Each agent starts new sessions the way it is set up on the computer, and New session shows that mode before the first message: the bridge names it in `agents.options`. Settings offers "Agent's default" (the default), "Ask first", "Auto", "Full access"; the last three pick the agent's mode of that kind, or its next more careful one. The mode New session shows is the mode that is sent, so a session never starts with more access than the phone showed (6.4). | Modes belong to agents, and not every agent has an "ask" mode, so the phone cannot promise one. It can promise to show what will happen. | Agents start shipping with full access as their own default. |
| Approval default, people who update | Who had chosen "Normal" keeps being asked ("Ask first"). Who ran without approvals (the old default) answers one question on the Import screen: Ask first, Auto, or Full access "as before". Nothing is preselected. | They never chose; now they do, once, knowingly. A silent switch to asking stalls unattended runs; a silent keep hides the risk. | No question is wanted: preselect "Full access" and show one line. |
| Sheets | One stack, `Router.sheets`. The root view presents level 0; the content of level n presents level n + 1 (`sheetLevel`). `present` adds a level, `show` changes the lowest level from one sheet to another in one step, and closing cuts the stack at that level. `.sheet(` is written in one file; a source rule keeps it so. What is a step of one task is pushed inside its sheet. | Measured on iPhone and iPad: a stack works. One sheet whose item goes to nil and then to the next route while it slides away shows the new content in the old sheet, with the old state; a direct change from A to B is fine, and so is opening from `onDismiss`. No view ever has two sheets to present. | none |
| Root screens' header | `RootHeader` in `safeAreaBar(edge: .top)`, the navigation bar hidden on root screens. Pushed screens and sheets keep the system bar with its inline title. | On simulators the system bar drew the mark and not the leading title beside it. | The header misbehaves with the scroll edge on a device (assumption: not measured): `.toolbarTitleDisplayMode(.inlineLarge)` with the mark as a bar item. |
| Request cards | A card takes at most 70% of the thread's room between the top bar and the keyboard or bottom edge (`RequestRules.cardShare`); what is taller scrolls inside the card as one piece. Every card draws a hairline. | Seen on simulators: at the largest text size a card left the thread 0 pt, and in light mode a card without a hairline has no edge. One limit at every text size is one rule. | none |
| Long runs | A running fold shows its newest 8 steps under one row that names how many came before; the person's last tap on a fold always wins (`FoldChoices`). | A run of 300 steps must not be 300 rows that move while it works, and a fold the person opened must not close by itself. | none |
| The composer's chip | The agent's mark always; the mode when it is not the agent's most careful one, full access always; model and effort when there is room; a context ring from 80% (`ComposerRules.chip`). The options chosen last per computer and agent are kept and shown in New session; the mode is not (it comes from the setting or the computer). | What a person needs before Send is which agent, and whether it may act unasked. | none |
| Agent marks | Four bundled single-colour marks (`codex`, `opencode`, `claude`, `cursor`) chosen by the bridge's `iconKey`; any other agent shows two letters (`AgentBadge`). | No screen has a case for one agent or assumes how many there are. | none |
| Leaving the foreground | No timer. On leaving: tell every bridge that the phone is away, save, close the sockets, all inside one background task. On return: reconnect; a link that is still open is asked `SetPresence` and has 3 s to answer (`Backoff.returnAnswerSeconds`). | Measured: a frame sent on entering the background arrives; a sleeping timer fires only on return; a server that went silent is found only by a request of our own with a time limit. | A real phone suspends later than the simulator and keeps sockets usable: nothing to change, the answer decides. |
| Keep-alive | The contract's: the app pings every 20 s and treats 10 s without the pong as a dead socket. `sendPing` is called in one file, which resumes its caller once. | `URLSessionWebSocketTask` does not show the bridge's pings. Measured: the handler of `sendPing` is called twice when a socket is cancelled with a ping outstanding, which would crash a plain continuation. | none |

## 3. Module map

One package, `apps/ios/Packages/ClawdexKit`, six library targets, one product. The dependency lists in `Package.swift` are the import rules; do not widen them.

| Target | May import | Holds | Must never hold |
|---|---|---|---|
| `ClawdexDomain` | Foundation | The app's own model (section 4). The link protocol: `BridgeLink`, `BridgeLinkFactory`, `BridgeCall` and the 36 calls, `LinkEvent`, `FeedEvent`, `Hello`. Protocols for what only the app target can do (`SecretStore`, `FileStore`, `PushService`, `VoiceRecorder`, ...). `AppSettings`. Design tokens. | A wire name. A rule that needs another module. |
| `ClawdexText` | Foundation, `Markdown` | `MarkdownBlock`, `MarkdownParser`, `StreamingMarkdown`, `CodeLexer`, `UnifiedDiff`, `AnsiText`, `CommandLabel`. | Domain types. It knows nothing about sessions. |
| `ClawdexWire` | `ClawdexDomain` | The codec of the contract, the socket, the handshake and its failure classes, HTTP, `PairingPayload`, `PushPayload`, `ExpoPushRelay`, `LegacyUpdater`. **The only code that knows a wire name.** | Stores, screens, copy. |
| `ClawdexEngine` | `ClawdexDomain`, `ClawdexText` | Stores (`AppModel`, `ComputerStore`, `SessionFeed`, `HomeStore`, `ChangesStore`, `OutboxStore`, ...), machines (`ConnectionMachine`, `PairingFlow`), rules (`TimelineDeriver`, `HomeSections`, `StatusSlot`, `ComposerRules`, `RequestRules`, `PushRules`, `Outbox`, `ChangesRules`), `Wording`, `Storage`, `LegacyImport`, `Router`, `ShellLayout`. | `import ClawdexWire`. |
| `ClawdexDemo` | Domain, Text, Engine | `DemoFixtures` (the sample world), `DemoScene` (44 screen states), `ScriptedLink` (a bridge in memory). | Wire names. |
| `ClawdexKit` | all five | `@_exported import` of the five, and `LiveLinks`, the one type that needs both Wire and Demo. | Anything else. |

The three large classes of the engine are one class each with their jobs in extension files: `AppModel` (`AppLaunch.swift`, `AppLife.swift`, `AppImport.swift`, `AppComputers.swift`, `AppSessions.swift`, `AppPush.swift`, `OutboxDrain.swift`, `ChangesActions.swift`), `ComputerStore` (`LinkPerform.swift`, `LinkActions.swift`) and `SessionFeed` (`FeedLife.swift`, `FeedPages.swift`, `FeedActions.swift`). What such a file keeps between calls is a struct it declares itself (`LinkWork`, `FeedLifeWork`, ...), so a job never needs a new stored property in the class. The codec is `WireCodec`, in parts: `WireRequests.swift` (what a call sends), `WireSessions.swift` and `WireObjects.swift` (the contract's objects and its error), `WireReplies.swift` (answers and the hello), `WireEvents.swift` (what the bridge pushes). The codec also keeps the revisions a link has seen (`WireRevisions`) and names the fields of the cursors it hands out (`CursorField`); the link in `WireLink.swift` only carries them.

The app target imports `ClawdexKit` and SwiftUI. Its folders, one part of the app each:

| Folder | Holds |
|---|---|
| `Clawdex/App` | `RootView` (the root of the sheet stack, and the one file that writes `.sheet(`), `LiveEnvironment` (the one place that names concrete services) |
| `Clawdex/Design` | `Theme` (`cx` colours, `cxGlass`), `Typography`, `Brand` (mark, ring), `Components`, `AccessID` |
| `Clawdex/Shell` | `RootShell`, `PhoneShell`, `PaneShell`, `Dock`, `SidebarFoot`, `RouteView`, `SheetHost` |
| `Clawdex/Home`, `Thread`, `Composer`, `Requests`, `Changes`, `NewSession`, `Computers`, `Onboarding`, `Settings` | One feature each |
| `Clawdex/Platform` | Every use of an Apple-only framework, one small file each (section 5.3) |
| `Tools` | `check-sources.sh` (the source rules, run by CI), `release.sh`, `simulator.sh`, `screenshots.sh` |

Why the engine may not see the wire: when the contract changes, the compiler proves that nothing outside `ClawdexWire` has to move. The engine and the demo talk to a bridge only through `BridgeLink.call(_:)` with a `BridgeCall` value and through `LinkEvent`.

## 4. Domain model

All types are `Sendable` values in `ClawdexDomain`. Ids are typed strings (`Identifier<Scope>`) and opaque. Dates are on the phone's clock: the wire module shifts bridge times by the offset measured at the handshake.

| Type | What it is | Replaced how |
|---|---|---|
| `Computer`, `Endpoint` | A paired bridge and its addresses. Two pairings that reach the same `bridgeID` are one computer with two endpoints. | Edited on the phone only |
| `BridgeInfo`, `BridgeLimits`, `BridgeFeature`, `BridgeStatus` | What a bridge says about itself: ids, version, root, optional features (`git`, `terminal`, `voice`, `preview`, `push`, `update`), limits, update state. | Whole, per handshake or event |
| `Agent`, `AgentBadge`, `AgentProblem`, `AgentFix`, `SignInMethod`, `AgentQuota` | An agent's state, its mark, the one thing that fixes it, ways to sign in, usage limits; whether the bridge has read its sessions yet (`isListed`). | Whole list per event |
| `SessionSummary` | One row of a computer's index: title, folder, `phase` (needsApproval, needsAnswer, working, failed, idle), since when, when the run started (`turnSince`), how the last run ended (`lastTurn`), unread, counts of open requests and queued messages, preview, origin, lock. | Whole row |
| `SessionHead` | What only an open session needs: the agent's options and commands, abilities (`can`), context usage, the bridge's queue and its hold, history state. | Whole |
| `Turn`, `TurnError` | One run: origin, state, start, end, end reason, error, the phone's message id, the final answer's item, the number of steps, changed files (a file may have no diff). | Whole, by id |
| `Item`, `ItemContent` | One entry of the timeline: `user`, `assistant`, `thought`, `tool(ToolCall)`, `plan(Plan)`, `request(Request)`, `notice(Notice)`, `unknown`. Text is on the item, with its full length in bytes. `seq` is its place in the session. | Whole, by id; ordered by `seq`; text and output also grow by delta |
| `Request`, `RequestBody`, `RequestOption`, `QuestionField` | An approval, plan review, question or sign-in. Options are the agent's own, with a `kind` for the look and `endsTurn` for the caption; `declineEndsTurn` says what declining a question does. | Whole, by id; never from closed back to open |
| `SessionOption`, `OptionChoice`, `AccessTier`, `SlashCommand`, `SessionControls` | The agent's own settings, as descriptors. `access` marks modes that change how much the agent may do unasked. `startMode` is the mode a new session gets when the phone names none. | Whole |
| `ChangeSet`, `ChangedFile`, `FileDiff`, `ChangeScope` | Git's status of a folder (branch, upstream, remote, detached head, ahead and behind), or the files of one run; one file's unified patch. | Whole |
| `Cursor` | Position data owned by the wire module (bridge instance, revision counters). The engine stores it and hands it back; it never reads it. | Whole |
| `BridgeError`, `UntrustedFolder`, `LinkFailure`, `LinkState` | Every failure a call, a run or a link can end in; what the UI shows for a connection. | - |
| `AppSettings`, `SavedPrompt`, `PairingOffer`, `PushEvent` | The phone's own data. | - |

Unknown values never crash and never vanish: an unknown item kind is `ItemContent.unknown` and draws a plain row; an unknown request kind is `RequestBody.unknown`; an unknown agent state is `.unknown` (not ready); an unknown error code is `.other` and shows the bridge's sentence. The wire module does this mapping (contract, section 17).

The 36 calls are listed in `BridgeCalls.all`; `WireMethods.table` maps each to its wire methods, and a test checks that neither list forgets one.

## 5. Data flow and concurrency

### 5.1 From a frame to the screen

```
socket task (not the main actor)        main actor
----------------------------------      ---------------------------------------------------------------
receive text frame                      ComputerStore's reader: for await event in link.events()
decode JSON, map to LinkEvent     -->     .sessions / .agents / .request / .git / .bridge: replace values, refreshHome()
(one frame = one LinkEvent)               .feed(session, events): for each event FeedState.apply(event)
                                             .textOnly   -> LiveText.append(delta)        one row redraws
                                             .structure  -> after the frame: rows = TimelineDeriver.rows(state...)
                                             .reopen     -> OpenSession(have: cursor or nil)
                                          .closed(failure): ConnectionMachine.handle(.lost(failure))
```

A view reads a store; SwiftUI's observation redraws exactly the views that read what changed. `rows` is assigned only when it differs. A streaming message's row reads its `LiveText`, so text deltas never touch `rows`.

### 5.2 Rules

1. Stores are `@MainActor @Observable`. Views read them and call their methods. A view never holds a link and never builds a `BridgeCall` with a wire name in mind.
2. A link owns exactly one reader. It yields `LinkEvent`s in wire order on one `AsyncStream` and ends with `.closed`. Calls throw only `BridgeError`.
3. One reader task per computer consumes that stream on the main actor. It is the only writer of that computer's stores. It applies one event at a time; nothing is reordered or held back.
4. Engine code never calls `Date()`, `UUID()` or `Task.sleep`. It uses `AppEnvironment.now`, `newID`, `sleep`, so every machine is tested with a fake clock.
5. Files go through `FileStore` (an actor). No file is read or written on the main actor, except through `await`. Each file is saved 500 ms after its last change and at once when the app leaves the foreground.
6. Everything that crosses an actor is a `Sendable` value. There are no singletons; `AppModel` is made once and passed through the environment.
7. Every task has an owner that cancels it: a `ComputerStore` owns its reader and its retry timer; a `SessionFeed` owns its debounce tasks. `AppModel.forget` cancels a computer's tasks before it removes its data.
8. Xcode 26.6 (Swift 6.3.3) decides what compiles for the release. The package is tested with Swift 6.3 and 6.4. Do not use syntax or API that is newer than Swift 6.3 and the iOS 26.0 SDK. There is no iOS 27 code in 6.0.0.
9. A class kept in `@State` is created at the root only (`ClawdexApp`). With Xcode 26.6 an `@State` initialiser runs on every view init.
10. Timers on screen (run time, "Trying again in 8 s") are drawn by `TimelineView` in the view from a date in the store. No store changes once a second.
11. A modifier that must work while a view is empty (`background`, `task`, `onGeometryChange`) sits on a real container, never on a `Group`: SwiftUI drops an empty `Group` together with its modifiers (measured: a blank app).
12. A view whose subject can change gets that subject's id: `.id(feed.ref)` on a thread in a pane, `.id(route.id)` on a sheet's content. Then its `.task` runs again and its `@State` starts fresh.
13. A feed's raw state is not observed. Views read `rows`, `summary`, `head`, `plan` and `isStopping`, each assigned only when it differs, so a text delta never redraws the screen around its row.
14. After every `await` of `sleep`, a task checks `Task.isCancelled` before it acts.
15. A rule that a pattern can check is in `Tools/check-sources.sh` and runs in CI: Apple frameworks only in `Clawdex/Platform`; `.sheet(` only in `Clawdex/App/RootView.swift`; `sendPing` only in `URLSessionSocket.swift`; no `ignoresSafeArea(.keyboard`; no `nonisolated` notification delegate; the forms of `@State`; no `debugDescription` of a coding error in a message; the privacy manifest's entries.

### 5.3 Apple-only code

UIKit, AVFoundation, VisionKit and the like exist only on Apple's platforms. Each use has a reason, its own file in `Clawdex/Platform`, the guard `#if canImport(…)`, and another branch that is SwiftUI or does nothing. Nothing outside that folder imports such a framework; a source rule checks it.

| Type | Framework | Why SwiftUI alone cannot | Other branch |
|---|---|---|---|
| `KeychainSecretStore` (new) | Security | Tokens belong in the Keychain | `MemorySecretStore` |
| `LegacyDataReader` (new) | Security | Reads the old app's Keychain item | returns nothing |
| `PushCenter` (new) | UIKit, UserNotifications | Apple hands the device token only to the app delegate; categories and taps need the notification centre | no push |
| `PathMonitor` (new) | Network | Tells when the phone gets a network path back | always online |
| `BackgroundWork` (new) | UIKit | Asks the system for the time to finish what leaving the foreground starts | runs the work as it is |
| `QRScannerView` | VisionKit | The system scanner is a view controller | "The camera is not available" |
| `AttachmentSource` | PhotosUI, UIKit | Photo picker and camera | presents nothing |
| `PlatformImage` | ImageIO | Decode at a bounded size, re-encode as JPEG | nil |
| `SelectableText` | UIKit | Range selection | `Text.textSelection` |
| `Clipboard` | UIKit | SwiftUI cannot write the pasteboard | nothing |
| `AudioRecorder` (new) | AVFAudio | Records AAC | no recorder: the mic is not drawn |
| `StoreKitTips` (new), `reviewPrompt` | StoreKit | Products, the review request | hidden row, nothing |
| `DeviceAuthenticator` (new) | LocalAuthentication | Face ID before "always" | always true |

`LiveEnvironment` is the one place that names them. Not needed, on purpose: SafariServices (links and previews open through `openURL`), WebKit, haptics through UIKit (`sensoryFeedback`), a zoom view (`MagnifyGesture`).

## 6. State machines

Each table is event, guard, effect. The pure parts are functions in the package and are named here; code and table must agree, and tests check both.

### 6.1 Launch and life cycle (`AppModel`)

| Event | Guard | Effect |
|---|---|---|
| `start()` | always | Read `settings.json`, `computers.json`, `drafts.json`, `outbox.json`, `prompts.json`, `pins.json`. The device id is in `env.deviceID` by then: `LiveEnvironment` resolves it (`LegacyImport.deviceID`) before anything else is made. |
| | no `import-v1.json` | Run the import (6.8, `importLegacyData()`). |
| | computers exist | For each: `makeStore`, `restore()` (reads `index/<computer>.json`, so home shows saved rows in the first frame), then `handle(.start)`. `launch = .ready`, or `.imported(report)` right after an import. |
| | no computer | `launch = .firstRun`. |
| the scene's phase changes | | `phaseChanged(_:)` is the one entry. Phases are handled one after the other, in the order they arrive, so a short trip to the background can never close the links after the return. |
| phase `active` | | Every computer: `.retryNow`, which connects an idle, waiting or blocked link at once. Every computer that is online: `SetPresence(active: true)`, which also proves the link: no answer within 3 s is `.lost(.timedOut)`. When the push registration is not current (8.1), it is traded again and sent to every computer that answered. Foreground seconds count. |
| phase `background` | | Inside one background task (`env.background`), in this order: `SetPresence(active: false)` to every online computer, waiting at most 1 s for the answers, so the bridge sends pushes again at once; every changed file is written (`saveNow()` for the phone's own files, `ComputerStore.saveNow()` for each computer's index and feed snapshots); every computer gets `.stop`. There is no timer: the return sends `.retryNow`. |
| reachability says "no path" | | Every computer: `.phoneOffline`. `phoneOnline = false`. |
| reachability says "path" | | `phoneOnline = true`. Every computer: `.retryNow`. |
| `open(url)` | `PairingPayload.parse` succeeds | Present the pairing sheet with the offer; a code that holds only a key opens the form with the key filled in. Nothing connects. Any other link is ignored. |
| `open(push)` | | Wait until the launch is over. Without a paired computer for `push.bridgeID`, or without a session id: show Sessions. When the session is not in that computer's index: wait up to 10 s for its next handshake and look again; still unknown: Sessions. Else `router.open(session)`. |
| | `push.action` is allow or reject | `pushAnswer = .waiting`. Wait up to 10 s until the computer is online and the request is among its open requests. Answer with the option id the notification carried, only when `PushRules.mayAnswer` holds (8.2). Whenever no answer went out (the rule forbids it, the 10 s are over, the bridge refused), the card says "Not sent from the notification. Answer here." |
| `forget(computer)` | | `.stop`; delete its tokens, `index/`, `feeds/`, drafts, pins, outbox entries and their files; `push.unregister` is sent first if the computer is online. |

Measured on a simulator: a frame sent as the scene enters the background reaches the server within 3 ms; a sleeping timer fires only on return unless a background task holds the app; after a return a server that went silent keeps a pending `receive()` waiting for ever and is found only by a request of our own with a time limit. That is why leaving closes the links and returning proves each one.

### 6.2 Connection (`ConnectionMachine`, one per computer)

States: `idle`, `connecting(attempt)`, `online`, `waiting(retryAt, cause)`, `blocked(cause)`. Effects are carried out by `ComputerStore`.

| State | Event | Guard | Next state | Effects |
|---|---|---|---|---|
| idle | start, retryNow | | connecting(1) | open(endpoint 0) |
| not idle | start | | same | none |
| connecting | opened | | online, failures = 0 | (6.3 "handshake done") |
| connecting, online | lost(cause) | `cause.needsPerson` (unauthorized, no token, bridge too old, app too old, not a bridge) | blocked(cause) | close |
| connecting, online | lost(cause) | the computer has another endpoint not tried in this round, and cause is not phoneOffline | connecting on the next endpoint | close, open(next) |
| connecting, online | lost(phoneOffline) | | waiting(never, phoneOffline) | close |
| connecting, online | lost(cause) | otherwise | waiting(now + delay, cause) | close, schedule(delay) |
| waiting(cause not phoneOffline) | retryDue | | connecting | open |
| waiting, blocked | retryNow | | connecting | cancelSchedule, open |
| not idle, not blocked | phoneOffline | | waiting(never, phoneOffline) | cancelSchedule, close |
| any | stop | | idle | cancelSchedule, close |
| any | anything else | | same | none |

- Delay: `Backoff.delay`: 1, 2, 5, then 10 s for every later attempt, each moved by up to 20% at random (the contract's schedule).
- `retryNow` comes from: the Retry button, the app coming to the front, the phone getting a network path back. On an idle link it acts as `start`.
- What the UI shows is `TroubleDelay`: a change away from online is shown only if it still holds 0.8 s later; recovery is shown at once. A new try after a failure does not show as `connecting`: the failure stays, `ComputerStore.isRetrying` is true for at least 0.8 s, and the wait counts as due. A refused connection fails within milliseconds, so without this every page would drop its failure and get it back with each try.
- Opening a link (`BridgeLinkFactory.open`): read the address's token from the Keychain (none stored: `lost(unauthorized)`; the Keychain cannot be read: `lost(unreachable)`); socket to `/v2/rpc` under the address's base path with the bearer token; then `hello` with the stored cursor.
- A refused socket is classified by `Handshake.failure` (contract 3.3):

  | The bridge's answer | Failure |
  |---|---|
  | 401 | `unauthorized` |
  | 403 | `bridgeHasNoToken` |
  | no connection | `unreachable` |
  | no answer in time | `timedOut` |
  | any other status, and `GET /health` answers no JSON | `notABridge` |
  | any other status, and the health JSON has no `protocols` | `bridgeTooOld` |
  | any other status, and the health JSON has `protocols` | `closedByBridge`: the bridge is there, try again with the back-off |
  | `hello` answers `protocol_unsupported` | `bridgeTooOld` or `appTooOld`, by `data.side` |

  If `URLSessionWebSocketTask` does not report the status of a refused upgrade (assumption: not measured), the factory asks `GET /v2/files` without a path and reads the same answer from its status: 401 and 403 as above, 400 says the token is good, 404 leads to the health check.
- While online the link pings every 20 s (`BridgeSocket.ping()`) and gives up after 10 s without the pong: `lost(timedOut)`. The bridge pings too, but `URLSessionWebSocketTask` does not show that to the app. The system calls the handler of `sendPing` twice when a socket is cancelled with a ping outstanding (measured, 5 of 5); `URLSessionSocket.swift` resumes its caller once and is the only file that calls it.
- A call without an answer after 30 s throws `timeout`. Git over the network, a clone, a commit (its hooks may run tests) and every call that may have to start an agent (a new session, a copy, the controls of a new session, a setting, a new name, a deletion, a sign-in, a sign-out, a restart) get 190 s, because the bridge allows a cold agent 90 s to start and then 90 s to answer; Git's other calls get 40 s, because the bridge gives Git 30 s and its words should arrive. An upload and a file have no limit in all, only the HTTP layer's for a connection that stands still (`WireLimits.seconds(for:)`). A repeat of `CreateSession` or `ForkSession` carries the same id, so nothing is made twice.

The app's `hello` says what it can read (`accepts`): packed frames (`Unpacker`: one raw DEFLATE stream for the socket, unpacked by the zlib of the system) and patches, which hold only the fields of a session that changed. The wire module keeps the last detail of every open session (`WireRevisions.details`), so nothing outside it knows patches. A patch without a detail before it counts as a lost frame.

### 6.3 Handshake done, and the session feed (`ComputerStore`, `SessionFeed`)

`SessionFeed.Load`: `idle`, `loading`, `live`, `saved(at)`, `failed(copy)`, `gone`.

| Event | Guard | Effect |
|---|---|---|
| handshake done (`Hello`) | | In this order: `bridge` and `agents` replaced; the index merged (`IndexRules.merge`); `openRequests` replaced; cursor and `savedAt` stored; `index/<computer>.json` written. The address that answered gets its `lastConnectedAt` and moves to the front; `computer.bridgeID` is set. Machine `.opened`. `SetPresence(active: true)`, in Low Data Mode with `savesData`. `OpenSession` again, with its cursor, for every feed that somebody looks at. `onHello`. Then, holding nothing up: `LoadBridgeStatus`, `ListProjects`, unless this bridge answered both in the last 10 minutes. |
| | `hello.isNewInstance` (the bridge restarted) | Every feed's cursor and page cursor is void. The index is replaced, except the rows of agents whose sessions the bridge has not read yet (`Agent.isListed` is false). Those stay as unconfirmed (`ComputerStore.unconfirmed`) and are drawn as saved copies. |
| | `bridge.bridgeID` differs from the stored one | The address now reaches another bridge: drop this computer's caches first. |
| `onHello` (`AppModel.afterHandshake`) | | In this order: `computers.json` saved; a second paired computer with the same bridge id is merged into this one; entries that were `sending` wait again; after a bridge restart `Outbox.afterBridgeRestart`, and every session that has an unconfirmed entry and no feed on screen is opened once and left again; `settle` (6.4); the outbox is drained; the push registration is sent (`registerPush(with:)`, 8.1). |
| `LinkEvent.sessions` | | Rows are inserted or replaced by id; removed ids are dropped. A row that arrives is confirmed. |
| `LinkEvent.agents` | | The list is replaced. `IndexRules.settle` drops the unconfirmed rows of agents whose list has now been read. A feed whose open answered "not found" while its agent was not listed opens again. |
| `LinkEvent.request` | | Stored by id. A request that is not open is never replaced by one that is. A request that closed is reported through `onClosed`, which takes its notification away (8.2). |
| `feed.appear()` | a snapshot is on disk | Show it at once: `load = .saved(at)`. If online: `OpenSession(have: its cursor)`, the cursor only when the snapshot's `instanceID` is the current one. |
| | no snapshot | `load = .loading` (skeleton). If online: `OpenSession(have: nil)`. If not online: `.failed` with the catalogue's sentence for a computer that cannot be reached, and Retry. |
| `OpenSession` answers | a whole answer (`replaces`) whose history is ready | `FeedState.apply(opening)` replaces turns, items and the page cursor. The session's requests are replaced by the answer's (`ComputerStore.replaceRequests`). `load = .live`. Derive. |
| | a whole answer whose history is still loading, or unavailable | What the phone saved stays on screen; `head.history` says why it may be old, and the thread shows it (UI spec 5.9). After "loading" a reset follows when the bridge has read the session. |
| | a delta | Turns are stored by id, items by `FeedState.store` (below). `load = .live`. Derive. A list of options or commands that did not change is not in it (`SessionHead.omits`); the phone keeps its own. |
| | a delta for a saved copy that was cut (`FeedState.cut`) | The answer also holds the page cursor for what was cut off (`OpenSession.oldest`). Without one the session is opened again as a whole. |
| `OpenSession` throws | not found, and the session's agent is not listed yet | Not final. The feed keeps what it shows and opens again when the agent is listed. |
| | `.notFound`, `.sessionGone` | `load = .gone`. Saved rows stay readable, the composer is replaced by one line (9.2). |
| | `.folderUntrusted` | `load = .failed` with the catalogue's copy and "Trust folder": `AppModel.trustFolder`, then the feed opens again. |
| | other, saved rows on screen | `load` stays `.saved`; the banner shows the failure with Retry. |
| | other, nothing on screen | `load = .failed(copy)`. |
| `LinkEvent.feed` | `load == .live` | Apply each event with `FeedState.apply`. `.textOnly`: append to the item's `LiveText` (made on first delta). `.structure`: derive once after the frame. `.reopen(withCursor:)`: `OpenSession` again, with the cursor after lost frames, without it (state dropped) after a reset. `.position`: store the cursor. |
| an item arrives (`FeedState.store`) | the phone holds that id | Replaced in place. A copy whose text the bridge cut does not replace text the phone already holds in full (`textBytes`). |
| | a new id | Inserted by `seq`. Dropped when its `seq` is below the lowest the phone holds: it belongs to a page that is not loaded. |
| an `.item` event for an item that has a `LiveText` | item status is no longer running | The row switches to the item's whole text (one full parse); the `LiveText` is released. |
| link lost | | `load = .saved(at: now)`. Rows stay. Running rings stop (stale rule). `LiveText`s keep what arrived. |
| `feed.disappear()` | this feed is not among the three most recently shown | `LeaveSession`, write `feeds/<computer>/<session>.json` (`FeedSnapshot.trimmed`: newest 200 items, with the cursor), drop the feed's rows from memory. |
| | it is among the three | Its rows stay in memory, so coming back is instant. |
| 10 s after `feed.disappear()` | nobody looks at it, and its Changes are not open | `LeaveSession`: the computer stops sending its text. The row in the list still says how it stands. Coming back opens it with its cursor and brings what changed. |
| `loadEarlier()` | `state.earlier != nil`, online, not already loading | `LoadEarlier(page)`; `FeedState.prepend`; derive. The row the person was reading keeps its place (2.2): `isLoadingEarlier` is true from the call until the rows are in `rows`. A page is not a cut: an item the phone already holds is kept. On `.cursorExpired` the page cursor is dropped and the session is opened again; nothing is shown. |
| the thread is on screen (`SessionFeed.isOnScreen`) | `summary.unread`, online | `MarkSeen`: once when the thread comes on screen, then after each run that ends and each request that opens, at most every 2 s. The session's notifications are taken away (8.2). In the background nothing is sent: the links are closed. |
| every structural change | | Save the snapshot at most every 5 s, and when the app leaves the front (`SessionFeed.saveSnapshot()`). |

The store applies a hello and then calls `onHello`. What concerns the phone's own state happens there, in `AppModel`: the outbox, the push registration, merging computers. The store itself never touches the outbox, drafts, pins or settings.

One limit is known: an item event that is dropped because its `seq` lies below the loaded window, while that older page is on its way, can leave an older copy of the item on screen until the session is opened again. The wire module checks the revision chain of every event and asks for a reopen when it breaks, so this needs a page request and an event for the same old item to cross.

### 6.4 Outbox (`OutboxStore`, `Outbox`)

Every message the person sends goes through the outbox, online or not: it is on disk before the bubble shows, and its id is the client message id the bridge de-duplicates on. Entry states: `waiting`, `sending`, `queuedOnBridge`, `unconfirmed`, `failed(copy)`. An entry also knows whether it ever went out (`tried`).

Two rules stand above the table. Nothing is sent again by itself after a failure that is not a lost link. And the phone never decides alone what became of a message: it asks the bridge, whose answer to a repeated id says so.

| Event | Guard | Next | Effect |
|---|---|---|---|
| Send tapped | `Outbox.refusal` is nil | waiting | Entry and attachment bytes written; composer emptied, draft removed; the bubble shows (`m:<id>`). Then "drain". For a new session the entry carries its `create` plan (`NewSessionPlan`: agent, folder, options, and whether New session showed the mode, `modeShown`) and a client-made session id; `Outbox.placeholder` gives that session a row and a thread at once (`ComputerStore.pending`). |
| Send tapped | refusal | - | The sentence shows under the composer. The text stays. |
| drain (after an add, a handshake, a receipt, Retry, Start) | entry is in `Outbox.ready` (computer online, oldest of its session, state waiting) | sending | Upload each attachment that has no upload yet (`UploadFile`, id = attachment id) and keep the id the computer answers (`OutboxAttachment.upload`); the message names that id, never the phone's. Then `CreateSession(first:)` for a new session, else `SendMessage` with `force` as stored. The entry is marked `tried`. |
| drain, the entry creates a session | `Outbox.start` answers `.ask`: the plan did not show the mode (it was written offline, before the agent's options were known) | failed(copy, Start) | The options are read now (`LoadControls`). The bubble says what the session would start with: "This session starts in <mode> on <computer>.", "<Agent> chooses the mode when this session starts on <computer>.", or "<Agent> on <computer> does not say which mode a new session gets." The mode that sentence names is written into the plan. "Start" (`AppModel.startHeld`) marks the plan as shown and drains. |
| drain | `Outbox.isStale`: the entry went out before and is older than the bridge remembers message ids (`BridgeLimits.messageIDLifetime`, a day) | failed("This message waited too long to be sent again by itself.", Retry), under a new id | The bridge could no longer tell this repeat from a new message. |
| drain | an attachment's bytes are no longer on the phone | failed("An attachment of this message is no longer on this phone.") | Nothing is sent. Edit and Delete remain. |
| receipt `started` or `steered` | | removed | Attachment bytes deleted. The item arrives through events and takes over the row (same id). |
| receipt `queued` | | queuedOnBridge | The bubble says "Queued". |
| receipt `removed` | | failed("Removed from the queue on another device.", Retry), under a new id (`OutboxStore.renew`) | The repeat of a message that somebody took out of the bridge's queue. |
| the session's state arrives: an `OpenSession` answer, or a session event that takes ids out of the queue (`Outbox.afterSessionState`) | a run or a user item carries the id | removed | It was sent. |
| | the queue holds the id | queuedOnBridge | |
| | `unconfirmed`, and neither | failed("Not sent. The bridge restarted first.", Retry) | |
| | `queuedOnBridge`, and neither | waiting | The send is repeated with the same id; the receipt says what became of it. |
| call throws | `.offline`, `.timeout`, `.shuttingDown` | waiting | Sent again after the next handshake, same id. When the link is still up (a timeout, a bridge that is shutting down) the engine drops it, so the next try follows a handshake and never loops. |
| call throws | `.folderUntrusted` | failed(copy, Trust folder) | `AppModel.trustFolder`, then the entry waits again. |
| call throws | anything else | failed(copy) | `Wording.failure` gives the sentence and the action (9.2). A failure the bridge calls retryable gets Retry when the catalogue names no action. |
| link lost | sending | waiting | |
| handshake with a new bridge instance | queuedOnBridge | unconfirmed | `Outbox.afterBridgeRestart`. The bridge lost its queue but remembers what it started; the session's state decides (above). Drawn as waiting. |
| Retry / Send anyway | failed | waiting (`force` set for Send anyway) | drain |
| "Try again" on a failed run | | a new entry | The run's message is sent again under a new id. A repeat of the old id would only be answered with the old result. |
| Edit | waiting, failed | removed | `AppModel.editWaiting`: text and attachments (with their bytes) go back into the composer, in front of anything typed since. |
| Edit | queuedOnBridge | removed, if the bridge still had it | `AppModel.editQueued`: `EditQueue(.remove)` first. Only when the answer says it was removed does the message come back into the composer. Otherwise the bubble stays: "This message has already started." |
| Delete | waiting, failed | removed | `AppModel.deleteWaiting`: the entry and its attachment bytes are deleted. |
| Edit or Delete | the entry was to create its session | | `OutboxStore.withdraw`: the plan passes to the oldest other message waiting for that session. With none left the session never existed: its thread closes, and Edit opens New session again with the same computer, folder and text. |
| new session created (`SessionCreated`) | entry had `create` | | The session's real id replaces the client id in the entry, in drafts and in the routes and sheets on screen (`Router.replace`). The thread shows the mode the session really has. |

**A session starts as shown, or not at all.** `SessionControls.initialMode` picks what New session shows: the kind the person set for new sessions, when the agent has a mode of that kind or a more careful one; else the mode the bridge names for a new session in that folder (`agents.options`, `start.mode`); else nothing, and the sheet says that the agent chooses. What the sheet showed is sent as `options.mode` with `session.create`; if the agent refuses it, nothing is created and the bubble says so. The phone never picks full access by itself.

Approval and question answers never enter the outbox. A late "allow" could approve something stale.

### 6.5 Composer (`ComposerModel`, `ComposerRules`)

| Event | Guard | Effect |
|---|---|---|
| text changes | | `trigger = ComposerRules.trigger(in:)`. Draft saved after 500 ms. Above 200,000 bytes: notice "This message is too long." and send is disabled. |
| trigger is `.mention(query)` | online | After 150 ms without typing: `SearchFiles(cwd, query, limit 8)`; results are `suggestions`. A folder's path ends in `/` and is mentioned as it is. Offline: no list. |
| trigger is `.command(query)` | | `suggestions` = the session's commands whose name starts with `query`. |
| suggestion picked | | `ComposerRules.completing`; a mention also records the path, so it is sent as a file reference. |
| attachment picked | fewer than 8, each within `Outbox.maxAttachmentBytes` | Images go through `ImageRules.plan` (kept, or JPEG at 2,048 px). A chip appears. Refused otherwise, with "A message can carry 8 attachments." or "<name> is larger than 20 MB." |
| Send (button `.send`) | `hasDraft`, `can.send` | 6.4. A run in progress makes no difference here: the bridge queues. |
| Send (button `.queue`) | computer not online | 6.4; the entry waits. |
| long press on Send | a run is in progress and `can.steer` | Menu: "Send now" (`SendIntent.steer`), "Queue" (`.queue`). |
| Stop (button `.stop`, or the stop accessory) | run in progress, `can.stop`, online | `StopTurn`. The ring keeps turning with "Stopping" until the turn ends. |
| | less than 0.6 s since the last send (`ComposerRules.stopGuard`) | The circle is disabled, not Stop: a double tap on Send never stops the run it started. |
| microphone | bridge has `voice`, online, state idle | `recorder.start()`: `voice = .recording(since: now)`. Permission refused: `.failed("Microphone access is off. Allow it in Settings.")`. |
| stop recording | at least 1 s recorded | `voice = .transcribing`; `UploadFile` (audio), `Transcribe`; the text is appended to the draft after a space; `.idle`. |
| stop recording | under 1 s | `.failed("That was too short. Tap, speak, tap again.")` for 4 s. |
| cancel recording | | `recorder.cancel()`; `.idle`; nothing is uploaded. |
| transcription throws | | `.failed(sentence)` for 4 s. `.transcriptionUnavailable` also hides the microphone for that computer until its next handshake. |

Four pure functions decide what the bar shows:

| Function | Rule |
|---|---|
| `ComposerRules.button` | First match wins. No draft, a run in progress, stopping allowed, online: `.stop`, or `.disabled` inside the stop guard. No draft: `.disabled`. Sending not allowed: `.disabled`. Computer not online: `.queue`. Else `.send`. |
| `ComposerRules.accessory` | A draft while a run is in progress: `.stop` (Send queues, this stops). Voice offered, online, text below the accessibility sizes: `.mic`. Else nothing. Whenever voice is offered and the microphone is not drawn, the plus menu has "Record a voice message". |
| `ComposerRules.chip` | Beside the agent's mark: the mode's name when it is not the agent's most careful one (its first mode of kind "ask"; without kinds, its first mode), and always for full access; model and effort for the view to show when there is room; the used share of the context window from 80% on. |
| `ComposerRules.placeholder` | "Message <Agent>"; "Message" for a name longer than 18 characters; "Answer above, or write what to do next" while a request is open. |

### 6.6 Request card (`SessionFeed`, `RequestRules`)

The card shows the oldest open request of the session. Requests come from `ComputerStore.openRequests`, which the handshake fills, `LinkEvent.request` keeps current and every whole `OpenSession` answer corrects for its session. So a request that opened while the app was closed is there after the next handshake.

| Event | Guard | Effect |
|---|---|---|
| a request of this session becomes the oldest open one | | `arrivedAt[id] = now` (`SessionFeed.requestsChanged()`, called by the store when its requests change and when the thread comes on screen). The card moves in. Warning haptic. VoiceOver announcement. |
| tap on a choice | less than 0.4 s since `arrivedAt` (`RequestRules.tapGuard`) | Ignored. |
| | computer not online | Not possible: choices are replaced by "Reconnect to answer. The agent is waiting on <computer>." |
| | choice is "allow always" and the setting is on (`RequestRules.needsDeviceAuth`) | `DeviceAuth.confirm`; go on only when it returns true. |
| | otherwise | `answering = id`; that button shows the ring, the others are disabled; `AnswerRequest`. |
| answer returns | `applied` | The card leaves. The closed row comes from the item event. |
| | not `applied` | The card leaves. The closed row says who answered (`RequestRules.closedText`). |
| answer throws | | `answering = nil`; `answerFailure` shows under the choices; choices are enabled again. Never retried by itself. |
| `LinkEvent.request` with a state that is not open | | Removed from `openRequests`; the card leaves; the next oldest request shows with its own 0.4 s guard. |
| question: "Send answer" | `RequestRules.canSend` | `AnswerRequest(.answers)` with `RequestRules.payload`: only fields that hold a value. Nothing is split on commas. |
| question: last button | | `AnswerRequest(.decline)`. `RequestRules.decline` names it by what the agent says declining does: "Decline" with "Ends the run"; "Skip"; or "Skip" with "May end the run" when the agent does not say. |
| sign-in card: "Sign in" | | Opens the sign-in sheet (`Router.present`). |
| sign-in card: "Not now", or the sheet's Cancel | | `AnswerRequest(.cancel)`. |
| an answer chosen on a notification is on its way (`AppModel.pushAnswer`) | `.waiting` | The card shows the ring and what was chosen. |
| | `.failed(sentence)` | The sentence shows above the choices, which work as usual. |

A plan to review is a request like any other; its card shows the plan as the agent wrote it and the agent's own choices.

### 6.7 Pairing (`PairingFlow`, `PairingRules`)

States: `idle`, `notClawdex`, `keyOnly(token)`, `offer`, `checking`, `failed(lines)`, `paired`.

| State | Event | Guard | Next | Effect |
|---|---|---|---|---|
| idle | `received(payload)` | `PairingPayload.parse` gives an offer | offer | The card rises. Nothing connects. |
| idle | `received(payload)` | the code holds the pairing key and no address | keyOnly | The by-hand form shows with the key filled in and the cursor in Address: "This code has the pairing key only. Enter the computer's address." |
| idle | `received(payload)` | not ours | notClawdex | "That code is not from Clawdex." The scanner goes on after 1.2 s (`reset`). |
| offer, failed | `confirm()` | | checking | Open a link to the offer's address with its token. |
| checking | fails | `.unreachable`, the address is local, less than 20 s since `confirm` | checking | Wait 2 s and try again. iOS may still be showing its Local Network question. |
| checking | fails | otherwise | failed | `PairingRules.lines(for:)`: five checks, the failing one with its sentence. Try again, Copy details; "Update bridge" when the bridge is too old. A local address that does not answer also names the Local Network switch and offers "Open Settings": iOS reports a refused local network as no answer. |
| checking | handshake done | a paired computer has the same `bridgeID` | paired | The address is added to that computer (newest first) and the token replaced. No duplicate. |
| checking | handshake done | 8 computers are paired (`PairingRules.maxComputers`) | failed | "Eight computers are paired. Forget one first." (`PairingRules.full`; the list of checks is empty) |
| checking | handshake done | otherwise | paired | Computer stored (name: the bridge's, else the offer's, else the host). Token in the Keychain. The pairing link is closed and the computer's own connection starts at once (`.start`). The sample computer goes away when samples were on. |
| failed, notClawdex | `reset()` | | idle | |

What counts as a pairing code is the contract's (section 2.1) and lives in `PairingPayload` in the wire module: the keys, the accepted values of `type`, the `clawdex:` link form. An address without a scheme gets `http://`; trailing slashes go; a path stays as a prefix, so a bridge behind a reverse proxy at `https://host/clawdex` is reached at `https://host/clawdex/v2/rpc` (`WireURL`).

A plain `http` or `ws` address whose host is neither local nor Tailscale (`PairingOffer.network == .other`) gets one more line on the card before `confirm`: "This address is not on a private network. Anyone between this phone and the computer can read the traffic." iOS itself would connect without a word (measured).

Two computers that turn out to be one bridge (an import of two profiles for the same computer, or an address typed twice) are merged after the handshake that shows it: one computer keeps both addresses, the newest first.

**Folder trust.** A folder that carries its own agent settings must be trusted on its computer before an agent runs there; a cloned repository could otherwise run a command. The bridge answers `.folderUntrusted` with the folder and the files that carry the settings (`UntrustedFolder`). The app shows them with "Trust folder" (`AppModel.trustFolder`: `TrustFolder`, then the refused step again) wherever the refusal arrives: New session, a waiting first message, a thread that is opening.

### 6.8 Import from the old app (`LegacyImport`)

| Step | Guard | Effect |
|---|---|---|
| read | `LegacyImport.read` throws (Keychain locked since restart) | Nothing is written. The launch goes on as if nothing were there. The next launch tries again. |
| read | returns nil (no old data) | Write `import-v1.json` with zeros. `launch` follows 6.1. |
| read | old settings exist but no profile could be read | Do **not** write the record. First run shows one extra line (`AppModel.lostPairing`, `LegacyImport.lostPairingNote`): "If you had paired a computer before: its saved pairing could not be read. Pair it again." The next launch tries again, until a computer is paired by hand, which writes the record. |
| read | profiles found | `LegacyImport.plan`: one computer per profile (the active one first, at most 8; two profiles with the same address and key are one computer), tokens to the Keychain, settings, prompts, drafts, pins. Write everything, then the record last. `launch = .imported(report)`. |
| Import screen, Continue | `report.needsAccessChoice` and nothing chosen | The button is disabled. |
| Import screen, Continue | | `settings.newSessionAccess` = the answer (if asked). `launch = .ready`. Connect. |

The old Keychain item and the old files are never changed or deleted. Details and file shapes: section 12.

### 6.9 Changes (`ChangesStore`, `ChangesRules`, `AppModel.performChanges`)

One store per Changes view. Its scope is the folder's uncommitted changes, or the files of one run.

| Action | Calls | Then |
|---|---|---|
| reload, or a change of scope | Uncommitted: `LoadChanges(cwd)`. One run: `Turn.files` from the feed, no call. | The list is replaced. Folds and viewed marks of files that are still there stay. |
| a file's header comes into view | Uncommitted: `LoadFileDiff`. One run: `SessionFeed.patch(of:path:)`. | The text goes through `UnifiedDiff.parse`. A file above 5,000 changed lines (`ChangesRules.summaryAbove`) is never read; it shows its counts. A file the agent reported without a diff shows "No diff". |
| Commit | `RunGit`: stage and unstage until Git's staging matches the checked files, then `commit`, then `push` for "Commit and push". | Stops at the first step Git refuses. |
| Push, Pull, Fetch | `RunGit`. Pull is fast-forward only. | Push is offered when `ChangeSet.canPush` holds, Pull when `canPull` does: not on a detached head, not without a remote. A branch without an upstream is pushed as "Publish branch". |
| Switch branch | `ListBranches` for the sheet, `RunGit(.switchBranch)`. | |
| Discard one file | `RunGit(.discard)` after the view asked. It cannot be undone. | |
| Viewed | none | `viewed.json` (section 7): a file stays viewed while its counts are the same. |

Rules for all of them. A Git command that fails is an answer, not an error: `lastFailure` holds Git's own words, shown in a mono box until the next action. Success sets `lastResult` ("Committed 3 files", "Pushed", "Switched to main") and reloads. Offline nothing is queued: `lastFailure` is the catalogue's sentence. "Ask about this line" puts `ChangesRules.quote` into the session's composer.

## 7. Persistence

JSON, UTF-8, keys sorted, written atomically (temporary file, then rename) by `DiskFileStore`. Dates are milliseconds since 1970 (`Storage.encoder`). Except `settings.json`, every file is `{"v":1,"data":…}` (`Stored<Value>`). A file that does not decode is renamed to `<name>.bad` and the app goes on with defaults; a cache file is simply deleted. Paths come from `Storage` only.

**Application Support/Clawdex**: what the person would miss. Backed up.

| File | Content | Cap | Written |
|---|---|---|---|
| `settings.json` | `AppSettings` (carries `version`; unknown keys ignored, missing keys default). Also what New session offers first: the last computer and agent, and the options chosen last per computer and agent. Never a mode. | 16 KiB | 500 ms after a change |
| `computers.json` | `[Computer]` with endpoints; no token | 8 computers | on change |
| `drafts.json` | `[String: String]`: key `<computer>/<session>` or `new` | 200 entries, 32 KiB each; the oldest goes first | 500 ms after the last keystroke |
| `outbox.json` | `[OutboxEntry]`, each with its state, whether it ever went out, and for a first message the plan of its session | 50 entries | before the bubble shows |
| `outbox-files/<attachment id>` | attachment bytes until the message is accepted | 20 MiB each, 100 MiB together | with the entry |
| `prompts.json` | `[SavedPrompt]` | 200 | on change |
| `pins.json` | `[String]`: pinned sessions as `<computer>/<session>`, newest first | 100 | on change |
| `viewed.json` | `{"<computer>/<cwd>": {"<path>": "<additions>-<deletions>"}}`: a file stays "viewed" while its counts are the same | 500 paths; the folder touched longest ago goes first | on change |
| `push.json` | `{apnsToken, relayToken, exchangedAt}` | - | after an exchange |
| `import-v1.json` | `ImportReport`. Its presence means the import ran. | - | once |

**Caches/Clawdex**: what the bridge can give again. Not backed up; iOS may delete it.

| File | Content | Cap | Written |
|---|---|---|---|
| `index/<computer>.json` | `IndexSnapshot`: bridge id, cursor, `savedAt`, `BridgeInfo`, agents, session rows, folders, the bridge's status | 500 rows | after a handshake and at most every 2 s on change |
| `feeds/<computer>/<session>.json` | `FeedSnapshot`: bridge id, instance id, `savedAt`, `FeedState` cut to the newest 200 items | 256 KiB a file (older items are dropped until it fits); 40 files and 20 MiB together, least recently written first | at most every 5 s on change, and on leaving the front |
| `kept/<computer>/<digest of the key>` | `KeptFiles`: one line of JSON (key, the bridge's tag, version, type), then the bytes. Previews and originals of files, photos this phone sent, pictures of drawn pages, texts and diffs of steps that are over, the controls of a new session | 100 MB for all of `kept`, least recently used first; 20 MB a file | on download, or when it was made |
| `kept/web/<digest of the address>` | the libraries that pages load | in the same 100 MB; loaded again after 30 days | on download |

A copy with the version that is wanted is shown without asking. Else the bridge is asked with the tag of the copy (`If-None-Match`), and an unchanged file is not sent again. Without an answer the copy is shown. Everything of a computer goes when the computer is removed; "Clear" in Settings removes the copies and the saved sessions of all.

**Keychain** (`KeychainSecretStore` (new), generic passwords, `AfterFirstUnlockThisDeviceOnly`, not synchronised):

| Key | Service | Account |
|---|---|---|
| `SecretKey.token(computer, endpoint)` | `clawdex.bridge-token` | `<computer id>/<endpoint id>` |
| `SecretKey.deviceID` | `clawdex.device` | `id` |

The old app's item (`clawdex.bridge-profiles.v1`) is read once and left as it is.

Who owns which fact:

| Fact | Owner | On the phone |
|---|---|---|
| Timeline, runs, requests, queue, index, unread, archived | bridge | a cache; safe to delete |
| Draft, message waiting to be sent, pins, viewed marks, folds | phone | the only copy |
| Settings, prompts | phone | the only copy |
| Computers and tokens | phone | the only copy |

## 8. Push, notification actions, links, purchases

### 8.1 Registration

1. Permission is asked in context, once: after the first message is sent from this phone and while the system says "not determined", a sheet asks "Get a notification when an agent needs you or finishes?" with "Allow notifications" and "Not now". A person who had allowed notifications in the old app is not asked.
2. With permission and at least one of the two switches on: `PushService.deviceToken()`, then the relay token from `ExpoPushRelay` (same endpoint and body as the old app, device id = the old installation id in lower case; Apple's sandbox when the app is signed for development, read from the `aps-environment` entitlement of the embedded profile, `AppEnvironment.pushSandbox`). The pair is kept in `push.json` and traded again when Apple's token changes or after 7 days (`PushRegistration.isCurrent`).
3. After every handshake with a bridge that has the `push` feature: `RegisterPush(deviceID, token, deviceName: "iPhone" or "iPad", requests, results, showsText)`. The call replaces the device's registration, and the bridge drops every other registration with the same token, also the one the old app left. So repeating it is harmless and nothing arrives twice.
4. Without permission, or with both switches off: `RegisterPush(token: nil)` after the next handshake, which removes the registration. `forget(computer)` does the same first when the computer is online.
5. `SetPresence` tells the bridge when the app is in front; the bridge then sends no push for a session that is open on this phone. Leaving the foreground says so before the sockets close (6.1), so the next push is not held back.

The notification text leaves the private network through Expo and Apple. "Include commands and replies" in Settings (on by default, as today) maps to `showsText`; off means a notification names the folder, the computer, what happened and the agent, and nothing of the content.

### 8.2 Notifications and their actions

The bridge writes the words (contract, section 16). The kinds: an approval, a plan to review, a question, a finished run, a failed run. The title is the folder and the computer, the subtitle says what happened, and the body is the content, or only the agent's name when text is not included.

Category `approval`, two actions: "Allow once" (`allow`) and "Reject" (`reject`, destructive). Both require the phone to be unlocked and both open the app, as today. A plan review has no actions: approving a plan starts the whole work, so its tap opens the session. `PushPayload.parse` turns the payload into a `PushEvent`; `AppModel.open(_:)` follows 6.1.

An action answers the request only if `PushRules.mayAnswer` holds: notifications show text, the request is still an open approval, the option is its allow-once or reject-once option, and the command is one line of at most 180 characters, so the notification showed all of it. Otherwise the session opens with the card in view and nothing is answered. Whenever an action was tapped and no answer went out, for this or any other reason, the card says "Not sent from the notification. Answer here." Nothing is retried.

A tap on any notification opens its session. A payload from a 5.x bridge has no bridge id: the app opens Sessions. In the foreground a notification for the session on screen is not shown; others show as a banner. The app sets no badge.

Three things were measured on a simulator and shape `PushCenter`:

- The tap that launched the app arrives before or after the first view task, in no fixed order. `PushService.taps()` keeps what arrives until the stream is read, and `AppModel.open(_:)` waits for the launch to be over.
- A notification delegate method written as `nonisolated … async` aborts in UIKit, because it finishes off the main thread. The delegate is main-actor code; a source rule forbids the other form.
- On the lock screen a notification that another one covers keeps only its title readable. That is why the title names the folder and the computer: two approvals from two places can be told apart without opening the stack.

A request that closes and a session that is seen take their notifications out of Notification Centre (`PushService.removeDelivered`), so nobody answers from a notification what is already answered.

### 8.3 Links

`clawdex://<anything>?bridgeUrl=…&bridgeToken=…` (also `url`, `token`, `name`) fills the pairing card. It never connects by itself. No other link is handled.

Links in agent text: `http(s)` links open in Safari (`openURL`). A link to `localhost`, `127.0.0.1` or `[::1]` means the computer, not the phone: it opens the web preview sheet with that address filled in (only when the bridge has the `preview` feature; otherwise the link offers Copy). File paths are not links.

### 8.4 Purchases and the review prompt

`TipStore` (StoreKit 2): `products()` loads the product ids the app is built with; `buy` purchases, verifies and finishes; a listener finishes transactions that complete later. Tips unlock nothing, so there is no restore. The "Tip jar" row is hidden while `products()` is empty, which is the case until the products exist in App Store Connect and their ids and types are in the app. The review prompt follows `ReviewRules.isDue`: never asked before, 600 s in front in total (the old app's counter is imported), and a run just finished without failure on screen (`AppModel.runEndedOnScreen`, which sets `reviewDue`).

## 9. Error catalogue

One sentence and one next action per failure. Sentences are made by `Wording` so tests pin the exact words. `<computer>` and `<agent>` are display names. Where the bridge's own message helps, it shows under the sentence as detail.

### 9.1 A computer is not connected (`LinkFailure`, `Wording.link`)

Shown as: the card at the top of home, the banner above the composer, the state line on the computer's page, and the failing line of a pairing attempt.

| Failure | The screen says | Next action |
|---|---|---|
| `phoneOffline` | This phone is offline. Showing what was saved. | none; it reconnects by itself |
| `unreachable` | <computer> cannot be reached. Trying again in N s. | Retry |
| `timedOut` | <computer> did not answer in time. Trying again in N s. | Retry |
| `closedByBridge` | <computer> closed the connection. Trying again in N s. | Retry |
| `protocolError` | <computer> sent something this app does not understand. Trying again in N s. | Retry |
| `notABridge` | No Clawdex bridge answers at <computer>'s address. | Open computer |
| `unauthorized` | <computer> no longer accepts this phone. | Pair again |
| `bridgeHasNoToken` | The bridge on <computer> runs without a pairing key. | Copy command (`clawdex init`) |
| `bridgeTooOld` | <computer> needs a bridge update. Until then, answer requests on the computer. | Update bridge |
| `appTooOld` | Update Clawdex to use <computer>. | Open App Store |

The first five retry by themselves; the last five wait for the person (`needsPerson`).

### 9.2 A call or a run failed (`BridgeError.Code`, `Wording.failure`)

Shown as: the error card of a failed run, the line under a failed message, the line under a request's choices, or a line in the sheet that made the call.

| Code | The screen says | Next action |
|---|---|---|
| `offline` | <Computer> cannot be reached. | Retry |
| `timeout` | <Computer> did not answer in time. (detail, when the bridge said more) | Retry |
| `unauthorized` | <Computer> no longer accepts this phone. | Pair again |
| `bridgeTooOld` | The bridge on <computer> is older than this app needs. | Update bridge |
| `appTooOld` | The bridge on <computer> is newer than this app. | Open App Store |
| `notABridge` | Something answered, but it is not a Clawdex bridge. | Open computer |
| `bridgeHasNoToken` | The bridge on <computer> runs without a pairing key. | Copy command |
| `insecureAddress` | Files cannot be sent over this address. Use the computer's Tailscale or local address, or https. | Open computer |
| `invalid` | The bridge did not accept this request. (detail) | Copy details |
| `notFound` | This is no longer on <computer>. | none; the row or sheet closes |
| `unsupported` | The bridge on <computer> cannot do this. | none; the control is hidden next time |
| `tooLarge` | This is too large to send. | none |
| `internalError` | The bridge ran into a problem. (detail) | Retry |
| `shuttingDown` | The bridge on <computer> is restarting. | Retry |
| `folderUntrusted` | This folder has its own settings for <agent> (the files). They can start programs on <computer>. Detail: Trust them only if you know this project. | Trust folder |
| `cursorExpired` | The list changed on <computer>. | Retry; a session's history opens again by itself (6.3) |
| `sessionGone` | This session no longer exists on <computer>. | Close |
| `sessionOpenElsewhere` | This session is open in another program on <computer>. Detail: Close it there, wait a minute, then try again. | Try again, or Continue in a copy |
| `sessionActiveElsewhere` | This session was just used on <computer>. Sending from here too can mix up its history. | Send anyway |
| `turnRunning` | A run is in progress. Wait for it to end, or stop it. | none |
| `agentNotInstalled` | <Agent> is not installed on <computer>. | Copy command (from the bridge), else Open computer |
| `agentUnsupportedVersion` | <Agent> on <computer> is too old for Clawdex. | Copy command, else Open computer |
| `agentAdapterMissing` | <Agent> needs a helper that is not installed on <computer>. | Copy command, else Open computer |
| `agentDisabled` | <Agent> is turned off on <computer>. | Open computer |
| `agentSignedOut` | <Agent> is signed out on <computer>. | Sign in |
| `agentCrashed` | <Agent> stopped unexpectedly. | Restart agent |
| `agentUnresponsive` | <Agent> is not answering. | Restart agent |
| `agentError` | <Agent> reported a problem. (detail) | Try again |
| `quotaExceeded` | <Agent> hit a usage limit. (detail, with the reset time when known) | Try again |
| `optionRejected` | <Agent> did not accept this setting. | none; the control goes back |
| `optionUnknown` | This choice is no longer offered. | none; the sheet or the request is read again |
| `invalidAnswer` | <Agent> did not accept this answer. (detail) | none; the field is marked |
| `cwdInvalid` | This folder cannot be used. | Choose folder |
| `pathOutsideRoot` | This folder is outside what the bridge allows. | Choose folder |
| `pathNotFound` | This file or folder no longer exists on <computer>. | none |
| `notAGitRepo` | This folder is not a Git repository. | none; Changes shows its empty state |
| `uploadNotFound` | The attachment is no longer on <computer>. | Retry (uploads again) |
| `transcriptionUnavailable` | Voice typing is not set up on <computer>. | none; the microphone is hidden |
| `refused` | <Agent> declined to continue. | none |
| `outputLimit` | The answer was cut off at the model's output limit. Send a message to go on. | none |
| `requestLimit` | <Agent> reached its limit of steps for one run. Send a message to go on. | none |
| `providerError` | <Agent>'s provider reported an error. (detail) | Try again |
| `bridgeRestarted` | The bridge restarted while this was running. | Try again |
| `other` | the bridge's own sentence, or "Something went wrong." | Retry when the bridge says it can be retried, else Copy details |

"Try again" on a failed run sends the message that started the run again, as a new message with a new id (6.4). "Copy details" copies the sentence, the code and the bridge's message; never a token.

### 9.3 States that are not errors

| State | The screen says | Next action |
|---|---|---|
| No computer paired | Pair a computer to start. Clawdex runs agents on your own computer. | Scan QR code, Enter the address by hand |
| A computer's saved rows while it is offline | Rows lose their status colour and show the age of their last activity. | Retry on the card |
| Rows the bridge has not confirmed since its restart | Drawn like saved rows until the agent's sessions have been read (6.3). | none |
| Session open, saved copy only | Footer "Saved on this phone at 9:36"; banner as 9.1 | Retry |
| The computer cannot read the history (`HistoryState.unavailable`) | The saved copy stays under "Showing the copy saved on this phone" with the bridge's sentence. With nothing saved: the sentence as a notice row. | none |
| The computer is still reading the history (`HistoryState.loading`) | The saved copy stays under the same banner: "<computer> is still reading this session." With nothing saved: skeleton rows. | none |
| Session locked elsewhere (`lock == .elsewhere`) | Line above the composer: "Open in another program on <computer>. You can read along." | Continue in a copy |
| Agent not usable in New session | The Agent row shows the problem in gold; the footer is the fix button | per `AgentFix` |
| The mode of a new session is not known | "<Agent> chooses the mode when the session starts." The thread shows the real mode once the session exists (6.4). | none |
| A first message written offline, the computer is back | The bubble says what the session would start with and waits. | Start |
| An agent waits to reach its model again | A notice row with the bridge's words; a countdown only when the agent says when it tries next. The run stays running. | Stop |
| Bridge without Git, voice or preview | The control is not drawn | none |
| Queue held (`QueueHold`) | the bridge's sentence above the queued messages | Send queued messages, Clear |
| Request answered elsewhere | Closed row "Answered on <client>" | none |
| Unknown item or request kind | A plain row from its title and text; a card that says "Answer this on the computer" | none |

## 10. Parity, row by row

Rows are what the Expo app does, screen by screen, including what its code holds but no screen reaches. **First** = in 6.0.0. **Later** = not in 6.0.0, nothing blocks it. **Dropped** = will not come back in this form.

| # | The Expo app has | Verdict | What the native app does, and why |
|---|---|---|---|
| 1 | Import old profiles, settings, prompts, pins, drafts | First | Section 12. Once, read-only. |
| 2 | Pair by QR or manual entry | First | `http://` is added for you; five named checks instead of one vague error; a scan fills the card and never connects by itself. |
| 3 | Pair by link or system Camera | First | `clawdex://` fills the same card. |
| 4 | Several bridges | First | Up to 8 computers, all connected. Add, rename, forget. Two addresses of one bridge become one computer. |
| 5 | Connection, replay | First | 6.2 and 6.3. There is no replay any more: the contract resumes from state. |
| 6 | Chat list by folder | First | Home groups by what needs the person; "Group by project" is in the filter menu. Status is pushed. Search, filters for computer, project and agent, pinned sessions. |
| 7 | Rename, archive, delete in the list | First | Swipe and long press. Delete only where the agent can delete. An Archived list with Unarchive. |
| 8 | New chat | First | Computer, project, agent; the agent's own options; the mode the session starts with is shown before the first message; works offline (the first message waits, and asks before it starts a session whose mode the phone could not show). |
| 9 | Streaming text | First | 5.1. The main gain. |
| 10 | Tool calls | First | Typed steps, live output tail, diffs for edits, a detail sheet with the whole output. |
| 11 | Markdown and code | First | Own block views, tables, own lexer, Copy, wrap toggle. |
| 12 | Copy message, share | First | Copy, Copy as Markdown, Select text, Share. |
| 13 | Reasoning | First | "Thought" steps inside the fold; shown when "Show reasoning" is on. |
| 14 | Images in chat, viewer | First | Pinch, double tap, Share (which also saves). |
| 15 | Composer with drafts | First | A draft is removed only when the message is in the outbox. |
| 16 | Attachments | First | Photos (several), camera, files. A chip for every item. Bytes go over HTTP when the message is sent; HEIC becomes JPEG. Later: pasting an image. |
| 17 | `@` file mentions | First | The bridge's file search. |
| 18 | Slash commands | First | The commands the agent advertises. The old local ones became controls: New session, Rename, Options, Changes, Continue in a copy. Dropped: the "CLI only" list. |
| 19 | Model, effort, mode | First | The options sheet draws whatever the agent describes. The composer's chip shows the agent's mark, and the mode when the agent may act unasked. |
| 20 | Approvals | First | 6.6. Every option in the agent's words, the whole command, the folder, the diff, several in a row, a failure never locks the card. |
| 21 | Questions from the agent | First | Typed fields; open questions are known after every handshake; a notification. |
| 22 | Plan cards | First | Task chip and plan sheet; a plan review is a request with the agent's own options. |
| 23 | Queue, steer, stop | First | The bridge's queue is shown as bubbles; Send now where the agent can steer; Stop shows "Stopping" and cannot be hit by a double tap on Send. |
| 24 | Push: register, tap, approve | First | Section 8. |
| 25 | Settings: approval mode, appearance, tool calls, notifications | First | "Show tool calls" becomes "Steps: Folded or Open". |
| 26 | Git: status, diff, stage, commit, push, switch | First | Changes, commit sheet (the checked files are staged for you), Push asks first, branch sheet, live updates. Dropped: moving a session to another folder (a session's folder is fixed in the contract). Later: the list of recent commits. |
| 27 | Offline banner | First | A card on home, a banner in the thread; saved sessions stay readable; messages wait. |
| 28 | iPad layout | First | Two or three panes by window width; Computers and Settings fill the main pane. |
| 29 | Accessibility | First | UI spec section 4; the system's audit runs on four scenes in CI. |
| 30 | Privacy, terms, support links | First | In Settings, opened in Safari. The texts must be updated for push. |
| 31 | Voice input | First | As today, plus Cancel. Later: on-device recognition. |
| 32 | Prompt library | First | Saved prompts; the first three start a new session. |
| 33 | Browser preview | First, reduced | Servers found by the bridge, or a port; opens in Safari. Later: desktop sizes, in-app view. |
| 34 | Sub-agents | First | One row per sub-agent; its steps in the detail sheet. Later: its own transcript. |
| 35 | Bridge-defined cards, goals | Dropped | The contract has no such surface. Work an agent starts by itself shows as a run. |
| 36 | Clone a repository | First | In the folder picker. |
| 37 | Context meter, usage limits | First | Context in the options sheet; limits on the computer's page; a card when a limit stops a run. |
| 38 | Fork, compact, review, rename | First | Rename and "Continue in a copy" in the menu; compact and review as the agent's commands. |
| 39 | Fast mode | First | It is one of the agent's options. |
| 40 | Update or restart the bridge | First | On the computer's page, and as the fix for a bridge that is too old. |
| 41 | Account page | First | Agents on the computer's page: state, version, account label, sign in, sign out. |
| 42 | Tip jar, store review | First | Review prompt. Tip jar once the products exist in App Store Connect. |
| 43 | Pinned folders | First | They lead the project chips; up to 8. |
| 44 | Git: pull, fetch, discard, pull request | First: pull, fetch, discard one file. Later: pull request. | Today's TestFlight build has them; the contract serves them; discard asks first. |
| 45 | Terminal | Later | Not reachable today. |
| 46 | Desktop preview sizes | Later | With the in-app preview. |
| 47 | Grey dark theme, seven fonts | Dropped | System, Dark, Light; system fonts; "Code size". Old values are ignored. |
| 48 | Computer-use timeline | Dropped as a view | Such calls are ordinary steps. |
| 49 | Live Activity, widgets, share extension | Later | Needs a relay, extension targets. |
| 50 | Query-string token, Android and web code | Dropped | |
| 51 | Text-flattened transcript, polling, watchdogs, running-state guesses | Dropped | Typed events and status from the bridge. |
| 52 | "CLI only" commands, `codex/event/*` parsing, unused components | Dropped | |

New in the native app and not in that list: more agents than two, each with its mark, and none of them known to the app by name; sample sessions (also the way in for App Review); the named pairing checks; trusting a folder's own agent settings from the phone; a one-tap update for a bridge that is too old; "Hand back to the terminal"; the Import screen.

The Expo app's known defects are designed out, not ported. Text that never streams: by streaming. A draft lost when sending fails, attachments that vanish, uploads that close the socket: by the outbox, chips and HTTP uploads. Approval buttons that stay disabled, one approval at a time, answers split on commas, a question asked while the app was closed: by requests as state. Lost events and a connection that is never retried: by 6.2 and 6.3. Duplicate computers and a hidden connection error: by pairing through one flow with named checks. Stale push tokens: by registration per handshake. Files not tied to a computer: by keys that include the computer. "Message Codex" for every agent: by the agent's name in every sentence. A drawer that fights sideways scrolling: by having no drawer.

## 11. Tests and CI

### 11.1 Layers

| Layer | Where | What it proves |
|---|---|---|
| 1. Package tests | Linux, with Swift 6.3 and 6.4, on every change; again on the Mac | Every rule: machines with a scripted clock, the deriver against the thread scenes, home sections, wording (exact sentences), outbox, import, Markdown (streaming equals a full parse on a hostile text), the lexer's goldens, the diff parser. One test target per module, so a test can only reach what its module may. No test sleeps. |
| 2. The contract's frames | Linux | `ClawdexWireTests` read `contracts/v2`, the same files the bridge is tested with: every request the codec writes equals its frame, every answer, notification and error decodes to its domain value. The contract's scenarios replay through the codec into `LinkEvent`s, then `FeedState` and `TimelineDeriver`, in `ClawdexKitTests`, the only target that may see Wire and Engine together. |
| 3. Source rules | Linux, `Tools/check-sources.sh` | What compiles everywhere and breaks on a Mac, on an older iPhone or at the App Store (5.2, rule 15). |
| 4. Hosted tests | Mac, simulator (`ClawdexTests`) | Every demo scene draws its root view in a window, so a missing environment value or a trap fails here. Every bundled mark is a template picture. Keychain round trip; a Keychain item written the way the Expo module wrote it is found by `LegacyDataReader`; `PlatformImage` decodes and re-encodes; a launch through `LiveEnvironment` with the old app's data in place imports it once (`UpgradeTests` (new)). |
| 5. UI tests over demo scenes | Mac, simulator (`ClawdexUITests`) | `SceneTests`: each scene launches, shows its landmark and leaves a named picture (UI spec, section 10); every arrangement reaches the three tabs and New session. The system's accessibility audit on four scenes (`AuditTests` (new)). Two probes: `ScrollProbeTests` (`threadStreaming`: the list follows while pinned, stays when scrolled away, comes back on "Scroll to latest") and `DiffProbeTests` (`changesLarge`, timed against a small diff on the same machine). `LaunchTests`: home, a thread, an approval, first run. |
| 6. End to end | Linux; one smoke test on a Mac | The real bridge with its scripted agent: handshake, list, create, send, stream, approval, stop, kill the socket and resume, restart the bridge, wrong token, upload and fetch. The Swift link runs against it on Linux (`BridgeLiveTests` (new)). On the Mac one UI test (`PairingLiveTests` (new)) pairs by link with a bridge on the same machine and sends one message; without a bridge's address it is skipped. |
| 7. Device checklist | a real phone (`docs/ios-release.md`) | What no runner shows: the update over the Expo build, the Local Network question, QR scan, a real push and its actions, voice, Face ID, a night in the background, scroll feel, VoiceOver through pairing, one approval and a long thread. |

Demo scenes are states, not recordings: `DemoScene.model()` fills the stores directly, so a screen can be built and photographed before the wire codec or the engine exist. Three things keep that honest: the deriver's tests must produce exactly the rows of the thread scenes from item lists written for that purpose; the contract's scenarios are replayed through the real codec in layer 2; and the sample computer (`ScriptedLink`) runs the real engine in the simulator.

Rules for UI tests, each from a failure seen on a simulator: an accessibility identifier on a scroll view or list comes before any `.overlay`, and a plain container gets `.accessibilityElement(children: .contain)` in front of it, else the identifier lands on the wrong element or on none; a scene test sets the text size with the launch argument `-UIPreferredContentSizeCategoryName`; a timing probe compares with a small case on the same machine, never with a fixed number.

### 11.2 CI jobs (`.github/workflows/ios.yml`)

| Job | Runner | Steps | Blocks a merge |
|---|---|---|---|
| `core`, once per Swift | Linux, the Swift 6.3 and 6.4 images | `Tools/check-sources.sh`, then `swift test` on the package | yes |
| `app` on `macos-26` | Xcode 26.6, iPhone 17 Pro, then an iPad | `build-for-testing`; hosted and UI tests; the iPad list; the release build with its checks (`Tools/release.sh`); the pictures; `swift test` of the package on the Mac | yes |
| `app` on `xcode-27` | Xcode 27.2, iPhone 18 Pro | build; hosted tests, the smoke list, the two probes | no |
| end to end (new) | Linux | build the bridge, start it with the scripted agent, run `BridgeLiveTests` | when the wire module, `contracts/v2` or the bridge change |

The workflow runs when `apps/ios` or `contracts/v2` change. A push to a working branch runs `core` alone; the Mac jobs run for a pull request, on `main` and by hand. Rules for the Mac jobs, each measured: restore the package cache before the simulator boots; compile while it boots; `-parallel-testing-enabled NO`; ad hoc signing, because without entitlements the Keychain fails in the simulator; pictures and the result bundle are uploaded also on failure.

## 12. The update from the Expo app

### 12.1 Identity and release order

1. The same bundle id, team and App Store record as the Expo app, and the URL scheme `clawdex`. The same team is what keeps the old Keychain item readable.
2. Version 6.0.0. The build number is the time of the build, so it is always above every earlier one.
3. Order: TestFlight on a phone that has real pairings, then App Review. After the approval the bridge with both contracts goes to npm, and only then the app is released, in phases. Phones below iOS 26 keep 5.x. The steps are in `docs/ios-release.md`.

### 12.2 What the import reads

| Old data | Where | Becomes |
|---|---|---|
| Bridge profiles | Keychain: generic password, service `app:no-auth` then `app`, account and generic attribute = the UTF-8 bytes of `clawdex.bridge-profiles.v1`. JSON `{activeProfileId, profiles:[{id,name,bridgeUrl,bridgeToken,…}]}` | One computer per profile, the active one first; tokens in the new Keychain items. Entries without id, address or token are dropped. Two profiles with the same address and key are one computer. |
| `Documents/clawdex-app-settings.json` (versions 1 to 10) | `approvalMode`, `appearancePreference`, `showToolCalls`; old `bridgeUrl` and `bridgeToken` | `normal` becomes "Ask first"; `yolo` or missing asks the question. Appearance is copied. An old file with an address and no profile yields one computer. Palette, font, engine defaults and recent preview addresses are ignored. |
| `Documents/clawdex-prompt-library.json` | `{version, prompts:[{id,title,body,…}]}` | Saved prompts. No file: the four seeds. An empty file stays empty. |
| `Documents/clawdex-pinned-chats.json` | `{ids:[…]}` or a bare array | Pinned sessions on the first computer. Session ids are the same in the new contract. |
| `Documents/clawdex-workspace-favorites.json` | `{version, paths:[…]}` or a bare array | Pinned folders (first 4). |
| `Documents/chat-drafts.json` | `{version, entries:{threadId or "__new_chat__": text}}` | Drafts: `__new_chat__` becomes the New session draft; the others are filed under the first computer. |
| `Documents/clawdex-push-settings.json` | `{optedOut, events:{turnCompleted, approvalRequested}, token}` | The two notification switches; both off when `optedOut`. The old token is not kept: the new registration replaces it, and the bridge drops the old app's registration for the same token. |
| `Documents/clawdex-store-review.json` | `{accumulatedForegroundMs, automaticRequestAt}` | Foreground seconds and "already asked". |
| Installation id | Keychain: service = the bundle id, account `EXDeviceInstallationUUIDKey`; else the UserDefaults string of the same key | The device id, lower case. The relay knows the phone by it, so the push token should stay the same (assumption: the exchange was never called from a native binary). |

Not imported: per-chat model choices (the agent's session holds them now), plan snapshots, bridge-defined cards. The files stay where they are.

### 12.3 Rules that protect the person

1. Read only. Nothing of the old app is changed or deleted in 6.0. A build that goes back to the Expo app finds its data.
2. Only "item not found" means "no profiles". A locked Keychain (a launch from a notification before the first unlock) means "try again next launch".
3. Old settings without a readable profile is a failed update, not a fresh install: no import record is written, and first run says so.
4. The import record is written last.
5. The Import screen shows what came over (computers, prompts, drafts) and, for people who ran without approvals, the one question of 2.2. It cannot be skipped and nothing is preselected.

### 12.4 A bridge older than the app

The App Store updates the app by itself; npm does not update the bridge. So this is the most common failure of the first days. The socket path `/v2/rpc` is refused by a 5.x bridge and its `/health` answers without naming protocols; that is `LinkFailure.bridgeTooOld` (6.2). Home shows the card "<computer> needs a bridge update" with "Update bridge". The sheet (UI spec 6.13) runs `LegacyUpdater`: on the old socket it reads `bridge/runtime/read`; if the bridge can update itself it calls `bridge/update/start` with `{"version":"latest"}`, then waits for `/health` to name the new protocol and reconnects. If it cannot (`BridgeUpdateStep.manual`), the sheet shows the command to run on the computer with Copy, and "Check again", which tries the connection at once (`ComputerStore.retryNow`): a link that an old bridge blocked waits for the person. An update stops what runs on that computer, so the sheet says so before it starts: "Runs on <computer> stop while the bridge updates." It names a number (`Wording.stops`) only for a bridge that is connected; nobody can count what runs on one that is too old. These legacy calls are the only ones the app knows (`docs/legacy-contract.md`). Saved sessions stay readable throughout.

### 12.5 Proof

1. Linux: the import's tests with the shapes above, including every tolerated variant.
2. Mac, hosted: write the Keychain item the way the Expo module did, read it through `LegacyDataReader`.
3. Mac, hosted (`UpgradeTests` (new)): with the old item in the test host's Keychain and the old files in its Documents folder, a launch through `LiveEnvironment` ends in `launch == .imported` with the computers, prompts and pins; a second launch imports nothing. What the Import screen looks like is the picture of the scene `imported`.
4. A real phone: install the TestFlight build over 5.x. This is the gate for wider release.

## 13. App Store submission

- Review needs a bridge Apple can reach. Plain HTTP to a public host is blocked by the app's own transport settings, on purpose: the review bridge needs HTTPS. Address and pairing key go in the review notes, as today. "Look around with sample sessions" is the fallback when the reviewer cannot reach it. `docs/app-review-notes.md` names agents instead of one engine, the sample sessions, and push through the relay.
- Usage strings (in the project's build settings): camera (QR codes and photos), microphone (voice messages that the computer transcribes), local network, Face ID, photo library additions (saving an image from the share sheet). No speech recognition string: nothing is recognised on the phone.
- Transport: `NSAllowsLocalNetworking`, and exceptions for the Tailscale address range and `ts.net` with subdomains. Nothing else. The exception needs one sentence in the review notes: the app talks to the user's own computer on a private network.
- `PrivacyInfo.xcprivacy`: no tracking; UserDefaults (launch arguments, the old installation id) and file timestamps (cache eviction reads modification dates), each with its reason. A source rule fails when the code uses such an API and the manifest does not name it.
- App Privacy answers: as today (a short text snippet and the push token, not linked to identity, no tracking); add purchases when the tip jar ships. `docs/privacy-policy.md` and the site's privacy page must name the Expo push service before release.
- `ITSAppUsesNonExemptEncryption` is false. The icon has no alpha channel. iPad: every orientation, any window size, one window.
- `aps-environment` must be `production` in the exported build; `Tools/release.sh` checks it, the bundle id, the signing team and the privacy manifest before anything is uploaded.
- Licence notices for swift-markdown and swift-cmark are in the Licences screen and in `docs/open-source-license-requirements.md`. The agents' marks are their makers' trademarks, shown to name the agent that runs.
- Store screenshots come from the demo scenes.

## 14. Risks

| Risk | Effect | What we do |
|---|---|---|
| Scroll feel in a very long session on a real phone | The headline feature feels wrong | The rule is one value with tests and the list one view (I5); measured on simulators; a real phone before release. |
| VoiceOver in a list of our own | A long thread is hard to read with VoiceOver | Order, page scroll and custom actions are part of the list's acceptance (2.2); checked on a real phone before release. |
| The Expo token exchange was never called from Swift | No push in 6.0.0 | Proven or not on the first TestFlight build. There is no quick fallback (direct APNs needs a relay). Whether 6.0.0 may ship without push is decided then. |
| The old Keychain attributes are known from reading source, not from a device | Everybody pairs again | Read-only import that retries; hosted test with the same attributes; TestFlight over the installed app first. |
| People get the app before they update the bridge | First launch shows "needs a bridge update" | Bridge ships first; one-tap update; the command otherwise. |
| The contract moves while the app is built | Rework | Only `ClawdexWire` changes. Its tests read the bridge's own frames, so a change on either side fails a test at once. |
| Demo scenes drift from what the engine produces | Pictures lie | The deriver's tests must reproduce the thread scenes' rows; the sample computer runs the real engine in the simulator. |
| An agent is only known from recordings | A session with it behaves differently | Claude Code and Cursor are marked experimental by the bridge; the app has no code per agent, so a fix is a bridge release. |
| Voice, camera, Face ID and the Local Network question cannot be tested in CI | A broken recorder or scanner ships | Each is one small file with a working other branch; the state machines are tested with fakes; device checklist. |
| Eight sockets | Battery | Only while in front; an idle socket carries one ping every 20 s. |

## 15. What was checked, and what was not

**On Linux, with Swift 6.3 and 6.4.** The package's tests, 40 runs in a row on each toolchain. `StreamingMarkdown` against a hostile text (a number that becomes a list, a setext heading, a late table rule, lazy quote lines, a fence inside a list, indented code, HTML) cut at pseudo-random points, 8 seeds: equal to a full parse after every append. 2,000 text deltas change the row list zero times. The socket code against a local server. One lesson: after the stored layout of a Domain type changes, a test binary built incrementally can crash at random; a clean build ends it.

**On simulators** (iOS 26 with Xcode 26.6 on a hosted runner; iOS 27 with Xcode 27.2 and 27.3; iPhone and iPad):

| What | Result |
|---|---|
| The project, the six-target package and its umbrella, the one-window scene manifest | Build, launch and run the hosted and UI tests on both Xcodes. |
| An empty `Group` with modifiers | SwiftUI drops it with its modifiers: a blank app. Rule 11 of 5.2. |
| The thread at its end (`ScrollProbeTests`) | With the collection view: 0 pt off through streaming text, the keyboard and a request card; 0.3 ms on the main thread per word. |
| Reaching the end ("Scroll to latest", a sent message) | Exact on iOS 27.3. On iOS 26 the button's action did not run in the test (open point 1 below). |
| "Show earlier messages" | 300 rows, 100 inserted above a reader. The collection view: 0 pt on iOS 26 and 27, still and with growing text. SwiftUI's lazy stack and `List`: exact on iOS 27.3 with a named row, but on iOS 26 the place is lost when the rows above are drawn for the first time. |
| Two sessions after each other in a pane | Without an id per session the second one never loaded. |
| A file with 5,000 changed lines in a `List` | First rows 0.6 s after the model is built; scrolls to its end. |
| A `TabView` with a hidden bar | Keeps each tab's stack and takes the other tabs out of the accessibility tree. |
| Sheets | A stack of sheets works. One sheet whose item changes through nil during the slide shows new content with old state. |
| The window's size | Must be measured before the safe area is applied, or a pane arrangement is picked from too small a width. |
| Leaving and returning | A frame sent on the way out arrives. A silent server is found only by a request of our own with a time limit. The handler of `sendPing` runs twice when a socket is cancelled. |
| Notifications | The launch tap arrives in no fixed order; a `nonisolated … async` delegate method aborts; a covered notification keeps only its title. |
| Text at the largest size | A request card left the thread no room; the 70% limit is the answer. Status words break in two; rows restack (UI spec 4.1). |
| The system's accessibility audit | Run on four scenes; its findings are rules in the UI spec (4.5). |
| `ws://` and plain HTTP | iOS connects to any host without a word; hence the warning of 6.7. |

**Not checked by anyone**

- A real phone: camera, microphone, push, Face ID, the Local Network question, a locked phone in the background, VoiceOver's page scroll in a long thread.
- The Expo token exchange with a token from a native build. The old Keychain item on a real update.
- Signing and upload. StoreKit products.
- Whether `URLSessionWebSocketTask` reports the status of a refused upgrade (6.2 has the way round it).
- `RootHeader` in a top safe-area bar, the agent's mark inside the thread's subtitle, and the tabs inside the iPad's main pane with `SidebarFoot` under the sidebar: written from the measurements above, not yet seen on a simulator in this form.
- Three points of the collection view, each seen on iOS 26 only, in a test, and each to be explained and closed before the list is finished: (1) a tap on "Scroll to latest" never ran its action, 3 of 3, in every container tried, so the cause is the button, its glass or the test's tap; (2) one fast swipe moved the text 112 to 114 pt against the finger, 2 of 3; (3) after a turn of the device the row was the right one but stood up to 31 pt off.
- In the list: VoiceOver's order and page scroll, the edge effect under the bars, and a change of text size while a thread is open.
- The widths at which the composer's chip changes (340 and 480 pt), and the window width of a folding phone in each posture.
- Liquid Glass on true black on a real display.
