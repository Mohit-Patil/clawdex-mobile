import ClawdexDomain
import ClawdexWire
import Foundation
import Testing

/// The address and the key that `clawdex dev-bridge` prints. Without them these tests are skipped.
private enum Live {
    static let url = ProcessInfo.processInfo.environment["CLAWDEX_E2E_URL"].flatMap { URL(string: $0) }
    static let token = ProcessInfo.processInfo.environment["CLAWDEX_E2E_TOKEN"] ?? ""
    static let isOn = url != nil && !token.isEmpty
}

/// A connection to the running bridge, and what it pushed in order.
private final class Phone {
    let link: any BridgeLink, hello: Hello
    private let events: AsyncStream<LinkEvent>

    init(path: String = "", token: String = Live.token, resume: Cursor? = nil) async throws {
        let links = WireLinkFactory(sockets: URLSessionSocketFactory(), http: URLSessionHTTP(), client: WireClient(version: "6.0.0", deviceID: "d_live_test"))
        let url = try #require(Live.url).appendingPathComponent(path)
        (link, hello) = try await links.open(Endpoint(id: "e1", url: url), token: token, resume: resume)
        events = link.events()
    }

    /// Everything one session gets, up to and with the first event that `isLast` accepts.
    func feed(_ session: SessionID, until isLast: (FeedEvent) -> Bool) async throws -> [FeedEvent] {
        var seen: [FeedEvent] = []
        for await event in events {
            guard case .feed(session, let batch) = event else { continue }
            seen += batch
            if batch.contains(where: isLast) { return seen }
        }
        Issue.record("The link ended first.")
        return seen
    }

    /// Runs a prompt to its end. A short run can be over in the answer that made the session.
    func run(_ prompt: String, _ attachments: [ClawdexDomain.Attachment] = []) async throws -> SessionID {
        let opening = try await start(prompt, attachments).opening
        if opening.turns.last?.endedAt == nil { _ = try await feed(opening.summary.id, until: ended) }
        return opening.summary.id
    }

    /// The first request of the session.
    func request(of session: SessionID) async -> Request? {
        for await event in events {
            if case .request(let request) = event, request.sessionID == session, request.state == .open { return request }
        }
        return nil
    }

    /// A new session of the scripted agent. The first word of a prompt names the script that answers it.
    func start(_ prompt: String, _ attachments: [ClawdexDomain.Attachment] = []) async throws -> SessionCreated {
        try await link.call(CreateSession(clientSessionID: UUID().uuidString.lowercased(), agent: "scripted", cwd: hello.bridge.root,
                                          first: OutgoingMessage(clientMessageID: UUID().uuidString.lowercased(), text: prompt, attachments: attachments)))
    }
}

private func ended(_ event: FeedEvent) -> Bool {
    if case .turn(let turn) = event { turn.endedAt != nil } else { false }
}

