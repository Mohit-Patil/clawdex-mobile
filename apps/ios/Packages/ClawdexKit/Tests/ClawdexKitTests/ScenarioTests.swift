import ClawdexKit
import Foundation
import Synchronization
import Testing

// The contract's scenarios (`contracts/v2/scenario.*.json`) played through the real link and the real engine: the test
// makes the calls, compares what is sent with the client's frames, and feeds the bridge's frames one by one.

/// The bridge's side of a socket, played by the scenario.
private final class ScenarioSocket: BridgeSocket, BridgeSocketFactory {
    let sent: AsyncStream<String>
    private let sending: AsyncStream<String>.Continuation
    private let arriving: AsyncThrowingStream<String, any Error>
    private let arrival: AsyncThrowingStream<String, any Error>.Continuation

    init() {
        (sent, sending) = AsyncStream.makeStream()
        (arriving, arrival) = AsyncThrowingStream.makeStream()
    }
    func connect(to url: URL, token: String) async throws -> any BridgeSocket { self }
    func receive(_ text: String) { arrival.yield(text) }
    func frames() -> AsyncThrowingStream<String, any Error> { arriving }
    func send(_ text: String) async throws { sending.yield(text) }
    func ping() async throws {}
    func close() async { arrival.finish() }
}

/// The bridge's HTTP side: it keeps the request and gives the scenario's answer.
private final class ScenarioHTTP: WireHTTP {
    let last = Mutex<WireRequest?>(nil), answer = Mutex(WireResponse(status: 404))
    func send(_ request: WireRequest) async throws -> WireResponse {
        last.withLock { $0 = request }
        return answer.withLock { $0 }
    }
}

private typealias JSON = [String: Any]
private struct Broken: Error { var why: String }

/// What the app got, in order.
private enum Step { case opened(FeedOpening), refused(BridgeError), answered, event(LinkEvent) }

