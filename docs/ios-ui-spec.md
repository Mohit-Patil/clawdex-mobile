# Clawdex for iPhone and iPad: visual and interaction specification

This is what to build from: every token, component, screen, state and sentence of the native app. The decisions behind it are in `docs/plans/2026-12-25-ios-native-app-design.md` ("design" below). The wire contract is `docs/bridge-protocol.md` ("contract").

- Target: iOS and iPadOS 26.0 and later. Liquid Glass is the one visual path.
- Dark is the first-class theme. Light is complete in tokens.
- Sizes are points at the Large text size unless a line says otherwise. "Hit" is the touch area when it is larger than the drawing.
- Code names: colours are `cx.<role>` (`Clawdex/Design/Theme.swift`, values in `Palette`), type roles are `CxFont.<role>` and the `cx…()` modifiers (`Typography.swift`), numbers are `Space`, `Radius`, `Motion` (`DesignTokens.swift`). Views name a role. A hex value or a bare number for a gap in a view is a defect.
- Computed words (durations, ages, status lines, failures, the composer's chip, request titles, pairing checks) come from `Wording`, `StatusSlot`, `HomeSections`, `ComposerRules`, `RequestRules`, `ChangesRules` and `PairingRules` in the package, where they are tested. Fixed labels are written in the views exactly as quoted here.
- Demo scenes: a state that can be opened without a computer names its scene as `scene: <name>` (`DemoScene`). Launch with `-ClawdexDemo YES -ClawdexScene <name>`. Section 10 lists the scenes and the pictures taken of them.

Words used everywhere: **Session**, **Computer**, **Agent**, **Project** (the last part of a session's folder), **Run**, **Step**.

## 1. Principles

1. The work is the picture. Chrome is quiet: true black, steel greys, no brand hue.
2. Colour is a signal. Gold: it needs you. Green: done, added, signed in. Red: failed, removed, reject. Running has no hue: it is motion and a timer.
3. One row, one glance: who (agent tile), what (title), state (status slot), where (project in mono), why (one line of context).
4. The phone asks, the computer acts. Anything that will run on a computer names that computer and shows the exact command or diff above the button.
5. Dense but touchable: 62 pt rows, 44 pt targets, 16 pt margins, no large titles.
6. Honest about the link. Connection state has one known place on each screen. Data from a computer we cannot reach loses its colour.
7. Machine facts in mono: project, path, command, branch, counts, timers. What a person wrote is in the UI face.
8. Colour is never the only carrier: every state has a glyph, a word or a sign as well.
9. No toasts, no alerts for errors. A failure is a line or a card where it happened, with one next action (design, section 9).
10. No surprise on the computer. A session never starts with more access than the screen showed, and nothing that stops running work happens on one tap without saying what stops.

## 2. Tokens

### 2.1 Colour

`Palette.resolve(dark:increasedContrast:)` is the one definition. `w 9%` is white at 9% opacity, `n 10%` is navy `#102030` at 10%.

| Role | Dark | Light | Use |
|---|---|---|---|
| `bgScreen` | `#000000` | `#FBFCFE` | Every screen: lists, thread, Changes, Settings, a computer's page |
| `bgCard` | `#15171C` | `#FFFFFF` | Cards, grouped rows, request cards |
| `bgRaised` | `#1F2228` | `#E9EEF4` | User bubble, chips, tiles, fields, secondary buttons |
| `bgSunken` | `#0B0C0F` | `#F2F5F9` | Code, command and diff boxes |
| `bgSheet` | `#111317` | `#F6F8FB` | Sheets, iPad panes |
| `bgSelected` | `#262A31` | `#DDE7F0` | Selected row on iPad, selected segment |
| `separator` | w 9% | n 10% | Hairlines between rows, 0.5 pt |
| `border` | w 13% | n 14% | Outline of cards and boxes, 0.5 pt |
| `controlOutline` | `#7A828F` | `#71829A` | Radio and check outlines, 1.5 pt |
| `scrim` | black 55% | n 28% | Behind sheets (the system draws it) |
| `textPrimary` | `#F3F4F8` | `#102030` | Titles, body, code |
| `textSecondary` | `#C9CFDA` | `#33475E` | Second-level text, project names, chip labels |
| `textMuted` | `#959CA9` | `#54667C` | Metadata, section headers, context line |
| `textFaint` | `#666D79` | `#7B8BA0` | Chevrons, small graphics and the label of a disabled control. Never other text. |
| `accent` | `#B5BDCC` | `#384F6A` | Links, text buttons, progress, the tint |
| `prominent` / `onProminent` | `#F3F4F8` / `#000000` | `#102030` / `#FFFFFF` | The primary button, send, selected chip |
| `attention` / `attentionFill` | `#F7D27E` / 14% | `#8A5000` / 13% | Needs you: approve, answer, queued, needs sign-in, update available |
| `running` | `#C2C9D8` | `#384F6A` | A run in progress. Steel, not a hue. |
| `done` / `doneFill` | `#34C759` / 15% | `#0A6E43` / 13% | Finished, signed in, connected, lines added, passed |
| `failed` / `failedFill` | `#FF6B63` / 17% | `#C4281C` / 10% | Failed, lines removed, reject, delete |
| `diffAddBg` / `diffAddBar` / `diffAddWord` | `#0C2616` / `#34C759` / green 30% | `#E3F5E9` / `#1E9E52` / green 24% | Added line |
| `diffDelBg` / `diffDelBar` / `diffDelWord` | `#2E1315` / `#FF6B63` / red 30% | `#FCE7E5` / `#D5382B` / red 22% | Removed line |
| `synPlain`, `synComment` (italic), `synKeyword`, `synString`, `synNumber`, `synType`, `synFunction`, `synPunct` | `#E4E8EF`, `#8891A0`, `#A9B8FF`, `#8FDCA4`, `#F7D27E`, `#7FD6E8`, `#F4AE96`, `#959CA9` | `#102030`, `#586A80`, `#3B4BC2`, `#17693C`, `#8A5000`, `#0A6C80`, `#A8432A`, `#54667C` | Code tokens (`TokenKind`) |

Increase Contrast (`colorSchemeContrast == .increased`) replaces: `textSecondary` `#E1E5EC` / `#1E3247`; `textMuted` `#B6BCC8` / `#3A4C62`; `textFaint` `#8C93A0` / `#5B6C82`; `controlOutline` `#A3ABB8` / `#54667C`; `accent` and `running` `#D2D8E3` / `#25384F`; `attention` `#F7D27E` / `#6E3F00`; `done` `#4BD86E` / `#075C37`; `failed` `#FF8F88` / `#A01B12`; `separator` w 24% / n 26%; `border` w 34% / n 38%.

Rules:

- A hue never appears without its meaning. No hue for agents, projects, tabs or selection. Selection is `bgSelected`.
- A destructive button is `failedFill` with a `failed` label, never a solid red block. A solid fill is kept for the one primary action of a screen.
- Every list and form that fills a screen sets its own background (`cxScreenList`). The system's grouped grey is never seen.
- Any readable text is `textMuted` or stronger at full opacity. No text is dimmed with opacity.
- The system toggle stays system green. On a steel accent an "on" switch would read as off.
- Contrast is tested in `PaletteTests`: primary and secondary text at least 7:1, other text 4.5:1, graphics that carry meaning 3:1, in all four variants.
- On glass, text is `textPrimary` or `textSecondary`. `textMuted` is allowed only for the composer's placeholder and unselected dock labels.

### 2.2 Type

System fonts only: SF Pro for interface text, SF Mono for machine facts. Never set tracking. Every role scales with Dynamic Type; only the dock label is fixed (the dock offers the Large Content Viewer instead). A view never sets a font by a fixed size.

| Role | Size / line | Weight | Code | Used for |
|---|---|---|---|---|
| Hero | 26 / 32 | bold | `.cxHero()` | First-run and Import headline |
| Screen title | 22 / 28 | bold | `CxFont.screenTitle` (`.title2`) | "Sessions", "Computers", "Settings" |
| Card title | 20 / 25 | semibold | `CxFont.cardTitle` (`.title3`) | Computer name on the pairing card, "Changes" in the iPad inspector |
| Headline | 17 / 22 | semibold | `CxFont.headline` | Thread title, sheet titles, request titles |
| Body | 16 / 22, prose with 2 pt line spacing | regular | `CxFont.body` (`.callout`) | Agent text, user bubble, composer |
| Row | 16 / 21 | regular, semibold | `CxFont.row`, `CxFont.rowStrong` | Row titles, settings labels, large buttons (semibold) |
| Choice | 15 / 20 | medium, semibold | `CxFont.choice`, `CxFont.choiceStrong` (`.subheadline`) | Request choices, files-card title, first-run steps |
| Detail | 14 / 19 | regular, medium | `.cxDetail()` | Step rows, fold header, small buttons, card explanations |
| Label | 13 / 18 | regular, semibold | `CxFont.label`, `CxFont.labelStrong` (`.footnote`) | Section headers, chips, status word, context line, footers, banners |
| Caption | 12 / 16 | regular | `CxFont.caption` | Thread subtitle, times, code-box header |
| Micro | 11 / 13 | semibold | `CxFont.micro` (`.caption2`) | Pills, tags, the eyebrow of a request card (upper case) |
| Dock label | 10 / 12 | semibold | `CxFont.dock`, fixed | Dock |
| Code | 13 / 20 | regular | `.cxCode()` | Code blocks, commands; inline code is drawn at 0.85 of the text around it |
| Mono small | 12 / 18, diff 12 / 20 | regular, medium | `.cxMonoSmall()` | Diff lines, paths, project names, counts, timers |
| Mono micro | 11 | regular | `.cxMonoMicro()` | Line numbers, hunk headers |

- Numbers that change (timers, counts) use `.monospacedDigit()`.
- "Code size" in Settings adds −1, 0, +1 or +2 pt to the three mono roles on top of Dynamic Type (`CodeSize.pointOffset`).
- Markdown headings inside agent text: level 1 Headline, level 2 Row semibold, level 3 and deeper Choice semibold. Never larger: an answer is not a document.

### 2.3 Spacing and size

- Grid 4 pt with 2 pt half steps. Named steps: `Space.x2, x4, x6, x8, x10, x12, x14, x16, x20, x24, x32`.
- Page margin `Space.page` = 16. Floating things (dock, composer, cards above the composer, banners) are inset `Space.floating` = 12 from the sides. Stacked buttons are 8 apart. A tile and its text are 12 apart.
- Every control answers on at least 44 × 44, also when drawn smaller (chips 32 high, small buttons 34, the send circle 34, check circles 22). The accessibility frame has that size too: give the label a frame of at least 44 × 44 and draw the smaller shape inside it. `.contentShape` alone enlarges the touch area, not the frame that the system's audit measures.
- The exception: a row that is one target across the full width (step 31 high, fold header 36, file row 40) keeps its height. Its width makes it easy to hit, and a taller target would overlap its neighbours.
- Text column: at most 720 wide, centred, in any pane wider than that.
- Bars: the system navigation bar on pushed screens and in sheets; `safeAreaBar(edge: .top)` for the header of a root screen (5.6); `safeAreaBar(edge: .bottom)` for everything that floats at the bottom. Do not position chrome by absolute coordinates. Scroll edges use the soft scroll-edge effect; bars have no background of their own.

### 2.4 Radii

Continuous corners everywhere (`.rect(cornerRadius:)` with the continuous style, or `Capsule`).

| Token | Value | Used for |
|---|---|---|
| `Radius.tile(side:)` | 0.28 × side | Agent and icon tiles |
| `Radius.badge` | 4.5 | File-state letter badge |
| `Radius.inline` | 6 | Inline code, tags |
| `Radius.box` | 12 | Code, command and diff boxes, thumbnails use 10 |
| `Radius.field` | 14 | Text fields, selected row on iPad |
| `Radius.choice` | 15 | Request choices |
| `Radius.card` | 18 | Changed-files card, banners, suggestion list |
| `Radius.bubble` | 19 | User bubble |
| `Radius.errorCard` | 20 | Error card |
| `Radius.group` | 22 | Grouped cards |
| `Radius.ask` | 24 | Request cards, composer pill |
| `Radius.pane` | 28 | iPad panes, the expanded composer of New session |
| `Radius.sheet` | 38 | Sheets (the system's own radius; do not set it) |
| `Radius.pairingCard` | 40 | Pairing card |
| capsule | | Buttons, chips, pills, dock |

### 2.5 Materials and elevation

| Level | Material | What sits there |
|---|---|---|
| 0 | `bgScreen`, flat | Lists, thread, diff |
| 1 | `bgCard` with a 0.5 pt `border` hairline (`cxCard`) | Cards in the feed, grouped cards, request cards. Solid, so a command is always legible. The hairline is the card's edge in light mode, where `bgCard` on `bgScreen` is white on near-white. |
| 2 | Liquid Glass through `cxGlass(in:interactive:)` | Dock, New session button, composer, plus button, task chip, banners in a thread, the Changes dock, scroll-to-latest. System bars and their buttons are glass by themselves. |
| 3 | `bgSheet` | Sheets (`.presentationBackground(cx.bgSheet)`), iPad panes |

- Glass is for things that float over scrolling content. Content never sits on glass. Glass never sits on glass.
- Neighbouring glass shapes share one `GlassEffectContainer` (dock and New session button; plus button and composer pill).
- Reduce Transparency: `cxGlass` draws `bgCard` with a `border` hairline instead. Layout does not change.

### 2.6 Symbols

SF Symbols, all available on iOS 26.0.

| Use | Symbol |
|---|---|
| Tabs | `text.bubble` / `text.bubble.fill`, `desktopcomputer`, `gearshape` / `gearshape.fill` |
| New session, attach, add | `plus` |
| Search, filter | `magnifyingglass`, `line.3.horizontal.decrease` |
| Back, close, more | system back button, `xmark`, `ellipsis` |
| Disclosure | `chevron.down`, `chevron.right`, `chevron.up.chevron.down` |
| Needs approval, needs answer | `exclamationmark.shield.fill`, `questionmark.bubble.fill` |
| Done, failed, queued | `checkmark.circle.fill`, `exclamationmark.circle.fill`, `clock` |
| Error, warning | `exclamationmark.triangle.fill` |
| Offline, open in another program | `wifi.slash`, `lock` |
| Changes | `plus.forwardslash.minus` |
| Branch, folder | `arrow.triangle.branch`, `folder` / `folder.fill` |
| Steps: read, run, think, edit | `doc.text`, `terminal`, `sparkle`, `pencil` |
| Steps: search, fetch, sub-agent, MCP and other tools | `magnifyingglass`, `globe`, `person.2`, `wrench.and.screwdriver` |
| Plan | `checklist` |
| Send, stop, voice | `arrow.up`, `stop.fill`, `mic`, `waveform` |
| Copy, wrap lines, share | `doc.on.doc`, `text.alignleft`, `square.and.arrow.up` |
| Allow once, allow always, reject once, reject always | `checkmark`, `checkmark.circle`, `xmark`, `xmark.circle` |
| Expand, unchanged lines | `arrow.up.left.and.arrow.down.right`, `arrow.up.arrow.down` |
| File list, previous and next file | `list.bullet`, `chevron.up`, `chevron.down` |
| Pairing | `qrcode.viewfinder`, `keyboard` |
| Mention a file, saved prompts | `at`, `bookmark` |
| Pin, unpin, archive, delete, rename | `pin`, `pin.slash`, `archivebox`, `trash`, `pencil` |
| Retry, options, web preview | `arrow.clockwise`, `slider.horizontal.3`, `safari` |
| iPad sidebar | `sidebar.left` |
| Settings rows | `circle.lefthalf.filled`, `textformat.size`, `hand.raised`, `faceid`, `bell.badge`, `checkmark.circle`, `text.quote`, `list.bullet`, `sparkle`, `bookmark`, `archivebox`, `info.circle`, `waveform.path.ecg`, `heart` |

### 2.7 The mark and the ring

- **C mark** (`ClawdexMark`): a ring with a wedge cut on the right; inner radius 0.587 of the outer, cut 35 degrees each side of the horizontal. Always `textPrimary`, except 48 pt in `textFaint` in empty states. Sizes: 25 beside a root title, 23 in the iPad sidebar, 76 on first run.
- **C ring** (`CxRing`): a stroked circle with a 70 degree gap, round caps, stroke 0.108 of its size, in `running`; one turn every 1.1 s, linear. Sizes: 13 in a row's status slot, 15 in the fold header and as a running step's icon, 40 around Stop, 20 inside a busy button. `CxRing(turning: false)` stands still ("Waiting for you").
- **Agent marks** (`AgentMark`, data `AgentBadge`): one single-colour vector per agent in `Assets.xcassets/Agents` (`codex`, `opencode`, `claude`, `cursor`), chosen by `Agent.iconKey` and drawn as a template image in `textSecondary`. An agent without a bundled mark (`generic` or any other word) shows two letters instead: the first two letters of its name in mono semibold (`AgentBadge.monogram`). Wherever the app names an agent it draws this mark: on a tile (5.1), in the thread's subtitle, in the composer's chip. No screen has a case for one agent, and none assumes how many agents there are.

## 3. Motion and haptics

No bounce anywhere. Nothing moves unless state changed. Durations are in `Motion`.

| What | Time | Curve |
|---|---|---|
| Press feedback (opacity 0.7, scale 0.98) | 0.12 s | ease out |
| State swap inside a row or card (status word, check, chip) | 0.2 s | ease in-out, cross-fade; timer digits use `.contentTransition(.numericText())` |
| A fold opens or closes | 0.2 s | ease in-out |
| A request card arrives / leaves | 0.25 s / 0.15 s | from below with a fade, no overshoot |
| A banner arrives / leaves | 0.2 s / 0.15 s | ease out |
| A session moves to another home section | 0.3 s | ease in-out; never while a finger is on the list |
| C ring | 1.1 s per turn | linear, endless |
| Shimmer (`cxShimmer`): the word or bar at 55% opacity, and a band of full opacity one third as wide crosses it from the leading to the trailing edge | 1.6 s per crossing | linear, endless |
| Streaming text | as it arrives | no animation, no typewriter. A block caret (8 × 17, `accent`, blinks once a second) ends the text. |
| Connection trouble | shown after 0.8 s | recovery is shown at once (`TroubleDelay`) |
| Copy confirmation | 1.2 s | the glyph turns into `checkmark`, then back |
| Sheets, pushes, menus | system | system |

Reduce Motion: the ring stands still and fades between 1.0 and 0.5 over 1.6 s; shimmer stands still at full opacity and the caret does not blink; moves become cross-fades.

One haptic per event, through `sensoryFeedback`. None for streaming text or for steps going by.

| Event | Feedback |
|---|---|
| Send a message | impact, light |
| Stop a run | impact, medium |
| A request card arrives while its thread is open | warning |
| Allow / Reject | success / impact, rigid |
| A run finishes / fails while its thread is open | success / error |
| Tab, chip, radio, segment, "viewed" check, fold | selection |
| Copy; Ask about this line | impact, light |
| QR code recognised | impact, medium |
| Paired | success |

## 4. Accessibility

### 4.1 Large text

Every text role scales up to AX5. Glyphs beside text scale with it (`@ScaledMetric`). At the accessibility sizes (`isLargeText`) layouts change shape; they do not just truncate more.

| Component | At accessibility sizes |
|---|---|
| Chip row | wraps onto more lines |
| Session row | Every part has its own line: the title (up to 2 lines), the status slot, the project, the context (up to 2 lines), and the computer label when there is one. The status word never shares a line, so it never breaks. |
| Thread header | Title up to 2 lines. Subtitle keeps the agent only. |
| Step row | The target moves to a second line. |
| Fold header | Lead on the first line, time and steps on the second. |
| Composer | The microphone moves into the plus menu ("Record a voice message"). The field grows to 4 lines instead of 6. |
| Request cards | The same limit as at every size (5.11): at most 70% of the thread's room, the rest scrolls inside the card. Choices wrap freely. The thread opens at its newest row above the card. |
| Code and diff | Line numbers are hidden; the sign column stays. |
| Grouped row | The value moves under the label. |
| Files card | The count moves under the path. |
| Dock | Keeps its size. A long press shows the Large Content Viewer. |
| Buttons side by side | Stack vertically, full width. |

### 4.2 VoiceOver

- A session row is one element, read in this order: title, status, agent, project, context, computer. Example: "Add rate limiting to the upload API. Needs approval. Codex, atlas-api. npm run db migrate. studio-mac." Status words: Approve "Needs approval", Answer "Needs an answer", Running "Running, 2 minutes" (not updated every second), Done "Finished", Failed "Failed", Queued "1 message waits", quiet "12 minutes ago", stale "Offline, 5 minutes ago". Swipe and long-press actions are custom actions: Pin, Mark as seen, Archive, Delete.
- The dock is a tab bar (`.isTabBar`); each tab says its name, "selected" and its dot ("Something needs you" on Sessions, "Needs attention" on Computers). The round button is "New session".
- Thread: each user message is one element with the trait header, so the headings rotor jumps between messages: "You: <text>. 9:38." A fold is a button: "Running, 2 minutes 14 seconds, 9 steps. Expanded." A step: "<verb> <target>. <result>." with the hint "Shows details". Agent text is read block by block. A code block is one element "Code, TypeScript, 6 lines" with the actions Copy and Select text. Streaming is announced once when it starts ("<Agent> is answering") and once when it ends; never per delta.
- A request card is announced when it arrives: "<Agent> needs approval" or "<Agent> has a question". Its command is one element. Each choice is a button whose label is the agent's text. During the 0.4 s guard the buttons are disabled for VoiceOver too.
- A diff line reads "Added, line 23: <code>", "Removed, line 22: <code>" or "Line 21: <code>". A file header reads "<name>, in <folder>, modified, 42 added, 9 removed, not viewed" and is a button that folds. Every path that VoiceOver reads goes through `Wording.spokenPath`: the name first, then the folder.
- Status changes of the thread on screen are announced: "Needs approval", "Needs an answer", "Finished", "Failed", "Stopped".
- Decorative things are hidden: agent tiles, the mark, the ring, separators.

### 4.3 Other settings

- Increase Contrast: the palette variant of 2.1; borders become 1 pt.
- Reduce Transparency: 2.5. Reduce Motion: section 3.
- Differentiate Without Colour: nothing to switch on; see principle 8.
- Bold Text follows the system fonts. Images and agent marks are marked so Smart Invert leaves them alone (`.accessibilityIgnoresInvertColors()`).

### 4.4 Identifiers for tests

`AccessID` holds them. UI tests find elements by these, never by position or by label.

| Where | Identifiers |
|---|---|
| Home | `home.list`, `home.filter`, `session.<session id>` |
| Dock, and the sidebar's header and foot bar in panes | `dock.sessions`, `dock.computers`, `dock.settings`, `dock.new` |
| Thread | `thread.list`, `thread.latest`, `composer.field`, `composer.send` |
| Requests | `request.approval`, `request.question`, `request.choice.<option id>` |
| Changes | `changes.list`, `commit.sheet`, `branches.sheet` |
| Sheets | `newSession.sheet`, `options.sheet`, `signIn.sheet`, `plan.sheet`, `stepDetail.sheet`, `preview.sheet`, `bridgeUpdate.sheet`, `pairing.card` |
| Computers, Settings | `computers.list`, `computer.detail`, `settings.list`, `prompts.list`, `prompts.editor`, `tipJar.list`, `archived.list` |
| First launch | `firstRun`, `import` |

Rules, both measured: on a scroll view or a list the identifier is set before any `.overlay`; on any other container `.accessibilityElement(children: .contain)` comes in front of it. Without that, the container's identifier replaces the identifiers of everything inside it. A piece that adds a screen adds its landmark to `AccessID` and to the scene list of section 10.

### 4.5 The system's audit

The UI tests run `performAccessibilityAudit()` on `home`, `threadRunning`, `approvalCommand` and `changes`. What keeps it clean:

| Finding | Rule |
|---|---|
| Hit region | 2.3: the frame of a control is at least 44 × 44, not only its touch area. The full-width rows of 2.3 are excused in the test by their identifier. |
| Dynamic Type | Text uses a role of 2.2. The dock label is the one fixed size and is excused in the test. |
| Clipped text | A text with a line limit is part of an element that reads the whole text (a session row, a step row), or has a way to show it all ("Show more", Step detail). One-line rows are excused in the test by their identifier. |
| Contrast | 2.1. Text that has scrolled under a glass bar is excused: the test compares only what is clear of the bars. |
| Labels | A path is read through `Wording.spokenPath`; an icon button always has a label. |

## 5. Components

### 5.1 Agent tile (`AgentTile`)

| Property | Value |
|---|---|
| Size | 32 in session rows, 30 in grouped rows, 24 on a computer's card, 40 in a sheet header, 46 on the pairing card. In the thread's subtitle and in the composer's chip the mark is drawn alone (`AgentMark`, 13 and 16), without a tile. |
| Shape | Rounded square, radius 0.28 × side, fill `bgRaised` |
| Content | The agent's mark at 0.58 of the side, or its two letters at 0.36 of the side, in `textSecondary` (2.7) |
| Stale | 50% opacity when the computer cannot be reached |
| Scaling | With text size, up to 1.4 × |
| VoiceOver | Hidden. The row names the agent. |

### 5.2 Status slot (`StatusLabel`, rule `StatusSlot.resolve`)

At the right end of a session row's first line. Glyph 13, word in Label semibold, 4 apart.

| Slot | Glyph | Text | Colour | Title weight | When (first match wins) |
|---|---|---|---|---|---|
| queued | `clock` | Queued | `attention` | semibold | Messages for this session wait on this phone. Also while offline. |
| stale | `wifi.slash` | the age of the session's own last activity: `5m` | `textMuted`, regular | regular | The row is a saved copy: its computer is not online, or its bridge restarted and has not confirmed the row yet |
| approve | `exclamationmark.shield.fill` | Approve | `attention` | semibold | Phase needs approval |
| answer | `questionmark.bubble.fill` | Answer | `attention` | semibold | Phase needs an answer |
| running | C ring 13, turning | `48s`, `2m 14s`, `1h 05m` in Mono small medium | `running` | regular | Phase working. The timer counts from the start of the run, so it does not start again after every approval. |
| failed | `exclamationmark.circle.fill` | Failed | `failed` | semibold | Last run failed and the session is unread |
| done | `checkmark.circle.fill` | Done | `done` | semibold | Idle and unread |
| quiet | none | `now`, `12m`, `3h`, `Mon`, `14 Jan`, `14 Jan 2025` | `textMuted`, regular | regular | Everything else |

Durations and ages come from `Wording.duration` and `Wording.age`. The running timer is drawn by a `TimelineView` once a second from `since`. Opening a Done or Failed session makes it quiet (the bridge clears `unread` after `MarkSeen`); so does "Mark as seen" (5.7). For the first 2 s of a computer's first connection attempt its rows keep their saved slots (`ComputerStore.rowsAreCurrent`): home does not turn grey and back at every launch. After that they are a saved copy until the computer answers.

### 5.3 Buttons

| Button | Metrics and states |
|---|---|
| Primary (`CxButtonStyle()`) | 50 high, capsule, `prominent` fill, `onProminent` label in Row semibold, full width. One per screen. Busy: the label gives way to a ring 20. Disabled: `bgRaised` fill, `textFaint` label. Pressed: section 3. |
| Secondary (`kind: .secondary`) | Same size, `bgRaised` fill, `textPrimary` label |
| Destructive (`kind: .destructive`) | Same size, `failedFill`, `failed` label |
| Small (`small: true`) | 34 high (hit 44), padding 14, Detail semibold, width by content. Primary, secondary and destructive fills. |
| Text button | 44 high, `accent` label in Row, no fill. Destructive text buttons use `failed`. |
| Glass round button | 44 circle (40 for scroll-to-latest, 48 for the composer's plus), symbol 22, `cxGlass(in: Circle(), interactive: true)` |
| Icon button in a bar | A plain `Button` with an `Image`; the system groups neighbours into one glass capsule. Always give it an accessibility label. |

Confirmations use `confirmationDialog` attached to the control that asked. A confirmation that stops work on a computer says what stops (`Wording.stops`). Alerts are used for one thing: Rename (an alert with a text field).

### 5.4 Chips, pills, tags, badges

| Part | Metrics and states |
|---|---|
| Filter chip | 32 high (hit 44), capsule, padding 12, Label medium, `bgRaised` fill, `textSecondary` label, trailing `chevron.down` 11. Active filter: `prominent` fill, `onProminent` label, showing the chosen value (project names in mono). Outline variant: 1 pt `border`, no fill ("Other folder…"). Opens a `Menu`. |
| Computer chip | A filter chip with a leading 8 pt dot. Green filled: all computers online. Gold filled: connecting, or some offline. Hollow (1.5 pt `controlOutline`): all offline. Text: the computer's name with one computer, "1 of 2 online" with several. |
| Pill (`Pill`) | 20 high, capsule, padding 8, Micro. Tones: attention ("6.0.3 available", "From a link"), done ("Code read"), failed, neutral ("Sample", "Experimental"). Fill is the tone's fill, text the tone's colour. |
| Tag | 18 high, radius 6, Micro medium, `bgRaised`, `textMuted`: "Generated", "Binary", "Renamed", "Large", "remote" |
| Letter badge (`LetterBadge`) | 16 × 16, radius 4.5, mono bold 10. M and R: `bgRaised` with `textSecondary`. A: `doneFill`, `done`. D: `failedFill`, `failed`. VoiceOver: "Modified", "Added", "Deleted", "Renamed". |
| Count pair | `+24` in `done`, `−9` in `failed` (U+2212), Mono small, 6 apart. A zero side is left out. |
| Dot | 8 pt circle. On a dock tab: `attention`, at the top right of the symbol. |

### 5.5 Fields and small controls

| Part | Metrics and states |
|---|---|
| Text field | 46 high, radius 14, `bgRaised`, Body, padding 14. Placeholder in `textMuted`. Focus: 1.5 pt `accent` outline. Error: 1.5 pt `failed` outline and a line under it in Label `failed`. |
| Search field | A text field with a leading `magnifyingglass` 16 in `textMuted` and a clear button |
| Toggle, segmented control, menu, picker | The system controls. Toggle on is system green. |
| Radio and check | 22 circle (a rounded square, radius 6, for multiple choice), 1.5 pt `controlOutline`. On: `prominent` fill with `checkmark` 12 in `onProminent`; the "viewed" circle uses `done` fill. Hit 44. |
| Progress bar | 3 pt high capsule, `accent` on `bgRaised` |
| Mono box | `bgSunken`, radius 12, 0.5 pt `border`, padding 10 × 12, text in Code. Used for commands, raw messages, output. A trailing `doc.on.doc` button (hit 44) copies. |
| Copy confirmation | The glyph turns into `checkmark` for 1.2 s. No toast. |

### 5.6 Bars and headers

Pushed screens and sheets use the system navigation bar (`toolbarTitleDisplayMode(.inline)`); the system draws its buttons in glass and groups neighbours. A root screen hides that bar and draws its own header: the system's bar draws no mark beside a leading title.

| Bar | Content |
|---|---|
| Root header (`RootHeader`) | In `safeAreaBar(edge: .top)` of a root screen, at least 44 high, 16 from the sides. Leading: C mark 25, 10 gap, the title in Screen title, one line; a "Sample" pill after it while sample sessions are shown. Trailing: the screen's icon buttons as glass round buttons (5.3). No glass behind the title; the list scrolls under the header with the soft scroll-edge effect. The title is a header for VoiceOver. |
| Thread header | The system's inline title and subtitle (`navigationTitle`, `navigationSubtitle`). Title in Headline, one line, tail truncation. Subtitle in Caption `textMuted`: the agent's mark 13, the agent's name, a middle dot, the project; with more than one computer a dot and the computer's name. The system centres a short title and moves a long one to the leading edge; that stays. Leading: the system back button (one column only). Trailing: the Changes button and `ellipsis`. The mark is an image inside the subtitle's text (assumption: the system draws it there; if it does not, the subtitle starts with the agent's name). |
| Thread header, computer offline | The subtitle is replaced by `wifi.slash` and "<computer> is offline" in `attention`. |
| Changes button | `plus.forwardslash.minus` and the number of changed files in Label semibold. Hidden when there is nothing to show (no repository and no run with files). Label: "Changes, 3 files". |
| Sheet header | The system's inline title in Headline, centred; a leading close button (`xmark`, "Close"). Sheets with one task and a clear primary button have no other bar items. |
| iPad sidebar top row | `sidebar.left` (hide the sidebar), then at the trailing end `magnifyingglass`, the filter button (6.1) and `plus` (New session) |

### 5.7 Session row (`SessionRowView`, actions `SessionRowActions`, data `HomeRow`)

| Property | Value |
|---|---|
| Height | At least 62. Padding 10 top and bottom, 16 sides. |
| Layout | Tile 32, gap 12, then two lines 2 apart |
| Line 1 | Title in Row (semibold when `isEmphasised`), one line, tail truncation. Status slot at the right, 10 gap. An untitled session shows "New session". |
| Line 2 | Project in Mono small, `textSecondary`. A 2.5 pt dot in `textFaint`. Context in Label, `textMuted`, one line, tail truncation; in Mono small when `contextIsCode`. An empty context drops the dot. |
| Computer label | Right end of line 2, only when `computerName` is set (more than one computer paired): `desktopcomputer` 12, or `wifi.slash` when stale, and the name in Caption, `textMuted`. |
| Separator | 0.5 pt `separator`, from x = 60 to the trailing edge. None after the last row of a section. |
| Pressed | `bgRaised` at 60% for 0.12 s |
| Selected (panes) | `bgSelected`, radius 14, inset 8 from the pane's sides; the separators above and below are hidden |
| Stale | Tile at 50%; the slot follows 5.2; no hue anywhere except Queued |
| Leading swipe | Pin (`pin`) or Unpin (`pin.slash`), neutral tint |
| Trailing swipe | Archive (`archivebox`, neutral), Delete (`trash`, `failed` tint, asks first; only when `canDelete`). A full swipe archives, except on a row that needs you or is running: there the swipe stops at the buttons. |
| Long press | Rename, Pin or Unpin, Mark as seen (`checkmark.circle`, only on a Done or Failed row), Archive, Delete (only when `canDelete`) |

The context line is made by `HomeSections.context` (first match wins): "1 message waits" / "3 messages wait"; a saved copy: "Was running", "Was waiting for your answer", else the saved preview; waiting on the person: the oldest open request's title (a command in mono); failed: the catalogue's sentence for the run's error ("Codex is signed out on studio-mac."), else `Wording.endReason`; else the bridge's preview, which is the end of the agent's last text.

"Mark as seen" makes a Done or Failed row quiet without opening it. The filter menu has "Mark all as seen" for every such row. Neither asks.

Delete asks: "Delete this session?" / "It is deleted on <computer> too. This cannot be undone." / Delete (destructive), Cancel. When messages of the session still wait on this phone or failed, "A message that was not sent is deleted with it." (or "2 messages that were not sent are deleted with it.") stands before the last sentence.

### 5.8 Timeline rows (`TimelineRowView`, data `TimelineRow`)

The list has no spacing of its own. Each row brings the space above it:

| Row | Space above | | Row | Space above |
|---|---|---|---|---|
| user | 16 | | files | 12 |
| fold | 10 | | footer | 6 |
| step, sub-agent, earlier steps | 0 | | error | 12 |
| prose | 12 | | notice, closed request, working | 8 |
| unknown | 8 | | earlier | 8 |
| made | 12 | | | |

Side padding is 16; in panes 20.

**User bubble** (`.user`). Right aligned, at most 86% of the list's width, `bgRaised`, radius 19, padding 9 × 13, Body 16 / 22, `textPrimary`. A text with more than 12 line breaks or more than 600 characters shows its first 12 lines and a text button "Show more" (then "Show less"; kept in `SessionFeed.openRows`). Attachments sit above the text inside the bubble: images as thumbnails 72 × 72 (radius 10, aspect fill, tap opens the viewer), files and mentions as tags with `doc.text` and the name. Under the bubble, right aligned, in Caption `textMuted`: the time (`Wording.clock`). Long press: Copy, Select text.

| Delivery | Look | Line under the bubble |
|---|---|---|
| sent | as above | the time |
| sent as a steer | as above | "Sent into the run" and the time |
| waiting on the phone, online | fill at 60% | "Sending…" |
| waiting on the phone, computer offline | no fill, 1 pt `border` | `clock` "Queued" in `attention`, then "Sends when <computer> is back and Clawdex is open", then text buttons Edit and Delete (Delete in `failed`) |
| queued on the bridge | no fill, 1 pt `border` | `clock` "Queued" in `attention`, then "Sends when this run ends", then text buttons "Send now" (only when the session can steer), Edit (not when `UserRow.canEdit` is false) and Delete |
| failed | no fill, 1 pt `failed` outline | the failure sentence in `failed` (Label), then its action as a text button with the words of `FailureAction.label` (Retry, Try again, Send anyway, Sign in, Start, Trust folder; "Try again" comes with "Continue in a copy" when the session is open in another program and can fork), then Edit and Delete |

Edit puts the message back into the composer, in front of anything typed since, with its attachments (`AppModel.editWaiting`). Delete removes it (`AppModel.deleteWaiting`). On the only message of a session that was never created, Delete closes the empty thread and Edit opens New session again with the same computer, folder and text. Retry, Try again and Send anyway call `OutboxStore.retry` (Send anyway with `force`).

A message in the bridge's queue cannot be changed in place. Edit takes it out of the queue first and then puts it into the composer (`AppModel.editQueued`); when the run took it in the meantime, the bubble stays and one line under it says "This message has already started." A queued message of another device has no Edit when the bridge cut its text or it carries files.

A waiting message can also end as failed with one of these sentences, each with Retry: "Not sent. The bridge restarted first." (the bridge lost its queue), "Removed from the queue on another device.", "This message waited too long to be sent again by itself." (older than a day). A message whose session could not start as shown says why and offers "Start" (6.7). "An attachment of this message is no longer on this phone." has no action of its own; Edit and Delete remain.

**Agent text** (`.prose`). No bubble, full width, Body 16 / 22 with 2 pt line spacing, `textPrimary`. One row per block (`MarkdownBlock`); the first block of a message has the row's usual space above it, every later one 10:

| Block | Look |
|---|---|
| paragraph | Runs with bold, italic, strikethrough. Inline code: mono at 0.85 size. Up to 24 letters without a blank stand on `bgRaised` and never break; a longer one has no box and a medium weight. Links in `accent`, no underline. |
| heading | 2.2. 6 more above. |
| list | Marker column 18 wide: a 5 pt dot in `textMuted`, the number in Body `textMuted`, or a check square 16 (done: `checkmark` in `done`). Items 4 apart. Nested lists indent 18. |
| quote | A 3 pt `separator`-coloured bar at the left, 12 gap, text in `textSecondary` |
| code | The code block below |
| table | A grid in a horizontal scroll view: cells padding 6 × 10, Label; header row semibold on `bgRaised`; 0.5 pt `border` lines; column width by content, at most 240 |
| rule | 0.5 pt `separator`, 6 above and below |
| image | A box of the image's aspect, at most 420 high, radius 18; tap opens the viewer. While loading: `bgRaised`, 240 high. Failed: `photo` in `textFaint` and "Image not available". A path is relative to the session's folder. An image of the web is a row "Show from <host>": a tap loads it, because what an agent wrote must not make the phone call an address nobody chose. |
| Mermaid, SVG, a whole HTML page | Once its fence is closed: a page card (below) in the place of the code, with a button that shows the code. A drawing that cannot be drawn is a code block. |

**Made** (`.made`, `MadeCards`). What the agent made for the person: the `made` list of its steps, outside the fold, and after the run what only the answer names (`MadeRules.named`), drawn once the file is there. Pictures: one alone as an image block; several in a sideways row, 200 high, 8 apart. A page or an SVG file: a page card. Another file: a row at least 56 high with `doc.text` (`safari` when it has only an address), its name and a chevron; a tap reads it and opens it in Quick Look.

**Page card** (`PageCard`). `bgCard`, radius 18, 0.5 pt `border`. On top the picture of the page (at most 420 high), below a hairline a line of 44: `macwindow` or `chart.xyaxis.line`, the name, `arrow.up.left.and.arrow.down.right`. The picture is drawn once, out of sight (`PageShots`): a live page in a row would make scrolling stutter. A tap opens the page itself (6.28).

While the item streams, a block that can still change draws `SessionFeed.block(of:)`; the blocks before it are final and are not drawn again. The last block (`ProseRow.isLast`) ends with the caret. A text the phone holds only in part ends, under its last block (`isTruncated`), with the text button "Show the whole answer" (`SessionFeed.fullText`). The agent's reasoning is not prose: with "Show reasoning" on it is a step "Thought" that opens Step detail; with it off it is not drawn. Long press on any block: Copy, Copy as Markdown, Select text, Share, each for the whole message (`SessionFeed.messageText`).

**Code block.** `bgSunken`, radius 12, 0.5 pt `border`. Header 34 high: one word in Caption medium `textMuted` (`CodeLexer.headerWord`: the fence's first word, for a cited file its name, else "Code"), then at the right `text.alignleft` (wrap lines; filled look when on) and `doc.on.doc` (copy), each hit 44. Body: Code 13 / 20, padding 9 top, 12 sides, 10 bottom, coloured by `CodeLexer`, also while it streams; scrolls sideways unless wrap is on. Wrap is kept per row in `SessionFeed.openRows`. No line numbers. More than 30 lines: 30 are shown, then a row "Show all 214 lines" (Label, `accent`, 36 high) that opens Select text with the code. An open fence (`isOpen`) is drawn the same. A block above 8 KiB takes in new text five times a second (`LiveText`), and its colours follow that rhythm.

**Fold** (`.fold`). 36 high, a 0.5 pt `separator` under it, the whole row is the button. Glyph 15, then the lead in Detail medium `textPrimary`, then time, dot, steps in Mono small `textMuted`, chevron 12 `textFaint` at the right (`chevron.down` open, `chevron.right` closed). Text from `Wording.fold`:

| State | Glyph | Text |
|---|---|---|
| running | C ring | **Running** 2m 14s · 9 steps |
| waiting | C ring, still | **Waiting for you** 1m 02s · 7 steps |
| finished | `checkmark` in `textMuted` | **Ran for** 3m 02s · 11 steps |
| failed | `exclamationmark.circle.fill` in `failed` | **Stopped after** 1m 12s · 5 steps |
| stopped | `stop.fill` in `textMuted` | **You stopped it after** 40s · 3 steps |

The time counts while the run is in progress (`TimelineView`). A run that the bridge did not time has no duration, and the lead then needs no number: "Ran · 9 steps", "Stopped", "You stopped it" (`Wording.fold`). The step count is the larger of what the bridge counted for the run and the steps the phone holds.

Open or closed (`FoldChoices`): a running or waiting fold is open; the newest failed or stopped fold is open; a finished fold is closed unless "Steps: Open" is set. A tap flips what is shown. The person's last tap on a fold always wins over these defaults, also when the run changes state later.

A running fold shows its newest 8 steps (`TimelineDeriver.runningTail`). The steps before them stand behind one row right under the header: "112 earlier steps" (`Wording.hiddenSteps`) in Detail `textMuted` with `chevron.right` 11, 31 high. A tap shows all steps of that run. So a run of 300 steps is 10 rows tall while it works, and the newest step is always the last row.

**Step** (`.step`). At least 31 high. Symbol 16 in a 20 slot, `textMuted` (by `ToolKind`, 2.6). Verb in Detail `textSecondary`. Target in Mono small `textMuted`, one line, middle truncation. Right end: the result, then `chevron.right` 11 `textFaint` when `opensDetail`.

| Result | Text | Colour |
|---|---|---|
| passed | `passed` | `done`, Mono small |
| failed | `exit 1`, `1 failed`, `declined` | `failed`, Mono small |
| cut off | `cut off` | `textMuted`, Mono small |
| counts | `+9 −3` | count pair |

The running step: the ring takes the symbol's place, the verb is `textPrimary` with shimmer. Verbs: "Ran", "Edited" ("Edited 3 files"), "Read", "Searched", "Fetched", "Thought"; neighbouring reads and searches are one row, "Read 4 files and searched twice"; any other tool shows its own title. A tap opens Step detail (6.23). An edit step with `diffPreview` shows, indented 29: a box (radius 12, `bgSunken`, 0.5 pt `border`) with at most 5 diff lines (5.12, no line numbers); a tap opens Changes at that file. Only the newest edit of a run that has not ended carries this preview.

**Sub-agent** (`.subagent`). A step row with `person.2`, the title in Detail `textSecondary`, and under it in Label `textMuted` the last line and "· 3 steps". Running: the ring. A tap opens Step detail, which lists its steps. While a sub-agent runs, its row is the sign of work; there is no working row.

**Changed-files card** (`.files`). A card (2.5), radius 18. Header 44: `plus.forwardslash.minus` 16 `textMuted`, "3 files changed" in Choice semibold, the total count pair at the right. One row per file, 40 high, at most 4, hairlines between: letter badge, path in Mono small (folder part `textMuted`, name `textPrimary`, head truncation), count pair. More files: a row "and 8 more" in Label `textMuted`. A file the bridge has no diff for (`noDiff`) carries the tag "No diff" in place of its counts. Footer, padding 12: "Review" (small primary), "Commit…" (small secondary, only when `canCommit`), and at the right `arrow.triangle.branch` 12 and the branch in Mono small `textMuted`. Review opens Changes for this run; a file row opens it at that file.

**Answer footer** (`.footer`). 28 high. Left: `doc.on.doc` 15 (hit 44), copies the answer as Markdown. Right, Caption `textMuted`: "9:41 · 3m 02s" (end time and run length). A run without times shows the end time alone, or nothing. A time that is not today carries its day: "Mon 9:41" (`Wording.clock`). While only a saved copy is shown: "Saved on this phone at 9:36".

**Error card** (`.error`). A card (2.5), radius 20, padding 14. `exclamationmark.triangle.fill` 18 in `failed` and the title in Row semibold (the catalogue's sentence, design 9.2). Explanation in Detail `textSecondary`: "The run stopped while `<last step>` was running. The 2 files it changed are still changed." (first sentence only when a step was cut off; second only when the run changed files). The bridge's raw message in a mono box, at most 4 lines. Actions in one row (`ErrorRow.actions`): the catalogue's fix as a small primary button (left out when it would fix an agent that is ready again); "Try again" as the next button when a message started the run (it sends that message again as a new one); "Copy details" last, as a text button with `doc.on.doc`.

**Notice** (`.notice`). One line in Detail: `info.circle` (`textMuted`), `exclamationmark.triangle.fill` (`attention`) or `exclamationmark.circle.fill` (`failed`) by level, then the text in `textSecondary`. With `retryAt`: a countdown after the text, "· in 6 s", in Mono small. An agent that does not say when it tries again has no countdown. An error notice that says the same as the error card under it is left out. A stopped run without steps ends with the notice "You stopped it".

**Closed request** (`.request`). One line in Detail `textMuted`: `checkmark` (`done`) when allowed, `xmark` (`failed`) when rejected, `checkmark.circle` otherwise; then the words of `RequestRules.closedText` as plain text: "Approved: npm run db:migrate", "Rejected", "Answered", "Declined", "Answered on <device>", "Answered by the agent", "No longer needed".

**Working** (`.working`). Ring 15 and the label in Detail `textMuted` with shimmer: "Thinking", "Waiting to retry", "Stopping". Shown while a run is in progress and none of its rows is running or streaming; never while a request is open.

**Earlier** (`.earlier`). A centred text button "Show earlier messages" (Label, `accent`, 44 high); a ring while loading; "Could not load. Try again" in `failed` after a failure.

**Unknown** (`.unknown`). The title in Detail `textSecondary` and the text in Label `textMuted`, at most 3 lines.

**Task chip.** A glass capsule 34 high above the bottom stack while the session has a plan with entries and no request card is open: `checklist` 16, "Task 4 of 5" in Label medium, a dot, the current task in `textMuted`, one line. The number is the position of the first entry in progress, else the count of finished entries. A tap opens the plan sheet (6.22). A session without a plan has no chip.

### 5.9 Banners

In a thread: glass, radius 18, padding 10 × 14, 12 from the sides, above the composer. On home: the same layout as a card (2.5) at the top of the list (`HomeNotice`). Symbol 20 at the left. First line in Label semibold `textPrimary`, second line in Label `textSecondary`. One small secondary button at the right. (`BannerView`)

The words for a computer that is not connected are `Wording.link`, the same in a thread's banner, on home's card, on the computer's page and in an empty home; the button's words are `FailureAction.label`.

| Banner | Symbol | First line | Second line | Button |
|---|---|---|---|---|
| No answer | `wifi.slash`, `attention` | "<computer> cannot be reached." / "<computer> did not answer in time." / "<computer> closed the connection." / "<computer> sent something this app does not understand." | "Trying again in 8 s." ("Trying again now." at zero) | Retry |
| The same, on home | as above | as above | as above; with saved rows on screen also "Showing what was saved at 9:36." | Retry |
| Phone offline | `wifi.slash`, `attention` | "This phone is offline." | "Showing what was saved." | none |
| Back online (2 s, then it leaves) | `checkmark.circle.fill`, `done` | Back online | 1 queued message sent. (left out when none was) | none |
| Pairing no longer valid | `exclamationmark.triangle.fill`, `failed` | "<computer> no longer accepts this phone." | none | Pair again |
| Bridge too old | `exclamationmark.triangle.fill`, `attention` | "<computer> needs a bridge update." | "Until then, answer requests on the computer." | Update bridge |
| App too old | `exclamationmark.triangle.fill`, `attention` | "Update Clawdex to use <computer>." | none | Open App Store |
| No key on the bridge | `exclamationmark.triangle.fill`, `attention` | "The bridge on <computer> runs without a pairing key." | `clawdex init` in mono | Copy command |
| Not a bridge | `exclamationmark.triangle.fill`, `attention` | "No Clawdex bridge answers at <computer>'s address." | none | Open computer |
| Queue paused | `clock`, `attention` | Queued messages are paused | the bridge's sentence | Send them (and a text button Clear) |
| Session locked elsewhere | `lock`, `attention` | Open in another program on <computer> | You can read along. | Continue in a copy (only when the session can fork) |
| History not current | `exclamationmark.triangle.fill`, `attention` | "Showing the copy saved on this phone" | the bridge's sentence, or "<computer> is still reading this session." while it loads | none |

Trouble shows after 0.8 s; recovery at once; a failure stays on screen while a new try runs (`TroubleDelay`). With the phone offline one banner replaces the per-computer ones. A thread shows one banner: the connection's first, then the lock, then the queue, then the history.

A refused action: when the computer refuses what a person asked for from a menu or a row (Rename, Archive, Unarchive, Delete, Continue in a copy, Hand back to the terminal), the screen where it was asked shows the catalogue's sentence in a banner (`BannerView`, `exclamationmark.triangle.fill` in `failed`, no button) for 4 s: at the top of a list, above the composer in a thread. It takes the place of the screen's banner for those seconds, and nothing else changes. A hand-back that worked shows "Handed back" / "Continue in the terminal." with `checkmark.circle.fill` in `done` for 2 s.

### 5.10 Composer (`ComposerBar`, rules `ComposerRules`)

Floats at the bottom of a thread through `safeAreaBar`, 12 from the sides: one glass shape, at least 48 high, radius 24. It has two forms, and the change between them is a movement (`ComposerLayout`; none with Reduce Motion):

- **At rest** (no keyboard, no draft): one line with the plus button, the text, the microphone and send.
- **Writing** (the keyboard is up, or there is a text or an attachment): the text has the whole width, and below it stand the plus button and the agent chip at the left, the microphone and send at the right.

| Part | Value |
|---|---|
| Plus button | `plus` 21, hit 44 × 48. Opens the attach sheet. Label "Add". |
| Attach sheet (`AttachSheet`, scene `attach`) | Medium. The newest photos in one row, 120 high (the system draws it, so the app needs no access to the library), and "Add 2 photos" once some are picked. Then rows of 54 with a symbol in a circle of 40: Camera, Photo library, File, Mention a file (inserts "@"), Saved prompts, Record a voice message. The first three are off at 8 attachments. What cannot be added is said at the top of the sheet. New session has the same entries in a menu. |
| Attachment strip | Above the text, only when there are attachments: a horizontal row, 8 apart, 10 above the text. Image: thumbnail 56 × 56, radius 10. File: a capsule 32 high with `doc.text` and the name (at most 160 wide). Each has a remove button: an 18 pt `xmark.circle.fill` at the top right (hit 44), label "Remove <name>". |
| Text | Body 16 / 22, grows to 6 lines and then scrolls. Placeholder `ComposerRules.placeholder`: "Message Codex", or "Message" for a long name; while a request of the session is open "Answer above, or write what to do next"; in `textMuted`. |
| Agent chip (`ComposerRules.chip`) | 32 high (hit 44), `bgRaised` at 60%. Always: the agent's mark 16 and `chevron.up.chevron.down` 12. Only while writing. The model's name and the effort ("Atlas · Medium", Caption `textSecondary`, middle truncation) when the composer is at least 300 wide. The mode's name (Caption medium `textSecondary`) when the composer is at least 480 wide or the agent names no model, and the session is not in the agent's most careful mode. A full-access mode always has `exclamationmark.triangle.fill` 12 in `attention`. From 80% of the context window a ring 14 with the used share: `attention`, and `failed` from 95%. Opens the options sheet (6.8). Label "Options for <agent>", then what the chip shows: "Atlas, Medium, Full access, context 84% used". |
| Accessory | `ComposerRules.accessory`: `mic` 21 in a 34 slot (hit 44), or a `stop.fill` button of the same size while a run is in progress and there is a draft, or nothing. |
| Send circle | 34 (hit 44 × 48), by `ComposerRules.button`, see below |

| Button state | Circle | Tap | Label |
|---|---|---|---|
| disabled | `arrow.up`, `bgRaised` fill, `textFaint` glyph | nothing | "Send", dimmed |
| send | `arrow.up`, `prominent` fill, `onProminent` glyph | sends; while a run is in progress the bridge queues it. A long press then offers "Send now" and "Queue" when the session can steer. | "Send" |
| stop | `stop.fill` 15 on `bgRaised`, the ring 40 turning around it | stops the run; the working row says "Stopping" until it ends | "Stop" |
| queue | `clock` on `bgRaised`, `textPrimary` glyph | the message waits on the phone | "Queue message" |

For 0.6 s after a send the circle stays the disabled arrow before it turns into Stop (`ComposerRules.stopGuard`): a double tap on Send never stops the run it just started.

Under the composer, when there is something to say, one line in Label `failed`: `composer.notice` ("This message is too long."), what `ComposerModel.attach` answers ("A message can carry 8 attachments.", "<name> is larger than 20 MB."), or the voice failure for 4 s.

**Suggestions.** While `composer.trigger` is set and there are suggestions, a list floats above the composer, 8 gap: `bgCard`, radius 18, 0.5 pt `border`, at most 5 rows of 44, scrolling. A mention row: `doc.text` 16 `textMuted` (`folder` for a path that ends in `/`), the path in Mono small with head truncation. A command row: "/name" in Mono small `textPrimary`, the hint and the detail in Label `textMuted`. A tap completes the token. The keyboard stays up. While a file search is running: one row with a ring and "Searching files…". No match: "No matching files." VoiceOver announces "5 suggestions".

**Voice.** Tap `mic`: the whole composer becomes one line: `waveform` 18 in `accent` (variable colour while sound comes in), the time `0:07` in Mono small, and "Listening…" in `textMuted`; the accessory becomes `xmark` (Cancel) and the send circle becomes `checkmark` on `prominent` (Done). Done: the row shows a ring and "Transcribing…"; then the text is appended to the draft. The microphone is not drawn when the bridge has no voice feature or the computer is offline.

**Draft.** Kept per session, restored when the thread opens and after a relaunch. Opening a thread does not focus the field. New session does.

### 5.11 Request cards (`ApprovalCard`, `QuestionCard`, rules `RequestRules`)

A card sits in the bottom stack, 12 from the sides. It is a card of 2.5 (`cxCard`): `bgCard`, radius 24, the hairline, padding 14. Both kinds draw the hairline; without it a card has no edge in light mode.

**Height.** A card takes at most 70% of the thread's room between the top bar and the keyboard or the bottom edge (`RequestRules.cardShare`), at every text size. What is taller scrolls inside the card as one piece (`CappedScroll`); nothing inside a card scrolls by itself. So the thread never disappears behind a card, and the choices always come after the whole command.

**Approval.** Above the composer, 8 gap. The composer stays usable.

| Part | Value |
|---|---|
| Eyebrow | `exclamationmark.shield.fill` 15 and the text of `RequestRules.eyebrow` in Micro bold, upper case, `attention`. At the right, when several wait: "1 of 2" in Caption semibold `textMuted`. |
| Title | `RequestRules.title` in Headline. It names the agent and the computer. |
| Command box | A mono box (5.5): `$` in `textMuted`, then `RequestRules.subject` in Code 13 / 19, wrapping anywhere, never truncated. Under a hairline: `folder` 12 and the working folder in Mono small `textMuted` (home shown as `~`). |
| Diff box (edits) | The same box. Header 34: letter badge, path, count pair, `arrow.up.left.and.arrow.down.right` (opens Changes at that file). Up to 8 diff lines of the first file's patch (`feed.patch(of:path:)`); the expand button shows the rest in Changes. Several files: one header row each; only the first shows lines. While the patch loads: a ring. If the step is not on the phone: paths only. |
| Paths (read, other) | The paths, one per line, in the mono box. No paths: the request's title. |
| Choices | Stacked, 8 apart, in the order of `RequestRules.ordered`. Each at least 46 high, radius 15, padding 11 × 14, symbol 18 at the left, the agent's label in Choice, left aligned, up to 4 lines; text between backticks in mono. Under a choice with `endsTurn`: "Ends the run" in Caption `textMuted`, inside the button. |

| Kind | Fill and label | Symbol |
|---|---|---|
| allow once | `prominent`, `onProminent`, semibold | `checkmark` |
| allow always | `bgRaised`, `textPrimary`, medium | `checkmark.circle` |
| other | `bgRaised`, `textPrimary`, medium | none |
| reject once | `failedFill`, `failed`, medium | `xmark` |
| reject always | `failedFill`, `failed`, medium | `xmark.circle` |

| Eyebrow | Title |
|---|---|
| APPROVE A COMMAND | <Agent> wants to run this on <computer> |
| APPROVE AN EDIT | <Agent> wants to edit 1 file / 3 files on <computer> |
| APPROVE ACCESS | <Agent> wants to read a file / files on <computer> |
| APPROVE WEB ACCESS | <Agent> wants to open a web address from <computer> |
| APPROVE A TOOL | <Agent> wants to use a tool on <computer> |
| APPROVE A PLAN | <Agent> has a plan and wants to start |
| SIGN IN | Sign in to <Agent> |
| NEEDS YOU | the request's own title |

States:

- Arrives with the move of section 3, a warning haptic and an announcement. Choices ignore taps for 0.4 s.
- Answering: the tapped choice shows a ring in place of its symbol; the others are disabled.
- Failed: one line in Label `failed` under the choices (the catalogue's sentence); choices are enabled again.
- Computer offline: the choices are replaced by one line in Label `textSecondary`: "Reconnect to answer. The agent is waiting on <computer>."
- Keyboard up: the card shrinks to a glass bar 44 high: the eyebrow's glyph, the eyebrow's words in sentence case ("Approve a command") in Label semibold, and a small secondary button "Review" that puts the keyboard away.
- "Allow always" with the setting on: Face ID (or the passcode) first, with the reason "Confirm that <agent> may always do this."
- Plan review: in place of the command box, the plan's Markdown (the text of the item the request is about) as agent text, with `arrow.up.left.and.arrow.down.right` opening it in the plan sheet. A long plan makes the card scroll. If that item is not on the phone, the plan is left out and the title stands alone.
- Unknown kind without choices: the title and one line "Answer this on the computer."
- Sign-in: the title, the agent's own sentence, "Sign in" (primary; opens 6.12) and "Not now" (text button; cancels the request).
- Opened by a notification's action, and no answer went out, for whatever reason (section 9): one line in Label `textSecondary` above the choices: "Not sent from the notification. Answer here."
- After an answer the card leaves and the timeline shows the closed row.

**Question.** Replaces the composer, because the answer is the next message. scene: `question`

| Part | Value |
|---|---|
| Eyebrow | `questionmark.bubble.fill` and QUESTION; at the right "1 of 2" and the decline button (`RequestRules.decline`) as a text button (Label, `accent`, hit 44): "Skip" when the agent goes on without the answer; "Decline" when declining ends the run, with "Ends the run" in Caption `textMuted` in front of it; "Skip" with "May end the run" when the agent does not say. |
| Question | The field's title in Headline; its detail under it in Detail `textMuted`. A request with several fields shows them one under the other, 16 apart, each with its title in Row semibold. |
| Choice row | Radio 22 (one answer) or check square 22 (several), 12 gap, title in Row medium, detail in Label `textMuted`. Padding 11 top and bottom, hairline between rows. The whole row is the target. |
| "Something else…" | For a choice with an `otherFieldID`: a text field under the choices with `pencil` and the placeholder "Something else…". Typing clears the radio. |
| Text, number | A text field; number uses the decimal pad. A secret field is a secure field. |
| Yes or no | A row with the title and a toggle |
| Footer | Collapse (glass circle 44, `chevron.down`, "Hide question"), "Send answer" (primary, 50 high, takes the width), Stop (circle 44, `stop.fill`, only while a run is in progress and can be stopped) |

States: "Send answer" is disabled until `RequestRules.canSend`. Collapsed: a glass bar 44 high, `questionmark.bubble.fill`, "Question waiting" and a small primary button "Answer"; the composer comes back under it. Sending: a ring in the button. Failed: a line in `failed` above the footer. Offline: the footer is replaced by "Reconnect to answer. The agent is waiting on <computer>." With several questions the card shows the next one after each answer.

### 5.12 Diff (`ChangesScreen`, one line `DiffLineView`, rules `ChangesRules`, model `DiffHunk`)

A `List` in plain style: one section per file, rows recycle, headers stick. `defaultMinListRowHeight` is 1; rows have no insets and no separators.

| Part | Value |
|---|---|
| Line | At least 20 high, Mono small 12 / 20, **wraps**. Continuation lines start at the code column, never at the screen's edge: the number and sign columns are a hanging indent. Background the full width. |
| Columns | New line number (old number for a removed line) 32 wide, right aligned, Mono micro `textMuted`. Sign column 10 wide: `+` or `−` in the bar colour. Code starts 3 after it. Without real positions (`showsLineNumbers` false) the number column is left out. |
| Added / removed | `diffAddBg` / `diffDelBg`, a 3 pt bar at the left edge in `diffAddBar` / `diffDelBar`. When a removed line is followed by an added line, `UnifiedDiff.changedRanges` marks the changed part of each with `diffDelWord` / `diffAddWord`, radius 3. |
| Colours | `UnifiedDiff.tokens`: a hunk is read as a whole, so a comment over several lines keeps its colour. Made once when a patch arrives (`ChangesFileState.tokens`; a request card and Step detail make them once when their patch arrives), never while a line is drawn. Files with more than 400 changed lines are plain. |
| Hunk header | 26 high, Mono micro `textMuted`, at the code column: the text after the second `@@`. Left out when empty. |
| Unchanged gap | Between two hunks: 28 high, `bgSunken` between hairlines, `arrow.up.arrow.down` 12 and "28 unchanged lines" in Label `textMuted`. Not a button. |
| File header | 46 high, `bgScreen` (`bgSheet` in a pane), sticks while its file scrolls. `chevron.down` or `chevron.right` 12, letter badge, path in Mono small medium (folder part `textMuted`, head truncation), an optional tag, count pair, the "viewed" circle 22 (hit 44). A tap on the header folds or unfolds. |
| Viewed | Marking a file viewed folds it. The mark is kept while the file's counts stay the same. |
| Starts folded | Generated files (tag "Generated"), files with more than 400 changed lines (tag "Large"), files marked viewed |
| Body states | not loaded or loading: one row with a ring. `summaryOnly`: one row in Label `textMuted`: "Binary file" or "Too large to show here". Cut by the bridge: after the last line a row "This diff is cut at 192 KB." failed: the sentence in `failed` and a text button "Try again". |
| Long press on a line | Copy line; Ask about this line (puts the path, the line number and the line as a quote into the session's composer, `ChangesRules.quote`; Changes stays open) |
| Long press on a file header | Copy path, Mark as viewed / not viewed, Discard changes… (uncommitted scope only) |

Discard asks: "Discard changes to <file name>?" / "The file goes back to the last commit. This cannot be undone." (for a new file: "The file is deleted. This cannot be undone.") / Discard (destructive), Cancel.

### 5.13 Grouped lists and sheets

| Part | Metrics |
|---|---|
| Grouped screen | `bgScreen` (`cxScreenList`); cards of 2.5 with radius 22 (`GroupedCard`), 16 from the sides |
| Row | At least 52 high, padding 8 × 14. Icon tile 30 (radius 8, `bgRaised`, symbol 18 `textSecondary`). Label in Row. Second line in Label `textMuted`. Value in Row `textMuted` (mono for addresses and versions). `chevron.right` 13 `textFaint` when it leads somewhere. Hairline from x = 56. Pressed: `bgRaised` at 60%. |
| Group title | Label semibold `textMuted`, 22 above, 8 below, 30 from the left |
| Group footer | Label `textMuted`, 8 above, 30 from the sides |
| Sheet | `bgSheet` background, the system's grabber and corner radius, medium and large detents unless a screen says otherwise. A sheet with typed input that would be lost asks before it closes: "Discard what you typed?" Discard, Keep editing. |

Build grouped screens from a `ScrollView` with these parts, or from a `Form` restyled to match; the look above is what counts.

**Sheets are one stack** (`Router.sheets`). The root view presents the lowest sheet and each sheet presents the one above it (`sheetLevel`); `.sheet(` is written in one file. No view ever has two sheets to present.

| Case | Call | What the person sees |
|---|---|---|
| A sheet leads to another sheet: Commit to Branches, "Insert a prompt" to the prompt editor, New session to Sign in or Agent problem, any sheet to Select text | `Router.present` | The second sheet over the first. The first is there again when the second closes. |
| One sheet follows a finished one: "Paired" to New session, a banner's "Pair again" | `Router.show` | The lowest sheet changes from one to the other in one step. |
| Steps of one task: the options, the folder picker and Clone inside New session | pushed inside the sheet's own navigation stack | A back button inside the sheet. |

A level never goes from one sheet to the next by way of "no sheet" with a pause: the closing sheet would show the new content and keep the old state. What must open after the person closed a sheet waits for that sheet's `onDismiss`. The content of every sheet carries `.id(route.id)`.

### 5.14 Dock (`Dock`)

One column only. The root screen of every tab carries it, and so does every screen of the Computers and Settings tabs (`Router.dockVisible`). On the Sessions tab a thread, Changes and the archive are full screen and have their own bottom bar.

| Property | Value |
|---|---|
| Bar | Glass capsule, 62 high, 4 inner padding, 21 from the left edge, in `safeAreaBar(edge: .bottom)` with 4 under it |
| Tab | 54 high capsule. Width `ShellLayout.dockTabWidth`: a third of what the window leaves beside the margins and the New session button, 61 in a window 320 wide, never under 60, at most 104; 84 or more from 388 wide. Symbol 24, 2 gap, Dock label. |
| Selected | Neutral pill (`textPrimary` at 11%), `textPrimary`, the filled symbol |
| Unselected | `textMuted`, outline symbol |
| Dot | 8 pt `attention` at the top right of the symbol. On Sessions: something needs you (`home.somethingNeedsYou`). On Computers: a computer is offline, an agent has a problem or a bridge is too old (`home.computerTrouble`). No counts. |
| New session | Glass circle 62, 21 from the right edge, `plus` 26. Opens New session (6.7). |
| Behaviour | A tap on the selected tab goes to its root. A tap on Computers with exactly one computer paired opens that computer (`Router.select`). Hidden while home's search field has the keyboard and while a sheet is up. Does not scale with text size; each item offers the Large Content Viewer. |

### 5.15 Empty states and skeletons

- Empty state (`EmptyState`): centred; the C mark 48 in `textFaint`; title in Headline; one sentence in Label `textMuted`, centred, at most 280 wide; at most two buttons (small primary, small secondary).
- Skeleton: the real row layout with `bgRaised` bars in place of text (title bar 60% of the width and 14 high, second bar 40% and 10 high), a slow fade between 1.0 and 0.5 (none with Reduce Motion). Shown only when there is nothing saved to show, and only after 0.3 s.

## 6. Screens

Every screen lists layout, states and exact copy. "Offline" means the session's computer is not online (`LinkState`). Text in double quotes is the copy. Each state names its demo scene.

### 6.1 Home: Sessions (`HomeScreen`) scene: `home`

**Layout.** Root header (5.6): C mark, "Sessions"; trailing `magnifyingglass` ("Search sessions") and `line.3.horizontal.decrease` ("Filter"). Under it a chip row that scrolls sideways (16 margins, 8 apart): computer chip, project chip, agent chip. Then cards for computers in trouble (5.9). Then the list: a `List` in plain style on `bgScreen`, rows without insets or system separators; section headers are ordinary rows (they do not stick). The dock floats over the end of the list. Pull down to refresh (asks every online computer to look for sessions again).

**Sections** (`HomeSections.build`):

| Section | Holds | Order |
|---|---|---|
| Needs you | Approve, Answer | longest wait first |
| Running | runs in progress | newest start first |
| Pinned | pinned sessions that are in neither section above | latest activity first |
| Recent | the rest, touched in the last 7 days | latest activity first |
| Earlier | the rest | latest activity first |

Header (`SectionHeader`): Label semibold `textMuted`, the count after it in regular; padding 16 top, 6 bottom, 16 sides. Empty sections are left out. Earlier is one shelf row, "Earlier · 42 sessions" with `chevron.right`, that opens in place (and closes again); at its end, while the computer has older sessions, a text button "Show older sessions". With grouping by project or by computer there is one section per name, ordered by its newest row.

**Chips and menus.**

| Control | Content |
|---|---|
| Computer chip menu | "All computers"; then one item per computer: name and state ("Connected", "Connecting…", "Offline since 9:36", "Needs an update", "Pair again"); "Add a computer…" (opens pairing) |
| Project chip | "All projects"; menu: every project name of the sessions held, in mono. Two folders with the same name show their parent too. |
| Agent chip | "All agents"; menu: every agent name |
| Filter menu (`home.filter`) | In panes, where the agent chip has no room: "Agent" with "All agents" and every agent name. "Group by" with Status, Project, Computer (only with several computers); "Only sessions from Clawdex" (`iphone`, with a tick; the setting of 6.14); "Mark all as seen" (`checkmark.circle`); "Archived sessions" (6.20) |
| Search | A tap on the glass puts a search field in place of the chip row and focuses it; "Cancel" at its right. Placeholder "Search sessions". Rows are filtered as you type (every word must occur in the title, the project or the context); after 0.3 s the computers are asked too, so older sessions appear. |

**States.**

| State | What shows | Scene |
|---|---|---|
| Normal | sections as above | `home` |
| No rows yet: a first connection is on its way, or the bridge is still reading an agent's sessions | six skeleton rows (5.15). Never "No sessions yet" while that is not known. (`HomeEmpty.connecting`) | - |
| No sessions | Empty state: "No sessions yet" / "Start one here, or pick up one that you started in a terminal." / "New session" | `homeEmpty` |
| Search or a filter hides every row | "No sessions match" / "Nothing fits the search or the filter." / "Clear" (small secondary; clears both) | `homeNoResults` |
| Only the setting "Only sessions from Clawdex" hides every row | "No sessions from Clawdex yet" / "Sessions you started in a terminal or another program are hidden." / "Show all sessions" (small secondary; turns the setting off). (`HomeEmpty.noneStartedHere`) | - |
| No computer paired (the last one was forgotten) | "Pair a computer to start" / "Clawdex runs agents on your own computer." / "Scan QR code", "Enter the address by hand" | - |
| No computer answers and nothing is saved | Empty state with the words of 5.9 for the first computer in trouble and its button ("studio-mac needs a bridge update." / "Update bridge"); where 5.9 has no second line: "Your sessions show here when <computer> answers." Never "New session". (`HomeEmpty.unreachable`) | `homeNeedsUpdate` |
| A computer is offline | Its card at the top (5.9). Its rows move out of Needs you and Running into Recent, lose their hue and show `wifi.slash` with the age of their own last activity (5.2). Queued keeps its gold. | `homeOffline` |
| A bridge restarted | The rows it has not listed again are drawn as saved copies. They are dropped once the bridge has read the agent's sessions and does not list them. | - |
| Phone offline | One card "This phone is offline"; every row is stale | - |
| Bridge too old, pairing invalid, no bridge at the address | The matching card (5.9) over the saved rows | - |
| Long title | One line, tail truncation; the status slot never shrinks | `home` |
| Large text | 4.1: chips wrap, every part of a row has its own line | `home` at the large text size |
| Panes | The same list is the sidebar: `bgSheet`, rows 58 high, the open session selected (5.7). No dock. Top row and foot bar: section 7. | `home` on iPad |
| Sample sessions | "Sample" pill beside the title. A footer row at the end of the list: "These are sample sessions." and a text button "Pair a computer". | - |

**Row actions.** 5.7. Rename uses an alert with a text field, title "Rename session", buttons "Rename" and "Cancel". Archive acts at once and needs no confirmation (the Archived list brings it back).

### 6.2 Thread (`ThreadScreen`) scenes: `threadRunning`, `threadDone`, `threadFailed`, `threadOffline`, `threadLong`, `threadElsewhere`, `threadLoading`, `threadQueued`, `threadMade`, `threadWriting`

**Layout.** Thread header (5.6). The timeline (`TimelineList`): rows of 5.8, text column at most 720. The bottom stack in `safeAreaBar(edge: .bottom)`, 8 between its parts, top to bottom: task chip; banner (5.9); request card or its collapsed bar; composer, or the question card in its place.

**Menu** (`ellipsis`): Rename; Options (`slider.horizontal.3`); Pin or Unpin; Web preview… (`safari`, only when the bridge has the preview feature); Continue in a copy (only when the session can fork); Hand back to the terminal (only when `can.release`); Archive; Delete (destructive, asks, only when the session can be deleted).

**Scrolling** (`TimelineList`, rules in `TimelineColumn`). The thread opens at its newest row, at every text size and whatever covers its end.

- The list is *pinned* while its end is at most 24 pt below the visible end. What covers the list (the bottom stack, the keyboard) counts as not visible.
- Pinned, the list stays at its end through everything: growing text, the keyboard, a request card that arrives or grows, a turn of the device. Without animation.
- A drag, a tap on the status bar (it goes to the top) or a page scroll of VoiceOver that takes the end more than 24 pt away unpins.
- Unpinned, nothing on screen moves: not while text grows below, not while rows above are drawn for the first time, not when earlier messages come in. The first row in view stays where it is. A turn of the device and a change of the text size keep that row too.
- Unpinned, a glass circle 40 with `chevron.down` ("Scroll to latest", `thread.latest`) appears centred, 8 above the bottom stack. That button and sending a message go to the end and pin the list again, from any distance.
- Dragging the list puts the keyboard away.
- Rows pass under the header and the bottom stack with the system's soft edge.
- VoiceOver reads the rows from top to bottom in their order. The actions of a row's long press are its custom actions.

The list holds the newest 300 rows; the first row is then "Show earlier messages". In a pane, another session is a new list that opens at its own end.

**States.**

| State | What shows | Scene |
|---|---|---|
| Run in progress | Fold open: "Running 2m 14s · 6 steps". Steps with results; the edit shows its diff. Text streams with the caret. Task chip. The send circle is Stop inside the turning ring. | `threadRunning` |
| Run finished | Fold closed: "Ran for 3m 02s · 11 steps". The answer. The files card. The footer "9:41 · 3m 02s". | `threadDone` |
| Run failed | Fold open: "Stopped after 1m 12s · 5 steps"; the cut-off step says `cut off`. The error card. | `threadFailed` |
| Run stopped by the person | Fold: "You stopped it after 40s · 3 steps". No error card. | - |
| Waiting for the person | Fold: "Waiting for you 1m 02s · 3 steps", ring still. The request card. | `approvalCommand`, `question` |
| A long run with queued messages | The fold "Running 38m 12s · 120 steps", the row "112 earlier steps", the newest steps, a sub-agent row, a retry notice with a countdown, then two queued bubbles | `threadQueued` |
| Offline | Header subtitle "<computer> is offline". Footer "Saved on this phone at 9:36". A new message is an outlined bubble marked Queued. Banner above the composer. Send shows `clock`. | `threadOffline` |
| Loading, nothing saved | Skeleton: one bubble shape at the right, a fold bar, three text bars. The composer is usable. | `threadLoading` |
| Could not load, nothing saved | Empty state: the failure sentence and "Try again" | - |
| Session gone | Saved rows stay. In place of the composer one line on `bgCard`: "This session no longer exists on <computer>." and a small secondary button "Close". | - |
| Open in another program | The banner "Open in another program on <computer>" (5.9). A refused message is a failed bubble with "Try again" and "Continue in a copy". "Hand back to the terminal" is refused while a run is in progress: "A run is in progress. Wait for it to end, or stop it." | `threadElsewhere` |
| New session, nothing sent | No rows, no placeholder art. The composer has focus. | - |
| The bridge has not read the history yet, or cannot | Saved rows stay, with the banner "Showing the copy saved on this phone" (5.9). With nothing saved: the skeleton while it loads, else the bridge's sentence as a notice row. | - |
| Long text | Table, nested list, quote, a long code line that scrolls sideways, a title of two lines in the header at large sizes | `threadLong` |
| Streaming | Text that grows 20 times a second for 15 s | `threadStreaming` |
| Panes | No back button. Side padding 20. The computer is in the subtitle. | iPad |

### 6.3 Requests in the thread scenes: `approvalCommand`, `approvalEdit`, `planReview`, `question`

The thread stays in place and can be scrolled. The fold reads "Waiting for you". The card is 5.11.

| Scene | Copy |
|---|---|
| `approvalCommand` | APPROVE A COMMAND / "Codex wants to run this on studio-mac" / `$ npm run db:migrate -- --env staging` / `~/code/atlas-api` / "Yes, proceed" / "Yes, and don't ask again for commands that start with `npm run db:migrate`" / "No, and tell Codex what to do differently" with "Ends the run" under it |
| `approvalEdit` | APPROVE AN EDIT · 1 of 2 / "OpenCode wants to edit 1 file on studio-mac" / `src/lib/dates.ts` +6 −4 and its first lines / "Allow once" / "Always allow" / "Reject" |
| `planReview` | APPROVE A PLAN / "Codex has a plan and wants to start" / the plan / "Yes, start" / "Yes, and accept edits without asking" / "No, keep planning" |
| `question` | QUESTION · 1 of 2 · Skip / "Which storage should the cache use?" / SQLite: "One file. Survives restarts and is easy to inspect." / In memory: "Fastest. Lost when the app quits." / Files in Caches: "Simple, but slow to query." / "Something else…" / "Send answer" |

The labels of choices are always the agent's own words. The app's words are the eyebrow, the title, "Ends the run" and the decline button of a question.

### 6.4 Changes (`ChangesScreen`) scenes: `changes`, `changesEmpty`

**Layout.** Header: back; title "Changes"; subtitle from `ChangesRules.subtitle`: "12 files · +486 −173 · atlas-api"; trailing `list.bullet` ("Files": a menu of every file, a tap scrolls to it) and `ellipsis`. Under the header one row, 44 high: the scope chip (`arrow.triangle.branch`, "Uncommitted" or "This run", a menu of the two; "This run" only when a run with changed files exists), and at the right "3 of 12 viewed" in Label `textMuted` with a progress bar 56 wide. Then the file sections (5.12). A glass dock floats at the bottom, 12 from the sides: a capsule with `chevron.up`, `chevron.down` ("Previous file", "Next file") and "1 of 12" in Label; "Ask" with `text.bubble` (a glass capsule: puts a mention of the file in view into the session's composer and returns to the thread); and the primary "Commit…" (50 high; only in the Uncommitted scope with at least one file). The header's Changes button of a thread opens the Uncommitted scope; "Review" on a files card opens "This run" for that run.

When the computer has more changed files than it named (it names 500), a line in Label `textMuted` under the last file says "Showing 500 of 1,240 files." (`Wording.cutFiles`).

**Menu** (`ellipsis`): Mark all as viewed; Pull; Fetch; Push (shown as "Push 2 commits" when commits wait, as "Publish branch" for a branch without an upstream; asks "Push 2 commits to the remote?" Push, Cancel); Switch branch… (6.6); Refresh. Pull, Fetch, Push and Switch branch show only in the Uncommitted scope. Pull and Push show only when Git can do them (`ChangeSet.canPull`, `canPush`): never on a detached head, Push never without a remote, Pull only when the upstream has commits to bring.

**States.**

| State | What shows | Scene |
|---|---|---|
| Loading | Four skeleton file headers | - |
| Loaded | File sections; the first unfolded file's patch loads when its header appears | `changes` |
| No changes | Empty state: "No changes" / "The working tree is clean." With unpushed commits: a small primary button "Push 1 commit". | `changesEmpty` |
| Not a repository (Uncommitted) | "Not a Git repository" / "Changes of a run still show under This run." | - |
| Offline | The loaded list stays; actions are disabled; the thread's banner rule applies here too | - |
| An action worked | One line under the scope row for 3 s, Label `textSecondary` with `checkmark` in `done`: "Committed 3 files", "Pushed", "Pulled", "Fetched", "Switched to main", "Discarded changes to dates.ts" | - |
| An action failed | Under the scope row: "Git could not do that." in Label `failed`, Git's own words in a mono box (at most 6 lines, scrolls), and a close button. It stays until the next action. | - |
| Large, generated, binary, renamed files | Tags and folds of 5.12 | `changes` |
| Panes, three | The inspector: `bgSheet`, radius 28. Its own top row: "Changes" in Card title, the total count pair, `list.bullet`, `xmark` ("Close"). No back button. Opened by the header's Changes button, by "Review", or with Command-Shift-D. | iPad |
| Panes, two | Pushed over the conversation, with a back button, as on a phone | iPad portrait |

### 6.5 Commit sheet (`CommitSheet`) scene: `commit`

A sheet, medium and large. Title "Commit 12 files" (the number of checked files; with everything checked in a list that was cut, the total: "Commit 1,240 files", and the line of 6.4 under the list. Then the commit takes all files; with a file unchecked it takes the checked ones by path). Top row: `arrow.triangle.branch` and the branch in mono, `chevron.right`; opens the branch sheet over this one. A message field, 3 to 8 lines, placeholder "Describe the change". The file list: check circle 22, letter badge, path in Mono small, count pair; a tap toggles the check. At first the checked files are those Git has staged; if none is staged, all are checked. Buttons at the bottom: "Commit" (primary) and "Commit and push" (secondary; left out on a detached head and without a remote).

| State | What shows |
|---|---|
| Nothing checked or no message | Both buttons disabled |
| Working | A ring in the tapped button; the list is disabled |
| Git refused | Git's words in a mono box above the buttons; the sheet stays |
| Worked | The sheet closes; Changes shows "Committed 3 files" (and "Pushed") |
| Offline | Buttons disabled; one line "Reconnect to commit." |

"Commit and push" asks first: "Commit and push to the remote?" Commit and push, Cancel.

### 6.6 Branch sheet (`BranchSheet`) scene: `branches`

A sheet, medium and large. Title "Branches". A search field, "Search branches". Rows 44 high: the name in Mono small; `checkmark` in `accent` on the current branch; the tag "remote" on a branch that exists only on a remote. Local branches first. A tap switches at once and closes the sheet; Changes shows "Switched to main". If Git refuses (uncommitted changes in the way), its words show in a mono box at the top and the sheet stays. Loading: a ring. No match: "No branch matches."

### 6.7 New session (`NewSessionSheet`) scenes: `newSession`, `newSessionNeedsSignIn`

A sheet at the large detent only, with its own navigation stack. Leading close, centred title "New session".

| Part | Content |
|---|---|
| Card, three rows, each a menu | **Computer**: icon tile `desktopcomputer`; second line "Connected · Tailscale" / "Connected · Local network" / "Offline"; value: a green dot and the name; `chevron.up.chevron.down`. **Project**: tile `folder`; second line the path with home as `~` in Mono small; value: the project name. Its menu lists the recent projects and "Other folder…". **Agent**: the agent's tile; second line the model, the effort and the mode the session starts in, by their own names ("Atlas · Medium · Auto"); value: the agent's name. Its menu lists the agents (one that cannot be used is greyed with its state), then "Options…", which pushes the option groups of 6.8 for the session to be. |
| Footer | "<Agent> runs on <computer> with the account that is signed in there." |
| "Recent projects" | Chips (5.4) that wrap: pinned folders first, then the computer's projects by last activity, 8 in all; the chosen one has the `prominent` fill and `folder.fill`. Last: the outline chip "Other folder…" with `plus` (6.26). A long press on a chip: Pin or Unpin. |
| "Start with" | A card with up to three rows from the saved prompts (5.13 row with a tile `bookmark` and `arrow.up.right` at the right): a tap puts the prompt's text into the composer. Then, when the computer has sessions that were started elsewhere and were active in the last day: "Pick up a session from the terminal" with `clock.arrow.circlepath`, second line "3 on studio-mac in the last day", `chevron.right`: it lists them (title, project, age); a tap closes the sheet and opens that session. |
| Composer | At the bottom, glass, radius 28, at least 120 high: the text on top, placeholder "What should Codex do in atlas-api?"; a row under it: `plus` (the attach menu of 5.10), `at`, a spacer, `mic` (when the bridge has voice), the send circle. It has focus when the sheet opens. |

The preselection: the computer, agent and project used last (`AppSettings.lastComputer`, `lastAgent`, the draft's folder), else the bridge's default agent and its newest project. The model, the effort and the other options are those chosen last for this computer and agent (`AppSettings.lastOptions`), as far as the agent still offers them.

**The mode is never a guess** (`SessionControls.initialMode`). First match wins:

1. The kind chosen under Settings, "New sessions start with", when the agent has a mode of that kind or a more careful one.
2. The mode that the computer says a new session of this agent gets in this folder.
3. Neither: the sheet says "<Agent> chooses the mode when the session starts", and the thread shows the real mode once the session exists.

The mode on the Agent row is the mode that is sent with the first message. So a session starts in the mode the person saw, or it does not start. A mode picked under "Options…" holds for this one session; it is not remembered, the other options are.

| State | What shows | Scene |
|---|---|---|
| Ready | as above | `newSession` |
| Options loading | The Agent row's second line is a shimmer bar. Send waits for them. | - |
| The agent has no mode of the chosen kind | The row shows the mode that is used instead. Under the card in Label `attention`: "<Agent> has no Full access mode. This session starts in <mode>." | - |
| The mode is not known | The row's second line ends after the effort. Under the card in Label `textSecondary`: "<Agent> chooses the mode when the session starts." | - |
| The folder has settings of its own that the agent does not trust yet | A card (2.5) in place of the footer, with `exclamationmark.triangle.fill` in `attention`: "This folder has its own settings for <Agent> (<files>). They can start programs on <computer>." / "Trust them only if you know this project." in Label `textMuted` / "Trust folder" (small primary). Send is disabled until the folder is trusted or another one is chosen. | - |
| Agent cannot be used | Its row's second line is the state in `attention` ("Needs sign-in", "Not installed", "Stopped unexpectedly"). The footer becomes a small primary button: "Sign in to Claude Code on studio-mac", "How to install Claude Code", "Restart Claude Code". Send is disabled. | `newSessionNeedsSignIn` |
| No agent at all | Footer: "No agent is ready on <computer>." and a text button "Open computer" | - |
| Computer offline | The Computer row says "Offline". Send shows `clock`. Under the composer: "The session starts when <computer> is back." Sending closes the sheet and opens the new thread with the queued bubble. The session then starts in the mode the row showed. | - |
| Computer offline and the agent's options were never loaded | The Agent row's second line: "Options load when <computer> is back". Sending works as above. When the computer is back, the session does not start by itself: the bubble says which mode it would get ("This session starts in Auto on <computer>.", "<Agent> chooses the mode when this session starts on <computer>." or "<Agent> on <computer> does not say which mode a new session gets.") and offers "Start". The bubble is drawn like a failed one, in `attention` instead of `failed`. | `newSessionOffline` |
| Folder refused | A line in `failed` under the card (the catalogue's sentence) | - |
| Full access chosen in Options | The Agent row's second line shows the mode with `exclamationmark.triangle.fill` in `attention` | - |

### 6.8 Options sheet (`OptionsSheet`) scene: `options`

A sheet, medium and large, opened from the composer's agent chip or the thread menu. New session pushes the same groups inside its own sheet (6.7). Everything in it is the agent's: option names, choices and descriptions are shown as sent. The app adds group order and the warnings.

**Layout.** Header: agent tile 40, the agent's name in Headline, under it in Caption `textMuted` "<computer> · signed in · 2.18.0" (or "signed out"; the part is left out when the agent does not say), close. When usage is known: a row "Context" with "41K of 272K" in Mono small and a progress bar. Then one group per option, in this order: mode, model, effort, others.

| Option | Drawn as |
|---|---|
| A selection with 2 to 4 choices that have no descriptions | One row: the option's name and a segmented control |
| Any other selection | A group titled with the option's name; one row per choice: name in Row (semibold when chosen), description in Label `textMuted`, `checkmark` in `accent` on the chosen one. Choices with the same `group` sit under a small header. More than 8 choices: the group is one row that opens a searchable list. |
| A switch | One row with the option's name, its description as a second line, and a toggle |
| A choice whose access is full | `exclamationmark.triangle.fill` in `attention` after its name |

Choosing a full-access mode asks: "Let <Agent> work without asking?" / "It can run any command on <computer> in this session." / Turn on, Cancel.

| State | What shows |
|---|---|
| A change is on its way | The new choice shows at once |
| The agent refused | The control goes back; one line in `failed` at the top: "<Agent> did not accept this setting." |
| A run is in progress | Footer under the last group: "Changes apply to the next message." |
| Offline | Controls are disabled; footer "Reconnect to change options." |
| No options | "This agent has no options." in Label `textMuted`, centred |

### 6.9 Computers (`ComputersScreen`) scene: `computers`

Root header (5.6): C mark, "Computers". One card per computer (radius 22, padding 14): the name in Headline; a state line in Label with a dot (5.4 computer chip colours): "Connected · Tailscale", "Connecting…", "Offline · last seen 9:36", "Needs a bridge update" (`attention`), "Pairing no longer valid" (`failed`); a row of the agents' tiles at 24 (a tile whose agent has a problem carries an 8 pt `attention` dot); `chevron.right`. Under the cards a secondary button "Add a computer" (opens pairing with the scanner). With exactly one computer the tab opens on that computer and Back leads here. The dock shows.

Empty: "No computer paired" / "Clawdex runs agents on your own computer." / "Scan QR code", "Enter the address by hand". (`pairingManual` shows this behind the sheet.)

### 6.10 Computer (`ComputerDetailScreen`) scenes: `computer`, `computerOffline`, `computerNeedsUpdate`

Header: back, the name in Headline, the state line as subtitle, `ellipsis`. The dock shows.

| Group | Rows |
|---|---|
| (first) | **Address**: the newest address in Mono small; with several, "2 addresses" and a menu of them. **Bridge**: the version in Mono small; a pill "6.0.3 available" before it when there is an update; `chevron.right`; opens 6.13. |
| Agents | One row per agent: tile 30, name in Row, second line, one control (table below). Under a ready agent with limits, one line each in Label `textMuted`: "5-hour limit · 38% used · resets 11:41". |
| Agents footer | "Agents run on <computer> and use the accounts that are signed in there. More agents are added on the computer." |
| Projects | One row per folder with sessions: tile `folder`, the project name, the path in Mono small `textMuted`, "14 sessions" as value, `chevron.right`. A tap shows Sessions filtered to that computer and project. |

| Agent state | Second line | Control |
|---|---|---|
| ready, stopped | "Signed in · 2.18.0" (`done` for "Signed in"), with the account's label between the two when the agent names one ("Signed in · Plus plan · 2.18.0"), or the version alone when the agent does not say | none. Long press: Restart; Sign out (when it can). Both ask first. When work would stop, the question says what (`Wording.stops`): "2 runs on studio-mac will stop. 1 request and 3 queued messages are dropped." / "Restart Codex" or "Sign out" (destructive), Cancel. |
| starting, checking | "Starting…", "Checking…" (shimmer) | ring |
| signed out | "Needs sign-in · 2.1.4" (`attention`) | "Sign in" (small primary), opens 6.12 |
| not installed, version too old, adapter missing | "Not installed", "Too old · 0.150.0", "Needs a helper" | "How" (small secondary), opens Agent problem |
| crashed, unresponsive | "Stopped unexpectedly" / "Not answering" (`failed`) | "Details" (small secondary), opens Agent problem |
| disabled | "Turned off on the computer" | none |
| experimental | the pill "Experimental" after the name | as its state |

**Agent problem** (a sheet, medium): title "<Agent> on <computer>"; the bridge's sentence in Body; its raw output in a mono box (at most 8 lines); then the fix: a command in a mono box with "Copy command" and the line "Run this on <computer>.", or a small primary button "Restart <Agent>", or "Sign in". "Copy details" as a text button.

**Menu** (`ellipsis`): Rename (alert with a text field, "Rename computer"); Check connection (retries now); Forget this computer.

Forget asks: "Forget <computer>?" / "Its sessions, drafts and waiting messages are removed from this phone. Nothing changes on <computer>." / Forget (destructive), Cancel.

| State | What shows | Scene |
|---|---|---|
| Connected | as above | `computer` |
| Offline | State line "Offline · last seen 9:36". Under the first group: the five checks of the last try (`PairingRules.lines`, drawn as in 6.11 "Failed"), under them a line that never leaves (`NextTry`): `arrow.clockwise` and "Trying again in 8 s.", while a try runs a ring and "Trying again now." for at least 0.8 s; "Trying again when this phone is online."; "Tap Check again when this is fixed." when no try comes by itself. Then "Check again", which tries at once. A try changes that line and nothing else on the page. Rows show the last known values in `textMuted`; controls are disabled. | `computerOffline` |
| Bridge too old | State line "Needs a bridge update". The first group's Bridge row says "Older than this app needs" with a small primary button "Update". Agents and projects are left out. | `computerNeedsUpdate` |
| Pairing invalid | State line "Pairing no longer valid". A primary button "Pair again" (opens pairing with the scanner). | - |

### 6.11 Pairing (`PairingScreen`) scenes: `pairingOffer`, `pairingFailed`, `pairingManual`

A sheet at the large detent. Top: close; centred title "Pair a computer"; trailing `keyboard` ("Enter the address by hand") or, in the form, `qrcode.viewfinder` ("Scan a code").

**Scanner.** The camera fills the sheet. A finder frame with rounded corners in the upper half. Under it in Label, white with a shadow: "Point the camera at the QR code that `clawdex init` shows." When a code is read: a medium haptic, the finder locks, and the card rises.

**Card** (`bgCard`, top radius 40, padding 20). Icon tile 46 `desktopcomputer`; the computer's name in Card title ("the name in the code, else the host"); under it "Not checked yet" in Label `textMuted`; a pill at the right: "Code read" (done), "From a link" (attention), "Typed" (neutral). A box of three rows (label in Label `textMuted`, value at the right): "Address" `100.101.102.103:8787` in mono; "Network" Tailscale / Local network / Other; "Pairing key" "ends in 4f2a" in mono (the terminal calls it "Bridge token"). A warning in Label `textSecondary`: "This phone will be able to run agents and commands on <name>. Pair only with a computer you trust." Then "Pair with <name>" (primary) and "Scan again" (text button).

| State | What shows | Scene |
|---|---|---|
| Offer | the card | `pairingOffer` |
| From a link | The gold pill, and one more line: "Check that this address is your own computer." | - |
| A code with a key and no address | The form opens with the key filled in and the address field in focus: "This code has the pairing key only. Enter the computer's address." | - |
| The bridge is already paired | The result is "Paired with <name>" as below. The new address and key are kept with that computer; no second computer appears. | - |
| Address not private (plain `http` to a host that is neither local nor Tailscale) | One more line in `attention`: "This address is not on a private network. Anyone between this phone and the computer can read the traffic." | - |
| Checking | "Pairing…" with a ring in the primary button; "Scan again" is disabled | - |
| Paired | `checkmark.circle.fill` 28 in `done`; "Paired with <name>" in Card title; "2 agents are ready: Codex, OpenCode." (or "No agent is ready yet.") in Label; "Start a session" (primary; the sheet changes to New session on that computer), "Done" (text button). Success haptic. | - |
| Failed | The card lists the five checks of `PairingRules.lines`, one row each: `checkmark.circle.fill` (`done`), `xmark.circle.fill` (`failed`) with its sentence under the title in Label `textSecondary`, or `circle.dashed` (`textFaint`) for checks not reached. Buttons: "Try again" (primary), "Copy details" (text button); "Update bridge" (small primary, opens 6.13) on the versions line when the bridge is too old. | `pairingFailed` |
| Not a Clawdex code | In place of the hint, for 1.2 s: "That code is not from Clawdex. Run `clawdex init` on your computer and scan the code it shows." | - |
| Camera off | Empty state: "Camera access is off" / "Allow the camera in Settings, or enter the address by hand." / "Open Settings", "Enter the address by hand" | - |
| No camera (simulator) | The form | `pairingManual` |
| By hand | "Enter the address" in Headline. Field "Address", placeholder `100.101.102.103:8787`, URL keyboard, no autocorrection. Field "Pairing key", secure, placeholder "From clawdex init", and under it in Label `textMuted`: "The terminal shows it as Bridge token." An address may carry a path (`https://host/bridge`); it is kept. "Check connection" (primary; disabled until both are filled). A bad address: the field's error line "Enter an address like 100.101.102.103:8787." Checking and the results are the card states above. | `pairingManual` |
| Eight computers | The failed list is replaced by "Eight computers are paired. Forget one first." (`PairingRules.full`) | - |

The five checks and their failure sentences (`PairingRules.lines`): "This phone is online" / "Connect this phone to Wi-Fi or mobile data."; "Found <name> at <host>" / "No answer from <host:port>. Is the computer awake, and on the same network or Tailscale?"; "A Clawdex bridge answered" / "Something answered, but it is not a Clawdex bridge."; "Pairing key accepted" / "The pairing key is wrong or was replaced. Run clawdex init again and scan the new code." (or "This bridge runs without a pairing key. Run clawdex init on the computer to set one up."); "Versions match" / "The bridge is older than this app needs. Update it from here, or run clawdex update on the computer." (or "The bridge is newer than this app. Update Clawdex from the App Store.").

For a local address the "Found" sentence goes on: "If you chose Don't Allow when iOS asked about the local network, allow Clawdex under Settings > Privacy & Security > Local Network.", and the line has a text button "Open Settings". iOS reports a refused local network as no answer, so the app cannot tell the two apart.

### 6.12 Sign in (`SignInSheet`) scene: `signIn`

A sheet, medium. Which form shows depends on the agent's sign-in methods. With several methods the sheet first lists them (the method's own name; those the phone can finish first).

| Form | Content |
|---|---|
| The phone can finish it (a page, often with a code) | "Sign in to <Agent>" in Headline. "Open the sign-in page and enter this code." The code in mono 26, centred; a tap copies it. "Open sign-in page" (primary, opens Safari), "Copy code" (secondary). Footer: "This sheet closes when <Agent> is signed in." Without a code the sentence is "Open the sign-in page and follow it." |
| It has to be done on the computer | "<Agent> signs in from a terminal" in Headline. "Run this on <computer>." The command in a mono box. "Copy command" (primary), "Check again" (secondary). |

| State | What shows |
|---|---|
| Starting | A ring in place of the code |
| Waiting | as above |
| Signed in | `checkmark.circle.fill` in `done` and "Signed in"; the sheet closes after 1 s; success haptic |
| Failed or expired | The agent's sentence in `failed`; "Try again" (primary) |
| Offline | "Reconnect to sign in." |

Closing the sheet while a sign-in is open cancels it.

### 6.13 Bridge update (`BridgeUpdateSheet`) scene: `bridgeUpdate`

A sheet, medium. Title "Update the bridge".

| State | What shows |
|---|---|
| Update available | "<computer> runs 6.0.2. 6.0.3 is available." / "Update now" (primary) / "Restart the bridge" (secondary, when it can restart itself) |
| Work would stop | Above the buttons in Label `attention`, the sentence of `Wording.stops`: "2 runs on studio-mac will stop. 1 request and 3 queued messages are dropped." The buttons then say it too: "Update and stop 2 runs", "Restart and stop 2 runs". |
| Up to date | "<computer> runs 6.0.3, the newest version." / "Restart the bridge" (secondary) |
| Too old for this app | "The bridge on <computer> is older than this app needs." / above the button in Label `attention`: "Runs on <computer> stop while the bridge updates." (`Wording.stopsUncounted`: the phone cannot count them) / "Update now" (primary) |
| Working | Three steps, one row each with a ring, a check or a dashed circle: "Starting the update", "Installing", "Restarting the bridge". Under them the bridge's own progress sentence in Label `textMuted`. No buttons; the sheet cannot be swiped away. |
| Done | `checkmark.circle.fill` in `done`; "<computer> now runs 6.0.3." / "Done" (primary) |
| Failed | "The update did not finish." in `failed`; the bridge's words in a mono box; "Try again" (primary) |
| Cannot update itself (`BridgeStatus.canUpdate` is false; for a bridge that is too old, `BridgeUpdateStep.manual`) | "On <computer>, run" / a mono box with `npm install -g clawdex-mobile@latest` / "Copy command" (primary), "Check again" (secondary; tries the connection at once, and the sheet shows Done when the computer answers). Footer: "Then start the bridge again." |

### 6.14 Settings (`SettingsScreen`) scene: `settings`

Root header (5.6): C mark, "Settings". Grouped cards (5.13). The dock shows. There is no account section: Clawdex has no account.

| Group | Rows (tile symbol) |
|---|---|
| (first) | **Appearance** (`circle.lefthalf.filled`): System, Dark, Light. **Code size** (`textformat.size`): Follows iOS, Small, Medium, Large. |
| Approvals | **New sessions start with** (`hand.raised`): Agent's default, Ask first, Auto, Full access. **Face ID for "always allow"** (`faceid`): toggle, off at first. |
| Approvals footer | "Agent's default starts each agent the way it is set up on your computer. The other choices pick the agent's mode of that kind, or its next more careful one. New session shows the mode before you send." |
| Notifications | **Approvals and questions** (`bell.badge`): toggle. **Finished and failed runs** (`checkmark.circle`): toggle. **Include commands and replies** (`text.quote`): toggle. |
| Notifications footer | "Notifications are sent by your computer through Expo's push service and Apple. Turn the last switch off to keep commands and reply text out of them." |
| Session list | **Only sessions from Clawdex** (`iphone`): toggle, off at first. Home leaves out sessions with the origin `elsewhere`, except one that waits for the person or holds a message of this phone. **Archived sessions** (`archivebox`): opens 6.20. |
| Session list footer | "Hides sessions you started in a terminal or another program. They still show while they wait for your answer." |
| Conversation | **Steps** (`list.bullet`): Folded, Open. **Show reasoning** (`sparkle`): toggle. **Saved prompts** (`bookmark`): opens 6.15. |
| Storage | **Saved on this iPhone** (`internaldrive`): the space that saved chats and files take ("48.2 MB"), and a small secondary button "Clear", off while nothing is saved. It asks: "Clear saved chats and files?" / "Nothing is deleted on your computers. What you open again is loaded again." / Clear, Cancel. |
| Storage footer | "Copies of recent chats, pictures and files, so they open at once and are not sent twice. Pictures and files take at most 100 MB; the oldest go first." |
| About | **Version**: "6.0.0 (412)" in mono. **Copy diagnostics** (`waveform.path.ecg`). **Rate Clawdex** (`heart`). **Tip jar** (`heart`, only when the store has products): 6.16. **Privacy policy**, **Terms of service**, **Support**: open in Safari. **Licences** (`info.circle`): 6.17. |

Pickers are menus on the value. Choosing "Full access" for new sessions asks: "Start new sessions with full access?" / "Agents will run commands and change files without asking, where they have such a mode." / Use full access, Cancel. "Copy diagnostics" copies `AppModel.diagnostics()` and turns its glyph into a check; the text holds versions and connection states, never a key, a path or a message.

| State | What shows |
|---|---|
| Notifications are off in iOS | The three toggles are replaced by one row: "Notifications are off for Clawdex" with a small secondary button "Open Settings" |
| Not asked yet | The toggles show; turning the first one on asks iOS |
| Face ID not available | The row says "Passcode for "always allow"" |
| Large text | Values move under their labels |

### 6.15 Saved prompts (`PromptsScreen`) scene: `prompts`

Title "Saved prompts"; trailing `plus` ("New prompt"). A search field, "Search prompts", filters by title and text. A list: the title in Row, two lines of the text in Label `textMuted`. The first three carry the tag "Start with". Swipe: Delete (asks: "Delete this prompt?" Delete, Cancel). Edit mode reorders. A tap opens the editor (`SheetRoute.promptEditor`): a sheet with the fields "Title" (one line, 80 characters) and "Prompt" (multi-line, 4,000 characters), "Save" (primary; disabled while both are empty). An empty title takes the first line of the prompt.

Opened from the composer's plus menu, the list is a sheet titled "Insert a prompt": a tap adds the prompt's text to the draft on a new line and closes the sheet. Empty: "No saved prompts" / "Save prompts you reuse often, then insert them with one tap." / "New prompt".

### 6.16 Tip jar (`TipJarScreen`) scene: `tipJar`

Title "Tip jar". One sentence in Body: "Clawdex is free. A tip helps to keep it going." One row per product: its name in Row, its price as a small secondary button. Buying: a ring in that button. Bought: the row shows `checkmark.circle.fill` in `done` and "Thank you." Pending: "Waiting for approval." Failed: the store's sentence in `failed` under the row. No products: this screen cannot be reached.

### 6.17 Licences (`LicencesScreen`)

Title "Licences". The bundled notice text (swift-markdown, swift-cmark) in Label, scrolling, selectable.

### 6.18 First run (`FirstRunScreen`) scene: `firstRun`

No bars. Content column at most 520 wide, centred; it scrolls on small screens.

| Part | Content |
|---|---|
| Mark | The C mark 76 in `textPrimary` |
| Headline (Hero, centred) | "Your coding agents, from your phone." |
| Paragraph (Body, `textMuted`, centred) | "Clawdex connects to the agents on your own computer. Watch them work, approve what they ask and review what they changed." |
| Card (`bgCard`, radius 22, padding 16) | Step 1 (a number in a 22 circle on `bgRaised`): "On your computer, run" and a mono box with two lines, `npm i -g clawdex-mobile` and `clawdex init`, with a copy button. Step 2: "Scan the QR code it shows. Both devices need the same network or Tailscale." |
| Actions | "Scan QR code" (primary, `qrcode.viewfinder`) · "Enter the address by hand" (secondary) · "Look around with sample sessions" (text button) |
| Legal (Caption, `textMuted`, centred) | "By pairing you accept the Terms and the Privacy Policy." The two names are links. |
| After a failed import | When `AppModel.lostPairing` is set, one line above the actions in Label `attention` (`LegacyImport.lostPairingNote`): "If you had paired a computer before: its saved pairing could not be read. Pair it again." The same line shows when the app's own list of computers could not be read; messages that waited for them are removed, and it adds "A message that waited to be sent is gone with it." (`AppModel.lostNote`). |

"Look around with sample sessions" pairs the built-in sample computer and shows home with the "Sample" pill. Every sample session opens with a timeline.

### 6.19 Import (`ImportScreen`) scene: `imported`

Shown once, right after the update from the old app. No bars. Column at most 520 wide.

| Part | Content |
|---|---|
| Headline (Hero) | "Welcome to the new Clawdex" |
| What came over (a card with one row each, `checkmark` in `done`) | "1 computer" · "6 saved prompts" · "2 drafts" · "1 pinned folder" (rows with a count of zero are left out) |
| The question, only when `needsAccessChoice` | Group title "Approvals". Text in Label `textSecondary`: "Until now, agents you started from this phone never asked before they ran a command or changed a file. Choose how new sessions start." Three radio rows (5.5), none chosen: **Ask first**: "Agents ask before edits and commands." · **Auto**: "Agents work inside the project and ask for the rest." · **Full access**: "Agents never ask. This is what you had." Footer: "Where an agent has no such mode, its own setting on the computer applies. You can change this in Settings." |
| Action | "Continue" (primary). Disabled until a choice is made, when the question is asked. |

### 6.20 Archived sessions (`ArchivedScreen`) scene: `archived`

Pushed from the filter menu or from Settings. Title "Archived". Session rows (5.7) without status hue, newest first, with the computer's name. Swipe: Unarchive (`archivebox`), Delete (when the agent can). A tap opens the session. Loading: a ring. Empty: "Nothing archived" / "Archived sessions are kept here." A computer that is offline: one line at the end, "<computer> is offline. Its archived sessions are not listed."

### 6.21 Web preview (`PreviewSheet`) scene: `preview`

A sheet, medium. Title "Web preview". Text in Label `textMuted`: "Open a web server that runs on <computer>." A group "Running now": one row per server found (`safari` tile, its name in Row, the address in Mono small): a tap opens it in Safari. A field "Port or local address", placeholder `3000`, with a small primary button "Open". Digits mean `http://127.0.0.1:<port>`.

| State | What shows |
|---|---|
| Looking | A ring in the group |
| Nothing found | "No web server found. Enter a port." |
| Not a local address | The field's error line: "Use a local address like localhost:3000, or a port." |
| Opening failed | The catalogue's sentence in `failed` |
| Offline | "Reconnect to open a preview." |

### 6.22 Plan sheet (`PlanSheet`) scene: `plan`

A sheet, medium and large. Title "Plan". The agent's task list: one row per entry, a state glyph 18 and the text in Row: pending `circle` in `textFaint`; in progress the ring 15 and the text semibold; done `checkmark.circle.fill` in `done` and the text in `textMuted`. Under the list "3 of 5 done" in Label `textMuted`. For a plan proposed for review the sheet shows the plan's Markdown as agent text instead.

### 6.23 Step detail (`StepDetailSheet`) scene: `stepDetail`

A sheet, medium and large. Title: the step's verb and target ("Ran npx vitest run checkout").

| Step kind | Content |
|---|---|
| Command | The command in a mono box with copy; one line in Label `textMuted`: the folder, "exit 1", "1.9 s"; the output in a mono box that fills the rest, Code size, scrolling both ways, colour codes removed (`AnsiText.plain`); it follows the end while the command runs. "Earlier output was not kept." in Label `textMuted` on top when the bridge dropped the start. A cut tail has a text button "Load the whole output" on top. |
| Edit | One row per file (letter badge, path, count pair); a tap opens Changes at that file. The first file's patch as diff lines (5.12). |
| Read, search, fetch | The paths or the address, one per row in mono; a tap copies. |
| Thought | The reasoning as agent text in `textSecondary`. |
| Sub-agent | Its steps as step rows (5.8); its last text as agent text. |
| Other tool | "Input" and "Output" as mono boxes, JSON pretty-printed. |

Trailing bar buttons: Copy (`doc.on.doc`, the output or the patch) and Select text. Loading more: a ring. Failed: the sentence and "Try again".

### 6.24 Select text (`SelectTextSheet`, `SelectableText`)

A sheet, large. Title "Select text"; trailing "Copy all". The text is read-only and selectable with the system's handles, Look Up and Translate. Agent text shows as plain text in Body; code and output in Code with horizontal scrolling off (it wraps).

### 6.25 Image viewer (`ImageViewer`)

A sheet at the large detent on black. The image fits the screen; pinch zooms from 1 to 5 times; a double tap toggles between fit and 2.5 times; drag pans when zoomed. Top: close, and Share (`square.and.arrow.up`; the system sheet also saves to Photos). Loading: a ring. Failed: `photo` in `textFaint`, "Image not available" and "Try again". The image is decoded at no more than 4,096 pixels on its long side.

### 6.26 Folder picker and Clone (`FolderPickerScreen`, `CloneScreen`, inside New session)

Pushed inside the New session sheet by "Other folder…". Title "Choose a folder"; subtitle the current path in mono. A search field, "Search folders", filters the rows shown. First row "Up" (`arrow.up`), absent at the top the bridge allows. Rows: `folder` (or `folder.fill` with the tag "Git" for a repository), the name in Row, `chevron.right`; a tap enters. A long press on a row: Pin. Bottom bar: "Use this folder" (primary) and a text button "Clone a repository…". Back on New session the keyboard stays away until the composer is tapped.

| State | What shows |
|---|---|
| Loading | A ring |
| Empty | "No folders here." |
| Outside what the bridge allows, or gone | The catalogue's sentence in `failed`; "Up" still works |
| Offline | "Reconnect to browse folders." The recent projects of 6.7 still work. |

**Clone** (pushed after the folder picker). Title "Clone a repository". Field "Repository", placeholder `git@github.com:org/repo.git`. Field "Folder name", filled from the address. A line in Label `textMuted`: "Will clone into <path>/<name>". "Clone and use" (primary). Working: a ring in the button and "Cloning…"; back and close are disabled. Failed: "Git could not clone this repository." and Git's words in a mono box. Worked: the stack goes back to New session with the new folder chosen.

### 6.28 Page (`PageSheet`, `PageView`)

A large sheet with the page of an agent, alive. Close at the left; Reload and, when the agent published it, "Open in browser" at the right. A swipe does not close it: a chart is moved with the same finger.

The page was written by a model that can have been steered by something it read. So (`PageDocument`): a web view of its own that keeps nothing, no form, no frame, no other page; scripts, styles and fonts only from the page, from the files next to it (only the kinds that pages are made of, read through the computer) and from the public hosts of the common chart libraries. It cannot make a video call or use the microphone, because the policy of a page does not cover that. A link asks "Open this link?" with its address before the browser opens, because a script can press it too. A page that does not answer for 30 seconds has no preview, and the next one goes on. A Mermaid diagram is drawn by the copy of Mermaid in the app, without the network.

### 6.27 Notifications question (`AllowNotificationsSheet`)

A sheet, medium, once, after the first message was sent from this phone and only while iOS has not been asked. `bell.badge` 34 in `accent`. "Get a notification when an agent needs you or finishes?" in Headline, centred. "Approvals and questions reach you on the lock screen. You can change this in Settings." in Label `textMuted`. "Allow notifications" (primary; asks iOS), "Not now" (text button). Either way it is not shown again.

## 7. iPad and window widths

The arrangement follows the window's size and nothing else (`ShellLayout.resolve`): never the device, the idiom or the size class. Rotating, resizing, Split View, Slide Over, Stage Manager and a folding phone all go through this one table. The route is the same in every arrangement, so the open session, a draft and an open sheet survive a change. The window is measured before the safe area is taken off, so the keyboard does not change the arrangement: an iPad in landscape keeps its panes while the keyboard is up.

| Window | Arrangement |
|---|---|
| Under 700 wide, or under 500 high | One column with the dock (everything in section 6 as written) |
| 700 to 1099 wide | Two panes: sidebar and main pane. Changes is pushed over the conversation. |
| 1100 and wider | Three panes: sidebar, main pane, and the Changes inspector when it is open |

**Panes** (`PaneShell`). Floating on `bgScreen`, 10 apart and 10 from the window's edges. Sidebar and inspector are `bgSheet` with radius 28; the main pane has no background of its own. Two and three panes are one view, so crossing 1100 keeps the thread, its scroll position and the keyboard.

| Pane | Width | Content |
|---|---|---|
| Sidebar | 27% of the window, at least 280, at most 340 | Top row: `sidebar.left` (hides the sidebar; the main pane's header then shows the same button to bring it back), and at the right `magnifyingglass`, `line.3.horizontal.decrease` (the filter menu of 6.1) and `plus` (New session). Then the C mark 23 and "Sessions" in Screen title. Chips: computer and project (the agent filter is in the filter menu). The home list with rows 58 high; the open session has `bgSelected`. Foot (`SidebarFoot`, in a bottom `safeAreaBar`): two buttons at least 44 high, "Computers" (`desktopcomputer`) and "Settings" (`gearshape`), each with its label in Label semibold. The one whose screens are in the main pane has the dock's neutral pill. A gold dot on Computers as on the dock. |
| Main pane | The rest, at least 440 | One of three, chosen by the tab (`Router.tab`): the conversation, the Computers screens (6.9, 6.10) or the Settings screens (6.14 and what it pushes). Each has its own navigation stack and keeps its place while another one shows. A tap on a session row or Command-1 brings the conversation back. The conversation is the thread (6.2) without a back button; the computer's name is in the subtitle; side padding 20; text column at most 720. With no session open: empty state "No session open" / "Pick a session from the list, or start a new one." |
| Inspector | 30.5% of the window, at least 320, at most 420, cut so the main pane keeps 440 | Changes (6.4) with its own top row |

- Computers and Settings are never sheets. The buttons of the foot bar and the `plus` of the top row carry the dock's identifiers (4.4), so a test reaches a tab the same way in every arrangement.
- Request cards and the composer stay in the main pane. They never cover the diff.
- Sheets (New session, Options, Pairing and the rest) are the system's sheets, centred on wide windows (5.13).
- Pointer: rows show `bgRaised` at 60% under the pointer; buttons use the system hover effect (`.hoverEffect()`).
- One window. The app does not offer a second one.
- A folding phone: closed it is the one-column arrangement; open it gets two panes if its window is at least 700 wide (assumption: nobody has measured that window). No hinge API is used.
- Landscape on an iPhone stays one column (the window is under 500 high).

## 8. Keyboard

For a hardware keyboard, in every arrangement.

| Keys | Action | Where it is set |
|---|---|---|
| Command-N | New session (not while a sheet is up) | `AppCommands` |
| Command-1, Command-2 | Sessions, Computers | `AppCommands` |
| Command-, | Settings | `AppCommands` |
| Command-F | Search sessions | `keyboardShortcut` on home's search button |
| Command-Return | Send (the composer and the New session composer) | on the send button |
| Return | A new line in the composer, on every keyboard | the field |
| Command-. | Stop the run | on the stop button |
| Command-Shift-D | Show or hide Changes | on the Changes button |
| Escape | Close the sheet or the suggestion list | system |
| Up, Down | Move through the sidebar (panes) and through the suggestion list | the list |

On the software keyboard Return makes a new line; sending is the button. The composer's field uses the default keyboard with autocorrection on and smart quotes and dashes off (`.autocorrectionDisabled(false)`, `.textInputAutocapitalization(.sentences)`); fields for addresses, keys, commands and branch names switch autocorrection and capitalisation off.

## 9. Notifications

The bridge writes the text (contract, section 16); the app shows what arrives.

| Kind | Title | Subtitle | Body |
|---|---|---|---|
| Approval | "<project> · <computer>" | "Approve a command"; for an edit "Approve a change"; for anything else "Approval needed" | The command or the file |
| Plan to review | the same | "Plan ready" | A sentence that names the agent |
| Question | the same | "Question" | The question |
| Finished | the same | "Finished" | The last line of the answer |
| Failed | the same | "Failed" | The error's sentence |

The title names the folder and the computer, because the lock screen keeps only the title of a notification that another one covers. With "Include commands and replies" off the body is the agent's name.

- A tap on any notification opens its session, with the open card in view. A plan to review has no actions: the plan must be read first.
- An approval that carries both option ids has two actions, shown on a long press: "Allow once" and "Reject" (destructive). Both need the phone unlocked and open the app at the session.
- An action answers the request only when the notification showed the whole command (`PushRules.mayAnswer`): one line, at most 180 characters, and notifications include text. Otherwise the app opens the session at the card.
- While the answer is on its way, the card's tapped choice shows its ring; when it was not sent within 10 s, the ring goes.
- Whenever an action was tapped and no answer went out, the card says "Not sent from the notification. Answer here." (5.11).
- The tap that launches the app can arrive before or after the first screen exists. It is kept until the app is ready and is used once.
- Notifications that no longer ask for anything are taken away while the app runs: those of a request when it closes, those of a session when it is seen (`PushService.removeDelivered`).
- On the lock screen, a newer notification covers all but the title of an older one. Two approvals from two folders or two computers can so be told apart without opening the stack; two in the same folder read alike until one is opened.
- The app sets no badge.

## 10. Demo scenes and pictures

`DemoScene` has 44 scenes. Each starts the app without a computer and without anything saved: `-ClawdexDemo YES -ClawdexScene <name>`. 42 of them are pictures. `threadStreaming` and `changesLarge` are probes: text that grows 20 times a second for the scroll rule, and one open file with as many changed lines as the view ever draws.

| Group | Scenes | Landmark (4.4) |
|---|---|---|
| Home | `home`, `homeEmpty`, `homeOffline`, `homeNeedsUpdate`, `homeNoResults` | `home.list` |
| | `archived` | `archived.list` |
| First launch | `firstRun`, `imported` | `firstRun`, `import` |
| Thread | `threadRunning`, `threadDone`, `threadFailed`, `threadOffline`, `threadLong`, `threadElsewhere`, `threadLoading`, `threadQueued`, `threadMade`, `threadWriting` | `thread.list` |
| Requests | `approvalCommand`, `approvalEdit`, `planReview` | `request.approval` |
| | `question` | `request.question` |
| Changes | `changes`, `changesEmpty` | `changes.list` |
| | `commit`, `branches` | `commit.sheet`, `branches.sheet` |
| Sheets | `options` | `options.sheet` |
| | `newSession`, `newSessionNeedsSignIn`, `newSessionOffline` | `newSession.sheet` |
| | `signIn`, `plan`, `stepDetail`, `preview` | `signIn.sheet`, `plan.sheet`, `stepDetail.sheet`, `preview.sheet` |
| Computers | `computers` | `computers.list` |
| | `computer`, `computerOffline`, `computerNeedsUpdate` | `computer.detail` |
| | `bridgeUpdate` | `bridgeUpdate.sheet` |
| | `pairingOffer`, `pairingFailed`, `pairingManual` | `pairing.card` |
| Settings | `settings`, `prompts`, `tipJar` | `settings.list`, `prompts.list`, `tipJar.list` |
| Probes | `threadStreaming`, `changesLarge` | `thread.list`, `changes.list` |

**Pictures.** A UI test (`SceneTests`) launches a scene, waits for its landmark, checks that a thread opened at its end ("Scroll to latest" is not there) and keeps a picture of the whole screen named `<scene>-<device>-<appearance>-<size>`, for example `approvalCommand-iphone-dark-ax3`.

| Part | Values |
|---|---|
| device | `iphone`; `ipad` (a window 1100 or wider: three panes); `ipadp` (700 to 1099: two panes); or the name the workflow gives a run on another device |
| appearance | `dark`, `light` (`-ClawdexAppearance`) |
| size | `large` (the default text size); `ax3` (the launch argument `-UIPreferredContentSizeCategoryName UICTContentSizeCategoryAccessibilityXL`, which reaches sheets too) |

| Run | Scenes |
|---|---|
| Dark, iPhone | all 42 |
| Light, iPhone | `home`, `threadDone`, `threadRunning`, `approvalCommand`, `question`, `changes`, `options`, `newSession`, `computer`, `settings`, `firstRun`, `pairingOffer` |
| Large text, iPhone | `home`, `threadDone`, `threadRunning`, `threadLong`, `approvalCommand`, `question`, `changes`, `newSession`, `settings` |
| iPad, landscape and portrait | `home`, `threadDone`, `changes`, `approvalEdit`, `newSession`, `settings`, `computers` |
| Short list, for a second Xcode or device | `home`, `threadRunning`, `approvalCommand`, `changes`, `firstRun` |

**What a person checks on the pictures.** A test cannot see these; they were all wrong once on a real screen.

1. A root screen shows its title beside the mark.
2. No status word breaks in the middle, at any text size.
3. Every card has an edge in light mode.
4. Every screen has the app's own background; no system grey.
5. A wrapped diff line continues at the code column.
6. A fold without times reads "Ran · 9 steps", never "Ran for" with nothing after it.
7. At the large text size the thread is visible above a request card.
8. On an iPad the foot bar is there, and the picture is upright.
9. A thread shows formatted text, step icons and the answer's footer.

A piece that adds a screen or a state adds the scene, its landmark and its line in this section.
