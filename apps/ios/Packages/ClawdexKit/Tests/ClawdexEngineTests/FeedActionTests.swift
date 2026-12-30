import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Synchronization
import Testing

private final class Owner: DeviceAuth {
    let answers = Mutex<[Bool]>([])
    func confirm(reason: String) async -> Bool { answers.withLock { $0.isEmpty ? false : $0.removeFirst() } }
}

@MainActor struct FeedActionTests {
    let bench = Bench()
    let link = ScriptedLink()
    let feed: SessionFeed

    init() throws {
        bench.store.sessions = [bench.summary]
        bench.store.liveLink = link
        bench.store.link = .online
        feed = try #require(bench.store.feed("codex:s1"))
    }

    func request(_ id: RequestID, at seconds: Double = 0, _ state: RequestState = .open) -> Request {
        Request(id: id, sessionID: "codex:s1", agentID: "codex", title: "npm test", body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: [
            RequestOption(id: "yes", name: "Yes", kind: .allowOnce), RequestOption(id: "always", name: "Always", kind: .allowAlways),
        ]), state: state, createdAt: bench.clock.now.addingTimeInterval(seconds))
    }
    func show(_ requests: Request...) { bench.store.replaceRequests(of: "codex:s1", with: requests) }
    var answers: [RequestChoice] { link.calls.compactMap { ($0 as? AnswerRequest)?.choice } }

    @Test func theOldestOpenRequestGetsItsArrivalTime() async {
        let start = bench.clock.now
        show(request("r2", at: 2), request("r1", at: 1))
        #expect(feed.arrivedAt == ["r1": start])
        await bench.clock.advance(3)
        feed.requestsChanged()
        #expect(feed.arrivedAt == ["r1": start])
        show(request("r2", at: 2))
        #expect(feed.arrivedAt == ["r2": start.addingTimeInterval(3)])
    }

    @Test func anAnswerShowsTheRingAndClosesTheCard() async {
        show(request("r1"), request("r2", at: 1))
        link.on(AnswerRequest.self) { [feed, closed = request("r1", .answered)] _ in
            MainActor.assumeIsolated { #expect(feed.answering == "r1") }
            return AnswerReceipt(applied: false, request: closed) // another device was first: the card closes all the same
        }
        await feed.answer("r1", .option(id: "yes"))
        #expect(answers == [.option(id: "yes")] && feed.answering == nil && feed.answerFailure == nil && feed.openRequests.map(\.id) == ["r2"])
    }

    @Test func answerNeverRetries() async {
        show(request("r1"))
        link.fail("AnswerRequest", with: BridgeError(.timeout))
        await feed.answer("r1", .option(id: "yes"))
        await bench.clock.advance(60)
        #expect(answers.count == 1 && feed.answering == nil && feed.openRequests.count == 1)
        #expect(feed.answerFailure == Wording.failure(BridgeError(.timeout), computer: "studio-mac").text)
        show()
        #expect(feed.answerFailure == nil)
    }

    @Test func anAlwaysChoiceAsksTheDevice() async throws {
        let owner = Owner()
        bench.store.env?.deviceAuth = owner
        feed.settings = { var settings = AppSettings(); settings.confirmAlwaysWithDeviceAuth = true; return settings }
        show(request("r1"))
        link.on(AnswerRequest.self) { [closed = request("r1", .answered)] _ in AnswerReceipt(applied: true, request: closed) }
        await feed.answer("r1", .option(id: "always"))
        #expect(answers.isEmpty && feed.answering == nil && feed.openRequests.count == 1)
        owner.answers.withLock { $0 = [true] }
        await feed.answer("r1", .option(id: "always"))
        #expect(answers == [.option(id: "always")])
    }

    @Test func offlineAnswersAreRefused() async {
        show(request("r1"))
        bench.store.link = .waiting(retryAt: bench.clock.now, cause: .unreachable)
        await feed.answer("r1", .option(id: "yes"))
        #expect(answers.isEmpty && feed.answerFailure == Wording.failure(BridgeError(.offline), computer: "studio-mac").text)
    }

    @Test func stopIsSafeToRepeat() async {
        link.on(StopTurn.self) { _ in StopReceipt(isStopping: false) }
        #expect(await feed.stop() == nil)
        #expect(await feed.stop() == nil)
        link.fail("StopTurn", with: BridgeError(.offline))
        #expect(await feed.stop() == "studio-mac cannot be reached.")
    }

    @Test func tryAgainSendsTheSameTextAsANewMessage() async throws {
        let mention = Attachment(id: "a1", kind: .mention, name: "a.ts", path: "src/a.ts"), image = Attachment(id: "a2", kind: .image, name: "b.png", path: "/up/b.png")
        feed.state.turns = [Turn(id: "t1", state: .failed, clientMessageID: "m1"), Turn(id: "t2", state: .failed)]
        feed.state.items = [Item(id: "u1", turnID: "t1", text: "Fix", isTruncated: true, content: .user(UserMessage(clientMessageID: "m1", attachments: [mention, image])))]
        link.on(LoadBody.self) { _ in BodyChunk(text: "Fix it all", totalBytes: 10) }
        link.on(FetchFile.self) { _ in FetchedFile(data: Data([1])) }
        #expect(await feed.tryAgain("t1") == nil)
        let entry = try #require(bench.model.outbox.entries.first)
        #expect(entry.text == "Fix it all" && entry.id != "m1" && entry.attachments.map(\.kind) == [.mention, .image])
        #expect(entry.attachments[0].path == "src/a.ts" && entry.attachments[1].bytes == 1 && entry.attachments[1].id != "a2")
        #expect(await feed.tryAgain("t2") != nil && bench.model.outbox.entries.count == 1)
    }

    @Test func queueEdits() async {
        for edit in [QueueEdit.remove("q1"), .steer("q1"), .resume, .clear] { #expect(await feed.editQueue(edit) == nil) }
        #expect(link.calls.compactMap { ($0 as? EditQueue)?.edit } == [.remove("q1"), .steer("q1"), .resume, .clear])
        link.fail("EditQueue", with: BridgeError(.shuttingDown))
        #expect(await feed.editQueue(.clear) == "The bridge on studio-mac is restarting.")
    }

    @Test func forkAndRelease() async {
        var copy = bench.summary
        copy.id = "codex:copy"
        link.fail("ForkSession", with: BridgeError(.timeout))
        let refused = await feed.fork()
        #expect(refused.copy == nil && refused.failure == "studio-mac did not answer in time.")
        link.fail("ForkSession", with: nil)
        link.on(ForkSession.self) { [copy] _ in SessionCopied(summary: copy) }
        #expect(await feed.fork().copy == SessionRef(computer: "c1", session: "codex:copy"))
        #expect(bench.store.session("codex:copy") != nil && !link.received.contains("OpenSession"))
        let ids = link.calls.compactMap { ($0 as? ForkSession)?.clientSessionID }
        #expect(ids.count == 2 && ids[0] == ids[1]) // the first try may have made the copy
        link.fail("ReleaseSession", with: BridgeError(.turnRunning))
        #expect(await feed.release() == "A run is in progress. Wait for it to end, or stop it.")
    }

    @Test func aPatchIsReadOnceAndKept() async {
        link.on(LoadBody.self) { _ in BodyChunk(text: "@@ -1 +1 @@", totalBytes: 11, tooLarge: true) }
        async let first = feed.patch(of: "e1", path: "a.ts")
        async let second = feed.patch(of: "e1", path: "a.ts")
        let both = await [first, second]
        #expect(both == [FileDiff(text: "@@ -1 +1 @@", tooLarge: true), FileDiff(text: "@@ -1 +1 @@", tooLarge: true)])
        #expect(await feed.patch(of: "e1", path: "a.ts") == both[0] && link.calls.count == 1)
        link.fail("LoadBody", with: BridgeError(.offline))
        #expect(await feed.patch(of: "e1", path: "b.ts") == nil)
    }

    @Test func aCutTextIsReadInPages() async {
        feed.state.items = [Item(id: "i1", text: "One", isTruncated: true, textBytes: 9, content: .assistant)]
        link.on(LoadBody.self) { call in
            call.offset == 0 ? BodyChunk(text: "One\n\nT", nextOffset: 6, totalBytes: 9) : BodyChunk(text: "wo.", totalBytes: 9)
        }
        let whole = await feed.fullText(of: "i1", part: .text)
        #expect(whole?.text == "One\n\nTwo." && whole?.nextOffset == nil && link.calls.compactMap { ($0 as? LoadBody)?.offset } == [0, 6])
        // The answer in the thread is whole from now on.
        #expect(feed.rows.map(\.id).prefix(2) == ["p:i1:0", "p:i1:1"] && feed.item("i1")?.isTruncated == false)
    }
}
