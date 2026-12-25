import ClawdexDomain
import ClawdexWire
import Foundation
import Testing

struct PairingPayloadTests {
    @Test func qrPayloadForms() {
        let offer = PairingPayload.parse(#"{"type":"clawdex-bridge-pair","bridgeUrl":"http://100.101.102.103:8787","bridgeToken":"abc4f2a"}"#)
        #expect(offer?.url.absoluteString == "http://100.101.102.103:8787")
        #expect(offer?.token == "abc4f2a")
        #expect(offer?.source == .qr)
        #expect(PairingPayload.parse(#"{"type":"clawdex/bridge-pair","url":"mac.local:8787","token":"t","name":"studio-mac"}"#)?.name == "studio-mac")
        #expect(PairingPayload.parse(#"{"type":"clawdex-bridge-token","bridgeToken":"t"}"#) == nil)
        #expect(PairingPayload.parse(#"{"type":"other","bridgeUrl":"http://h","bridgeToken":"t"}"#) == nil)
        #expect(PairingPayload.parse("https://example.com/?bridgeUrl=http://h&bridgeToken=t") == nil)
    }

    @Test func linkForm() {
        let offer = PairingPayload.parse("clawdex://pair?bridgeUrl=http%3A%2F%2F192.168.1.40%3A8787&bridgeToken=key")
        #expect(offer?.url.absoluteString == "http://192.168.1.40:8787")
        #expect(offer?.source == .link)
        #expect(offer?.network == .local)
    }

    @Test func typedAddresses() {
        #expect(PairingPayload.address(" 100.101.102.103:8787 ")?.absoluteString == "http://100.101.102.103:8787")
        #expect(PairingPayload.address("https://mac.tail1.ts.net/rpc?x=1")?.absoluteString == "https://mac.tail1.ts.net")
        #expect(PairingPayload.address("ftp://h") == nil)
        #expect(PairingPayload.address("two words") == nil)
        #expect(PairingPayload.address("") == nil)
    }
}

struct WireRuleTests {
    @Test func socketAndHTTPAddresses() {
        #expect(WireURL.socket(for: URL(string: "http://h:8787")!)?.absoluteString == "ws://h:8787/v2/rpc")
        #expect(WireURL.socket(for: URL(string: "https://h/x?token=1")!, path: "v2/rpc")?.absoluteString == "wss://h/v2/rpc")
        #expect(WireURL.socket(for: URL(string: "file:///x")!) == nil)
        #expect(WireURL.http(for: URL(string: "ws://h:8787/old")!, path: WireURL.healthPath)?.absoluteString == "http://h:8787/health")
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
        #expect(Handshake.failure(socket: .offline, health: nil) == .unreachable)
        #expect(Handshake.failure(socket: .timeout, health: nil) == .timedOut)
    }

    @Test func everyCallHasItsWireMethods() {
        let names = Set(BridgeCalls.all.map { String(describing: $0) })
        #expect(names == Set(WireMethods.table.keys))
        #expect(WireMethods.table.values.allSatisfy { !$0.isEmpty })
        #expect(WireLimits.protocolRange.contains(1))
    }

    @Test func seamsThrowUnsupportedUntilBuilt() async {
        let factory = WireLinkFactory(sockets: URLSessionSocketFactory(), http: URLSessionHTTP(), client: WireClient(version: "6.0.0", deviceID: "test-device"))
        await #expect(throws: BridgeError.self) {
            _ = try await factory.open(Endpoint(id: "e1", url: URL(string: "http://127.0.0.1:1")!), token: "t", resume: nil)
        }
    }
}

/// The contract's fixture files, copied into `Tests/ClawdexWireTests/Fixtures` at step 0 of the work order.
enum Fixtures {
    static let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("Fixtures")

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
        #expect(FileManager.default.fileExists(atPath: Fixtures.folder.appendingPathComponent("README.md").path))
        // Until step 0 copies the contract's files the list is empty; afterwards every name is a method, an error or a scenario.
        #expect(Fixtures.names.allSatisfy { !$0.isEmpty })
    }
}
