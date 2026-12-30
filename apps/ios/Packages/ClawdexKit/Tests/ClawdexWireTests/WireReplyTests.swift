import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

struct WireReplyTests {
    private let context = Fixtures.context
    private let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"
    private let message = OutgoingMessage(clientMessageID: "m", text: "Go on.")

    /// One answer frame, the call it answers and what must be in the reply.
    private struct Row {
        var name: String
        var check: (WireContext) throws -> Bool
        init<C: BridgeCall>(_ name: String, _ call: C, _ check: @escaping (C.Reply) -> Bool) {
            self.name = name
            self.check = { context in
                var revisions = WireRevisions()
                return check(try WireCodec.reply(to: call, result: try Fixtures.result(name + ".response"), context: context, revisions: &revisions))
            }
        }
    }

    private var rows: [Row] {
        let done = { (_: NoReply) in true }, cwd = "/home/dev/app", worked = { (result: GitResult) in result.ok }
        return [
            Row("agents.list", ChangeAgent(agent: "codex", action: .refresh)) { $0.signIn == nil },
            Row("agents.options", LoadControls(agent: "codex", cwd: cwd)) { $0.options.count == 5 && $0.commands.count == 3 && $0.startMode == "agent" },
            Row("agents.options.unknown", LoadControls(agent: "opencode", cwd: cwd)) { $0 == SessionControls() },
            Row("agents.restart", ChangeAgent(agent: "codex", action: .restart)) { $0.signIn == nil },
            Row("agents.signIn", ChangeAgent(agent: "codex", action: .signIn(methodID: "chat-gpt-device-code"))) {
                $0.signIn?.sessionID == nil && $0.signIn?.state == .open && $0.signIn?.body == .signIn(
                    url: URL(string: "https://auth.example.com/codex/device"), code: "ABCD-12345", message: "Sign in to ChatGPT and enter this code: ABCD-12345")
            },
            Row("agents.signOut", ChangeAgent(agent: "codex", action: .signOut)) { $0.signIn == nil },
            Row("agents.trustFolder", TrustFolder(agent: "codex", cwd: cwd), done),
            Row("bridge.restart", ChangeBridge(action: .restart), done),
            Row("bridge.status", LoadBridgeStatus()) { $0.latestVersion == "6.0.1" && $0.updateAvailable },
            Row("bridge.update", ChangeBridge(action: .update), done),
            Row("client.setState", SetPresence(active: true), done),
            Row("client.setState.calm", SetPresence(active: true, savesData: true), done),
            Row("fs.list", ListFolder(path: "/home/dev")) {
                $0 == FolderListing(path: "/home/dev", parent: "/home", entries: [FolderEntry(path: "/home/dev/app", name: "app", isRepository: true),
                                                                                  FolderEntry(path: "/home/dev/tools", name: "tools", isRepository: true)])
            },
            Row("fs.search", SearchFiles(cwd: cwd, query: "upl")) { $0 == ["src/upload.ts", "test/upload.spec.ts"] },
            // `origin/main` is not offered beside the local `main`.
            Row("git.branches", ListBranches(cwd: cwd)) { $0 == BranchList(current: "main", branches: ["main"]) },
            Row("git.clone", CloneRepository(url: "u", name: "tools2")) { $0 == CloneResult(ok: true, path: "/home/dev/tools2", output: "Cloning into 'tools2'...\n") },
            Row("git.commit", RunGit(cwd: cwd, action: .commit(message: "m"))) { $0.ok && $0.output.hasPrefix("[main 3b1d9c2]") },
            Row("git.diff", LoadFileDiff(cwd: cwd, path: "src/upload.ts")) { $0.text.utf8.count == 382 && !$0.tooLarge && $0.hasLineNumbers },
            Row("git.fetch", RunGit(cwd: cwd, action: .fetch), worked),
            Row("git.pull", RunGit(cwd: cwd, action: .pull)) { !$0.output.isEmpty },
            Row("git.push", RunGit(cwd: cwd, action: .push)) { !$0.ok && $0.output.hasPrefix("fatal: could not read Username") },
            Row("git.restore", RunGit(cwd: cwd, action: .discard(path: "src/upload.ts")), worked),
            Row("git.stage", RunGit(cwd: cwd, action: .stage(path: "src/upload.ts")), worked),
            Row("git.stageAll", RunGit(cwd: cwd, action: .stageAll), worked),
            Row("git.status", LoadChanges(cwd: cwd)) { $0.files.count == 2 && $0.total == 2 && $0.branch == "main" },
            Row("git.switch", RunGit(cwd: cwd, action: .switchBranch("fix/upload-timer"))) { $0 == GitResult(ok: true, output: "Switched to branch 'fix/upload-timer'\n") },
            Row("git.unstage", RunGit(cwd: cwd, action: .unstage(path: "src/upload.ts")), worked),
            Row("git.unstageAll", RunGit(cwd: cwd, action: .unstageAll), worked),
            Row("item.read", LoadBody(session: codex, item: "i", part: .output)) { $0 == BodyChunk(text: "> vitest run upload\n ✓ upload.spec.ts (3)\n", totalBytes: 44) },
            Row("item.read.diff", LoadBody(session: codex, item: "i", part: .diff(path: "src/upload.ts"))) { $0.totalBytes == 276 && !$0.hasLineNumbers && !$0.tooLarge },
            Row("item.read.dropped", LoadBody(session: codex, item: "i", part: .output)) { $0.droppedBytes == 3_145_728 && $0.nextOffset == 3_145_791 },
            Row("item.read.text", LoadBody(session: codex, item: "i", part: .text)) { $0.nextOffset == 65775 && $0.totalBytes == 150_000 },
            Row("preview.close", ClosePreview(id: "p"), done),
            Row("preview.create", OpenPreview(targetURL: "http://127.0.0.1:5173")) {
                $0.id == "pv_01KDA83C7R" && $0.url.absoluteString == "http://192.0.2.10:8788/__clawdex/bootstrap?sid=pv_01KDA83C7R&st=3kq9w2x8v5n1m7b4c6z0"
            },
            Row("preview.discover", FindPreviews()) { $0 == [PreviewSuggestion(targetURL: "http://127.0.0.1:5173", name: "Vite dev server")] },
            Row("push.register", RegisterPush(deviceID: "d", token: "t"), done),
            Row("push.unregister", RegisterPush(deviceID: "d", token: nil), done),
            Row("queue.update", EditQueue(session: codex, edit: .remove("q"))) { $0.removed },
            Row("queue.update.clear", EditQueue(session: codex, edit: .clear)) { !$0.removed },
            Row("queue.update.steer", EditQueue(session: codex, edit: .steer("q"))) { !$0.removed },
            Row("request.resolve", AnswerRequest(request: "r", choice: .option(id: "allow_once"))) { $0.applied && $0.request.resolution?.optionID == "allow_once" },
            Row("request.resolve.answers", AnswerRequest(request: "r", choice: .answers([:]))) { $0.applied && $0.request.state == .answered && $0.request.isQuestion },
            Row("request.resolve.cancel", AnswerRequest(request: "r", choice: .cancel)) { $0.applied && $0.request.state == .withdrawn && $0.request.resolution?.declined == true },
            Row("request.resolve.other", AnswerRequest(request: "r", choice: .answers([:]))) { $0.applied && $0.request.state == .answered },
            Row("request.resolve.plan", AnswerRequest(request: "r", choice: .option(id: "implement_plan"))) { $0.applied && $0.request.options.count == 2 },
            Row("request.resolve.repeat", AnswerRequest(request: "r", choice: .option(id: "cancel"))) { !$0.applied && $0.request.resolution?.optionID == "allow_once" },
            Row("session.archive", ChangeSession(session: codex, change: .archive(true)), done),
            Row("session.create", CreateSession(clientSessionID: "c", agent: "codex", cwd: cwd, first: message)) {
                $0.opening.replaces && $0.opening.items.count == 1 && $0.opening.turns.count == 1 && $0.receipt?.outcome == .started && !$0.duplicate
            },
            Row("session.delete", DeleteSession(session: codex), done),
            Row("session.fork", ForkSession(session: codex, clientSessionID: "c")) { $0.summary.title == "Fix flaky upload test (fork)" && !$0.duplicate },
            Row("session.history", LoadEarlier(session: codex, page: "c_3")) { $0.turns.count == 1 && $0.items.first?.seq == 1 && $0.turns[0].startedAt == nil },
            Row("session.leave", LeaveSession(session: codex), done),
            Row("session.open", OpenSession(session: codex)) { $0.replaces && $0.items.count == 5 && $0.earlier == "c_3" && $0.requests.isEmpty },
            Row("session.open.delta", OpenSession(session: codex)) { !$0.replaces && $0.items.count == 3 && $0.earlier == nil },
            Row("session.open.short", OpenSession(session: codex)) { !$0.replaces && $0.earlier == "c_3" && $0.head.omits == [.options, .commands] },
            Row("session.open.unavailable", OpenSession(session: codex)) { $0.items.isEmpty && $0.head.history != .ready && $0.head.omits.isEmpty },
            Row("session.release", ReleaseSession(session: codex), done),
            Row("session.rename", ChangeSession(session: codex, change: .rename("t")), done),
            Row("session.seen", MarkSeen(session: codex), done),
            Row("session.send", SendMessage(session: codex, message: message)) { $0.outcome == .started },
            Row("session.send.force", SendMessage(session: codex, message: message, force: true)) { $0.outcome == .started },
            Row("session.send.removed", SendMessage(session: codex, message: message)) { $0.outcome == .removed },
            Row("session.setOption", ChangeSession(session: codex, change: .option(id: "mode", value: .text("read-only"))), done),
            Row("session.stop", StopTurn(session: codex)) { $0.isStopping },
            Row("sessions.list", LoadSessions()) { $0.sessions.count == 2 && $0.nextPage != nil },
            Row("voice.transcribe", Transcribe(audio: "u")) { $0 == "Run the upload tests again." },
            Row("workspaces.list", ListProjects()) {
                $0 == [Project(path: "/home/dev/app", sessionCount: 14, lastActivityAt: Fixtures.date(1_798_217_920_511)),
                       Project(path: "/home/dev/tools", sessionCount: 3, lastActivityAt: Fixtures.date(1_798_188_249_000))]
            },
        ]
    }

