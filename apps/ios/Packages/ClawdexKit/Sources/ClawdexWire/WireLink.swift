import ClawdexDomain
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Timing the link applies. Sizes come from the bridge's hello (`BridgeLimits`).
public enum WireLimits {
    /// The protocol numbers this app speaks.
    public static let protocolRange = 1...1
    public static let pingEverySeconds = 20.0
    public static let pongWithinSeconds = 10.0
    public static let handshakeSeconds = 10.0
    /// A call without an answer after this long throws `.timeout`. Git network calls get 130 s.
    public static let callSeconds = 30.0
    public static let slowCallSeconds = 130.0
}

/// Who this app is, as the handshake says it.
public struct WireClient: Sendable, Equatable {
    public var name: String
    public var version: String
    /// Stable per installation. Ties sockets to the device's push registration.
    public var deviceID: String
    public init(name: String = "clawdex-ios", version: String, deviceID: String) {
        self.name = name
        self.version = version
        self.deviceID = deviceID
    }
}

/// Which wire methods each call uses. The only table of wire names outside the codec; the codec's tests check every
/// name here against a fixture file of the contract.
public enum WireMethods {
    public static let table: [String: [String]] = [
        "OpenSession": ["session.open"], "LeaveSession": ["session.leave"], "LoadEarlier": ["session.history"],
        "LoadSessions": ["sessions.list"], "CreateSession": ["session.create"], "ForkSession": ["session.fork"],
        "SendMessage": ["session.send"], "StopTurn": ["session.stop"], "AnswerRequest": ["request.resolve"],
        "EditQueue": ["queue.update"], "ChangeSession": ["session.rename", "session.archive", "session.setOption"],
        "DeleteSession": ["session.delete"], "ReleaseSession": ["session.release"], "MarkSeen": ["session.seen"],
        "LoadControls": ["agents.options"], "LoadBody": ["item.read"], "SetPresence": ["client.setState"],
        "ChangeAgent": ["agents.list", "agents.signIn", "agents.signOut", "agents.restart"],
        "LoadBridgeStatus": ["bridge.status"], "ChangeBridge": ["bridge.update", "bridge.restart"],
        "ListProjects": ["workspaces.list"], "ListFolder": ["fs.list"], "SearchFiles": ["fs.search"],
        "LoadChanges": ["git.status"], "LoadFileDiff": ["git.diff"],
        "RunGit": ["git.stage", "git.unstage", "git.stageAll", "git.unstageAll", "git.commit", "git.push", "git.pull", "git.fetch", "git.switch", "git.restore"],
        "CloneRepository": ["git.clone"],
        "ListBranches": ["git.branches"], "UploadFile": ["POST /v2/uploads"], "FetchFile": ["GET /v2/files"],
        "RegisterPush": ["push.register", "push.unregister"], "Transcribe": ["voice.transcribe"],
        "FindPreviews": ["preview.discover"], "OpenPreview": ["preview.create"], "ClosePreview": ["preview.close"],
    ]
}

/// Classifies a refused socket or hello (contract 3.3).
public enum Handshake {
    /// What a refused socket means. Rule (contract, section 3.3): 401 -> `.unauthorized`; 403 -> `.bridgeHasNoToken`;
    /// 404 and the health address answers JSON with `"status":"ok"` -> `.bridgeTooOld`; nothing answered -> `.unreachable`;
    /// the attempt timed out -> `.timedOut`; anything else -> `.notABridge`.
    public static func failure(socket: BridgeError.Code, health: Data?) -> LinkFailure {
        switch socket {
        case .unauthorized: return .unauthorized
        case .bridgeHasNoToken: return .bridgeHasNoToken
        case .offline: return .unreachable
        case .timeout: return .timedOut
        case .notFound:
            guard let health, let root = try? JSONSerialization.jsonObject(with: health) as? [String: Any], root["status"] as? String == "ok" else {
                return .notABridge
            }
            return .bridgeTooOld
        default: return .notABridge
        }
    }
}

/// Makes real links: one socket, the handshake, then calls and events translated by the codec of the contract
/// (design/final/bridge-protocol.md). This module is the only code in the app that knows a wire name.
public struct WireLinkFactory: BridgeLinkFactory {
    private let sockets: any BridgeSocketFactory
    private let http: any WireHTTP
    private let client: WireClient

    public init(sockets: any BridgeSocketFactory, http: any WireHTTP, client: WireClient) {
        self.sockets = sockets
        self.http = http
        self.client = client
    }

    /// Opens the socket with the token, says hello with the cursor, and returns the link and the hello.
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        // Seam body. The wire piece writes the codec against the contract and its fixtures.
        throw BridgeError(.unsupported, message: "The wire codec is not built yet.")
    }
}

/// Opens real sockets with URLSession. Works on Linux too, which is how the end-to-end tests run without a Mac.
public struct URLSessionSocketFactory: BridgeSocketFactory {
    public init() {}

    /// Opens a WebSocket with the bearer token in its header.
    public func connect(to url: URL, token: String) async throws -> any BridgeSocket {
        // Seam body, written by the wire piece.
        throw BridgeError(.unsupported, message: "The socket is not built yet.")
    }
}

/// HTTP through URLSession, for uploads, files and the health check.
public struct URLSessionHTTP: WireHTTP {
    public init() {}

    /// Sends one HTTP request with the bearer token.
    public func send(_ request: WireRequest) async throws -> WireResponse {
        var native = URLRequest(url: request.url)
        native.httpMethod = request.method
        native.httpBody = request.body
        for (name, value) in request.headers { native.setValue(value, forHTTPHeaderField: name) }
        do {
            let (data, response) = try await URLSession.shared.data(for: native)
            guard let http = response as? HTTPURLResponse else { throw BridgeError(.notABridge) }
            var headers: [String: String] = [:]
            for (name, value) in http.allHeaderFields { headers["\(name)".lowercased()] = "\(value)" }
            return WireResponse(status: http.statusCode, headers: headers, body: data)
        } catch let error as BridgeError {
            throw error
        } catch let error as URLError {
            // -1022: App Transport Security refused a plain HTTP load.
            if error.errorCode == -1022 { throw BridgeError(.insecureAddress) }
            throw BridgeError(error.code == .timedOut ? .timeout : .offline, retryable: true)
        } catch {
            throw BridgeError(.offline, retryable: true)
        }
    }
}
