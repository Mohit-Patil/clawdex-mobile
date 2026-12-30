import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

struct WireObjectTests {
    private let context = Fixtures.context

    private func request(_ name: String) throws -> Request {
        let json = try #require(try Fixtures.params(name).object("request"))
        return try #require(WireCodec.request(json, context: context))
    }

    @Test func requestsOfEveryKind() throws {
        let command = try request("request.changed.notification")
        #expect(command.body == .approval(
            ApprovalDetail(toolKind: .execute, command: "touch approved.txt && echo approved", cwd: "/home/dev/app"),
            options: [RequestOption(id: "allow_once", name: "Yes, proceed", kind: .allowOnce),
                      RequestOption(id: "accept_execpolicy_amendment", name: "Yes, and don't ask again for commands that start with `touch approved.txt`", kind: .allowAlways),
                      RequestOption(id: "cancel", name: "No, and tell Codex what to do differently", kind: .rejectOnce, endsTurn: true)]))
        #expect(command.state == .open && command.resolution == nil && command.aboutItem == "exec-9a3f77d1" && command.createdAt == Fixtures.date(1_798_190_403_120))

        guard case .approval(let edit, _) = try request("request.changed.edit.notification").body else { Issue.record("no approval"); return }
        #expect(edit.toolKind == .edit && edit.paths == ["src/upload.ts", "src/retry.ts", "test/upload.test.ts"])

        let question = try request("request.changed.question.notification")
        guard case .question(let fields) = question.body else { Issue.record("no question"); return }
        #expect(question.declineEndsTurn == true && fields.map(\.id) == ["q0", "q0_custom", "q1", "q1_custom"])
        #expect(fields[0] == QuestionField(id: "q0", title: "Color", detail: "Which color?", kind: .choice,
                                           options: [QuestionOption(value: "Red", title: "Red", detail: "Warm"), QuestionOption(value: "Blue", title: "Blue", detail: "Cold")],
                                           isRequired: false, otherFieldID: "q0_custom"))
        #expect(fields[2].kind == .multi && fields[3].kind == .text)

        let expired = try request("request.changed.expired.notification")
        #expect(expired.state == .expired && expired.resolution == RequestResolution(by: .bridge) && expired.resolvedAt == Fixtures.date(1_798_190_415_003))
        let answered = try request("request.changed.legacy.notification")
        #expect(answered.state == .answered && answered.resolution == RequestResolution(by: .client, clientName: "Clawdex", optionID: "once"))
    }

    @Test func requestsThisVersionDoesNotKnow() throws {
        func read(_ text: String) throws -> Request { try #require(WireCodec.request(try Fixtures.json(text), context: context)) }
        let odd = try read(#"{"id":"r","agentId":"a","kind":"vote","state":"paused","title":"Vote","options":[{"optionId":"x","name":"X","kind":"maybe"}]}"#)
        #expect(odd.state != .open && odd.body == .unknown(options: [RequestOption(id: "x", name: "X", kind: .other)]))
        // A field that has to be answered and cannot be drawn: the whole request is answered on the computer.
        #expect(try read(#"{"id":"r","kind":"question","state":"open","fields":[{"id":"f","label":"F","type":"map","required":true}]}"#).body == .unknown(options: []))
        guard case .question(let fields) = try read(#"{"id":"r","kind":"question","state":"open","fields":[{"id":"f","label":"F","type":"map"},{"id":"n","label":"N","type":"number","default":2.5}]}"#).body else {
            Issue.record("no question")
            return
        }
        #expect(fields.map(\.kind) == [.text, .number] && fields[1].defaultValue == .number(2.5))
        #expect(try read(#"{"id":"r","kind":"signIn","state":"open","url":"file:///x"}"#).body == .signIn(url: nil, code: nil, message: nil))
    }

    @Test func agentsWithTheirState() throws {
        let agents = try Fixtures.result("agents.list.response").objects("agents").compactMap { WireCodec.agent($0, context: context) }
        #expect(agents.map(\.id) == ["codex", "opencode", "claude", "cursor"])
        let codex = agents[0], claude = agents[2]
        #expect(codex.auth == .signedIn && codex.account == "ChatGPT" && codex.canSteer && codex.canSignOut && codex.isListed && codex.problem == nil)
        #expect(codex.signInMethods == [SignInMethod(id: "chat-gpt-device-code", name: "Sign in with ChatGPT", kind: .deviceCode, fromPhone: true),
                                        SignInMethod(id: "api-key", name: "Use an API key", kind: .apiKey, fromPhone: false, command: "codex login --with-api-key")])
        #expect(claude.state == .adapterMissing && claude.isExperimental && !claude.canDelete && !claude.isListed)
        #expect(claude.problem == AgentProblem(code: .agentAdapterMissing, message: "The Claude adapter is not installed on this computer.",
                                               fix: .command(label: "Run on the computer", command: "clawdex agents install claude")))
        let hello = try Fixtures.result("hello.response").objects("agents").compactMap { WireCodec.agent($0, context: context) }
        #expect(hello[0].quota.first == AgentQuota(id: "primary", name: "5h limit", usedPercent: 42, resetsAt: Fixtures.date(1_798_225_200_000)))
        let starting = try Fixtures.result("hello.starting.response").objects("agents").compactMap { WireCodec.agent($0, context: context) }
        #expect(starting.count == 4 && starting.allSatisfy { $0.isListing && !$0.isListed })
        #expect(WireCodec.agent(try Fixtures.json(#"{"id":"new","state":"asleep"}"#), context: context)?.state == .unknown)
    }

    @Test func bridgeAndGitStatus() throws {
        #expect(WireCodec.bridgeStatus(try Fixtures.result("bridge.status.response"), context: context)
            == BridgeStatus(version: "6.0.0", latestVersion: "6.0.1", updateAvailable: true, canUpdate: true, canRestart: true))
        let status = try Fixtures.result("git.status.response")
        #expect(WireCodec.changeSet(status, context: context) == ChangeSet(
            cwd: "/home/dev/app", branch: "main",
            files: [ChangedFile(path: "src/upload.ts", additions: 6, deletions: 2), ChangedFile(path: "approved.txt", change: .add, isUntracked: true)],
            upstream: "origin/main", topLevel: "/home/dev/app"))
        var cut = status
        cut["truncated"] = true
        cut["counts"] = ["staged": 700, "unstaged": 500, "untracked": 40]
        #expect(WireCodec.changeSet(cut, context: context)?.total == 1240)
        let letters = [("R", " "), ("M", "D"), ("A", "M"), ("D", " "), ("U", "D")]
        cut["files"] = letters.map { ["path": "f", "indexStatus": $0.0, "worktreeStatus": $0.1] }
        #expect(WireCodec.changeSet(cut, context: context)?.files.map(\.change) == [.rename, .delete, .add, .delete, .modify])
    }

    @Test func everyErrorFrameHasItsCode() throws {
        let codes: [String: BridgeError.Code] = [
            "agent_adapter_missing": .agentAdapterMissing, "agent_crashed": .agentCrashed, "agent_disabled": .agentDisabled, "agent_error": .agentError,
            "agent_not_installed": .agentNotInstalled, "agent_signed_out": .agentSignedOut, "agent_unresponsive": .agentUnresponsive,
            "agent_unsupported_version": .agentUnsupportedVersion, "bridge_shutting_down": .shuttingDown, "command_not_allowed": .unsupported,
            "cursor_expired": .cursorExpired, "cwd_invalid": .cwdInvalid, "folder_untrusted": .folderUntrusted, "hello_required": .invalid,
            "internal": .internalError, "invalid_answer": .invalidAnswer, "invalid_params": .invalid, "invalid_request": .invalid,
            "method_not_found": .unsupported, "not_a_git_repo": .notAGitRepo, "not_found": .notFound, "not_supported": .unsupported,
            "option_rejected": .optionRejected, "option_unknown": .optionUnknown, "path_not_found": .pathNotFound, "path_outside_root": .pathOutsideRoot,
            "protocol_unsupported": .bridgeTooOld, "quota_exceeded": .quotaExceeded, "session_active_elsewhere": .sessionActiveElsewhere,
            "session_gone": .sessionGone, "session_open_elsewhere": .sessionOpenElsewhere, "terminal_disabled": .unsupported, "timeout": .timeout,
            "too_large": .tooLarge, "transcription_unavailable": .transcriptionUnavailable, "turn_running": .turnRunning, "upload_not_found": .uploadNotFound,
        ]
        let files = Fixtures.names.filter { $0.hasPrefix("error.") }
        #expect(Set(files) == Set(codes.keys.map { "error." + $0 }))
        var read: [String: BridgeError] = [:]
        for file in files {
            let word = String(file.dropFirst(6)), json = try #require(try Fixtures.object(file).object("error"))
            let error = WireCodec.error(json, context: context)
            #expect(error.code == codes[word], "\(word)")
            #expect(error.message == json.text("message") && !error.message.isEmpty && error.retryable == json.object("data")?.flag("retryable"), "\(word)")
            read[word] = error
        }
        #expect(read["quota_exceeded"]?.retryAt == Fixtures.date(1_798_225_200_000))
        let wait = try #require(read["session_open_elsewhere"]?.retryAt).timeIntervalSinceNow
        #expect(wait > 0 && wait <= 60)
        #expect(read["agent_not_installed"]?.fix == .command(label: "Install OpenCode", command: "curl -fsSL https://opencode.ai/install | bash"))
        #expect(read["agent_signed_out"]?.fix == .signIn(label: "Sign in") && read["agent_unresponsive"]?.fix == .restart(label: "Restart Codex"))
        #expect(read["folder_untrusted"]?.untrusted == UntrustedFolder(root: "/home/dev/app", files: [".codex/config.toml"]))

        func error(_ text: String) throws -> BridgeError { WireCodec.error(try Fixtures.json(text), context: context) }
        #expect(try error(#"{"code":-32000,"message":"New trouble.","data":{"code":"brand_new","retryable":true}}"#) == BridgeError(.other, message: "New trouble.", retryable: true))
        #expect(try error(#"{"code":-32000,"message":"m","data":{"code":"protocol_unsupported","side":"app_too_old"}}"#).code == .appTooOld)
        // HTTP answers carry the same object without `data`.
        for (file, code) in [("http.upload.too_large", BridgeError.Code.tooLarge), ("http.file.outside_root", .pathOutsideRoot)] {
            let json = try #require(try Fixtures.object(file).object("response")?.object("body")?.object("error"))
            #expect(WireCodec.error(json, context: context).code == code && !WireCodec.error(json, context: context).message.isEmpty)
        }
    }

    @Test func pairingAndPushFramesParse() throws {
        let key = "3f9c1e7a5b2d4c6e8f0a1b3c5d7e9f1a3f9c1e7a5b2d4c6e"
        func scan(_ name: String) throws -> PairingScan? { PairingPayload.parse(String(decoding: try Fixtures.frame(name), as: UTF8.self)) }
        let offer = try scan("pairing.qr.full")?.offer
        #expect(offer?.url.absoluteString == "http://100.101.102.103:8787" && offer?.token == key && offer?.source == .qr)
        #expect(try scan("pairing.qr.token") == .keyOnly(token: key))

        func push(_ name: String) throws -> PushEvent? {
            let data = try #require(try Fixtures.object(name).object("request")?.objects("body").first?.object("data"))
            return PushPayload.parse(["body": data])
        }
        let bridge = "br_4f7c2a9e1b3d", session: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"
        #expect(try push("push.payload.approval") == PushEvent(kind: .approval, bridgeID: bridge, session: session, request: "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6",
                                                               allowOptionID: "allow_once", rejectOptionID: "cancel"))
        #expect(try push("push.payload.finished") == PushEvent(kind: .finished, bridgeID: bridge, session: session))
        #expect(try push("push.payload.planReview") == PushEvent(kind: .planReview, bridgeID: bridge, session: session, request: "r_01KDA7RK3M6P9S2V5Y8B1D4G7J"))
    }
}