    @Test func everyAnswerDecodes() throws {
        for row in rows { #expect(try row.check(context), "\(row.name)") }
        let others: Set = ["hello", "hello.resume", "hello.starting", "agents.set", "git.history", "terminal.exec"]
        let files = Fixtures.names.filter { $0.hasSuffix(".response") }.map { String($0.dropLast(9)) }
        #expect(!files.isEmpty && Set(files) == others.union(rows.map(\.name)))
    }

    private func hello(_ name: String, resume: Cursor? = nil, receivedAt: Date = Date(timeIntervalSince1970: 0)) throws
        -> (hello: Hello, context: WireContext, revisions: WireRevisions) {
        try WireCodec.hello(try Fixtures.result(name), resume: resume, receivedAt: receivedAt, base: context.base, token: "tok")
    }

    @Test func helloWholeDeltaAndStarting() throws {
        let old = Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "1841"])
        let opencode: SessionID = "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ"
        let whole = try hello("hello.response")
        #expect(whole.hello.replacesIndex && whole.hello.isNewInstance && whole.hello.sessions.count == 3 && whole.hello.agents.count == 4)
        #expect(whole.hello.openRequests.map(\.title) == ["npm test"])
        #expect(whole.hello.bridge == BridgeInfo(bridgeID: "br_4f7c2a9e1b3d", instanceID: "in_01KDA7M2Q4", version: "6.0.0", name: "dev-laptop", root: "/home/dev",
                                                 features: Set(BridgeFeature.allCases), defaultAgent: "codex"))
        #expect(whole.hello.cursor == Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "1846"]))
        #expect(whole.revisions == WireRevisions(rows: [opencode: 1846, codex: 1844, "codex:0199a301-22aa-7c10-8e44-5b0c1d2e3f40": 1820]))
        #expect(whole.context.instanceID == "in_01KDA7M2Q4" && whole.context.token == "tok")

        let delta = try hello("hello.resume.response", resume: old)
        #expect(!delta.hello.replacesIndex && !delta.hello.isNewInstance && delta.hello.sessions.count == 2 && delta.hello.nextPage == nil)
        var json = try Fixtures.result("hello.resume.response"), index = try #require(json.object("sessions"))
        index["removed"] = ["codex:gone"]
        json["sessions"] = index
        let removed = try WireCodec.hello(json, resume: old, receivedAt: Date(), base: context.base, token: "tok").hello.removed
        #expect(removed == ["codex:gone"])

        let starting = try hello("hello.starting.response", resume: old)
        #expect(starting.hello.isNewInstance && starting.hello.replacesIndex && starting.hello.sessions.isEmpty && starting.hello.agents.allSatisfy(\.isListing))
        #expect(throws: BridgeError(.notABridge)) { try WireCodec.hello([:], resume: nil, receivedAt: Date(), base: context.base, token: "") }
    }

    @Test func theClockOffsetComesFromTheHello() throws {
        let phone = Fixtures.date(1_798_218_131_004 - 45_000)
        let made = try hello("hello.response", receivedAt: phone)
        #expect(abs(made.context.clockOffset + 45) < 0.001)
        // Something of the bridge's "now" is the phone's "now".
        let activity = try #require(made.hello.sessions.first { $0.id == codex }).lastActivityAt
        #expect(abs(phone.timeIntervalSince(activity) - (1_798_218_131.004 - 1_798_190_172.870)) < 0.001)
    }

    @Test func openAndCreateAreCuts() throws {
        var revisions = WireRevisions()
        let opened = try WireCodec.reply(to: OpenSession(session: codex), result: try Fixtures.result("session.open.response"), context: context, revisions: &revisions)
        #expect(opened.cursor == Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "2231"]) && revisions.sessions == [codex: 2231])
        let create = CreateSession(clientSessionID: "c", agent: "codex", cwd: "/home/dev/app")
        let created = try WireCodec.reply(to: create, result: try Fixtures.result("session.create.response"), context: context, revisions: &revisions)
        #expect(revisions.sessions[created.opening.summary.id] == 2)
        _ = try WireCodec.reply(to: LeaveSession(session: codex), result: [String: Any](), context: context, revisions: &revisions)
        #expect(revisions.sessions[codex] == nil && revisions.sessions.count == 1)
        let delta = try WireCodec.reply(to: OpenSession(session: codex), result: try Fixtures.result("session.open.delta.response"), context: context, revisions: &revisions)
        #expect(!delta.replaces && revisions.sessions[codex] == 2231)
        // An answer without the session is an error, never an empty session.
        #expect(throws: BridgeError.self) {
            try WireCodec.reply(to: OpenSession(session: codex), result: [String: Any](), context: context, revisions: &revisions)
        }
    }

    @Test func anOlderRowOfAListPageIsLeftOut() throws {
        var revisions = WireRevisions(rows: [codex: 1847])
        let page = try WireCodec.reply(to: LoadSessions(), result: try Fixtures.result("sessions.list.response"), context: context, revisions: &revisions)
        #expect(page.sessions.map(\.agentID) == ["opencode"])
        #expect(revisions.rows == [codex: 1847, "opencode:ses_d5537a794ffeOU1Fqw04EaWhGJ": 1846])
    }

    @Test func receiptsSayWhatBecameOfAMessage() throws {
        var revisions = WireRevisions()
        func receipt(_ result: [String: Any]) throws -> SendReceipt {
            try WireCodec.reply(to: SendMessage(session: codex, message: message), result: result, context: context, revisions: &revisions)
        }
        #expect(try receipt(try Fixtures.result("session.send.response"))
            == SendReceipt(outcome: .started, turn: "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0", item: "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:user"))
        #expect(try receipt(try Fixtures.result("session.send.force.response")).turn == "t_01KDA7R1K6N9S2U5W8Y3A6D9F2")
        #expect(try receipt(try Fixtures.result("session.send.removed.response")) == SendReceipt(outcome: .removed, turn: "t_01KDA7T4J7P0R3V6X9Z2C5E8G1", duplicate: true))
        let queued = try receipt(try Fixtures.json(#"{"disposition":"queued","turnId":"t","itemId":null,"queueItemId":"q","duplicate":true}"#))
        #expect(queued == SendReceipt(outcome: .queued, turn: "t", queueItem: "q", duplicate: true))
        // A word of a newer bridge does not lose the message: its row stays until it arrives.
        #expect(try receipt(try Fixtures.json(#"{"disposition":"parked","turnId":"t"}"#)).outcome == .queued)
    }

    @Test func httpAnswers() throws {
        var revisions = WireRevisions()
        let answer = try #require(try Fixtures.object("http.upload").object("response")?.object("body"))
        let body = try JSONSerialization.data(withJSONObject: answer)
        let upload = UploadFile(id: "8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c", name: "screenshot.png", mimeType: "image/png", data: Data())
        #expect(try WireCodec.reply(to: upload, result: body, context: context, revisions: &revisions)
            == UploadedFile(id: "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c", path: answer.text("path")))
        #expect(throws: BridgeError.self) { try WireCodec.reply(to: upload, result: Data("<html>".utf8), context: context, revisions: &revisions) }
        let bytes = Data([0, 1, 255])
        #expect(WireCodec.file(WireResponse(status: 200, headers: ["etag": "\"a\""], body: bytes)) == FetchedFile(data: bytes, tag: "\"a\""))
        #expect(WireCodec.file(WireResponse(status: 304, headers: ["etag": "\"a\""])) == FetchedFile(data: nil, tag: "\"a\""))
    }

    @Test func aPreviewAddressIsOneThePhoneReaches() throws {
        var revisions = WireRevisions(), json = try Fixtures.result("preview.create.response")
        func url(_ base: String) throws -> String {
            json["previewBaseUrl"] = base
            return try WireCodec.reply(to: OpenPreview(targetURL: "x"), result: json, context: context, revisions: &revisions).url.absoluteString
        }
        #expect(try url("http://127.0.0.1:8788").hasPrefix("http://100.101.102.103:8788/__clawdex/"))
        // An address the operator set stays as it is.
        #expect(try url("https://preview.example.com").hasPrefix("https://preview.example.com/__clawdex/"))
    }
}
