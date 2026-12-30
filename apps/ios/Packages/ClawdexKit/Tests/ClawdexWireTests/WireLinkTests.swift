import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

/// A link on a scripted socket whose bridge answers the hello.
private struct Bed {
    let sockets = ScriptedSockets(), http = ScriptedHTTP(), clock = TestClock()
    let endpoint = Endpoint(id: "e1", url: URL(string: "http://100.101.102.103:8787")!)

    /// Without `hello` the bridge stays silent.
    init(hello: String? = "hello.response") throws {
        guard let hello = try hello.map({ try answer($0, to: 1) }) else { return }
        sockets.prepare { $0.onSend { $0.contains(#""method":"hello""#) ? [hello] : [] } }
    }

    var factory: WireLinkFactory {
        WireLinkFactory(sockets: sockets, http: http, client: WireClient(version: "6.0.0", deviceID: "d_3f9a52c17e04"), clock: clock.wire)
    }

    func open(resume: Cursor? = nil) async throws -> (link: any BridgeLink, hello: Hello, socket: ScriptedSocket) {
        let opened = try await factory.open(endpoint, token: "tok", resume: resume)
        return (opened.link, opened.hello, sockets.sockets[0])
    }

    /// The error that `open` throws.
    func refusal() async -> BridgeError? {
        do { _ = try await open() } catch { return error as? BridgeError }
        return nil
    }
}

/// A frame of the contract as the answer to the request `id`.
private func answer(_ name: String, to id: Int, _ change: (inout [String: Any]) -> Void = { _ in }) throws -> String {
    var frame = try Fixtures.object(name)
    frame["id"] = id
    change(&frame)
    return try text(frame)
}

private func text(_ frame: [String: Any]) throws -> String { String(decoding: try JSONSerialization.data(withJSONObject: frame), as: UTF8.self) }

private func failure<T: Sendable>(_ body: () async throws -> T) async -> BridgeError? {
    do { _ = try await body() } catch { return error as? BridgeError }
    return nil
}

struct WireLinkTests {
    private let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"

    @Test func opensWithTheHello() async throws {
        let bed = try Bed()
        let (link, hello, socket) = try await bed.open()
        #expect(bed.sockets.connects == [ScriptedSockets.Connect(url: URL(string: "ws://100.101.102.103:8787/v2/rpc")!, token: "tok")])
        var hello0 = try Fixtures.json(socket.sent[0]), params = try #require(hello0.object("params"))
        #expect(params.removeValue(forKey: "accepts") as? [String] == ["deflate", "patch"])
        hello0["params"] = params
        #expect(try hello0 as NSDictionary == Fixtures.object("hello.request") as NSDictionary)
        #expect(hello.bridge.instanceID == "in_01KDA7M2Q4" && hello.replacesIndex && hello.isNewInstance && !hello.sessions.isEmpty)
        await link.close()
    }

    @Test func resumeSendsTheCursor() async throws {
        let bed = try Bed(hello: "hello.resume.response")
        let (link, hello, socket) = try await bed.open(resume: Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "1841"]))
        let resume = try #require(try Fixtures.json(socket.sent[0]).object("params")?.object("resume"))
        #expect(resume.text("instanceId") == "in_01KDA7M2Q4" && resume.int("listRev") == 1841)
        #expect(!hello.isNewInstance && !hello.replacesIndex)
        await link.close()
    }

    @Test func aRefusedSocketSaysWhy() async throws {
        let bed = try Bed()
        for (code, link) in [(BridgeError.Code.unauthorized, LinkFailure.unauthorized), (.bridgeHasNoToken, .bridgeHasNoToken), (.offline, .unreachable)] {
            bed.sockets.refuse(BridgeError(code))
            #expect(await bed.refusal()?.linkFailure == link)
        }
        #expect(bed.http.requests.isEmpty)

        // Something answered "not found". The health address says what it is.
        bed.sockets.refuse(BridgeError(.notFound))
        bed.http.onRequest { _ in WireResponse(status: 200, body: Data(#"{"status":"ok","at":"2026-01-01T00:00:00Z","uptimeSec":3}"#.utf8)) }
        #expect(await bed.refusal()?.linkFailure == .bridgeTooOld)
        #expect(bed.http.requests == [WireRequest(method: "GET", url: URL(string: "http://100.101.102.103:8787/health")!)])
        bed.http.onRequest { _ in WireResponse(status: 200, body: Data("<html>".utf8)) }
        #expect(await bed.refusal()?.linkFailure == .notABridge)
        let health = try #require(try Fixtures.object("http.health").object("response")?.object("body"))
        let body = try JSONSerialization.data(withJSONObject: health)
        bed.http.onRequest { _ in WireResponse(status: 200, body: body) }
        // The bridge is there: nothing a person has to do, so the connection tries again.
        let passing = await bed.refusal()
        #expect(passing?.linkFailure == nil && passing?.retryable == true)
        // A proxy answers for a bridge that is away: that passes, with a page or without.
        for body in ["", "<html>502 Bad Gateway</html>"] {
            bed.http.onRequest { _ in WireResponse(status: 502, body: Data(body.utf8)) }
            let away = await bed.refusal()
            #expect(away?.retryable == true && away?.linkFailure?.needsPerson != true)
        }
        #expect(Handshake.failure(socket: .other, health: Data("<html>".utf8), status: 503) == .unreachable)
        bed.http.onRequest { _ in WireResponse(status: 404, body: Data("<html>".utf8)) }
        #expect(await bed.refusal()?.linkFailure == .notABridge)
        // The computer went away between the two questions.
        bed.http.onRequest { _ in throw BridgeError(.offline) }
        #expect(await bed.refusal()?.linkFailure == .unreachable)
    }

    @Test func anOldSideIsNamed() async throws {
        let bed = try Bed(hello: "error.protocol_unsupported")
        #expect(await bed.refusal()?.linkFailure == .bridgeTooOld)
        #expect(bed.sockets.sockets[0].isClosed)
    }

    @Test func noHelloInTimeIsATimeout() async throws {
        let bed = try Bed(hello: nil)
        async let refusal = bed.refusal()
        await bed.clock.waitForSleep(10)
        bed.clock.advance(10)
        #expect(await refusal?.linkFailure == .timedOut)
        #expect(bed.sockets.sockets[0].isClosed)
    }

    @Test func answersAreMatchedById() async throws {
        let (link, _, socket) = try await Bed().open()
        async let status = link.call(LoadBridgeStatus())
        _ = await socket.sent(at: 1)
        async let projects = link.call(ListProjects())
        _ = await socket.sent(at: 2)
        socket.receive(try answer("workspaces.list.response", to: 3))
        #expect(try await !projects.isEmpty)
        socket.receive(try answer("bridge.status.response", to: 2))
        #expect(try await !status.version.isEmpty)
        await link.close()
    }

    /// Out of the thread and back in: the answer to leaving comes after the thread was opened again.
    @Test func aLateGoodbyeDoesNotEndTheNewOpen() async throws {
        let (link, _, socket) = try await Bed().open()
        async let left = link.call(LeaveSession(session: codex))
        _ = await socket.sent(at: 1)
        async let opened = link.call(OpenSession(session: codex))
        _ = await socket.sent(at: 2)
        socket.receive(try answer("session.leave.response", to: 2))
        socket.receive(try answer("session.open.response", to: 3))
        _ = try await (left, opened)
        socket.receive(try text(Fixtures.object("session.event.notification")))
        var events = link.events().makeAsyncIterator()
        guard case .feed(codex, let feed)? = await events.next() else { Issue.record("no event"); return }
        #expect(feed.last != .lost && feed.count == 4)
        await link.close()
    }

    @Test func anErrorFrameIsTheAppsError() async throws {
        let (link, _, socket) = try await Bed().open()
        let refused = try answer("error.not_found", to: 2)
        socket.onSend { _ in [refused] }
        let error = await failure { try await link.call(OpenSession(session: codex)) }
        #expect(error?.code == .notFound && error?.message == "This chat is not on the computer any more.")
        await link.close()
    }

    @Test func aCallWithoutAnAnswerTimesOut() async throws {
        let bed = try Bed()
        let (link, _, _) = try await bed.open()
        async let stop = failure { try await link.call(StopTurn(session: codex)) }
        await bed.clock.waitForSleep(30)
        bed.clock.advance(30)
        #expect(await stop?.code == .timeout)
        for slow in 0..<2 {
            async let call = failure {
                if slow == 0 { _ = try await link.call(RunGit(cwd: "/x", action: .push)) } else {
                    _ = try await link.call(CreateSession(clientSessionID: "c1", agent: "codex", cwd: "/x"))
                }
            }
            await bed.clock.waitForSleep(190)
            bed.clock.advance(190)
            #expect(await call?.code == .timeout)
        }
        await link.close()
    }

    /// A frame above the bridge's limit would close the socket, again after every reconnect.
    @Test func aMessageThatIsTooLongIsNotSent() async throws {
        let (link, hello, socket) = try await Bed().open()
        let long = OutgoingMessage(clientMessageID: "m1", text: String(repeating: "a", count: hello.bridge.limits.requestBytes))
        #expect(await failure { try await link.call(SendMessage(session: codex, message: long)) }?.code == .tooLarge)
        #expect(socket.sent.count == 1)
        await link.close()
    }

    @Test func eventsArriveInOrder() async throws {
        let (link, _, socket) = try await Bed().open()
        let opened = try answer("session.open.response", to: 2) { frame in
            var result = frame.object("result") ?? [:]
            result["rev"] = 2231
            frame["result"] = result
        }
        socket.onSend { _ in [opened] }
        _ = try await link.call(OpenSession(session: codex))
        let frames = try Fixtures.scenario("text-turn-command-diff").filter { $0.text("method") == "session.event" }
        for frame in frames { socket.receive(try text(frame)) }
        socket.end()
        var positions: [String?] = [], last: LinkEvent?
        for await event in link.events() {
            last = event
            guard case .feed(codex, let events) = event else { continue }
            guard events.count > 1, case .position(let cursor)? = events.last else { Issue.record("no position"); continue }
            positions.append(cursor.fields[CursorField.rev])
        }
        #expect(positions == (2232...2245).map(String.init) && last == .closed(.closedByBridge))
    }

    @Test func aSilentSocketIsDropped() async throws {
        let bed = try Bed()
        let (link, _, socket) = try await bed.open()
        socket.setPongs(false)
        await bed.clock.waitForSleep(20)
        bed.clock.advance(20)
        await bed.clock.waitForSleep(10)
        bed.clock.advance(9)
        #expect(!socket.isClosed)
        bed.clock.advance(1)
        var events: [LinkEvent] = []
        for await event in link.events() { events.append(event) }
        #expect(events == [.closed(.timedOut)])
    }

    @Test func aSocketThatEndsFailsWhatWaits() async throws {
        let (link, _, socket) = try await Bed().open()
        async let call = failure { try await link.call(LoadBridgeStatus()) }
        _ = await socket.sent(at: 1)
        socket.end(BridgeError(.offline))
        #expect(await call?.code == .offline)
        var events: [LinkEvent] = []
        for await event in link.events() { events.append(event) }
        #expect(events == [.closed(.unreachable)])
        #expect(await failure { try await link.call(LoadBridgeStatus()) }?.code == .offline)
    }

    @Test func closeEndsWithoutAnEvent() async throws {
        let (link, _, socket) = try await Bed().open()
        await link.close()
        for await event in link.events() { Issue.record("\(event)") }
        #expect(socket.isClosed)
    }

    @Test func aFrameInPiecesIsJoined() async throws {
        let (link, _, socket) = try await Bed().open()
        let whole = try answer("bridge.status.response", to: 2)
        let middle = whole.index(whole.startIndex, offsetBy: whole.count / 2)
        socket.onSend { _ in [String(whole[..<middle]), String(whole[middle...])] }
        #expect(try await !link.call(LoadBridgeStatus()).version.isEmpty)
        await link.close()
    }

    @Test func filesTravelOverHTTP() async throws {
        let bed = try Bed()
        let (link, _, socket) = try await bed.open()
        func respond(_ name: String) throws {
            let response = try #require(try Fixtures.object(name).object("response")), body = try JSONSerialization.data(withJSONObject: response.object("body") ?? [:])
            let status = try #require(response.int("status"))
            bed.http.onRequest { _ in WireResponse(status: status, body: body) }
        }
        let file = UploadFile(id: "8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c", name: "screenshot.png", mimeType: "image/png", data: Data([1, 2]))
        try respond("http.upload")
        #expect(try await link.call(file).id == "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c")
        #expect(bed.http.requests.first?.headers["X-Upload-Id"] == file.id.rawValue && bed.http.requests.first?.body == file.data)
        try respond("http.upload.too_large")
        #expect(await failure { try await link.call(file) } == BridgeError(.tooLarge, message: "Attachments can be at most 25 MiB."))
        bed.http.onRequest { WireResponse(status: $0.headers["If-None-Match"] == "\"a\"" ? 304 : 200, headers: ["etag": "\"a\""], body: Data([1])) }
        #expect(try await link.call(FetchFile(path: "/x")) == FetchedFile(data: Data([1]), tag: "\"a\""))
        #expect(try await link.call(FetchFile(path: "/x", tag: "\"a\"")) == FetchedFile(data: nil, tag: "\"a\""))
        try respond("http.file.outside_root")
        #expect(await failure { try await link.call(FetchFile(path: "/etc/passwd")) }?.code == .pathOutsideRoot)
        try respond("http.unauthorized")
        #expect(await failure { try await link.call(FetchFile(path: "/x")) }?.code == .unauthorized)
        #expect(socket.sent.count == 1)
        await link.close()
    }
}
