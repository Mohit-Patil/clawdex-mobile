import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

@MainActor struct OutboxDrainTests {
    /// Puts the bench's computer online by hand.
    private func online(_ bench: Bench) -> ScriptedLink {
        let link = ScriptedLink()
        bench.store.liveLink = link
        bench.store.link = .online
        bench.store.sessions = [bench.summary]
        bench.store.agents = [Agent(id: "codex", name: "Codex")]
        return link
    }

    private func answer(_ link: ScriptedLink, _ outcome: SendReceipt.Outcome = .started) {
        link.on(SendMessage.self) { _ in SendReceipt(outcome: outcome, turn: "t1") }
    }

    private func sent(_ link: ScriptedLink) -> [SendMessage] { link.calls.compactMap { $0 as? SendMessage } }

    private func handshake(_ bench: Bench, isNew: Bool = false) {
        bench.model.afterHandshake(bench.store, Hello(bridge: BridgeInfo(bridgeID: "b1", instanceID: "i", version: "6.0.0"), isNewInstance: isNew))
    }

    private func file(_ id: String) -> OutboxAttachment { OutboxAttachment(id: id, kind: .file, name: "\(id).txt", bytes: 3) }

    @Test func sendsOncePerId() async {
        let bench = Bench(), link = online(bench)
        answer(link)
        bench.model.outbox.add(bench.entry("m1"))
        bench.model.drain()
        await settle()
        bench.model.drain()
        await settle()
        #expect(sent(link).map(\.message.clientMessageID) == ["m1"] && bench.model.outbox.entries.isEmpty && bench.model.draining.isEmpty)
    }

    @Test func keepsOrderPerSession() async {
        let bench = Bench(), link = online(bench)
        answer(link)
        bench.model.outbox.entries = [bench.entry("m2", at: 2), bench.entry("m1", at: 1), bench.entry("m3", at: 3)]
        bench.model.drain()
        await settle()
        #expect(sent(link).map(\.message.clientMessageID) == ["m1", "m2", "m3"])
    }

    @Test func anAttachmentThatIsGoneFailsTheMessage() async {
        let bench = Bench(), link = online(bench)
        var entry = bench.entry("m1")
        entry.attachments = [file("a1")]
        bench.model.outbox.add(entry)
        await settle()
        #expect(bench.model.outbox.entries.map(\.state) == [.failed(FailureCopy(text: "An attachment of this message is no longer on this phone.", action: .none))])
        #expect(link.calls.isEmpty)
    }

    @Test func uploadsComeFirstAndOnce() async throws {
        let bench = Bench(), link = online(bench)
        link.on(UploadFile.self) { UploadedFile(id: UploadID("up-\($0.id)"), path: "/up/\($0.id).png") }
        link.fail("SendMessage", with: BridgeError(.sessionActiveElsewhere))
        for id in ["a1", "a2"] { try await bench.files.write(Data("abc".utf8), to: Storage.outboxFile(id)) }
        var entry = bench.entry("m1")
        entry.attachments = [file("a1"), file("a2"), OutboxAttachment(id: "a3", kind: .mention, name: "x.ts", path: "src/x.ts")]
        bench.model.outbox.add(entry)
        await settle()
        #expect(link.received == ["UploadFile", "UploadFile", "SendMessage"])
        #expect(sent(link)[0].message.attachments.map(\.upload) == ["up-a1", "up-a2", nil])
        // The thread shows what this phone sent, and does not read it back.
        #expect(await bench.store.file("/up/a1.png", maxPixel: 1200) == Data("abc".utf8) && !link.received.contains("FetchFile"))
        // The bridge has lost the files: Retry uploads them again.
        link.fail("SendMessage", with: BridgeError(.uploadNotFound))
        bench.model.outbox.retry("m1", force: true)
        await settle()
        #expect(link.received.count == 4 && bench.model.outbox.entries[0].attachments.allSatisfy { $0.upload == nil })
        link.fail("SendMessage", with: nil)
        answer(link)
        bench.model.outbox.retry("m1")
        await settle()
        #expect(link.received.count == 7 && bench.model.outbox.entries.isEmpty)
        #expect(try await bench.files.read(Storage.outboxFile("a1")) == nil)
    }

