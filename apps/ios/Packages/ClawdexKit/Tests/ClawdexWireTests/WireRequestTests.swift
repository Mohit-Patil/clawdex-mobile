import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

struct WireRequestTests {
    private let context = Fixtures.context

    /// One request frame and the call that has to send it. `differs`: params the app chooses by itself, so the
    /// example's value is not compared.
    private struct Row {
        var name: String
        var differs: Set<String>
        var outgoing: (WireContext) throws -> WireOutgoing
        init(_ name: String, _ call: some BridgeCall, differs: Set<String> = []) {
            self.name = name
            self.differs = differs
            outgoing = { try WireCodec.outgoing(call, context: $0) }
        }
    }

    private var rows: [Row] {
        let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10", cwd = "/home/dev/app"
        func message(_ id: String, _ text: String) -> OutgoingMessage { OutgoingMessage(clientMessageID: id, text: text) }
        func git(_ action: GitAction) -> RunGit { RunGit(cwd: cwd, action: action) }
        return [
            Row("agents.list", ChangeAgent(agent: "codex", action: .refresh)),
            Row("agents.options", LoadControls(agent: "codex", cwd: cwd)),
            Row("agents.options.unknown", LoadControls(agent: "opencode", cwd: cwd)),
            Row("agents.restart", ChangeAgent(agent: "codex", action: .restart)),
            Row("agents.signIn", ChangeAgent(agent: "codex", action: .signIn(methodID: "chat-gpt-device-code"))),
            Row("agents.signOut", ChangeAgent(agent: "codex", action: .signOut)),
            Row("agents.trustFolder", TrustFolder(agent: "codex", cwd: "/home/dev/app/packages/api")),
            Row("bridge.restart", ChangeBridge(action: .restart)),
            Row("bridge.status", LoadBridgeStatus()),
            Row("bridge.update", ChangeBridge(action: .update)),
            Row("client.setState", SetPresence(active: true)),
            Row("client.setState.calm", SetPresence(active: true, savesData: true)),
            Row("fs.list", ListFolder(path: "/home/dev")),
            Row("fs.search", SearchFiles(cwd: cwd, query: "upl", limit: 20)),
            Row("git.branches", ListBranches(cwd: cwd)),
            Row("git.clone", CloneRepository(url: "https://git.example.com/dev/tools.git", parent: "/home/dev", name: "tools2")),
            Row("git.commit", git(.commit(message: "Fix shared retry timer in upload"))),
            Row("git.diff", LoadFileDiff(cwd: cwd, path: "src/upload.ts")),
            Row("git.fetch", git(.fetch)),
            Row("git.pull", git(.pull)),
            Row("git.push", git(.push)),
            Row("git.restore", git(.discard(path: "src/upload.ts"))),
            Row("git.stage", git(.stage(path: "src/upload.ts"))),
            Row("git.stageAll", git(.stageAll)),
            Row("git.status", LoadChanges(cwd: cwd)),
            Row("git.switch", git(.switchBranch("fix/upload-timer"))),
            Row("git.unstage", git(.unstage(path: "src/upload.ts"))),
            Row("git.unstageAll", git(.unstageAll)),
            Row("item.read", LoadBody(session: codex, item: "exec-41c0e2aa", part: .output, limit: 65536)),
            // The example leaves the first byte and the largest size to the bridge; the app says them.
            Row("item.read.diff", LoadBody(session: codex, item: "patch-7e19b4c0", part: .diff(path: "src/upload.ts")), differs: ["offset", "limit"]),
            Row("item.read.dropped", LoadBody(session: codex, item: "exec-c41d77e9", part: .output, limit: 64)),
            Row("item.read.text", LoadBody(session: codex, item: "msg_3d7f21", part: .text, offset: 65536, limit: 256)),
            Row("preview.close", ClosePreview(id: "pv_01KDA83C7R")),
            Row("preview.create", OpenPreview(targetURL: "http://127.0.0.1:5173")),
            Row("preview.discover", FindPreviews()),
            Row("push.register", RegisterPush(deviceID: "d_3f9a52c17e04", token: "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]", deviceName: "Phone")),
            Row("push.unregister", RegisterPush(deviceID: "d_3f9a52c17e04", token: nil)),
            Row("queue.update", EditQueue(session: codex, edit: .remove("q_01KDA7U6F9J2M5Q8T1W4Z7B0E3"))),
            Row("queue.update.clear", EditQueue(session: codex, edit: .clear)),
            Row("queue.update.steer", EditQueue(session: codex, edit: .steer("q_01KDA7U2D5G8K1N4R7U0X3A6C9"))),
            Row("request.resolve", AnswerRequest(request: "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6", choice: .option(id: "allow_once"))),
            Row("request.resolve.answers", AnswerRequest(request: "r_01KDA7PC4F7J0M3P6S9V2Y5A8D", choice: .answers([
                "question_0": .text("Staging"), "question_1": .text("Deploy after the tests pass."),
            ]))),
            Row("request.resolve.cancel", AnswerRequest(request: "r_01KDA7SJ8K1N4R7U0X3A6C9F2H", choice: .cancel)),
            Row("request.resolve.other", AnswerRequest(request: "r_01KDA7PC4F7J0M3P6S9V2Y5A8D", choice: .answers(["question_0_note": .text("Canary")]))),
            Row("request.resolve.plan", AnswerRequest(request: "r_01KDA7RK3M6P9S2V5Y8B1D4G7J", choice: .option(id: "implement_plan"))),
            Row("request.resolve.repeat", AnswerRequest(request: "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6", choice: .option(id: "cancel"))),
            Row("session.archive", ChangeSession(session: codex, change: .archive(true))),
            Row("session.create", CreateSession(clientSessionID: "5b0e7c11-2a4f-4d0b-b1a9-51b5a9b0c7de", agent: "codex", cwd: cwd, options: ["mode": .text("read-only")],
                                                first: message("9b2e4d70-5a1c-4f3e-8d6b-7c8a9b0c1d2e", "Find out why the upload test is flaky and fix it."))),
            Row("session.delete", DeleteSession(session: codex)),
            Row("session.fork", ForkSession(session: codex, clientSessionID: "c2f1a0b9-8d7e-4c6b-a5f4-3e2d1c0b9a8f")),
            Row("session.history", LoadEarlier(session: codex, page: "c_3", limit: 50)),
            Row("session.leave", LeaveSession(session: codex)),
            // The example asks for few items to stay short.
            Row("session.open", OpenSession(session: codex), differs: ["limit"]),
            Row("session.open.delta", OpenSession(session: codex, have: Cursor([CursorField.instance: context.instanceID, CursorField.rev: "2207"]))),
            Row("session.open.short", OpenSession(session: codex, have: Cursor([CursorField.instance: context.instanceID, CursorField.rev: "2207"]), oldest: "msg_0b7d1e")),
            Row("session.open.unavailable", OpenSession(session: "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40")),
            Row("session.release", ReleaseSession(session: codex)),
            Row("session.rename", ChangeSession(session: codex, change: .rename("Upload test fix"))),
            // The contract asks clients to leave the time out: it is on the bridge's clock.
            Row("session.seen", MarkSeen(session: codex), differs: ["at"]),
            Row("session.send", SendMessage(session: codex, message: message("0c9d1f6a-7e2b-4b8f-9a3c-1d2e3f4a5b6c", "Also run the linter and fix what it finds."))),
            Row("session.send.force", SendMessage(session: "opencode:ses_d5540c21a7f3QmT8Ks19LpXeRb",
                                                  message: message("b41c7d02-9e3a-4f6b-8c5d-2a1b0c9d8e7f", "Go on with the uploader."), force: true)),
            Row("session.send.removed", SendMessage(session: codex, message: message("7d3b1f08-6a2c-4e5d-9f1a-0b2c3d4e5f6a", "And bump the version."))),
            Row("session.setOption", ChangeSession(session: codex, change: .option(id: "mode", value: .text("read-only")))),
            Row("session.stop", StopTurn(session: codex)),
            Row("sessions.list", LoadSessions(limit: 2)),
            Row("voice.transcribe", Transcribe(audio: "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c")),
            Row("workspaces.list", ListProjects()),
        ]
    }