/// The app's link against a real bridge: `clawdex dev-bridge` and its scripted agent, without an account.
@Suite(.enabled(if: Live.isOn), .timeLimit(.minutes(1))) struct BridgeLiveTests {
    @Test func helloAndTheSessionList() async throws {
        let phone = try await Phone()
        #expect(phone.hello.isNewInstance && phone.hello.replacesIndex && phone.hello.agents.contains { $0.id == "scripted" })
        let made = try await phone.start("text")
        let page = try await phone.link.call(LoadSessions())
        #expect(page.sessions.contains { $0.id == made.opening.summary.id })
        await phone.link.close()
        // The next hello brings only what changed.
        let again = try await Phone(resume: phone.hello.cursor)
        #expect(!again.hello.isNewInstance && !again.hello.replacesIndex && again.hello.sessions.contains { $0.id == made.opening.summary.id })
        await again.link.close()
    }

    @Test func aWrongTokenIsUnauthorized() async throws {
        await #expect { _ = try await Phone(token: "wrong") } throws: { ($0 as? BridgeError)?.linkFailure == .unauthorized }
    }

    @Test func anAddressWithoutABridgeIsNotABridge() async throws {
        await #expect { _ = try await Phone(path: "nothing/here") } throws: { ($0 as? BridgeError)?.linkFailure == .notABridge }
    }

    @Test func aCallGetsItsAnswer() async throws {
        let phone = try await Phone()
        #expect(try await phone.link.call(LoadBridgeStatus()).version == phone.hello.bridge.version)
        let changes = try await phone.link.call(LoadChanges(cwd: phone.hello.bridge.root))
        #expect(changes.branch == "main")
        await #expect { _ = try await phone.link.call(OpenSession(session: "scripted:nobody")) } throws: { ($0 as? BridgeError)?.code == .notFound }
        await phone.link.close()
    }

    @Test func anAnswerStreams() async throws {
        let phone = try await Phone(), made = try await phone.start("slow").opening, id = made.summary.id
        var text = made.items.last { $0.content == .assistant }?.text ?? "", deltas = 0, gaps = 0
        for event in try await phone.feed(id, until: ended) {
            switch event {
            case .item(let item) where item.content == .assistant:
                // The whole item replaces what the deltas built, and may be a few words ahead of them.
                if !item.text.hasPrefix(text) { gaps += 1 }
                text = item.text
            case .textDelta(_, false, let offset, let piece):
                if offset != text.utf8.count { gaps += 1 }
                text += piece
                deltas += 1
            default: break
            }
        }
        // What the deltas built is what the bridge holds.
        let opening = try await phone.link.call(OpenSession(session: id))
        #expect(deltas > 10 && gaps == 0 && opening.items.last { $0.content == .assistant }?.text == text)
        #expect(opening.turns.map(\.state) == [.completed])
        await phone.link.close()
    }

    @Test func anApprovalIsAnswered() async throws {
        let phone = try await Phone(), id = try await phone.start("approval").opening.summary.id
        let request = try #require(await phone.request(of: id))
        let allow = try #require(request.options.first { $0.kind == .allowOnce })
        let receipt = try await phone.link.call(AnswerRequest(request: request.id, choice: .option(id: allow.id)))
        #expect(receipt.applied && receipt.request.state == .answered)
        _ = try await phone.feed(id, until: ended)
        #expect(try await !phone.link.call(AnswerRequest(request: request.id, choice: .option(id: allow.id))).applied)
        await phone.link.close()
    }

    @Test func stopEndsTheRun() async throws {
        let phone = try await Phone(), id = try await phone.start("slow").opening.summary.id
        _ = try await phone.feed(id) { if case .textDelta = $0 { true } else { false } }
        #expect(try await phone.link.call(StopTurn(session: id)).isStopping)
        _ = try await phone.feed(id, until: ended)
        #expect(try await phone.link.call(OpenSession(session: id)).turns.last?.state == TurnState.interrupted)
        await phone.link.close()
    }

    /// The phone loses its connection in the middle of an answer and comes back with the place it had.
    @Test func aLostSocketResumes() async throws {
        let first = try await Phone(), made = try await first.start("slow"), id = made.opening.summary.id
        let seen = try await first.feed(id) { if case .textDelta = $0 { true } else { false } }
        guard case .position(let place)? = seen.last else { Issue.record("no position"); return }
        await first.link.close()
        let second = try await Phone(resume: first.hello.cursor)
        let opening = try await second.link.call(OpenSession(session: id, have: place))
        #expect(!opening.replaces && opening.summary.activeTurnID != nil)
        let rest = try await second.feed(id, until: ended)
        #expect(!rest.contains(.lost) && !rest.contains(.reset))
        await second.link.close()
    }

    @Test func aFileGoesThereAndBack() async throws {
        let phone = try await Phone(), id = UploadID(UUID().uuidString.lowercased())
        let data = Data((0..<300_000).map { UInt8(truncatingIfNeeded: $0) })
        let upload = try await phone.link.call(UploadFile(id: id, name: "übersicht.bin", mimeType: "application/octet-stream", data: data))
        let session = try await phone.run("text", [ClawdexDomain.Attachment(id: "a", kind: .file, name: "übersicht.bin", upload: upload.id)])
        let message = try await phone.link.call(OpenSession(session: session)).items.first { if case .user = $0.content { true } else { false } }
        guard case .user(let sent)? = message?.content else { Issue.record("no message"); return }
        let path = try #require(sent.attachments.first?.path)
        #expect(sent.attachments.first?.name == "übersicht.bin")
        let file = try await phone.link.call(FetchFile(path: path))
        #expect(upload.path == path && file.data == data && file.tag != nil)
        // The phone has it: the bytes are not sent again.
        #expect(try await phone.link.call(FetchFile(path: path, tag: file.tag)) == FetchedFile(data: nil, tag: file.tag))
        await phone.link.close()
    }

    /// Frames of the largest size arrive whole. Plain letters only: Foundation on Linux ends the process when a frame's
    /// piece ends inside a letter of several bytes.
    @Test func aLongMessageComesBackWhole() async throws {
        let phone = try await Phone(), long = "text " + String(repeating: "a long line ", count: 15_000)
        let id = try await phone.run(long)
        let opening = try await phone.link.call(OpenSession(session: id))
        let message = try #require(opening.items.first { if case .user = $0.content { true } else { false } })
        #expect(message.isTruncated)
        var text = "", next: Int? = 0
        while let offset = next {
            let chunk = try await phone.link.call(LoadBody(session: id, item: message.id, part: .text, offset: offset))
            text += chunk.text
            next = chunk.nextOffset
        }
        #expect(text == long)
        await phone.link.close()
    }
}
