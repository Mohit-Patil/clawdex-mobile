import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Testing

private typealias F = DemoFixtures

private func tool(_ id: ItemID, _ status: ItemStatus = .done, title: String = "", parent: ItemID? = nil, call: ToolCall) -> Item {
    Item(id: id, turnID: "t1", status: status, title: title, parent: parent, content: .tool(call))
}
private func ran(_ id: ItemID, _ command: String = "true", _ status: ItemStatus = .done, exit: Int? = 0) -> Item {
    tool(id, status, call: ToolCall(kind: .execute, command: command, exitCode: exit))
}
private func read(_ id: ItemID, _ paths: String...) -> Item { tool(id, call: ToolCall(kind: .read, locations: paths.map { FileLocation(path: $0) })) }
private func search(_ id: ItemID, title: String = "") -> Item { tool(id, title: title, call: ToolCall(kind: .search)) }
private func edit(_ id: ItemID, _ path: String, _ additions: Int, _ deletions: Int) -> Item {
    tool(id, call: ToolCall(kind: .edit, files: [FileChange(path: path, additions: additions, deletions: deletions)]))
}
private func text(_ id: ItemID, _ text: String, _ status: ItemStatus = .done) -> Item { Item(id: id, turnID: "t1", status: status, text: text, content: .assistant) }

struct DeriverTests {
    let t0 = Date(timeIntervalSince1970: 10_000)
    let summary = SessionSummary(id: "codex:s1", agentID: "codex", title: "Dates", cwd: "/x/atlas-api", lastActivityAt: Date(timeIntervalSince1970: 10_000))

    func run(_ turn: TurnState = .running, steps: Int = 0, items: [Item]) -> FeedState {
        var state = FeedState(summary: summary)
        state.turns = [Turn(id: "t1", state: turn, startedAt: t0, steps: steps)]
        state.items = items
        return state
    }
    func ids(_ state: FeedState, folds: FoldChoices = FoldChoices(), context: RowContext = RowContext()) -> [String] {
        TimelineDeriver.rows(state, folds: folds, context: context).map(\.id)
    }

    @Test func anEditWithoutAPatchHasNoNumbersAndAnUnknownErrorIsSaidOnce() {
        let change = FileChange(path: "a.bin", noDiff: true)
        var state = run(.failed, items: [tool("e1", call: ToolCall(kind: .edit, files: [change]))])
        state.turns[0].error = TurnError(code: .other, message: "Disk is full.")
        let rows = TimelineDeriver.rows(state)
        #expect(rows.contains { if case .step(let step) = $0.content { step.result == nil } else { false } })
        #expect(rows.contains { if case .error(let error) = $0.content { error.title == "Disk is full." && error.detail == nil } else { false } })
    }

    @Test func aRunWithTextACommandADiffAndAnApproval() {
        let change = FileChange(path: "src/lib/dates.ts", additions: 6, deletions: 4)
        var context = RowContext()
        context.deviceID = "d1"
        var request = Request(id: "rq1", sessionID: "codex:s1", agentID: "codex", turnID: "t1", title: "npm test",
                              body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: [RequestOption(id: "yes", name: "Allow once", kind: .allowOnce)]), createdAt: t0)
        let message = Item(id: "u1", turnID: "t1", text: "Accept +0530.", content: .user(UserMessage(clientMessageID: "m1")))
        var state = run(items: [message])
        #expect(ids(state) == ["m:m1", "working"])

        // The command waits for its approval: neither a row nor a step, and nothing says "Thinking".
        state.items += [text("a1", "I will read the parser first."), read("r1", "src/lib/dates.ts"), ran("e1", "npm test", .pending, exit: nil),
                        Item(id: "rq1", turnID: "t1", status: .pending, content: .request(request))]
        var rows = TimelineDeriver.rows(state, context: context)
        #expect(rows.map(\.id) == ["m:m1", "fold:t1", "p:a1:0", "s:r1"])
        #expect(rows[1].content == .fold(FoldRow(turn: "t1", state: .waiting, startedAt: t0, steps: 1, isExpanded: true)))