private struct Player {
    static let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"
    static let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../../../contracts/v2").standardizedFileURL
    static var scenarios: [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []).filter { $0.hasPrefix("scenario.") }.map { String($0.dropLast(5)) }.sorted()
    }

    static func file(_ name: String) throws -> JSON {
        try json(Data(contentsOf: folder.appendingPathComponent(name + ".json")))
    }
    static func json(_ data: Data) throws -> JSON { try #require(try JSONSerialization.jsonObject(with: data) as? JSON) }
    static func text(_ json: JSON) throws -> String { String(decoding: try JSONSerialization.data(withJSONObject: json), as: UTF8.self) }

    /// Plays one scenario. One that starts in the middle of a connection gets a hello and its open sessions in front.
    /// `opened` is the session as it was before the scenario.
    static func play(_ name: String) async throws -> (hello: Hello, opened: [FeedOpening], steps: [Step]) {
        var frames = try #require(try file(name)["frames"] as? [JSON])
        var before: [JSON] = []
        if (frames.first?["frame"] as? JSON)?["method"] as? String != "hello" {
            before = [try file("hello.request"), try file("hello.response")] + (try openings(before: frames))
        }
        let extra = before.count
        frames = before + frames

        let socket = ScenarioSocket(), http = ScenarioHTTP()
        var sent = socket.sent.makeAsyncIterator()
        let links = WireLinkFactory(sockets: socket, http: http, client: WireClient(version: "6.0.0", deviceID: "d_3f9a52c17e04"))
        let asked = try #require(frames[0]["frame"] as? JSON), resume = (asked["params"] as? JSON)?["resume"] as? JSON
        let cursor = resume.map { Cursor(["instance": $0["instanceId"] as? String ?? "", "rev": "\($0["listRev"] ?? "")"]) }
        async let opening = links.open(Endpoint(id: "e1", url: URL(string: "http://10.0.0.1:8787")!), token: "tok", resume: cursor)
        try compare(await sent.next(), asked, name)
        var answer = try #require(frames[1]["frame"] as? JSON)
        answer["id"] = 1
        socket.receive(try text(answer))
        let (link, hello) = try await opening
        var events = link.events().makeAsyncIterator()

        var calls: [Int: (id: Int, answer: Task<Step, Never>)] = [:]
        var opened: [FeedOpening] = [], steps: [Step] = []
        for (index, entry) in frames.enumerated().dropFirst(2) {
            var frame = try #require(entry["frame"] as? JSON)
            if entry["kind"] as? String == "http" {
                try await upload(frame, link, http)
            } else if entry["direction"] as? String == "client" {
                let call = try call(frame, hello)
                let task = Task { () -> Step in
                    do { return try await call(link) } catch { return .refused(error as? BridgeError ?? BridgeError(.other)) }
                }
                calls[try #require(frame["id"] as? Int)] = (try compare(await sent.next(), frame, name), task)
            } else if let id = frame["id"] as? Int {
                let waiting = try #require(calls[id])
                frame["id"] = waiting.id
                socket.receive(try text(frame))
                let step = await waiting.answer.value
                if index < extra, case .opened(let opening) = step { opened.append(opening) } else { steps.append(step) }
            } else {
                socket.receive(try text(frame))
                steps.append(.event(try #require(await events.next())))
            }
        }
        await link.close()
        #expect(await events.next() == nil, "\(name): something else arrived")
        return (hello, opened, steps)
    }

    /// `session.open` for every session that gets an event before the scenario opens it, standing right before that event.
    private static func openings(before frames: [JSON]) throws -> [JSON] {
        var known: Set<String> = [], result: [JSON] = []
        for entry in frames {
            guard let frame = entry["frame"] as? JSON else { continue }
            let params = frame["params"] as? JSON, answer = frame["result"] as? JSON
            if frame["method"] as? String == "session.open" { known.insert(params?["sessionId"] as? String ?? "") }
            if let made = (answer?["session"] as? JSON)?["id"] as? String { known.insert(made) }
            guard frame["method"] as? String == "session.event", let id = params?["sessionId"] as? String, known.insert(id).inserted else { continue }
            var opened = try #require(try file("session.open.response")["frame"] as? JSON), result2 = try #require(opened["result"] as? JSON)
            var session = try #require(result2["session"] as? JSON)
            session["id"] = id
            result2["session"] = session
            result2["rev"] = params?["prev"]
            opened["result"] = result2
            opened["id"] = 9000 + result.count
            result.append(["direction": "client", "kind": "request", "frame": [
                "jsonrpc": "2.0", "id": 9000 + result.count, "method": "session.open", "params": ["sessionId": id, "limit": 60] as JSON,
            ] as JSON])
            result.append(["direction": "bridge", "kind": "response", "frame": opened])
        }
        return result
    }

    /// The frame the app sent is the scenario's, but for its id, which is returned.
    @discardableResult private static func compare(_ sent: String?, _ frame: JSON, _ name: String) throws -> Int {
        var sent = try json(Data(try #require(sent).utf8))
        let id = try #require(sent["id"] as? Int)
        sent["id"] = frame["id"]
        // The recorded client is one that takes every frame plain and whole.
        if var params = sent["params"] as? JSON, params.removeValue(forKey: "accepts") != nil { sent["params"] = params }
        #expect(sent as NSDictionary == frame as NSDictionary, "\(name)")
        return id
    }

    private static func upload(_ frame: JSON, _ link: any BridgeLink, _ http: ScenarioHTTP) async throws {
        let request = try #require(frame["request"] as? JSON), response = try #require(frame["response"] as? JSON)
        let headers = try #require(request["headers"] as? [String: String]), body = try #require(response["body"] as? JSON)
        let status = try #require(response["status"] as? Int), data = try JSONSerialization.data(withJSONObject: body)
        http.answer.withLock { $0 = WireResponse(status: status, body: data) }
        let file = try await link.call(UploadFile(id: UploadID(headers["X-Upload-Id"] ?? ""), name: headers["X-File-Name"] ?? "", mimeType: headers["Content-Type"] ?? "",
                                                data: Data(count: request["bodyBytes"] as? Int ?? 0)))
        #expect(file.id.rawValue == body["uploadId"] as? String && file.path == body["path"] as? String)
        let sent = try #require(http.last.withLock { $0 })
        #expect(sent.method == request["method"] as? String && sent.url.path == request["path"] as? String && sent.body?.count == request["bodyBytes"] as? Int)
    }

    /// The app's call for a frame of the client.
    private static func call(_ frame: JSON, _ hello: Hello) throws -> @Sendable (any BridgeLink) async throws -> Step {
        let params = frame["params"] as? JSON ?? [:]
        let session = SessionID(params["sessionId"] as? String ?? "")
        func sending<C: BridgeCall>(_ call: C) -> @Sendable (any BridgeLink) async throws -> Step {
            { link in
                _ = try await link.call(call)
                return .answered
            }
        }
        func message(_ params: JSON) -> OutgoingMessage {
            var message = OutgoingMessage(clientMessageID: params["messageId"] as? String ?? "", text: "")
            for block in params["content"] as? [JSON] ?? [] {
                if let text = block["text"] as? String { message.text = text }
                if let upload = block["uploadId"] as? String { message.attachments.append(Attachment(id: upload, kind: .image, name: "", upload: UploadID(upload))) }
            }
            return message
        }
        switch frame["method"] as? String {
        case "session.open":
            let have = (params["have"] as? JSON).map { Cursor(["instance": hello.bridge.instanceID, "rev": "\($0["rev"] ?? "")"]) }
            return { .opened(try await $0.call(OpenSession(session: session, have: have))) }
        case "session.create":
            let options = (params["options"] as? [String: String] ?? [:]).mapValues { OptionValue.text($0) }
            let create = CreateSession(clientSessionID: params["createId"] as? String ?? "", agent: AgentID(params["agentId"] as? String ?? ""),
                                       cwd: params["cwd"] as? String ?? "", options: options, first: (params["message"] as? JSON).map(message))
            return { .opened(try await $0.call(create).opening) }
        case "session.send": return sending(SendMessage(session: session, message: message(params), intent: SendIntent(rawValue: params["delivery"] as? String ?? "") ?? .auto))
        case "session.stop": return sending(StopTurn(session: session))
        case "session.seen": return sending(MarkSeen(session: session))
        case "agents.trustFolder": return sending(TrustFolder(agent: AgentID(params["agentId"] as? String ?? ""), cwd: params["cwd"] as? String ?? ""))
        case "queue.update":
            return sending(EditQueue(session: session, edit: (params["queueItemId"] as? String).map { .remove(QueueItemID($0)) } ?? .resume))
        case "request.resolve":
            let choice: RequestChoice = if let option = params["optionId"] as? String { .option(id: option) } else {
                .answers((params["answers"] as? [String: String] ?? [:]).mapValues { AnswerValue.text($0) })
            }
            return sending(AnswerRequest(request: RequestID(params["requestId"] as? String ?? ""), choice: choice))
        default: throw Broken(why: "No call for \(frame["method"] ?? "a frame")")
        }
    }

    /// The session after the steps, starting from what the phone holds.
    static func state(_ held: FeedOpening?, _ steps: [Step], of session: SessionID = codex) throws -> FeedState {
        let first = try #require(held ?? steps.lazy.compactMap { if case .opened(let opening) = $0 { opening } else { nil } }.first)
        var state = FeedState(summary: first.summary)
        if let held { state.apply(held) }
        for step in steps {
            switch step {
            case .opened(let opening): state.apply(opening)
            case .event(.feed(session, let events)): for event in events { _ = state.apply(event) }
            default: break
            }
        }
        return state
    }
}

@Suite(.timeLimit(.minutes(1))) struct ScenarioTests {
    /// Every call sends the scenario's frame, every frame of the bridge arrives, in order, and none is taken for a gap.
    @Test func everyScenarioReplays() async throws {
        #expect(Player.scenarios.count == 16)
        for name in Player.scenarios {
            let frames = try #require(try Player.file(name)["frames"] as? [JSON]).filter { $0["kind"] as? String == "notification" }.compactMap { $0["frame"] as? JSON }
            let events = try await Player.play(name).steps.compactMap { if case .event(let event) = $0 { event } else { nil } }
            #expect(events.count == frames.count, "\(name)")
            for (event, frame) in zip(events, frames) where frame["method"] as? String == "session.event" {
                let params = frame["params"] as? JSON
                guard case .feed(let session, let feed) = event, session.rawValue == params?["sessionId"] as? String else { Issue.record("\(name)"); continue }
                if case .position(let cursor)? = feed.last {
                    #expect(cursor.fields["rev"] == "\(params?["rev"] ?? "")", "\(name)")
                } else {
                    #expect(feed == [.reset] && name == "scenario.history-loading", "\(name)")
                }
            }
        }
    }

    @Test func textTurnCommandDiff() async throws {
        let played = try await Player.play("scenario.text-turn-command-diff")
        let state = try Player.state(played.opened.first, played.steps)
        var context = RowContext()
        context.stepsOpen = true
        let rows = TimelineDeriver.rows(state, context: context)
        let start = try #require(rows.lastIndex { if case .user = $0.content { true } else { false } })
        let kinds = rows[start...].map { row in
            switch row.content {
            case .user: "user"
            case .fold: "fold"
            case .step(let step): "step \(step.kind)"
            case .prose: "prose"
            case .files: "files"
            case .footer: "footer"
            default: "other"
            }
        }
        #expect(kinds == ["user", "fold", "step execute", "step edit", "prose", "files", "footer"])
    }

    @Test func aGapResumes() async throws {
        // What the phone held when its socket died.
        let held = try #require(try await Player.play("scenario.text-turn-command-diff").opened.first)
        let played = try await Player.play("scenario.resume-after-gap")
        #expect(!played.hello.isNewInstance && !played.hello.replacesIndex)
        let state = try Player.state(held, played.steps)
        #expect(Set(state.items.map(\.id)).count == state.items.count && state.items.count == 6)
        #expect(state.turns.count == 2 && state.cursor?.fields["rev"] == "2233")
    }

    @Test func aRestartedBridgeIsANewInstance() async throws {
        let played = try await Player.play("scenario.resume-after-bridge-restart")
        #expect(played.hello.isNewInstance && played.hello.replacesIndex)
        guard case .opened(let opening)? = played.steps.first else { Issue.record("not opened"); return }
        // The message whose answer never came is settled: a turn carries its id.
        #expect(opening.replaces && opening.turns.contains { $0.clientMessageID != nil })
    }

    @Test func anApprovalOpensAndCloses() async throws {
        let played = try await Player.play("scenario.approval")
        let requests = played.steps.compactMap { if case .event(.request(let request)) = $0 { request } else { nil } }
        #expect(requests.map(\.state) == [.open, .answered] && Set(requests.map(\.id)).count == 1)
        let state = try Player.state(played.opened.first, played.steps)
        #expect(state.summary.activeTurnID == nil && state.items.contains { if case .request(let request) = $0.content { request.state == .answered } else { false } })
    }
}
