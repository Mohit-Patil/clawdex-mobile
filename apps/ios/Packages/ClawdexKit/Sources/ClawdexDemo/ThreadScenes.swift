import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation

/// Thread states. The rows are written by hand: they are what `TimelineDeriver` must produce for such a session,
/// and what the list is built against before the deriver exists.
enum ThreadScenes {
    typealias F = DemoFixtures

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        switch scene {
        case .threadRunning: open(F.checkout, in: model) { running($0, in: model) }
        case .threadDone: open(F.dates, in: model) { done($0, in: model) }
        case .threadFailed: open(F.packages, in: model) { failed($0, in: model) }
        case .threadOffline:
            let store = model.computers[0]
            store.link = .waiting(retryAt: F.now.addingTimeInterval(8), cause: .unreachable)
            store.savedAt = F.ago(300)
            model.outbox.entries = [OutboxEntry(id: "demo-out-1", computer: F.studio, session: F.dates.session, text: "Also cover the case where the offset has no colon.", createdAt: F.ago(20))]
            open(F.dates, in: model) { feed in
                done(feed, in: model)
                feed.load = .saved(at: F.ago(300))
                feed.rows.append(TimelineRow(id: "m:demo-out-1", .user(UserRow(text: "Also cover the case where the offset has no colon.", at: F.ago(20), delivery: .waitingOnPhone, outboxID: "demo-out-1"))))
            }
        case .threadLong: open(F.dates, in: model) { long($0, in: model) }
        case .threadElsewhere:
            // A session that was started in a terminal and is still open there: the send was refused.
            let refusal = Wording.failure(BridgeError(.sessionOpenElsewhere), computer: "studio-mac")
            model.outbox.entries = [OutboxEntry(id: "demo-out-2", computer: F.studio, session: F.readme.session, text: "Where is the checksum verified?", createdAt: F.ago(15), state: .failed(refusal))]
            open(F.readme, in: model) { feed in
                feed.state.summary.lock = .elsewhere
                feed.state.head = F.head(can: SessionAbilities(fork: true, release: false), usage: nil)
                feed.rows = [
                    TimelineRow(id: "u:i1", .user(UserRow(text: "How are uploads stored?", at: F.ago(5 * 3600)))),
                    ] + prose("i2", "Uploads go to object storage first, then a row is written to `uploads` with the key and the checksum.") + [
                    TimelineRow(id: "foot:t1", .footer(FooterRow(turn: "t1", copyText: "Uploads go to object storage first.", endedAt: F.ago(5 * 3600 - 40), seconds: 40))),
                    TimelineRow(id: "m:demo-out-2", .user(UserRow(text: "Where is the checksum verified?", at: F.ago(15), delivery: .failed, outboxID: "demo-out-2", failure: refusal))),
                ]
            }
        case .threadLoading: open(F.checkout, in: model) { $0.load = .loading }
        case .threadWriting: open(F.dates, in: model) { feed in
            done(feed, in: model)
            feed.composer.text = "Also accept a lower-case z, and add a test for each form that the Android client sends."
        }
        case .threadMade: open(F.schema, in: model) { made($0, in: model) }
        case .threadQueued: open(F.checkout, in: model) { queued($0, in: model) }
        case .threadStreaming:
            // The running thread with a long answer that keeps growing, 20 words a second for as long as the app runs. For the
            // scroll probe (ClawdexUITests/ScrollProbeTests) and for looking at streaming on a simulator.
            open(F.checkout, in: model) { feed in
                running(feed, in: model)
                feed.live["i9"] = LiveText(streaming + " " + (1...12).map { "Paragraph \($0) of the part that was there before the stream began." }.joined(separator: "\n\n"))
                follow(feed)
            }
            model.demoScript = { [weak model] in
                for index in 1... {
                    do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
                    guard let live = model?.feed(F.checkout)?.liveText(for: "i9") else { return }
                    if live.append(index % 25 == 0 ? "\n\nNext paragraph, word \(index). " : "word\(index) "), let feed = model?.feed(F.checkout) { follow(feed) }
                }
            }
        default: break
        }
    }

    /// Lets `fill` set the rows of a session's thread and, with `show`, opens the thread.
    @MainActor static func open(_ ref: SessionRef, in model: AppModel, show: Bool = true, fill: (SessionFeed) -> Void) {
        guard let feed = model.feed(ref) else { return }
        feed.load = .live
        feed.rowsAreScripted = true
        fill(feed)
        if show { model.router.open(ref) }
    }

    /// The rows of the text that streams, for the blocks it has now.
    @MainActor static func follow(_ feed: SessionFeed) {
        guard let live = feed.live["i9"] else { return }
        feed.rows.removeAll { $0.id.hasPrefix("p:i9:") }
        feed.rows += ProseRow.rows("i9", ProseBlocks(live.markdown, isStreaming: true))
    }

    /// The rows of a text an agent wrote, as the deriver makes them.
    static func prose(_ item: ItemID, _ text: String, isStreaming: Bool = false, isTruncated: Bool = false) -> [TimelineRow] {
        ProseRow.rows(item, ProseBlocks(StreamingMarkdown(text), isStreaming: isStreaming), isTruncated: isTruncated)
    }

    /// What an agent makes, in every form: a page it published, two pictures, a document, a diagram, and a path in the answer.
    @MainActor static func made(_ feed: SessionFeed, in model: AppModel) {
        let folder = "/Users/dev/code/atlas-api/out"
        let page = """
        <!doctype html><html><head><meta charset="utf-8"><title>Requests</title><style>body{font:15px -apple-system;margin:0;padding:18px;background:#fff;color:#222}
        h1{font-size:19px;margin:0 0 14px}.bar{height:26px;margin:8px 0;border-radius:6px;background:#4a7dff;color:#fff;padding:0 10px;line-height:26px}button{font:inherit;margin-top:10px;padding:8px 14px}</style></head>
        <body><h1>Requests per day</h1><div id="bars"></div><button onclick="draw()">Another week</button><script>
        let n=0;function draw(){const v=n++%2?[52,88,71,40,95]:[80,64,91,73,58];document.getElementById('bars').innerHTML=v.map((x,i)=>'<div class="bar" style="width:'+x*0.8+'%">'+['Mon','Tue','Wed','Thu','Fri'][i]+' '+x+'</div>').join('')}draw()
        </script></body></html>
        """
        func drawing(_ colour: String, _ points: String) -> String {
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 320 160\"><rect width=\"320\" height=\"160\" fill=\"#f6f7f9\"/><polyline points=\"\(points)\" fill=\"none\" stroke=\"\(colour)\" stroke-width=\"5\"/></svg>"
        }
        let store = model.computer(F.studio)
        store?.sampleFiles = ["\(folder)/requests.html": Data(page.utf8), "\(folder)/latency.svg": Data(drawing("#d9534f", "20,130 80,90 140,100 200,40 300,60").utf8)]
        let answer = """
        The limiter holds. Traffic goes through three stages, and the limit is checked in the second one:

        ```mermaid
        flowchart LR
          A[Phone] --> B{Limiter}
          B -->|under the limit| C[API]
          B -->|over the limit| D[429]
        ```

        The page above can be used. The latency is in `out/latency.svg`, and `make report` writes both again.
        """
        let turn: TurnID = "t1"
        feed.rows = [
            TimelineRow(id: "u:i1", .user(UserRow(text: "Show me the traffic of this week and how the limiter works.", at: F.ago(300)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: turn, state: .finished, startedAt: F.ago(298), endedAt: F.ago(210), steps: 6, isExpanded: false))),
            TimelineRow(id: "made:i2", .made(MadeRow(things: [
                MadeRow.Thing(Made(.page, name: "requests.html", path: "\(folder)/requests.html", url: URL(string: "https://example.com/requests")), version: "i2"),
                MadeRow.Thing(Made(.file, name: "requests.csv", path: "\(folder)/requests.csv"), version: "i2"),
            ]))),
        ] + prose("i3", answer) + [
            TimelineRow(id: "made:t1:named", .made(MadeRow(things: MadeRules.named(in: StreamingMarkdown(answer).blocks, folder: "/Users/dev/code/atlas-api", except: []).map {
                MadeRow.Thing($0, version: "i3", isGuess: true)
            }))),
            TimelineRow(id: "foot:t1", .footer(FooterRow(turn: turn, copyText: answer, endedAt: F.ago(210), seconds: 88))),
        ]
    }

    static let checkoutPlan = Plan(entries: [
        PlanEntry(id: 1, text: "Reproduce the failure", state: .done), PlanEntry(id: 2, text: "Find the source of the flakiness", state: .done),
        PlanEntry(id: 3, text: "Freeze the clock in the test", state: .done), PlanEntry(id: 4, text: "Make the test deterministic", state: .inProgress),
        PlanEntry(id: 5, text: "Run the suite twenty times", state: .pending),
    ])

    static let streaming = "The test reads the clock twice: once when the cart is created and once when the total is checked. When a second ticks over in between, the discount window closes and the total differs.\n\nI froze the timer in the test and moved the check into"

    @MainActor static func running(_ feed: SessionFeed, in model: AppModel) {
        feed.state.head = F.head()
        feed.state.turns = [Turn(id: "t1", state: .running, startedAt: F.ago(134), files: [FileChange(path: "src/checkout/useCheckout.test.ts", additions: 9, deletions: 3)])]
        feed.state.items = [Item(id: "plan1", turnID: "t1", at: F.ago(120), title: "Plan", content: .plan(checkoutPlan))]
        model.computers[0].git[F.storefront] = ChangeSet(cwd: F.storefront, branch: "fix/flaky-checkout", files: [ChangedFile(path: "src/checkout/useCheckout.test.ts", additions: 9, deletions: 3)])
        feed.live["i9"] = LiveText(streaming)
        // Six steps: i2 to i5, i7 and i8. The thought i6 is no step and has no row, because thoughts are not shown by default.
        feed.rows = [
            TimelineRow(id: "u:i1", .user(UserRow(text: "The checkout test fails about one run in five on CI. Find out why and make it deterministic.", at: F.ago(140)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .running, startedAt: F.ago(134), steps: 6, isExpanded: true))),
            TimelineRow(id: "s:i2", .step(StepRow(items: ["i2", "i3", "i4"], kind: .read, verb: "Read 4 files and searched twice"))),
            TimelineRow(id: "s:i5", .step(StepRow(items: ["i5"], kind: .execute, verb: "Ran", target: "npx vitest run checkout", result: .failed("exit 1")))),
            TimelineRow(id: "s:i7", .step(StepRow(items: ["i7"], kind: .edit, verb: "Edited", target: "useCheckout.test.ts", result: .counts(additions: 9, deletions: 3), diffPreview: [
                DiffPreviewLine(kind: .context, text: "describe('checkout total', () => {"),
                DiffPreviewLine(kind: .removed, text: "  const now = Date.now()"),
                DiffPreviewLine(kind: .added, text: "  beforeEach(() => vi.useFakeTimers({ now: FIXED_NOW }))"),
                DiffPreviewLine(kind: .added, text: "  afterEach(() => vi.useRealTimers())"),
                DiffPreviewLine(kind: .context, text: "  it('applies the launch discount', async () => {"),
            ], path: "src/checkout/useCheckout.test.ts"))),
            TimelineRow(id: "s:i8", .step(StepRow(items: ["i8"], kind: .execute, verb: "Ran", target: "npx vitest run checkout --repeat 20", result: .passed))),
            ] + prose("i9", streaming, isStreaming: true)
    }

    /// A long run: 120 steps in 38 minutes, of which the fold shows the newest eight rows under "112 earlier steps";
    /// a sub-agent at work, a retry notice and two messages waiting on the bridge.
    @MainActor static func queued(_ feed: SessionFeed, in model: AppModel) {
        let waiting = [
            QueueItem(id: "q1", text: "When that passes, run the whole suite once.", createdAt: F.ago(40)),
            QueueItem(id: "q2", text: "Then open a pull request with a short description.", createdAt: F.ago(12)),
        ]
        feed.state.summary.queued = 2
        feed.state.head = F.head(queue: waiting)
        feed.state.turns = [Turn(id: "t1", state: .running, startedAt: F.ago(2292))]
        feed.rows = [
            TimelineRow(id: "u:i1", .user(UserRow(text: "The checkout test fails about one run in five on CI. Find out why and make it deterministic.", at: F.ago(2300)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .running, startedAt: F.ago(2292), steps: 120, isExpanded: true))),
            TimelineRow(id: "more:t1", .hiddenSteps(turn: "t1", count: 112)),
            TimelineRow(id: "s:i113", .step(StepRow(items: ["i113"], kind: .read, verb: "Read", target: "src/checkout/total.ts"))),
            TimelineRow(id: "s:i114", .step(StepRow(items: ["i114"], kind: .edit, verb: "Edited", target: "total.ts", result: .counts(additions: 4, deletions: 1), path: "src/checkout/total.ts"))),
            TimelineRow(id: "s:i115", .step(StepRow(items: ["i115"], kind: .execute, verb: "Ran", target: "npx vitest run checkout", result: .failed("exit 1")))),
            TimelineRow(id: "s:i116", .step(StepRow(items: ["i116"], kind: .search, verb: "Searched", target: "Date.now"))),
            TimelineRow(id: "s:i117", .step(StepRow(items: ["i117"], kind: .edit, verb: "Edited", target: "useCheckout.test.ts", result: .counts(additions: 9, deletions: 3), path: "src/checkout/useCheckout.test.ts"))),
            TimelineRow(id: "s:i118", .step(StepRow(items: ["i118"], kind: .execute, verb: "Ran", target: "npx vitest run checkout", result: .passed))),
            TimelineRow(id: "s:i119", .step(StepRow(items: ["i119"], kind: .execute, verb: "Ran", target: "npx vitest run checkout --repeat 20", result: .passed))),
            TimelineRow(id: "sub:i120", .subagent(SubagentRow(item: "i120", title: "Look for other tests that read the clock", status: .running, lastLine: "Searched for Date.now in src", steps: 3))),
            TimelineRow(id: "n:i121", .notice(text: "The provider is busy. Trying again (2).", level: .warning, retryAt: F.now.addingTimeInterval(6))),
            TimelineRow(id: "q:q1", .user(UserRow(text: waiting[0].text, at: waiting[0].createdAt, delivery: .queuedOnBridge, queueID: "q1"))),
            TimelineRow(id: "q:q2", .user(UserRow(text: waiting[1].text, at: waiting[1].createdAt, delivery: .queuedOnBridge, queueID: "q2"))),
        ]
    }

    static let answer = """
    The parser now accepts offsets with and without a colon, and `Z`.

    What changed:

    - `parseDate` reads the offset with one pattern instead of three.
    - Dates without an offset are treated as UTC, as before.
    - Three new tests cover `+0530`, `+05:30` and `Z`.

    ```ts
    const OFFSET = /(Z|[+-]\\d{2}:?\\d{2})$/

    export function parseDate(input: string): Date {
      const match = OFFSET.exec(input)
      return match ? withOffset(input, match[1]) : asUTC(input)
    }
    ```

    All 48 tests pass. Nothing else in `src/lib` calls the old helpers, so I removed them.
    """

    static let dateFiles = [
        FileChange(path: "src/lib/dates.ts", change: .modify, additions: 18, deletions: 2),
        FileChange(path: "src/lib/dates.test.ts", change: .modify, additions: 41, deletions: 0),
        FileChange(path: "docs/dates.md", change: .add, additions: 12, deletions: 0),
    ]

    @MainActor static func done(_ feed: SessionFeed, in model: AppModel) {
        feed.state.summary.unread = false
        feed.state.head = F.head(can: SessionAbilities(steer: true, fork: true), usage: ContextUsage(used: 88_400, size: 272_000))
        feed.state.turns = [Turn(id: "t1", state: .completed, startedAt: F.ago(902), endedAt: F.ago(720), endReason: .endTurn, finalItem: "i12", files: dateFiles)]
        model.computers[0].git[F.atlas] = ChangeSet(cwd: F.atlas, branch: "fix/date-offsets", files: dateFiles.map {
            ChangedFile(path: $0.path, change: $0.change, additions: $0.additions, deletions: $0.deletions, isUntracked: $0.change == .add)
        }, ahead: 0)
        feed.rows = [
            TimelineRow(id: "u:i1", .user(UserRow(text: "Dates like 2026-01-14T09:41:00+0530 fail to parse. Make the parser accept offsets with and without a colon.", at: F.ago(910)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .finished, startedAt: F.ago(902), endedAt: F.ago(720), steps: 11, isExpanded: false))),
            ] + prose("i12", answer) + [
            TimelineRow(id: "files:t1", .files(FilesRow(turn: "t1", files: dateFiles, branch: "fix/date-offsets", canCommit: true))),
            TimelineRow(id: "foot:t1", .footer(FooterRow(turn: "t1", copyText: answer, endedAt: F.ago(720), seconds: 182))),
        ]
    }

    @MainActor static func failed(_ feed: SessionFeed, in model: AppModel) {
        feed.state.summary.unread = false
        feed.state.head = F.head(mode: "read-only", can: SessionAbilities(), usage: nil)
        let error = TurnError(code: .agentSignedOut, message: "API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"OAuth token has expired\"}}")
        feed.state.turns = [Turn(id: "t1", state: .failed, startedAt: F.ago(3 * 3600 + 72), endedAt: F.ago(3 * 3600), endReason: .error, error: error,
                                 files: [FileChange(path: "Package.resolved", additions: 38, deletions: 38), FileChange(path: "Package.swift", additions: 2, deletions: 0)])]
        model.computers[0].git[F.harbor] = ChangeSet(cwd: F.harbor, branch: "release/2.4", files: [ChangedFile(path: "Package.resolved", additions: 38, deletions: 38), ChangedFile(path: "Package.swift", additions: 2, deletions: 0)])
        feed.rows = [
            TimelineRow(id: "u:i1", .user(UserRow(text: "Upgrade the Swift packages to their latest minor versions and run the tests.", at: F.ago(3 * 3600 + 80)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .failed, startedAt: F.ago(3 * 3600 + 72), endedAt: F.ago(3 * 3600), steps: 5, isExpanded: true))),
            TimelineRow(id: "s:i2", .step(StepRow(items: ["i2"], kind: .read, verb: "Read", target: "Package.swift"))),
            TimelineRow(id: "s:i3", .step(StepRow(items: ["i3"], kind: .execute, verb: "Ran", target: "swift package update", result: .passed))),
            TimelineRow(id: "s:i4", .step(StepRow(items: ["i4"], kind: .edit, verb: "Edited", target: "Package.resolved", result: .counts(additions: 38, deletions: 38), path: "Package.resolved"))),
            TimelineRow(id: "s:i5", .step(StepRow(items: ["i5"], kind: .edit, verb: "Edited", target: "Package.swift", result: .counts(additions: 2, deletions: 0), path: "Package.swift"))),
            TimelineRow(id: "s:i6", .step(StepRow(items: ["i6"], kind: .execute, verb: "Ran", target: "swift test", result: .cutOff))),
            TimelineRow(id: "err:t1", .error(ErrorRow(
                turn: "t1",
                title: "Claude Code is signed out on studio-mac.",
                explanation: "The run stopped while swift test was running. The 2 files it changed are still changed.",
                detail: error.message,
                actions: [.signIn(F.claude), .tryAgain, .copyDetails]))),
        ]
    }

    /// A long thread that holds every kind of row the other thread scenes do not: the row for earlier messages, a
    /// table, a fold opened by a tap with a thought in it, a steer, a closed request, a row of an unknown kind and an
    /// answer that was cut.
    @MainActor static func long(_ feed: SessionFeed, in model: AppModel) {
        model.settings.value.showReasoning = true
        feed.folds.open["fold:t2"] = true
        feed.state.summary.title = "Make date parsing tolerant of offsets, of missing seconds and of the lower-case forms that the mobile clients send"
        feed.state.summary.unread = false
        feed.state.head = F.head(can: SessionAbilities(steer: true, fork: true), usage: ContextUsage(used: 251_000, size: 272_000))
        let table = """
        ## What each client sends

        | Client | Example | Offset | Seconds |
        |---|---|---|---|
        | Web | `2026-01-14T09:41:00+05:30` | with colon | yes |
        | iOS | `2026-01-14T09:41:00+0530` | no colon | yes |
        | Android | `2026-01-14t09:41z` | lower case | no |

        1. The web client is already correct.
        2. The iOS client needs the pattern change.
           - It also sends `Z` for UTC.
           - It never sends fractional seconds.
        3. The Android client needs lower-case handling. See [RFC 3339, section 5.6](https://www.rfc-editor.org/rfc/rfc3339#section-5.6).

        > Lower-case `t` and `z` are allowed by the RFC, so this is a bug on our side.

        ```ts
        export const CLIENT_FORMATS: Record<ClientKind, DateFormat> = { web: { offset: 'colon', seconds: true }, ios: { offset: 'plain', seconds: true }, android: { offset: 'plain', seconds: false, lowerCase: true } }
        ```
        """
        feed.rows = [
            TimelineRow(id: "earlier", .earlier(isLoading: false, failed: false)),
            TimelineRow(id: "u:i1", .user(UserRow(text: "Before you change anything, list what each client sends. Then make the parser accept all of it. Keep the old behaviour for dates without an offset, and tell me if any caller depends on the helpers you remove.", at: F.ago(1200)))),
            TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .finished, startedAt: F.ago(1190), endedAt: F.ago(1100), steps: 14, isExpanded: false))),
            ] + prose("i9", table) + [
            TimelineRow(id: "foot:t1", .footer(FooterRow(turn: "t1", copyText: table, endedAt: F.ago(1100), seconds: 90))),
            TimelineRow(id: "u:i10", .user(UserRow(text: "Good. Go ahead.", at: F.ago(1000)))),
            TimelineRow(id: "fold:t2", .fold(FoldRow(turn: "t2", state: .finished, startedAt: F.ago(995), endedAt: F.ago(813), steps: 5, isExpanded: true))),
            TimelineRow(id: "s:i11", .step(StepRow(items: ["i11", "i12"], kind: .read, verb: "Read 2 files"))),
            TimelineRow(id: "s:i13", .step(StepRow(items: ["i13"], kind: .think, verb: "Thought", opensDetail: true))),
            TimelineRow(id: "s:i14", .step(StepRow(items: ["i14"], kind: .edit, verb: "Edited", target: "dates.ts", result: .counts(additions: 18, deletions: 2), path: "src/lib/dates.ts"))),
            TimelineRow(id: "u:i15", .user(UserRow(text: "Also accept a lower-case z.", at: F.ago(930), isSteer: true))),
            TimelineRow(id: "req:r-test", .request(text: "Approved: npm test -- dates", allowed: true)),
            TimelineRow(id: "s:i17", .step(StepRow(items: ["i17"], kind: .execute, verb: "Ran", target: "npm test -- dates", result: .passed))),
            TimelineRow(id: "x:i18", .unknown(title: "Checkpoint", text: "Saved the state of the folder before the last edit.")),
            ] + prose("i20", answer, isTruncated: true) + [
            TimelineRow(id: "foot:t2", .footer(FooterRow(turn: "t2", copyText: answer, endedAt: F.ago(813), seconds: 182))),
        ]
    }
}