    /// Params as text with sorted keys. `null` and a missing field mean the same in the contract.
    private func text(_ params: [String: Any], without: Set<String> = []) throws -> String {
        let kept = params.filter { !without.contains($0.key) && !($0.value is NSNull) }
        return String(decoding: try JSONSerialization.data(withJSONObject: kept, options: [.sortedKeys, .withoutEscapingSlashes]), as: UTF8.self)
    }

    private func params(_ call: some BridgeCall) throws -> String {
        guard case .frame(_, let params) = try WireCodec.outgoing(call, context: context) else { return "" }
        return String(decoding: params, as: UTF8.self)
    }

    @Test func everyRequestEqualsItsFrame() throws {
        for row in rows {
            let frame = try Fixtures.object(row.name + ".request")
            guard case .frame(let method, let data) = try row.outgoing(context) else { Issue.record("\(row.name) is no frame"); continue }
            let sent = try Fixtures.json(String(decoding: data, as: UTF8.self)), wanted = try #require(frame.object("params"))
            #expect(method == frame.text("method"), "\(row.name)")
            #expect(try text(sent, without: row.differs) == text(wanted, without: row.differs), "\(row.name)")
        }
        let others: Set = ["hello", "hello.resume", "hello.starting", "agents.set", "git.history", "terminal.exec"]
        let files = Fixtures.names.filter { $0.hasSuffix(".request") }.map { String($0.dropLast(8)) }
        #expect(!files.isEmpty && Set(files) == others.union(rows.map(\.name)))
    }

