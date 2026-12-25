import Foundation

/// The kind of network an address is on, told from its host name.
public enum NetworkKind: String, Sendable, Codable { case tailscale, local, other }

/// One address of a computer's bridge. The token for it lives in the Keychain under `SecretKey.token(computer, endpoint)`.
public struct Endpoint: Hashable, Sendable, Codable, Identifiable {
    public var id: String
    /// Base URL as paired: `http`, `https`, `ws` or `wss`, host, optional port. A path, if there is one, is a prefix
    /// of every address the app asks (`WireURL`).
    public var url: URL
    public var network: NetworkKind
    public var lastConnectedAt: Date?
    public init(id: String, url: URL, network: NetworkKind = .other, lastConnectedAt: Date? = nil) {
        self.id = id
        self.url = url
        self.network = network
        self.lastConnectedAt = lastConnectedAt
    }
}

/// A paired computer. Two profiles that reach the same `bridgeID` are one computer with two endpoints.
public struct Computer: Hashable, Sendable, Codable, Identifiable {
    public var id: ComputerID
    public var name: String
    /// Tried in order of `lastConnectedAt`, newest first.
    public var endpoints: [Endpoint]
    /// The bridge's stable id, known after the first hello.
    public var bridgeID: String?
    public var pairedAt: Date
    public var isSample: Bool
    public init(id: ComputerID, name: String, endpoints: [Endpoint], bridgeID: String? = nil, pairedAt: Date, isSample: Bool = false) {
        self.id = id
        self.name = name
        self.endpoints = endpoints
        self.bridgeID = bridgeID
        self.pairedAt = pairedAt
        self.isSample = isSample
    }
}

/// Why a link is not up. Each case has exactly one screen text and one next action (design doc, error catalogue).
public enum LinkFailure: String, Sendable, Codable, CaseIterable {
    case phoneOffline, unreachable, notABridge, unauthorized, bridgeHasNoToken, bridgeTooOld, appTooOld, timedOut, closedByBridge, protocolError
    /// True when retrying by itself cannot help: the person has to act.
    public var needsPerson: Bool {
        switch self {
        case .unauthorized, .bridgeHasNoToken, .bridgeTooOld, .appTooOld, .notABridge: true
        case .phoneOffline, .unreachable, .timedOut, .closedByBridge, .protocolError: false
        }
    }
}

/// What the UI shows for a computer's connection. Trouble is shown only after 800 ms; recovery at once.
public enum LinkState: Sendable, Equatable {
    case idle
    case connecting(attempt: Int)
    case online
    /// Retrying by itself. `retryAt` drives "Trying again in 8 s".
    case waiting(retryAt: Date, cause: LinkFailure)
    /// Not retrying: `cause.needsPerson` is true.
    case blocked(LinkFailure)

    public var isOnline: Bool { self == .online }
}

/// Bounds the bridge reports in its hello. Read from there, never hard-coded elsewhere.
public struct BridgeLimits: Sendable, Codable, Equatable {
    /// Largest frame the bridge accepts. Bounds the length of a message.
    public var requestBytes: Int
    public var uploadBytes: Int
    /// Largest file `FetchFile` can read.
    public var fileBytes: Int
    /// Largest page of items.
    public var pageItems: Int
    /// Seconds the bridge remembers the id of a message or of a new session. A send that is older is never repeated
    /// without asking the person: the bridge would run it a second time.
    public var messageIDLifetime: Double
    public init(requestBytes: Int = 1_048_576, uploadBytes: Int = 26_214_400, fileBytes: Int = 67_108_864, pageItems: Int = 100,
                messageIDLifetime: Double = 86_400) {
        self.requestBytes = requestBytes
        self.uploadBytes = uploadBytes
        self.fileBytes = fileBytes
        self.pageItems = pageItems
        self.messageIDLifetime = messageIDLifetime
    }
}

/// Optional groups of bridge abilities. A control for one of these is drawn only when the bridge names it.
public enum BridgeFeature: String, Sendable, Codable, CaseIterable {
    case git, terminal, voice, preview, push, update
}

/// What a bridge says about itself in its hello.
public struct BridgeInfo: Sendable, Codable, Equatable {
    /// Stable across restarts. Two endpoints with the same id are one computer. A change means: drop every cache of this computer.
    public var bridgeID: String
    /// New on every bridge start. A change voids every stored cursor; queued messages are gone.
    public var instanceID: String
    public var version: String
    /// The computer's name, for the pairing card.
    public var name: String
    /// The bridge's working folder, and whether sessions and file calls may leave it.
    public var root: String
    public var allowsOutsideRoot: Bool
    public var features: Set<BridgeFeature>
    public var limits: BridgeLimits
    /// The agent New session preselects.
    public var defaultAgent: AgentID?

    public init(bridgeID: String, instanceID: String, version: String, name: String = "", root: String = "/", allowsOutsideRoot: Bool = true,
                features: Set<BridgeFeature> = [], limits: BridgeLimits = BridgeLimits(), defaultAgent: AgentID? = nil) {
        self.bridgeID = bridgeID
        self.instanceID = instanceID
        self.version = version
        self.name = name
        self.root = root
        self.allowsOutsideRoot = allowsOutsideRoot
        self.features = features
        self.limits = limits
        self.defaultAgent = defaultAgent
    }
}

/// Version and update state of a bridge, for the computer's page.
public struct BridgeStatus: Sendable, Codable, Equatable {
    /// The state of the bridge's update job.
    public enum JobState: String, Sendable, Codable { case running, succeeded, failed }
    public var version: String
    public var latestVersion: String?
    public var updateAvailable: Bool
    /// False for installs the bridge cannot update or restart by itself: the page then shows the command to run.
    public var canUpdate: Bool
    public var canRestart: Bool
    /// The running or last update or restart, with the bridge's sentence about it.
    public var job: JobState?
    public var jobMessage: String?
    public var isShuttingDown: Bool

    public init(version: String, latestVersion: String? = nil, updateAvailable: Bool = false, canUpdate: Bool = false, canRestart: Bool = false,
                job: JobState? = nil, jobMessage: String? = nil, isShuttingDown: Bool = false) {
        self.version = version
        self.latestVersion = latestVersion
        self.updateAvailable = updateAvailable
        self.canUpdate = canUpdate
        self.canRestart = canRestart
        self.job = job
        self.jobMessage = jobMessage
        self.isShuttingDown = isShuttingDown
    }
}

/// A folder on the computer that has sessions.
public struct Project: Hashable, Sendable, Codable, Identifiable {
    public var id: String { path }
    public var path: String
    public var sessionCount: Int
    public var lastActivityAt: Date?
    public init(path: String, sessionCount: Int = 0, lastActivityAt: Date? = nil) {
        self.path = path
        self.sessionCount = sessionCount
        self.lastActivityAt = lastActivityAt
    }
    /// Last path component, the name rows show in mono.
    public var name: String { Project.name(ofPath: path) }
    /// Rule: last non-empty path component; `/` and `~` stay as they are.
    public static func name(ofPath path: String) -> String {
        let parts = path.split(separator: "/", omittingEmptySubsequences: true)
        return parts.last.map(String.init) ?? path
    }
}
