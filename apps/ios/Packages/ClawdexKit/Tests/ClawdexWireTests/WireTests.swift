import ClawdexDomain
import ClawdexWire
import Foundation
import Testing

struct PairingPayloadTests {
    @Test func qrPayloadForms() {
        let offer = PairingPayload.parse(#"{"type":"clawdex-bridge-pair","bridgeUrl":"http://100.101.102.103:8787","bridgeToken":"abc4f2a"}"#)?.offer
        #expect(offer?.url.absoluteString == "http://100.101.102.103:8787")
        #expect(offer?.token == "abc4f2a")
        #expect(offer?.source == .qr)
        #expect(PairingPayload.parse(#"{"type":"clawdex/bridge-pair","url":"mac.local:8787","token":"t","name":"studio-mac"}"#)?.offer?.name == "studio-mac")
        // The code of a bridge that has no address a phone can use carries the key alone.
        #expect(PairingPayload.parse(#"{"type":"clawdex-bridge-token","bridgeToken":"t"}"#) == .keyOnly(token: "t"))
        #expect(PairingPayload.parse(#"{"type":"Clawdex/Bridge-Token","token":" t "}"#) == .keyOnly(token: "t"))
        #expect(PairingPayload.parse(#"{"type":"clawdex-bridge-token","bridgeToken":""}"#) == nil)
        // Older bridges left the type out. Trailing slashes go; a path stays as a prefix.
        #expect(PairingPayload.parse(#"{"bridgeUrl":"http://10.0.0.5:8787/","bridgeToken":"t"}"#)?.offer?.url.absoluteString == "http://10.0.0.5:8787")
        #expect(PairingPayload.parse(#"{"bridgeUrl":"https://h.example/clawdex/","bridgeToken":"t"}"#)?.offer?.url.absoluteString == "https://h.example/clawdex")
        #expect(PairingPayload.parse(#"{"bridgeToken":"t"}"#) == .keyOnly(token: "t"))
        #expect(PairingPayload.parse(#"{"bridgeUrl":"http://h"}"#) == nil) // no token: not a pairing code
        #expect(PairingPayload.parse(#"{"type":"other","bridgeUrl":"http://h","bridgeToken":"t"}"#) == nil)
        #expect(PairingPayload.parse("https://example.com/?bridgeUrl=http://h&bridgeToken=t") == nil)
    }

    @Test func linkForm() {
        let offer = PairingPayload.parse("clawdex://pair?bridgeUrl=http%3A%2F%2F192.168.1.40%3A8787&bridgeToken=key")?.offer
        #expect(offer?.url.absoluteString == "http://192.168.1.40:8787")
        #expect(offer?.source == .link)
        #expect(offer?.network == .local)
    }

    @Test func typedAddresses() {
        #expect(PairingPayload.address(" 100.101.102.103:8787 ")?.absoluteString == "http://100.101.102.103:8787")
        #expect(PairingPayload.address("https://mac.tail1.ts.net/?x=1")?.absoluteString == "https://mac.tail1.ts.net")
        #expect(PairingPayload.address("https://mac.tail1.ts.net/bridge//")?.absoluteString == "https://mac.tail1.ts.net/bridge")
        #expect(PairingPayload.address("http://user:secret@h") == nil)
        #expect(PairingPayload.address("ftp://h") == nil)
        #expect(PairingPayload.address("two words") == nil)
        #expect(PairingPayload.address("") == nil)
    }
}

struct WireRuleTests {
    @Test func socketAndHTTPAddresses() {
        #expect(WireURL.socket(for: URL(string: "http://h:8787")!)?.absoluteString == "ws://h:8787/v2/rpc")
        // A path of the paired address is a prefix of everything the app asks.
        #expect(WireURL.socket(for: URL(string: "https://h/x/?token=1")!, path: "v2/rpc")?.absoluteString == "wss://h/x/v2/rpc")
        #expect(WireURL.socket(for: URL(string: "file:///x")!) == nil)
        #expect(WireURL.http(for: URL(string: "ws://h:8787/proxy")!, path: WireURL.healthPath)?.absoluteString == "http://h:8787/proxy/health")
        #expect(WireURL.http(for: URL(string: "https://h")!, path: WireURL.filePath, query: ["path": "/a b/c.png"])?.absoluteString == "https://h/v2/files?path=/a%20b/c.png")
        // The bridge may know itself by a name the phone cannot resolve: the preview keeps its port and takes the phone's host.
        #expect(WireURL.preview(base: "http://127.0.0.1:8790", bootstrapPath: "/__clawdex/boot?k=1", connectedTo: URL(string: "http://100.101.102.103:8787")!)?.absoluteString
            == "http://100.101.102.103:8790/__clawdex/boot?k=1")
    }

