import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

/// The sample computer without the engine: calls in, events out. Its runs do not wait.
struct SampleTests {
    private let endpoint = Endpoint(id: "sample", url: URL(string: "sample://studio-mac")!)
    private let idle = DemoFixtures.readme.session

    private func open() async throws -> (link: any BridgeLink, hello: Hello) {
        try await ScriptedLinkFactory(sleep: { _ in await Task.yield() }).open(endpoint, token: "", resume: nil)
    }

    /// Everything the link says until a turn of the session ended.
    private func untilTheTurnEnds(_ link: any BridgeLink, _ session: SessionID) async -> [FeedEvent] {
        var seen: [FeedEvent] = []
        for await event in link.events() {
            guard case .feed(session, let events) = event else { continue }
            seen += events
            if events.contains(where: { if case .turn(let turn) = $0 { turn.isSettled } else { false } }) { break }
        }
        return seen
    }

    @Test func everyCallIsAnsweredOrRefusedWithASentence() async throws {
        let session = idle, cwd = DemoFixtures.atlas, message = OutgoingMessage(clientMessageID: "m1", text: "hello")
        let calls: [any BridgeCall] = [
            OpenSession(session: session), LeaveSession(session: session), LoadEarlier(session: session, page: "p"), LoadSessions(),
            CreateSession(clientSessionID: "c", agent: "codex", cwd: cwd), ForkSession(session: session, clientSessionID: "f"), SendMessage(session: session, message: message),
            StopTurn(session: session), AnswerRequest(request: "r-command", choice: .option(id: "approved")), EditQueue(session: session, edit: .clear),
            ChangeSession(session: session, change: .rename("x")), ReleaseSession(session: session), MarkSeen(session: session), LoadControls(agent: "codex", cwd: cwd),
            TrustFolder(agent: "codex", cwd: cwd), LoadBody(session: session, item: "a1", part: .text), SetPresence(active: true), ChangeAgent(agent: "codex", action: .refresh),
            LoadBridgeStatus(), ListProjects(), ListFolder(), SearchFiles(cwd: cwd, query: "dates"), LoadChanges(cwd: cwd), LoadFileDiff(cwd: cwd, path: "package.json"),
            RunGit(cwd: cwd, action: .stageAll), ListBranches(cwd: cwd), UploadFile(id: "u", name: "a", mimeType: "text/plain", data: Data()),
            RegisterPush(deviceID: "d", token: nil), FindPreviews(), ClosePreview(id: "p"), DeleteSession(session: session),
        ]
        let refused: [any BridgeCall] = [
            ChangeBridge(action: .update), CloneRepository(url: "u", name: "n"), FetchFile(path: "/x"), Transcribe(audio: "u"), OpenPreview(targetURL: "http://127.0.0.1:5173"),
        ]
        #expect(Set((calls + refused).map { String(describing: type(of: $0)) }) == Set(BridgeCalls.all.map { String(describing: $0) }))
        let link = try await open().link
        for call in calls { _ = try await link.call(call) }
        for call in refused {
            await #expect(throws: BridgeError(.unsupported, message: "Sample sessions cannot do this. Pair a computer to try it.")) { _ = try await link.call(call) }
        }
    }

    @Test func everySessionOpensWithATimelineOfToday() async throws {
        let (link, hello) = try await open()
        let archived = try await link.call(LoadSessions(archived: true)).sessions
        #expect(hello.sessions.count == 9 && archived.count == 2)
        for row in hello.sessions + archived {
            let opening = try await link.call(OpenSession(session: row.id))
            #expect(opening.items.count >= 3 && opening.turns.count == 1 && opening.head.can.stop == (row.activeTurnID != nil))
        }
        #expect(abs(hello.sessions[0].lastActivityAt.timeIntervalSinceNow) < 120)
    }

    @Test func aSentMessageStreamsAndEnds() async throws {
        let (link, _) = try await open()
        var state = FeedState(summary: SessionSummary(id: idle, agentID: "codex", title: "", cwd: "/", lastActivityAt: Date()))
        state.apply(try await link.call(OpenSession(session: idle)))
        let send = SendMessage(session: idle, message: OutgoingMessage(clientMessageID: "m1", text: "Go on"))
        let receipt = try await link.call(send)
        #expect(receipt.outcome == .started && !receipt.duplicate)
        let events = await untilTheTurnEnds(link, idle)
        for event in events { _ = state.apply(event) }
        #expect(events.count { if case .textDelta = $0 { true } else { false } } > 10)
        let turn = try #require(state.turns.last)
        #expect(turn.id == receipt.turn && turn.state == .completed && turn.clientMessageID == "m1" && turn.steps == 2 && state.summary.phase == .idle)
        #expect(state.items.first { $0.id == turn.finalItem }?.text.hasSuffix("your own code.") == true && state.incomplete.isEmpty)
        #expect(try await link.call(send).duplicate)
    }

    @Test func anApprovalCanBeAnswered() async throws {
        let (link, hello) = try await open(), session = DemoFixtures.rateLimit.session
        #expect(hello.openRequests.contains { $0.id == "r-command" })
        let answer = try await link.call(AnswerRequest(request: "r-command", choice: .option(id: "approved")))
        #expect(answer.applied && RequestRules.closedText(answer.request, thisDevice: DemoFixtures.deviceID).allowed == true)
        #expect(try await !link.call(AnswerRequest(request: "r-command", choice: .option(id: "abort"))).applied)
        _ = await untilTheTurnEnds(link, session)
        let opening = try await link.call(OpenSession(session: session))
        #expect(opening.requests.isEmpty && opening.summary.openApprovals == 0 && opening.turns.last?.state == .completed && opening.items.first { $0.id == "i5" }?.status == .done)
    }

    @Test func stopEndsTheRun() async throws {
        let (link, _) = try await open(), session = DemoFixtures.checkout.session
        let queued = try await link.call(SendMessage(session: session, message: OutgoingMessage(clientMessageID: "m1", text: "Then this")))
        #expect(queued.outcome == .queued)
        #expect(try await link.call(StopTurn(session: session)).isStopping)
        var opening = try await link.call(OpenSession(session: session))
        #expect(opening.turns.last?.state == .interrupted && opening.summary.phase == .idle && opening.head.queueHold != nil && opening.head.queue.count == 1)
        // "Send them": the waiting message starts its run.
        _ = try await link.call(EditQueue(session: session, edit: .resume))
        opening = try await link.call(OpenSession(session: session))
        #expect(opening.head.queue.isEmpty && opening.turns.last?.id == queued.turn)
    }

    @Test func aNewSessionAppears() async throws {
        let (link, _) = try await open()
        let create = CreateSession(clientSessionID: "c1", agent: "claude", cwd: DemoFixtures.harbor, options: ["mode": .text("read-only")], first: OutgoingMessage(clientMessageID: "m1", text: "Hello"))
        let created = try await link.call(create)
        #expect(created.receipt?.outcome == .started && created.opening.head.mode?.value == "read-only" && created.opening.items.count == 1)
        let rows = try await link.call(LoadSessions()).sessions
        #expect(rows.first?.id == created.opening.summary.id && rows.first?.title == "Hello" && rows.count == 10)
        #expect(try await link.call(create).opening.summary.id == created.opening.summary.id)
    }
}