    @Test func aQueuedReceiptWaitsForItsTurn() async {
        let bench = Bench(), link = online(bench), summary = bench.summary
        answer(link, .queued)
        link.on(OpenSession.self) { _ in FeedOpening(summary: summary, head: SessionHead(queue: [QueueItem(id: "q1", clientMessageID: "m1", text: "hello", createdAt: summary.lastActivityAt)])) }
        await bench.model.feed(bench.ref)?.appear()
        bench.model.outbox.add(bench.entry("m1"))
        await settle()
        bench.model.settle(bench.store)
        #expect(bench.model.outbox.entries.map(\.state) == [.queuedOnBridge])
        // Its turn starts: the computer's own copy takes over.
        bench.store.apply(.feed("codex:s1", [.session(summary, SessionHead()), .turn(Turn(id: "t2", state: .running, clientMessageID: "m1"))]))
        #expect(bench.model.outbox.entries.isEmpty && sent(link).count == 1)
    }

    @Test func aRemovedReceiptFailsUnderANewId() async {
        let bench = Bench(), link = online(bench)
        answer(link, .removed)
        bench.model.outbox.add(bench.entry("m1"))
        await settle()
        let entry = bench.model.outbox.entries.first
        #expect(entry?.state == .failed(FailureCopy(text: "Removed from the queue on another device.", action: .retry)) && entry?.id == "id1" && entry?.tried == false)
    }

    @Test func aLostLinkSendsAgainAfterTheNextHandshake() async {
        let bench = Bench()
        bench.links.prepare { $0.fail("SendMessage", with: BridgeError(.timeout)) }
        bench.store.handle(.start)
        #expect(await until { bench.store.isOnline })
        bench.model.outbox.add(bench.entry("m1"))
        // Links answer on other threads: the next step waits for what it needs, not for a number of turns.
        // The next try is after 1 s; what was away for less than 0.8 s says nothing about it.
        #expect(await until { bench.store.liveLink == nil && Set(bench.clock.asked).isSuperset(of: [1, Motion.troubleDelay]) && bench.model.draining.isEmpty })
        #expect(sent(bench.links.links[0]).count == 1 && bench.store.liveLink == nil && bench.model.outbox.entries.map(\.state) == [.waiting])
        bench.links.prepare { link in link.on(SendMessage.self) { _ in SendReceipt(outcome: .started, turn: "t1", duplicate: true) } }
        await bench.clock.advance(0.8)
        #expect(await until { !bench.store.isOnline })
        await bench.clock.advance(0.2)
        #expect(await until { bench.model.outbox.entries.isEmpty })
        #expect(bench.links.links.count == 2 && sent(bench.links.links[1]).map(\.message.clientMessageID) == ["m1"])
        #expect(await until { bench.model.banner == AppBanner(title: "Back online", text: "1 queued message sent.", tone: .good) })
        #expect(await until { bench.clock.asked.count(where: { $0 == 2 }) >= 2 })
        await bench.clock.advance(2)
        #expect(await until { bench.model.banner == nil })
    }

    @Test func anyOtherFailureStaysFailed() async {
        let bench = Bench(), link = online(bench)
        link.fail("SendMessage", with: BridgeError(.sessionActiveElsewhere))
        bench.model.outbox.entries = [bench.entry("m1"), bench.entry("m2", at: 1)]
        bench.model.drain()
        await settle()
        handshake(bench)
        await settle()
        let copy = Wording.failure(BridgeError(.sessionActiveElsewhere), agent: "Codex", computer: "studio-mac")
        #expect(sent(link).count == 1 && bench.model.outbox.entries.map(\.state) == [.failed(copy), .waiting])
        // "Send anyway"
        link.fail("SendMessage", with: nil)
        answer(link)
        bench.model.outbox.retry("m1", force: true)
        await settle()
        #expect(sent(link).map(\.force) == [false, true, false] && bench.model.outbox.entries.isEmpty)
    }

    @Test func aStaleEntryIsNotSentAgain() async {
        let bench = Bench(), link = online(bench)
        var entry = bench.entry("m1", at: -90_000)
        entry.tried = true
        bench.model.outbox.add(entry)
        await settle()
        #expect(link.calls.isEmpty && bench.model.outbox.entries.map(\.id) == ["id1"])
        #expect(bench.model.outbox.entries.map(\.state) == [.failed(FailureCopy(text: "This message waited too long to be sent again by itself.", action: .retry))])
    }