    @Test func pushPayloadShapes() {
        let legacy = PushPayload.parse(["body": ["type": "approval_requested", "threadId": "t1", "approvalId": "a1"]])
        #expect(legacy == PushEvent(kind: .approval, session: "t1", request: "a1"))
        let data: [String: Any] = ["v": 2, "kind": "approval", "bridgeId": "b1", "sessionId": "codex:s1", "requestId": "r1", "allowOptionId": "allow_once",
                                   "rejectOptionId": "cancel", "type": "approval_requested", "threadId": "codex:s1", "approvalId": "r1"]
        let opened = PushPayload.parse(["body": data])
        #expect(opened == PushEvent(kind: .approval, bridgeID: "b1", session: "codex:s1", request: "r1", allowOptionID: "allow_once", rejectOptionID: "cancel"))
        #expect(PushPayload.parse(["body": data], actionID: PushPayload.allowAction)?.action == .allow)
        #expect(PushPayload.parse(["body": data], actionID: PushPayload.rejectAction)?.action == .reject)
        // An action without its option id only opens the session.
        #expect(PushPayload.parse(["body": ["kind": "question", "sessionId": "s1"]], actionID: PushPayload.allowAction)?.action == .open)
        // A plan is never approved from a notification: its push carries no option ids, and a tap opens the session.
        let plan = PushPayload.parse(["body": ["v": 2, "kind": "planReview", "bridgeId": "b1", "sessionId": "s1", "requestId": "r2"]], actionID: PushPayload.allowAction)
        #expect(plan == PushEvent(kind: .planReview, bridgeID: "b1", session: "s1", request: "r2"))
        #expect(PushPayload.parse(["body": ["v": 2, "kind": "somethingNew", "sessionId": "s1"]])?.kind == .other)
        #expect(PushPayload.parse(["aps": ["alert": "x"]]) == nil)
    }

    @Test func relayBody() {
        let body = ExpoPushRelay(appID: "app.id", projectID: "p1").body(deviceToken: Data([0x0A, 0xFF, 0x01]), deviceID: "ABC", sandbox: false)
        #expect(body["deviceToken"] as? String == "0aff01")
        #expect(body["deviceId"] as? String == "abc")
        #expect(body["development"] as? Bool == false)
        #expect(body["type"] as? String == "apns")
    }

    @Test func whatARefusedSocketMeans() {
        #expect(Handshake.failure(socket: .unauthorized, health: nil) == .unauthorized)
        #expect(Handshake.failure(socket: .bridgeHasNoToken, health: nil) == .bridgeHasNoToken)
        #expect(Handshake.failure(socket: .notFound, health: Data(#"{"status":"ok","version":"5.3.0"}"#.utf8)) == .bridgeTooOld)
        #expect(Handshake.failure(socket: .notFound, health: Data("<html>".utf8)) == .notABridge)
        #expect(Handshake.failure(socket: .notFound, health: nil) == .notABridge)
        // A bridge of this contract is there and something in between refused: the connection tries again.
        #expect(Handshake.failure(socket: .other, health: Data(#"{"status":"ok","protocols":{"v2":{"min":1,"max":1}}}"#.utf8)) == .closedByBridge)
        #expect(Handshake.failure(socket: .offline, health: nil) == .unreachable)
        #expect(Handshake.failure(socket: .timeout, health: nil) == .timedOut)
    }

    @Test func slowCallsGetTheLongLimit() {
        #expect(WireLimits.seconds(for: StopTurn(session: "s1")) == 30)
        #expect(WireLimits.seconds(for: RunGit(cwd: "/x", action: .stageAll)) == 40) // longer than Git's own 30 s, so its words arrive
        #expect(WireLimits.seconds(for: LoadChanges(cwd: "/x")) == 40)
        #expect(WireLimits.seconds(for: UploadFile(id: "u", name: "a", mimeType: "a/b", data: Data())) == nil) // as long as its bytes move
        #expect(WireLimits.seconds(for: FetchFile(path: "/x")) == nil)
        #expect(WireLimits.seconds(for: ChangeSession(session: "s1", change: .option(id: "mode", value: .text("auto")))) == 190)
        #expect(WireLimits.seconds(for: ChangeSession(session: "s1", change: .archive(true))) == 30)
        #expect(WireLimits.seconds(for: DeleteSession(session: "s1")) == 190)
        #expect(WireLimits.seconds(for: ChangeAgent(agent: "codex", action: .signOut)) == 190)
        #expect(WireLimits.seconds(for: RunGit(cwd: "/x", action: .commit(message: "m"))) == 190)
        #expect(WireLimits.seconds(for: RunGit(cwd: "/x", action: .push)) == 190)
        #expect(WireLimits.seconds(for: CloneRepository(url: "https://example.com/a.git", parent: nil, name: "a")) == 190)
        #expect(WireLimits.seconds(for: CreateSession(clientSessionID: "c1", agent: "codex", cwd: "/x")) == 190)
        #expect(WireLimits.seconds(for: ForkSession(session: "s1", clientSessionID: "c2")) == 190)
        #expect(WireLimits.seconds(for: LoadControls(agent: "codex", cwd: "/x")) == 190)
        #expect(WireLimits.seconds(for: ChangeAgent(agent: "codex", action: .signIn(methodID: "chatgpt"))) == 190)
        #expect(WireLimits.seconds(for: ChangeAgent(agent: "codex", action: .refresh)) == 30)
    }

