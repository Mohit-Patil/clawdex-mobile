import ClawdexDomain
import Foundation
import Synchronization

/// Everything the engine needs from outside. The app fills it with real services, the demo and the tests with fakes.
/// Engine code never calls `Date()`, `UUID()` or `Task.sleep` directly: it goes through `now`, `newID` and `sleep`.
public struct AppEnvironment: Sendable {
    public var links: any BridgeLinkFactory
    public var secrets: any SecretStore
    public var files: any FileStore
    public var legacy: (any LegacyDataSource)?
    public var push: (any PushService)?
    public var relay: (any PushRelay)?
    public var reachability: (any Reachability)?
    public var recorder: (any VoiceRecorder)?
    public var tips: (any TipStore)?
    public var deviceAuth: (any DeviceAuth)?
    public var updater: (any LegacyBridgeUpdater)?
    /// Reads a QR payload or a `clawdex://` link. The app passes the wire module's `PairingPayload.parse`.
    public var parsePairing: @Sendable (String) -> PairingOffer?
    public var now: @Sendable () -> Date
    /// For clock times and weekdays in copy. The demo pins it to UTC so screenshots do not depend on the machine.
    public var calendar: Calendar
    public var sleep: @Sendable (_ seconds: Double) async -> Void
    public var newID: @Sendable () -> String
    public var appVersion: String
    /// "iPhone" or "iPad": the name a bridge lists this device under.
    public var deviceName = "iPhone"
    /// True only in a debug build: the push relay is then told to use Apple's sandbox.
    public var pushSandbox = false

    public init(links: any BridgeLinkFactory, secrets: any SecretStore = MemorySecretStore(), files: any FileStore = MemoryFileStore(),
                legacy: (any LegacyDataSource)? = nil, push: (any PushService)? = nil, relay: (any PushRelay)? = nil,
                reachability: (any Reachability)? = nil, recorder: (any VoiceRecorder)? = nil, tips: (any TipStore)? = nil,
                deviceAuth: (any DeviceAuth)? = nil, updater: (any LegacyBridgeUpdater)? = nil,
                parsePairing: @escaping @Sendable (String) -> PairingOffer? = { _ in nil }, calendar: Calendar = .current,
                now: @escaping @Sendable () -> Date = { Date() },
                sleep: @escaping @Sendable (Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) },
                newID: @escaping @Sendable () -> String = { UUID().uuidString.lowercased() }, appVersion: String = "6.0.0") {
        self.links = links
        self.secrets = secrets
        self.files = files
        self.legacy = legacy
        self.push = push
        self.relay = relay
        self.reachability = reachability
        self.recorder = recorder
        self.tips = tips
        self.deviceAuth = deviceAuth
        self.updater = updater
        self.parsePairing = parsePairing
        self.calendar = calendar
        self.now = now
        self.sleep = sleep
        self.newID = newID
        self.appVersion = appVersion
    }
}

/// Secrets in memory, for tests, the demo and the Linux type check.
public final class MemorySecretStore: SecretStore {
    private let values = Mutex<[SecretKey: String]>([:])
    public init() {}
    public func read(_ key: SecretKey) throws -> String? { values.withLock { $0[key] } }
    public func write(_ value: String?, for key: SecretKey) throws { values.withLock { $0[key] = value } }
}

/// Files in memory, for tests, the demo and the Linux type check.
public final class MemoryFileStore: FileStore {
    private let values = Mutex<[StoredFile: Data]>([:])
    public init() {}
    public func read(_ file: StoredFile) async throws -> Data? { values.withLock { $0[file] } }
    public func write(_ data: Data, to file: StoredFile) async throws { values.withLock { $0[file] = data } }
    public func remove(_ file: StoredFile) async throws { values.withLock { $0[file] = nil } }
    public func list(_ area: StoredFile.Area, prefix: String) async throws -> [(path: String, bytes: Int, modified: Date)] {
        values.withLock { all in
            all.filter { $0.key.area == area && $0.key.path.hasPrefix(prefix) }.map { ($0.key.path, $0.value.count, Date(timeIntervalSince1970: 0)) }
        }
    }
}

/// A link factory that reaches nothing. The default for previews and for tests that never connect.
public struct NoLinks: BridgeLinkFactory {
    public init() {}
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        throw BridgeError(.offline, message: "No link in this environment.")
    }
}