        // Approved here; the command runs, which is the sign of work although the closed request stands below it.
        request.state = .answered
        request.resolution = RequestResolution(by: .client, clientName: "iPhone", deviceID: "d1", optionID: "yes")
        state.items[3] = ran("e1", "npm test", .running, exit: nil)
        state.items[4].content = .request(request)
        #expect(ids(state, context: context) == ["m:m1", "fold:t1", "p:a1:0", "s:r1", "s:e1", "req:rq1"])

        // The end: the steps fold, the closed request and the answer stay.
        state.items[3] = ran("e1", "npm test")
        state.items += [edit("d1", change.path, 6, 4), text("a2", "Both forms work.")]
        state.turns = [Turn(id: "t1", state: .completed, startedAt: t0, endedAt: t0.addingTimeInterval(62), finalItem: "a2", files: [change])]
        rows = TimelineDeriver.rows(state, context: context)
        #expect(rows.map(\.id) == ["m:m1", "fold:t1", "req:rq1", "p:a2:0", "files:t1", "foot:t1"])
        #expect(rows[1].content == .fold(FoldRow(turn: "t1", state: .finished, startedAt: t0, endedAt: t0.addingTimeInterval(62), steps: 3, isExpanded: false)))
        #expect(rows[5].content == .footer(FooterRow(turn: "t1", copyText: "Both forms work.", endedAt: t0.addingTimeInterval(62), seconds: 62)))
    }

    @Test func anAnswerFromThisPhoneReadsAsItsChoice() {
        let request = Request(id: "rq1", agentID: "codex", turnID: "t1", title: "npm test",
                              body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: [RequestOption(id: "yes", name: "Allow once", kind: .allowOnce)]),
                              state: .answered, createdAt: t0, resolution: RequestResolution(by: .client, clientName: "iPad", deviceID: "d1", optionID: "yes"))
        let state = run(.completed, items: [Item(id: "i1", turnID: "t1", content: .request(request))])
        var context = RowContext()
        context.deviceID = "d1"
        #expect(TimelineDeriver.rows(state, context: context).map(\.content) == [.request(text: "Approved: npm test", allowed: true)])
        context.deviceID = "d2"
        #expect(TimelineDeriver.rows(state, context: context).map(\.content) == [.request(text: "Answered on iPad", allowed: true)])
    }

    @Test func foldRules() {
        func isOpen(_ turn: TurnState, tapped: Bool? = nil, stepsOpen: Bool = false, isLast: Bool = true) -> Bool? {
            var state = run(turn, items: [read("r1", "a.ts")])
            if !isLast { state.turns.append(Turn(id: "t2", state: .completed)) }
            var folds = FoldChoices()
            folds.open["fold:t1"] = tapped
            var context = RowContext()
            context.stepsOpen = stepsOpen
            guard case .fold(let row)? = TimelineDeriver.rows(state, folds: folds, context: context).first?.content else { return nil }
            return row.isExpanded
        }
        #expect(isOpen(.running) == true && isOpen(.completed) == false && isOpen(.completed, stepsOpen: true) == true)
        #expect(isOpen(.failed) == true && isOpen(.interrupted) == true && isOpen(.failed, isLast: false) == false)
        // The person's last tap wins both ways.
        #expect(isOpen(.running, tapped: false) == false && isOpen(.completed, tapped: true) == true && isOpen(.completed, tapped: false, stepsOpen: true) == false)
        // A run without a step has no fold, so nothing of it may hide.
        #expect(ids(run(.completed, items: [text("a1", "One."), text("a2", "Two.")])) == ["p:a1:0", "p:a2:0", "foot:t1"])
    }

    @Test func aDrawingBetweenTheStepsStaysWhenTheFoldCloses() {
        let drawn = text("a1", "Here it is:\n\n```mermaid\ngraph TD; A-->B\n```"), code = text("a2", "I ran:\n\n```swift\nlet a = 1\n```")
        let rows = ids(run(.completed, items: [read("r1", "a.ts"), drawn, code, read("r2", "b.ts"), text("a3", "Done.")]))
        #expect(rows == ["fold:t1", "p:a1:0", "p:a1:1", "p:a3:0", "foot:t1"])
    }

    @Test func anErrorIsSaidOnce() {
        func rows(_ notice: String, _ level: Notice.Level = .error) -> [String] {
            var state = run(.failed, items: [Item(id: "n1", turnID: "t1", text: notice, content: .notice(Notice(level: level, code: "other")))])
            state.turns[0].error = TurnError(code: .other, message: "Your credit is too low.")
            return ids(state)
        }
        #expect(rows("Your credit is too low.") == ["err:t1"])
        #expect(rows("The server of the tools did not start.") == ["n:n1", "err:t1"])
        #expect(rows("Your credit is too low.", .warning) == ["n:n1", "err:t1"])
    }

    @Test func aStoppedRunSaysSoWithAndWithoutAStep() {
        #expect(ids(run(.interrupted, items: [text("a1", "One, two")])) == ["p:a1:0", "foot:t1", "stopped:t1"])
        #expect(ids(run(.interrupted, items: [read("r1", "a.ts"), text("a1", "One")])).contains("stopped:t1") == false)
    }

    @Test func stepsMergeAndSubagents() {
        let state = run(items: [
            read("i2", "a", "b", "c", "d"), search("i3"), search("i4"), ran("i5", "npm test"), read("i6", "a"),
            Item(id: "i7", turnID: "t1", content: .thought), read("i8", "b"), search("i9", title: "Date.now"), tool("i10", .failed, title: "Look up the issue", call: ToolCall(kind: .mcp)),
            tool("i11", .running, title: "Look for other tests", call: ToolCall(kind: .agent)),
            tool("c1", parent: "i11", call: ToolCall(kind: .read)), tool("c2", title: "Searched for Date.now in src", parent: "i11", call: ToolCall(kind: .search)),
        ])
        let rows = TimelineDeriver.rows(state)
        #expect(rows.map(\.id) == ["fold:t1", "s:i2", "s:i5", "s:i6", "s:i10", "sub:i11"])
        #expect(rows[1].content == .step(StepRow(items: ["i2", "i3", "i4"], kind: .read, verb: "Read 4 files and searched twice")))
        #expect(rows[3].content == .step(StepRow(items: ["i6", "i8", "i9"], kind: .read, verb: "Read 2 files and searched once"))) // the hidden thought does not split them
        #expect(rows[4].content == .step(StepRow(items: ["i10"], kind: .mcp, verb: "Look up the issue", result: .failed("failed"))))
        #expect(rows[5].content == .subagent(SubagentRow(item: "i11", title: "Look for other tests", status: .running, lastLine: "Searched for Date.now in src", steps: 2)))
        var context = RowContext()
        context.showReasoning = true
        #expect(ids(state, context: context).contains("s:i7"))
    }

    @Test func aTextIsOneRowPerBlock() {
        let items = [text("a1", "One.\n\nTwo."), ran("e1"), text("a2", " \n"), text("a3", "Three.\n\nFo", .running)]
        #expect(ids(run(items: items)) == ["fold:t1", "p:a1:0", "p:a1:1", "s:e1", "p:a3:0", "p:a3:1"])
        let held = TimelineDeriver.rows(run(items: items), blocks: { _ in ProseBlocks(StreamingMarkdown("Held."), isStreaming: false) })
        #expect(held.map(\.id) == ["fold:t1", "p:a1:0", "s:e1", "p:a3:0", "working"])
    }

    @Test func aLongRunHidesItsOlderSteps() {
        let items = [ran("e0"), text("a0", "One.\n\nTwo.")] + (1...6).map { ran(ItemID("e\($0)")) }
            + [text("a1", "Three.\n\nFour."), Item(id: "n1", turnID: "t1", text: "Compacted", content: .notice(Notice())), ran("e7"), text("a2", "Five.")]
        // Of 120 steps the phone holds eight and shows seven: a text counts as one row whatever its blocks are, the newest one not at all.
        let long = run(steps: 120, items: items)
        let rows = TimelineDeriver.rows(long)
        #expect(rows.map(\.id) == ["fold:t1", "more:t1"] + (1...6).map { "s:e\($0)" } + ["p:a1:0", "p:a1:1", "n:n1", "s:e7", "p:a2:0", "working"])
        #expect(rows[1].content == .hiddenSteps(turn: "t1", count: 113))
        var folds = FoldChoices()
        folds.whole = ["fold:t1"]
        #expect(!ids(long, folds: folds).contains("more:t1") && ids(long, folds: folds).contains("s:e0"))
    }

    @Test func noWorkingRowWhileASubagentRuns() {
        let running = run(items: [tool("i1", .running, call: ToolCall(kind: .agent)), Item(id: "n1", turnID: "t1", text: "Trying again.", content: .notice(Notice(retryAt: t0)))])
        #expect(ids(running) == ["fold:t1", "sub:i1", "n:n1"])
        var done = running
        done.items[0].status = .done
        #expect(TimelineDeriver.rows(done).last?.content == .working(label: "Waiting to retry"))
        // Folded away by a tap it is no sign of work any more.
        var folds = FoldChoices()
        folds.open["fold:t1"] = false
        #expect(ids(running, folds: folds) == ["fold:t1", "n:n1", "working"])
        done.turns.append(Turn(id: "t2", state: .stopping))
        done.turns[0].state = .completed
        #expect(TimelineDeriver.rows(done).last?.content == .working(label: "Stopping")) // a turn without an item yet
    }

    @Test func waitingMessagesFollowTheTimeline() {
        var state = run(items: [Item(id: "u1", turnID: "t1", text: "One", content: .user(UserMessage(clientMessageID: "m1")))])
        let file = Attachment(id: "f", kind: .file, name: "a.txt")
        state.head.queue = [QueueItem(id: "q2", clientMessageID: "m2", text: "Two", attachments: [file], createdAt: t0),
                            QueueItem(id: "q3", clientMessageID: "m3", text: "Thr", isTruncated: true, createdAt: t0), QueueItem(id: "q4", text: "Four", createdAt: t0)]
        let waiting = ["m1", "m2", "m5"].map { UserRow(text: $0, delivery: .waitingOnPhone, outboxID: $0) }
        let rows = TimelineDeriver.rows(state, waitingOnPhone: waiting)
        #expect(rows.map(\.id) == ["m:m1", "working", "m:m2", "m:m3", "q:q4", "m:m5"])
        let users = rows.compactMap { row -> UserRow? in if case .user(let user) = row.content { user } else { nil } }
        #expect(users.map(\.delivery) == [.sent, .queuedOnBridge, .queuedOnBridge, .queuedOnBridge, .waitingOnPhone])
        #expect(users.map(\.queueID) == [nil, "q2", "q3", "q4", nil] && users.map(\.outboxID) == ["m1", "m2", nil, nil, "m5"])
        #expect(users.map(\.canEdit) == [true, true, false, true, true]) // this phone holds all of m2; another device sent m3
    }

    @Test func theWindowCutsAtTheLimit() {
        var state = run(.completed, items: (1...5).map { Item(id: ItemID("u\($0)"), text: "Hi", content: .user(UserMessage())) })
        var context = RowContext()
        context.rowLimit = 3
        context.earlierFailed = true
        let rows = TimelineDeriver.rows(state, context: context)
        #expect(rows.map(\.id) == ["earlier", "u:u3", "u:u4", "u:u5"] && rows[0].content == .earlier(isLoading: false, failed: true))
        context.rowLimit = 5
        #expect(ids(state, context: context).first == "u:u1")
        state.earlier = "page"
        #expect(ids(state, context: context).first == "earlier")
    }

    @Test func anErrorOffersWhatHelpsNow() {
        func actions(_ code: BridgeError.Code, ready: Bool = false, message: String? = "m1") -> [ErrorAction] {
            var state = run(.failed, items: [])
            state.items = [text("a1", "Hm.")]
            state.turns[0].error = TurnError(code: code, message: "raw")
            state.turns[0].clientMessageID = message
            var context = RowContext()
            context.agentReady = ready
            guard case .error(let row)? = TimelineDeriver.rows(state, context: context).last?.content else { return [] }
            return row.actions
        }
        #expect(actions(.agentCrashed) == [.restartAgent("codex"), .tryAgain, .copyDetails])
        #expect(actions(.agentCrashed, ready: true) == [.tryAgain, .copyDetails])
        #expect(actions(.agentNotInstalled, ready: true, message: nil) == [.openComputer, .copyDetails])
    }
}

