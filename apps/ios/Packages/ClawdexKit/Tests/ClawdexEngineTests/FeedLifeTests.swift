import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import ClawdexText
import Foundation
import Synchronization
import Testing

@MainActor struct FeedLifeTests {
    let bench = Bench()
    let link = ScriptedLink()
    let id: SessionID = "codex:s1"

    init() {
        bench.store.computer.bridgeID = "b1"
        bench.store.bridge = BridgeInfo(bridgeID: "b1", instanceID: "inst1", version: "6.0.0", name: "studio-mac")
        bench.store.sessions = [bench.summary]
        bench.store.agents = [Agent(id: "codex", name: "Codex")]
        bench.store.liveLink = link
        bench.store.link = .online
    }

    func text(_ id: ItemID, _ text: String, _ status: ItemStatus = .done, turn: TurnID? = nil) -> Item {
        Item(id: id, turnID: turn, status: status, text: text, content: .assistant)
    }
    func opening(_ rev: String, _ items: [Item] = [], turns: [Turn] = [], replaces: Bool = true, history: HistoryState = .ready) -> FeedOpening {
        FeedOpening(cursor: Cursor(["rev": rev]), replaces: replaces, summary: bench.summary, head: SessionHead(history: history), turns: turns, items: items)
    }
    func answer(_ opening: FeedOpening) { link.on(OpenSession.self) { _ in opening } }
    var opens: [OpenSession] { link.calls.compactMap { $0 as? OpenSession } }
    func feed(_ id: SessionID = "codex:s1") throws -> SessionFeed { try #require(bench.store.feed(id)) }

    func save(_ items: [Item], instance: String = "inst1") async throws {
        var state = FeedState(summary: bench.summary)
        state.items = items
        state.cursor = Cursor(["rev": "5"])
        let snapshot = FeedSnapshot(bridgeID: "b1", instanceID: instance, savedAt: Date(timeIntervalSince1970: 900_000), state: state)
        try await bench.files.write(try Storage.encoder().encode(Stored(snapshot)), to: Storage.feed(bench.ref))
    }
    func saved(_ session: SessionID = "codex:s1") async throws -> FeedSnapshot? {
        try await bench.files.read(Storage.feed(SessionRef(computer: "c1", session: session))).map { try Storage.decoder().decode(Stored<FeedSnapshot>.self, from: $0).data }
    }

    @Test(arguments: ["inst1", "older"]) func opensFromTheSnapshotThenLive(instance: String) async throws {
        try await save([text("i1", "Saved.")], instance: instance)
        let feed = try feed()
        bench.store.link = .waiting(retryAt: bench.clock.now, cause: .unreachable)
        await feed.appear()
        #expect(feed.rows.map(\.id) == ["p:i1:0"] && feed.load == .saved(at: Date(timeIntervalSince1970: 900_000)) && opens.isEmpty)
        bench.store.link = .online
        answer(opening("6", [text("i2", "New.")], replaces: false))
        await feed.reopen()
        #expect(opens.map(\.have) == [instance == "inst1" ? Cursor(["rev": "5"]) : nil])
        #expect(feed.rows.map(\.id) == ["p:i1:0", "p:i2:0"] && feed.load == .live && feed.state.cursor == Cursor(["rev": "6"]))
    }

    @Test func withoutASnapshotItLoads() async throws {
        let feed = try feed()
        let seen = Mutex<SessionFeed.Load?>(nil)
        link.on(OpenSession.self) { [opening = opening("1", [text("i1", "One.")])] _ in
            MainActor.assumeIsolated { seen.withLock { $0 = feed.load } }
            return opening
        }
        await feed.appear()
        #expect(seen.withLock { $0 } == .loading && feed.load == .live && feed.rows.map(\.id) == ["p:i1:0"])
    }

    @Test func offlineWithoutASnapshotSaysSo() async throws {
        let feed = try feed()
        bench.store.link = .waiting(retryAt: bench.clock.now, cause: .unreachable)
        await feed.appear()
        let copy = Wording.failure(BridgeError(.offline), computer: "studio-mac")
        #expect(feed.load == .failed(copy))
        // During the first attempt it loads; the failure shows only when that takes long.
        bench.store.link = .connecting(attempt: 1)
        let task = Task { await feed.appear() }
        await settle()
        #expect(feed.load == .loading)
        await bench.clock.advance(ComputerStore.firstAttemptGrace)
        await task.value
        #expect(feed.load == .failed(copy))
    }

    @Test func aHistoryThatIsStillLoadingKeepsTheSavedRows() async throws {
        try await save([text("i1", "Saved.")], instance: "older")
        let feed = try feed()
        answer(opening("1", history: .loading))
        await feed.appear()
        #expect(feed.rows.map(\.id) == ["p:i1:0"] && feed.head.history == .loading)
        answer(opening("2", [text("i1", "Saved."), text("i2", "Read.")]))
        feed.apply([.reset])
        #expect(!feed.rows.isEmpty) // no blank thread while the answer is on its way
        await settle()
        #expect(opens.map(\.have) == [nil, nil] && feed.rows.map(\.id) == ["p:i1:0", "p:i2:0"])
    }

    @Test func notFoundIsGoneOnlyWhenTheAgentIsListed() async throws {
        try await save([text("i1", "Saved.")])
        let feed = try feed()
        bench.store.agents[0].isListed = false
        link.fail("OpenSession", with: BridgeError(.notFound))
        await feed.appear()
        #expect(feed.load == .saved(at: Date(timeIntervalSince1970: 900_000)))
        await feed.reopen() // an agent list came, but not this agent's
        #expect(opens.count == 1)
        bench.store.agents[0].isListed = true
        await feed.reopen()
        #expect(opens.count == 2 && feed.load == .gone && feed.rows.map(\.id) == ["p:i1:0"])
    }

    @Test func aRefusedOpenOverSavedRowsSaysWhy() async throws {
        try await save([text("i1", "Saved.")])
        let feed = try feed(), at = Date(timeIntervalSince1970: 900_000)
        link.fail("OpenSession", with: BridgeError(.agentCrashed))
        await feed.appear()
        guard case .saved(at, let problem?) = feed.load else { Issue.record("no problem"); return }
        #expect(!problem.text.isEmpty && feed.rows.map(\.id) == ["p:i1:0"])
        // "Retry" is `appear()`.
        link.fail("OpenSession", with: nil)
        answer(opening("6", replaces: false))
        await feed.appear()
        #expect(feed.load == .live)
    }

    @Test func aBackgroundCommandRunsOnWhileTheFeedIsLive() async throws {
        let feed = try feed()
        let command = Item(id: "i1", turnID: "t1", status: .running, content: .tool(ToolCall(kind: .execute, command: "npm run dev", isBackground: true)))
        answer(opening("1", [command], turns: [Turn(id: "t1", state: .completed)]))
        await feed.appear()
        feed.showAllSteps("t1")
        if let fold = feed.rows.first, fold.id == "fold:t1", feed.rows.count == 1 { feed.toggleFold(fold.id) }
        func step() -> StepRow? { feed.rows.lazy.compactMap { if case .step(let step) = $0.content { step } else { nil } }.first }
        #expect(step()?.isRunning == true && step()?.result == nil)
        feed.linkLost()
        #expect(step()?.isRunning == false && step()?.result == .cutOff)
    }

    @Test func anUntrustedFolderOffersTrust() async throws {
        let feed = try feed()
        link.fail("OpenSession", with: BridgeError(.folderUntrusted, untrusted: UntrustedFolder(root: "/x", files: [".codex/config.toml"])))
        await feed.appear()
        guard case .failed(let copy) = feed.load else { Issue.record("not failed"); return }
        #expect(copy.action == .trustFolder)
        // The screen opens it again after the folder was trusted.
        link.fail("OpenSession", with: nil)
        answer(opening("1"))
        await feed.appear()
        #expect(feed.load == .live)
    }

    @Test func aBatchDerivesOnce() async throws {
        let feed = try feed()
        answer(opening("1"))
        await feed.appear()
        // Every derive asks for the settings once.
        var derives = 0
        feed.settings = { derives += 1; return AppSettings() }
        feed.apply([.turn(Turn(id: "t1", state: .running)), .item(text("i1", "", .running, turn: "t1")), .item(text("i0", "Before.", turn: "t1")), .position(Cursor(["rev": "2"]))])
        #expect(derives == 1 && feed.state.cursor == Cursor(["rev": "2"]))
        feed.apply([.textDelta(item: "i1", output: false, offset: 0, text: "One")])
        #expect(feed.rows.map(\.id) == ["p:i1:0", "p:i0:0"])
        derives = 0
        feed.apply([.textDelta(item: "i1", output: false, offset: 3, text: " more")])
        #expect(derives == 0 && feed.liveText(for: "i1")?.text == "One more")
        feed.apply([.textDelta(item: "i1", output: false, offset: 8, text: "\n\nTwo\n"), .textDelta(item: "i1", output: false, offset: 14, text: "\nThree\n")])
        #expect(derives == 1 && feed.rows.map(\.id) == ["p:i1:0", "p:i1:1", "p:i1:2", "p:i0:0"])
    }

    @Test func anItemThatSettlesReleasesItsLiveText() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "", .running)]))
        await feed.appear()
        feed.apply([.textDelta(item: "i1", output: false, offset: 0, text: "Half")])
        #expect(feed.liveText(for: "i1") != nil)
        feed.apply([.item(text("i1", "Half and whole."))])
        #expect(feed.liveText(for: "i1") == nil && feed.messageText("i1") == "Half and whole.")
        guard case .prose(let row)? = feed.rows.first?.content else { Issue.record("no text"); return }
        #expect(!row.isStreaming && row.content.plainText == "Half and whole.")
    }

    @Test func lostFramesReopenWithTheCursor() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "One.")]))
        await feed.appear()
        answer(opening("9", [text("i2", "Two.")], replaces: false))
        feed.apply([.lost])
        // These reach the feed before the answer does. The first is part of the answer, the second follows it.
        feed.apply([.item(text("i2", "Old.")), .position(Cursor(["rev": "9"]))])
        feed.apply([.item(text("i3", "Three.")), .position(Cursor(["rev": "10"]))])
        await settle()
        #expect(opens.map(\.have) == [nil, Cursor(["rev": "1"])] && feed.load == .live)
        #expect(feed.state.items.map(\.text) == ["One.", "Two.", "Three."] && feed.state.cursor == Cursor(["rev": "10"]))
    }

    @Test func aResetReopensWithoutIt() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "One.")]))
        await feed.appear()
        answer(opening("2", [text("j1", "Other.")]))
        feed.apply([.reset])
        await settle()
        #expect(opens.map(\.have) == [nil, nil] && feed.rows.map(\.id) == ["p:j1:0"])
    }

    @Test func aLostLinkKeepsTheRows() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "", .running)]))
        await feed.appear()
        feed.apply([.textDelta(item: "i1", output: false, offset: 0, text: "Half")])
        feed.linkLost()
        #expect(feed.load == .saved(at: bench.clock.now) && feed.rows.map(\.id) == ["p:i1:0"] && feed.liveText(for: "i1")?.text == "Half")
        answer(opening("2", replaces: false))
        await feed.reopen()
        #expect(feed.load == .live && opens.count == 2)
        await feed.reopen() // an agent list: nothing to do
        #expect(opens.count == 2)
    }

    @Test func keepsThreeFeedsSubscribed() async throws {
        let ids = (1...4).map { SessionID("codex:s\($0)") }
        bench.store.sessions = ids.map { SessionSummary(id: $0, agentID: "codex", title: "", cwd: "/x", lastActivityAt: bench.clock.now) }
        link.on(OpenSession.self) { call in
            FeedOpening(cursor: Cursor(["rev": "1"]), summary: SessionSummary(id: call.session, agentID: "codex", title: "", cwd: "/x", lastActivityAt: .distantPast),
                        items: [Item(id: "i1", text: "One.", content: .assistant)])
        }
        for id in ids {
            #expect(link.calls.allSatisfy { !($0 is LeaveSession) })
            let feed = try feed(id)
            await feed.appear()
            await feed.disappear()
        }
        #expect(link.calls.compactMap { ($0 as? LeaveSession)?.session } == [ids[0]])
        #expect(try feed(ids[0]).rows.isEmpty && feed(ids[1]).rows.count == 1)
        #expect(try await saved(ids[0])?.state.items.map(\.id) == ["i1"])
        // A kept thread is there at once; the dropped one comes back from its file.
        await (try feed(ids[3])).appear()
        #expect(opens.count == 4)
        await (try feed(ids[0])).appear()
        #expect(opens.count == 5 && opens.last?.have == Cursor(["rev": "1"]))
    }

    /// A thread that nobody looks at costs nothing. Coming back brings what changed.
    @Test func aThreadOffScreenIsLeftAfterAMoment() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "One.")]))
        await feed.appear()
        await feed.disappear()
        await settle()
        await bench.clock.advance(SessionFeed.leavesAfter - 1)
        await feed.appear()
        #expect(opens.count == 1 && !link.received.contains("LeaveSession")) // a look at the list
        await feed.disappear()
        await settle()
        await bench.clock.advance(SessionFeed.leavesAfter)
        #expect(await until { link.received.last == "LeaveSession" })
        #expect(feed.rows.count == 1 && !feed.isCurrent)
        answer(opening("9", [text("i2", "Two.")], replaces: false))
        await feed.reopen() // the link came back: nobody looks
        #expect(opens.count == 1)
        await feed.appear()
        #expect(opens.map(\.have) == [nil, Cursor(["rev": "1"])] && feed.rows.count == 2 && feed.isCurrent)
    }

    @Test func aThreadUnderItsChangesStaysLive() async throws {
        let feed = try feed()
        let isReviewed = Mutex(true)
        feed.isReviewed = { isReviewed.withLock { $0 } }
        answer(opening("1", [text("i1", "One.")]))
        await feed.appear()
        await feed.disappear()
        await settle()
        for _ in 0..<3 { await bench.clock.advance(SessionFeed.leavesAfter) }
        #expect(!link.received.contains("LeaveSession") && feed.isCurrent)
        isReviewed.withLock { $0 = false }
        await bench.clock.advance(SessionFeed.leavesAfter)
        #expect(await until { link.received.last == "LeaveSession" })
    }

    /// The saved part of a long thread goes on from its place. The answer says how to get what was cut off.
    @Test func aCutThreadGoesOn() async throws {
        func saveCut() async throws {
            var state = FeedState(summary: bench.summary)
            state.items = [text("i8", "Eight."), text("i9", "Nine.")]
            state.cursor = Cursor(["rev": "5"])
            state.cut = "i8"
            let snapshot = FeedSnapshot(bridgeID: "b1", instanceID: "inst1", savedAt: bench.clock.now, state: state)
            try await bench.files.write(try Storage.encoder().encode(Stored(snapshot)), to: Storage.feed(bench.ref))
        }
        try await saveCut()
        var known = opening("6", [text("i10", "Ten.")], replaces: false)
        known.earlier = "page"
        answer(known)
        let feed = try feed()
        await feed.appear()
        #expect(opens.map(\.oldest) == ["i8"] && feed.state.items.map(\.id) == ["i8", "i9", "i10"] && feed.state.earlier == "page" && feed.state.cut == nil)

        // The computer does not find the place: everything is read again.
        let other = FeedLifeTests()
        try await other.save([text("i8", "Eight.")])
        let late = try other.feed()
        late.state.cut = "i8"
        other.link.on(OpenSession.self) { [part = opening("6", replaces: false), whole = opening("6", [text("i1", "One."), text("i8", "Eight.")])] in $0.have == nil ? whole : part }
        late.state.cursor = Cursor(["rev": "5"])
        late.load = .live
        late.linkLost()
        await late.appear()
        #expect(other.opens.map(\.oldest) == ["i8", nil] && late.state.items.map(\.id) == ["i1", "i8"])
    }

    @Test func savesAtMostEveryFiveSeconds() async throws {
        let feed = try feed()
        answer(opening("1", [text("i1", "One.")]))
        await feed.appear()
        await settle()
        feed.apply([.item(text("i2", "Two."))])
        await bench.clock.advance(4)
        #expect(try await saved() == nil)
        await bench.clock.advance(1)
        #expect(try await saved()?.state.items.count == 2)
        #expect(bench.clock.asked == [5])
        feed.apply([.item(text("i3", "Three."))])
        await feed.saveSnapshot() // the app leaves the front
        #expect(try await saved()?.state.items.count == 3)
        // A long thread is cut to the size of a file. It keeps its place, and says where it begins.
        feed.apply((0..<20).map { .item(text(ItemID("big\($0)"), String(repeating: "x", count: 30_000))) })
        await feed.saveSnapshot()
        let cut = try #require(try await saved())
        #expect((1...8).contains(cut.state.items.count) && cut.state.items.last?.id == "big19")
        #expect(cut.state.cursor == Cursor(["rev": "1"]) && cut.state.cut == cut.state.items.first?.id && cut.state.earlier == nil)
    }

    @Test func aRunThatEndsOnScreenIsReportedAndSeen() async throws {
        let feed = try feed()
        var ends: [Bool] = []
        feed.runEnded = { ends.append($0) }
        answer(opening("1", turns: [Turn(id: "t1", state: .running), Turn(id: "t2", state: .running)]))
        await feed.appear()
        feed.apply([.turn(Turn(id: "t1", state: .completed)), .turn(Turn(id: "t1", state: .completed))])
        feed.apply([.turn(Turn(id: "t2", state: .failed))])
        #expect(ends == [false, true])
        #expect(!link.received.contains("MarkSeen"))
        var row = bench.summary
        row.unread = true
        feed.apply([.session(row, SessionHead())]) // can come after the turn's own event
        await settle()
        #expect(link.received.contains("MarkSeen"))
    }

    @Test func theNewestEditOfARunShowsItsFirstLines() async throws {
        let feed = try feed()
        feed.patches[SessionFeed.patchKey("e1", "a.ts")] = FileDiff(text: "--- a/a.ts\n+++ b/a.ts\n@@ -1,1 +1,1 @@\n-old\n+new\n")
        let edit = Item(id: "e1", turnID: "t1", content: .tool(ToolCall(kind: .edit, files: [FileChange(path: "a.ts", additions: 1, deletions: 1)])))
        answer(opening("1", [edit], turns: [Turn(id: "t1", state: .running)]))
        await feed.appear()
        await settle()
        guard case .step(let step)? = feed.rows.first(where: { $0.id == "s:e1" })?.content else { Issue.record("no step"); return }
        #expect(step.diffPreview == [DiffPreviewLine(kind: .removed, text: "old"), DiffPreviewLine(kind: .added, text: "new")])
    }
}