    @Test func createsTheSessionThenSendsTheRest() async {
        let bench = Bench(), link = online(bench), at = bench.clock.now
        link.on(CreateSession.self) { call in
            SessionCreated(opening: FeedOpening(summary: SessionSummary(id: "codex:real", agentID: call.agent, title: "", cwd: call.cwd, lastActivityAt: at)),
                           receipt: SendReceipt(outcome: .started, turn: "t1"))
        }
        answer(link)
        let old = SessionRef(computer: "c1", session: "client-1"), new = SessionRef(computer: "c1", session: "codex:real")
        bench.model.outbox.entries = [bench.entry("m1", session: "client-1", create: NewSessionPlan(agent: "codex", cwd: "/x", options: ["mode": .text("auto")], modeShown: true)),
                                      bench.entry("m2", session: "client-1", at: 1)]
        bench.model.drafts.set("and then", for: DraftStore.key(old))
        bench.model.router.open(old)
        bench.model.drain()
        await settle()
        let created = link.calls.compactMap { $0 as? CreateSession }
        #expect(created.map(\.clientSessionID) == ["client-1"] && created[0].first?.clientMessageID == "m1" && created[0].options == ["mode": .text("auto")])
        #expect(sent(link).map(\.session) == ["codex:real"] && bench.model.outbox.entries.isEmpty && !link.received.contains("LoadControls"))
        #expect(bench.model.router.selectedSession == new && bench.model.feed(new)?.composer.text == "and then")
        #expect(bench.store.pending.isEmpty && bench.store.session("codex:real") != nil)
    }

    @Test func aSessionWhoseModeWasNotShownAsksFirst() async {
        let bench = Bench(), link = online(bench)
        bench.model.outbox.add(bench.entry("m1", session: "client-1", create: NewSessionPlan(agent: "codex", cwd: "/x")))
        await settle()
        #expect(bench.model.outbox.entries.map(\.state) == [.failed(FailureCopy(text: "This session starts in Auto on studio-mac.", action: .start))])
        #expect(link.received == ["LoadControls"])
        link.fail("CreateSession", with: BridgeError(.optionRejected))
        bench.model.startHeld("m1")
        await settle()
        #expect(link.calls.compactMap { $0 as? CreateSession }.map(\.options) == [["mode": .text("auto")]])
    }

    @Test func anUntrustedFolderOffersTrust() async {
        let bench = Bench(), link = online(bench)
        link.fail("LoadControls", with: BridgeError(.folderUntrusted, untrusted: UntrustedFolder(root: "/x", files: [".codex/config.toml"])))
        bench.model.outbox.add(bench.entry("m1", session: "client-1", create: NewSessionPlan(agent: "codex", cwd: "/x")))
        await settle()
        guard case .failed(let copy)? = bench.model.outbox.entries.first?.state else { Issue.record("not failed"); return }
        #expect(copy.action == .trustFolder && copy.text.contains(".codex/config.toml"))
    }

    @Test func aNewBridgeInstanceMarksQueuedMessagesUnconfirmed() async {
        let bench = Bench(), link = online(bench), summary = bench.summary
        // The bridge first still reads the session, then says what it knows of it.
        let reads = Mutex(0)
        link.on(OpenSession.self) { _ in
            guard reads.withLock({ $0 += 1; return $0 }) > 1 else { return FeedOpening(summary: summary, head: SessionHead(history: .loading)) }
            return FeedOpening(summary: summary, head: SessionHead(queue: [QueueItem(id: "q", clientMessageID: "queued", text: "", createdAt: summary.lastActivityAt)]),
                               turns: [Turn(id: "t1", state: .completed, clientMessageID: "ran")])
        }
        bench.model.outbox.entries = ["ran", "queued", "lost"].enumerated().map { index, id in
            var entry = bench.entry(id, at: Double(index))
            entry.state = .queuedOnBridge
            return entry
        }
        handshake(bench, isNew: true)
        await settle()
        #expect(bench.model.outbox.entries.map(\.state) == [.unconfirmed, .unconfirmed, .unconfirmed] && sent(link).isEmpty)
        await bench.clock.advance(2)
        #expect(bench.model.outbox.entries.map(\.id) == ["queued", "lost"])
        #expect(bench.model.outbox.entries.map(\.state) == [.queuedOnBridge, .failed(FailureCopy(text: "Not sent. The bridge restarted first.", action: .retry))])
        #expect(link.received.filter { $0 == "LeaveSession" }.count == 2)
    }

