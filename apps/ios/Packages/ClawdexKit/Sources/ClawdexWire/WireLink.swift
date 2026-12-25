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
    /// A call without an answer after this long throws `.timeout`.
    public static let callSeconds = 30.0
    /// The limit for calls that can take long on the computer.
    /// The contract: up to 90 s to start an agent's program, then up to 90 s for its answer.
    public static let slowCallSeconds = 190.0
    /// Git gives an ordinary command 30 s; the phone waits longer, so Git's own words arrive.
    public static let gitCallSeconds = 40.0

    /// The time limit of a call. Slow: Git over the network, a clone, a commit (its hooks may run tests), and every call
    /// that may have to start an agent and wait for its answer (a new session, a copy, the controls of a new session, a
    /// setting, a new name, a deletion, a sign-in, a sign-out, a restart).
    /// Nil: no limit in all. An upload or a file takes as long as its bytes move; the HTTP layer ends one that stands still.
    public static func seconds(for call: any BridgeCall) -> Double? {
        switch call {
        case is UploadFile, is FetchFile:
            return nil
        case is CreateSession, is ForkSession, is LoadControls, is CloneRepository, is DeleteSession:
            return slowCallSeconds
        case let change as ChangeSession:
            if case .archive = change.change { return callSeconds }
            return slowCallSeconds
        case is LoadChanges, is LoadFileDiff, is ListBranches:
            return gitCallSeconds
        case let git as RunGit:
            switch git.action {
            case .commit, .push, .pull, .fetch: return slowCallSeconds
            default: return gitCallSeconds
            }
        case let agent as ChangeAgent:
            switch agent.action {
            case .signIn, .signOut, .restart: return slowCallSeconds
            default: return callSeconds
            }
        default:
            return callSeconds
        }
    }
}

/// The clock the link's timers run on: the pings, the time limit of a call and of the handshake, the old bridge's
/// update. Tests pass a scripted one, so no test waits.
public struct WireClock: Sendable {
    public var now: @Sendable () -> Date
    public var sleep: @Sendable (_ seconds: Double) async -> Void
    public init(now: @escaping @Sendable () -> Date = { Date() },
                sleep: @escaping @Sendable (Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) }) {
        self.now = now
        self.sleep = sleep
    }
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
        "LoadControls": ["agents.options"], "TrustFolder": ["agents.trustFolder"], "LoadBody": ["item.read"],
        "SetPresence": ["client.setState"],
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
    /// What a refused socket means. `health` is the body of the health address, read after the refusal (nil: it did
    /// not answer). Rule (contract, section 3.3), first match wins: 401 -> `.unauthorized`; 403 -> `.bridgeHasNoToken`;
    /// nothing answered -> `.unreachable`; the attempt timed out -> `.timedOut`; then by the health answer: no JSON
    /// with `"status":"ok"` -> `.notABridge`; JSON without `protocols` -> `.bridgeTooOld`; JSON with `protocols` (a
    /// bridge is there, the refusal was something in between) -> `.closedByBridge`, which the connection retries.
    public static func failure(socket: BridgeError.Code, health: Data?) -> LinkFailure {
        switch socket {
        case .unauthorized: return .unauthorized
        case .bridgeHasNoToken: return .bridgeHasNoToken
        case .offline: return .unreachable
        case .timeout: return .timedOut
        default:
            guard let health, let root = try? JSONSerialization.jsonObject(with: health) as? [String: Any], root["status"] as? String == "ok" else {
                return .notABridge
            }
            return root["protocols"] == nil ? .bridgeTooOld : .closedByBridge
        }
    }
}

/// Makes real links: one socket, the handshake, then calls and events translated by the codec of the contract
/// (docs/bridge-protocol.md). This module is the only code in the app that knows a wire name.
public struct WireLinkFactory: BridgeLinkFactory {
    private let sockets: any BridgeSocketFactory
    private let http: any WireHTTP
    private let client: WireClient
    private let clock: WireClock

    public init(sockets: any BridgeSocketFactory, http: any WireHTTP, client: WireClient, clock: WireClock = WireClock()) {
        self.sockets = sockets
        self.http = http
        self.client = client
        self.clock = clock
    }

    /// Opens the socket with the token, says hello with the cursor, and returns the link and the hello.
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        // Seam body. The wire link piece writes it: the socket, the hello, calls and events through `WireCodec`.
        throw BridgeError(.unsupported, message: "The wire codec is not built yet.")
    }
}