    @Test func everyCallHasItsWireMethods() {
        let names = Set(BridgeCalls.all.map { String(describing: $0) })
        #expect(names == Set(WireMethods.table.keys))
        #expect(WireMethods.table.values.allSatisfy { !$0.isEmpty })
        #expect(WireLimits.protocolRange.contains(1))
    }
}

/// The contract's fixture files: `contracts/v2` at the repository root, the same files the bridge's tests load.
enum Fixtures {
    static let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appendingPathComponent("../../../../../../contracts/v2").standardizedFileURL

    /// The names of the fixture files that are present, without the extension.
    static var names: [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []).filter { $0.hasSuffix(".json") }.map { String($0.dropLast(5)) }.sorted()
    }

    /// The `frame` of a fixture (`hello.response`, `error.not_found`, ...) as JSON data. Scenario files have `frames` instead.
    static func frame(_ name: String) throws -> Data {
        let data = try Data(contentsOf: folder.appendingPathComponent(name + ".json"))
        let root = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        guard let frame = root?["frame"] else { throw BridgeError(.other, message: "The fixture \(name) has no frame.") }
        return try JSONSerialization.data(withJSONObject: frame)
    }
}

struct FixtureFolderTests {
    @Test func theFolderIsWhereTheTestsLook() {
        #expect(Fixtures.folder.path.hasSuffix("/contracts/v2"))
        // A checkout without the bridge's contract has no such folder and the list is empty; a codec test then fails
        // on the first frame it asks for.
        #expect(Fixtures.names.allSatisfy { !$0.isEmpty })
    }
}

/// What finished code reads from the contract's own frames.
struct ContractFrameTests {
    private func root(_ name: String) throws -> [String: Any] {
        let data = try Data(contentsOf: Fixtures.folder.appendingPathComponent(name + ".json"))
        return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func pushPayloads() throws {
        func event(_ name: String, _ action: String? = nil) throws -> PushEvent? {
            // The app gets the message's `data` under "body".
            let text = String(decoding: try JSONSerialization.data(withJSONObject: try root(name)), as: UTF8.self)
            let data = try #require(find("data", in: find("request", in: try JSONSerialization.jsonObject(with: Data(text.utf8))) as Any) as? [String: Any])
            return PushPayload.parse(["body": data], actionID: action)
        }
        let approval = try #require(try event("push.payload.approval", PushPayload.allowAction))
        #expect(approval.kind == .approval && approval.action == .allow && approval.request != nil && approval.bridgeID != nil)
        #expect(approval.allowOptionID != nil && approval.rejectOptionID != nil)
        let plan = try #require(try event("push.payload.planReview", PushPayload.allowAction))
        #expect(plan.kind == .planReview && plan.action == .open && plan.allowOptionID == nil && plan.request != nil)
        let finished = try #require(try event("push.payload.finished"))
        #expect(finished.kind == .finished && finished.session != nil && finished.request == nil)
    }

    @Test func pairingCodes() throws {
        func parse(_ name: String) throws -> PairingScan? { PairingPayload.parse(String(decoding: try Fixtures.frame(name), as: UTF8.self)) }
        #expect(try parse("pairing.qr.full")?.offer != nil)
        guard case .keyOnly(let token)? = try parse("pairing.qr.token") else { Issue.record("no key"); return }
        #expect(!token.isEmpty)
    }

    /// The bridge names an upload itself, so a message must carry the answer and never the id that was sent.
    @Test func anUploadsNameComesFromTheAnswer() throws {
        let frame = try root("http.upload")
        let sent = try #require(find("X-Upload-Id", in: frame) as? String), named = try #require(find("uploadId", in: frame) as? String)
        #expect(sent != named)
    }

    private func find(_ key: String, in value: Any) -> Any? {
        if let object = value as? [String: Any] {
            if let found = object[key] { return found }
            return object.values.lazy.compactMap { find(key, in: $0) }.first
        }
        return (value as? [Any])?.lazy.compactMap { find(key, in: $0) }.first
    }
}