    @Test func aHandshakeMakesSendingEntriesWaitAgain() async {
        let bench = Bench(), link = online(bench)
        answer(link)
        var entry = bench.entry("m1")
        entry.state = .sending // as a stopped app left it on disk
        bench.model.outbox.entries = [entry]
        handshake(bench)
        await settle()
        #expect(sent(link).count == 1 && bench.model.outbox.entries.isEmpty)
    }

    @Test func aQueuedMessageDeletedHereIsGone() async {
        let bench = Bench(), link = online(bench), summary = bench.summary
        let queue = ["m1", "m2"].map { QueueItem(id: QueueItemID("q" + $0), clientMessageID: $0, text: "hello", createdAt: summary.lastActivityAt) }
        link.on(OpenSession.self) { _ in FeedOpening(summary: summary, head: SessionHead(queue: queue)) }
        link.on(EditQueue.self) { _ in QueueReceipt(removed: true) }
        answer(link, .removed)
        await bench.model.feed(bench.ref)?.appear()
        bench.model.outbox.entries = queue.compactMap(\.clientMessageID).map {
            var entry = bench.entry($0)
            entry.state = .queuedOnBridge
            return entry
        }
        #expect(await bench.model.deleteQueued("qm1", in: bench.ref) == nil)
        bench.store.apply(.feed("codex:s1", [.session(summary, SessionHead(queue: [queue[1]]))]))
        await settle()
        #expect(bench.model.outbox.entries.map(\.id) == ["m2"] && sent(link).isEmpty) // not sent again to learn that it was removed
        link.on(EditQueue.self) { _ in QueueReceipt() }
        #expect(await bench.model.deleteQueued("qm2", in: bench.ref) == Wording.alreadyStarted)
        #expect(bench.model.outbox.entries.map(\.id) == ["m2"])
        // "Clear" needs no word about a single message.
        #expect(await bench.model.deleteQueued(in: bench.ref) == nil)
        #expect(bench.model.outbox.entries.isEmpty)
        bench.store.liveLink = nil
        bench.store.link = .idle
        #expect(await bench.model.deleteQueued("qm2", in: bench.ref) != nil)
    }

    /// Deleted here, reported as removed, gone at the next handshake, and unknown when it is opened or a message goes out.
    @Test(arguments: 0..<5) func theMessagesOfADeletedSessionGoWithIt(way: Int) async throws {
        let bench = Bench(), link = online(bench), file = Storage.outboxFile("f1")
        try await bench.files.write(Data([1]), to: file)
        var failed = bench.entry("m1")
        failed.state = way == 4 ? .waiting : .failed(FailureCopy(text: "No", action: .retry))
        failed.attachments = [OutboxAttachment(id: "f1", kind: .file, name: "a", bytes: 1, upload: "u1")]
        bench.model.outbox.entries = [failed, bench.entry("m2", at: 1), bench.entry("m3", session: "codex:s2", at: 2)]
        bench.model.outbox.entries[2].state = .failed(FailureCopy(text: "No", action: .retry))
        link.on(DeleteSession.self) { _ in NoReply() }
        link.fail("OpenSession", with: BridgeError(.notFound))
        link.fail("SendMessage", with: BridgeError(.notFound))
        switch way {
        case 0: #expect(await bench.store.deleteSession("codex:s1") == nil)
        case 1: bench.store.apply(.sessions(changed: [], removed: ["codex:s1"], cursor: Cursor(["index": "8"])))
        case 2:
            bench.links.setHello(Hello(bridge: BridgeInfo(bridgeID: "b1", instanceID: "inst1", version: "6.0.0"), agents: bench.store.agents, replacesIndex: false, removed: ["codex:s1"]))
            bench.store.handle(.start)
        case 3: await bench.model.feed(bench.ref)?.appear()
        default: bench.model.drain()
        }
        await settle()
        #expect(bench.model.outbox.entries.map(\.id) == ["m3"])
        #expect(try await bench.files.read(file) == nil)
    }

    @Test func theQuestionBeforeDeletingNamesUnsentMessages() {
        #expect(HomeRules.deletes(on: "studio-mac") == "It is deleted on studio-mac too. This cannot be undone.")
        #expect(HomeRules.deletes(on: "studio-mac", unsent: 1) == "It is deleted on studio-mac too. A message that was not sent is deleted with it. This cannot be undone.")
        #expect(Wording.unsentGoes(2) == "2 messages that were not sent are deleted with it.")
    }
}