/// Items written for a scene give exactly the rows the scene draws.
@MainActor struct DeriverSceneTests {
    /// The scene's feed with `items` in it, derived with what its computer knows, against the scene's own rows.
    func check(_ scene: DemoScene, _ ref: SessionRef, steps: Int = 0, ready: Bool = true, _ items: (SessionFeed) -> [Item]) throws {
        let model = scene.model()
        let feed = try #require(model.feed(ref))
        guard case .user(let user)? = feed.rows.first?.content else { Issue.record("no message"); return }
        var state = feed.state
        state.turns[0].steps = steps
        state.items = [Item(id: "i1", turnID: "t1", at: user.at, text: user.text, content: .user(UserMessage()))] + items(feed)
        var context = feed.rowContext()
        context.agentReady = ready
        let rows = TimelineDeriver.rows(state, context: context)
        #expect(rows.map(\.id) == feed.rows.map(\.id))
        for (mine, scene) in zip(rows, feed.rows) { #expect(mine == scene) }
    }

    @Test func threadDoneScene() throws {
        try check(.threadDone, F.dates, steps: 11) { feed in
            guard case .footer(let footer)? = feed.rows.last?.content else { return [] }
            return [read("i2", "a"), ran("i3"), text("i4", "Between."), text("i12", footer.copyText)]
        }
    }

    @Test func threadRunningScene() throws {
        try check(.threadRunning, F.checkout) { feed in
            for row in feed.rows { if case .step(let step) = row.content, !step.diffPreview.isEmpty { feed.previews["i7"] = step.diffPreview } }
            return [feed.state.items[0], read("i2", "a", "b", "c", "d"), search("i3"), search("i4"), ran("i5", "npx vitest run checkout", .failed, exit: 1),
                    Item(id: "i6", turnID: "t1", content: .thought), edit("i7", "src/checkout/useCheckout.test.ts", 9, 3), ran("i8", "npx vitest run checkout --repeat 20"),
                    text("i9", feed.messageText("i9"), .running)]
        }
    }

    @Test func threadFailedScene() throws {
        try check(.threadFailed, F.packages, ready: false) { _ in
            [read("i2", "Package.swift"), ran("i3", "swift package update"), edit("i4", "Package.resolved", 38, 38), edit("i5", "Package.swift", 2, 0),
             ran("i6", "swift test", .interrupted, exit: nil)]
        }
    }

    @Test func threadQueuedScene() throws {
        try check(.threadQueued, F.checkout, steps: 120) { _ in
            [ran("i112"), read("i113", "src/checkout/total.ts"), edit("i114", "src/checkout/total.ts", 4, 1), ran("i115", "npx vitest run checkout", .failed, exit: 1),
             search("i116", title: "Date.now"), edit("i117", "src/checkout/useCheckout.test.ts", 9, 3), ran("i118", "npx vitest run checkout"),
             ran("i119", "npx vitest run checkout --repeat 20"), tool("i120", .running, title: "Look for other tests that read the clock", call: ToolCall(kind: .agent)),
             read("c1", "a").child(of: "i120"), read("c2", "b").child(of: "i120"), search("c3", title: "Searched for Date.now in src").child(of: "i120"),
             Item(id: "i121", turnID: "t1", text: "The provider is busy. Trying again (2).", content: .notice(Notice(level: .warning, code: "retrying", retryAt: F.now.addingTimeInterval(6))))]
        }
    }

    @Test func approvalWaitingScene() throws {
        try check(.approvalCommand, F.rateLimit) { _ in
            [read("i2", "a", "b", "c", "d", "e", "f"), search("i3"), ran("i4", "npm test -- uploads"), ran("i5", "npm run db:migrate", .pending, exit: nil),
             Item(id: "i6", turnID: "t1", status: .pending, content: .request(F.commandRequest))]
        }
    }
}

private extension Item {
    func child(of parent: ItemID) -> Item {
        var copy = self
        copy.parent = parent
        return copy
    }
}