    @Test func helloParamsEqualTheFrames() throws {
        let client = WireClient(version: "6.0.0", deviceID: "d_3f9a52c17e04")
        /// `accepts` is only in the example of a client that says it.
        func check(_ name: String, _ resume: Cursor?, without: Set<String> = [], more: Set<String> = ["accepts"]) throws {
            let sent = try Fixtures.json(String(decoding: WireCodec.helloParams(client: client, resume: resume), as: UTF8.self))
            #expect(try text(sent, without: more) == text(try Fixtures.params(name), without: without), "\(name)")
        }
        try check("hello.request", nil)
        try check("hello.starting.request", nil, without: ["resume"])
        try check("hello.resume.request", Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "1841"]), more: [])
    }

    @Test func aCursorOfAnotherBridgeProcessIsNotSent() throws {
        let old = Cursor([CursorField.instance: "in_before", CursorField.rev: "2207"])
        #expect(try params(OpenSession(session: "s", have: old)) == #"{"limit":60,"sessionId":"s"}"#)
    }

    @Test func aMessageCarriesItsFiles() throws {
        let files = [Attachment(id: "1", kind: .image, name: "a.png", upload: "u_1"), Attachment(id: "2", kind: .mention, name: "src", path: "src/")]
        #expect(try params(SendMessage(session: "s", message: OutgoingMessage(clientMessageID: "m", text: "Look", attachments: files), intent: .steer))
            == #"{"content":[{"type":"upload","uploadId":"u_1"},{"name":"src","path":"src/","type":"file"},{"text":"Look","type":"text"}],"delivery":"steer","messageId":"m","sessionId":"s"}"#)
        // A photo without words has no empty text block; one that was never uploaded stops the message.
        #expect(try params(SendMessage(session: "s", message: OutgoingMessage(clientMessageID: "m", text: "", attachments: [files[0]])))
            == #"{"content":[{"type":"upload","uploadId":"u_1"}],"delivery":"auto","messageId":"m","sessionId":"s"}"#)
        let lost = OutgoingMessage(clientMessageID: "m", text: "Look", attachments: [Attachment(id: "3", kind: .image, name: "b.png")])
        #expect(throws: BridgeError(.uploadNotFound)) { try params(SendMessage(session: "s", message: lost)) }
    }

    @Test func answersKeepTheirTypes() throws {
        let answers: [String: AnswerValue] = ["a": .list(["S", "L"]), "b": .flag(true), "c": .number(2.5), "d": .number(3)]
        #expect(try params(AnswerRequest(request: "r", choice: .answers(answers))) == #"{"answers":{"a":["S","L"],"b":true,"c":2.5,"d":3},"requestId":"r"}"#)
        #expect(throws: BridgeError(.invalidAnswer)) { try params(AnswerRequest(request: "r", choice: .answers(["a": .number(.nan)]))) }
        #expect(try params(AnswerRequest(request: "r", choice: .decline)) == #"{"action":"decline","requestId":"r"}"#)
    }

    @Test func pushChoicesReachTheBridge() throws {
        #expect(try params(RegisterPush(deviceID: "d", token: "t", requests: true, results: false, showsText: false))
            == #"{"detail":"minimal","deviceId":"d","events":{"approval":true,"failed":false,"finished":false,"question":true},"name":"iPhone","provider":"expo","token":"t"}"#)
    }

    @Test func uploadsAndFilesAreHTTPRequests() throws {
        func request(_ call: some BridgeCall) throws -> WireRequest? {
            guard case .http(let request) = try WireCodec.outgoing(call, context: context) else { return nil }
            return request
        }
        let wanted = try #require(try Fixtures.object("http.upload").object("request"))
        var headers = try #require(wanted["headers"] as? [String: String])
        headers["Content-Length"] = nil // the system writes it from the body
        headers["Authorization"] = "Bearer tok"
        let bytes = Data([1, 2, 3])
        let upload = try #require(try request(UploadFile(id: "8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c", name: "screenshot.png", mimeType: "image/png", data: bytes)))
        #expect(upload == WireRequest(method: "POST", url: URL(string: "http://100.101.102.103:8787/v2/uploads")!, headers: headers, body: bytes))
        #expect(try request(UploadFile(id: "u", name: "Übersicht 1.png", mimeType: "", data: bytes))?.headers["X-File-Name"] == "%C3%9Cbersicht%201.png")

        let example = try #require(try Fixtures.object("http.file").object("request")?.text("path"))
        let file = try #require(try request(FetchFile(path: "/home/dev/app/docs/chart.png")))
        #expect(file.method == "GET" && file.headers == ["Authorization": "Bearer tok"] && file.body == nil && file.url.path == "/v2/files")
        #expect(file.url.query?.removingPercentEncoding == example.split(separator: "?").last.flatMap { String($0).removingPercentEncoding })
        let preview = try #require(try Fixtures.object("http.file.preview").object("request")?.text("path"))
        let small = try #require(try request(FetchFile(path: "/home/dev/app/docs/chart.png", maxPixel: 1200, tag: "\"a\"")))
        #expect(small.headers["If-None-Match"] == "\"a\"")
        func query(_ address: String) -> Set<String> { Set((URLComponents(string: address)?.queryItems ?? []).map(\.description)) }
        #expect(query(small.url.absoluteString) == query(preview) && query(preview).count == 2)
        // Letters that mean something in a query belong to the path.
        #expect(try request(FetchFile(path: "/a&b=c d#1.png"))?.url.absoluteString.hasSuffix("/v2/files?path=/a%26b%3Dc%20d%231.png") == true)
    }
}
