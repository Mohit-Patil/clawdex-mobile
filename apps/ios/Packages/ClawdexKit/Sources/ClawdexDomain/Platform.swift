import Foundation

// Things only the app target can do (Keychain, notifications, camera, audio, StoreKit). The package sees these protocols;
// the app implements each in its own small file behind `#if canImport(...)`, with another branch that does nothing where the framework is missing.

/// What the Keychain holds for the app.
public enum SecretKey: Hashable, Sendable {
    case token(ComputerID, endpoint: String)
    /// Sent to bridges and to the push relay. Imported from the old app when present, so a registered push token stays valid.
    case deviceID
}

/// Keychain, generic passwords, `AfterFirstUnlockThisDeviceOnly`, not synchronised. Never logs a value.
/// `.token(computer, endpoint)`: service `clawdex.bridge-token`, account `<computer>/<endpoint>`.
/// `.deviceID`: service `clawdex.device`, account `id`.
public protocol SecretStore: Sendable {
    func read(_ key: SecretKey) throws -> String?
    /// Nil deletes.
    func write(_ value: String?, for key: SecretKey) throws
}

/// A file of the app: an area and a path inside it.
public struct StoredFile: Hashable, Sendable {
    /// `support`: backed up, never deleted by the system. `cache`: can be read again from a computer.
    public enum Area: String, Sendable { case support, cache }
    public var area: Area
    /// Relative path with forward slashes, for example `feeds/c1/s-9f2a.json`.
    public var path: String
    public init(_ area: Area, _ path: String) {
        self.area = area
        self.path = path
    }
}

/// Atomic file access under Application Support/Clawdex and Caches/Clawdex. One writer at a time per file.
public protocol FileStore: Sendable {
    func read(_ file: StoredFile) async throws -> Data?
    func write(_ data: Data, to file: StoredFile) async throws
    func remove(_ file: StoredFile) async throws
    /// Makes the file's modification date now: it was used.
    func touch(_ file: StoredFile) async throws
    /// Relative paths of the files under `prefix`, with their sizes and modification dates, for the size caps.
    func list(_ area: StoredFile.Area, prefix: String) async throws -> [(path: String, bytes: Int, modified: Date)]
}

/// Read-only access to what the Expo app left on the device. Nothing here ever writes or deletes.
public protocol LegacyDataSource: Sendable {
    /// expo-secure-store item: generic password, service `app:no-auth` then `app`, account and generic attribute = `key` as UTF-8 data.
    func secureItem(_ key: String) throws -> String?
    /// A file in the app's Documents folder.
    func documentsFile(_ name: String) throws -> Data?
    func defaultsString(_ key: String) -> String?
    /// The old app's installation id: generic password with service = the bundle id and account `EXDeviceInstallationUUIDKey`,
    /// else the UserDefaults string of the same key. The push relay knows this device by it.
    func installationID() -> String?
}

/// What the person decided about notifications.
public enum PushAuthorization: String, Sendable { case notDetermined, denied, allowed }

/// Notifications. The app's implementation also registers the category `approval` with the two actions
/// "Allow once" and "Reject". Both need the phone unlocked and both open the app; whether the action then answers the
/// request is decided by `PushRules.mayAnswer`. The app sets no badge.
public protocol PushService: Sendable {
    func authorization() async -> PushAuthorization
    func requestAuthorization() async -> PushAuthorization
    /// Registers with Apple and returns the device token. Throws when the system refuses.
    func deviceToken() async throws -> Data
    /// Taps on notifications and on their actions, including the one that launched the app. Each is delivered once.
    /// The service keeps what arrives before this stream is read: the tap that launched the app comes before or
    /// after the first view task, in no fixed order.
    func taps() -> AsyncStream<PushEvent>
    /// Takes delivered notifications out of Notification Centre: those of these requests, and all of these sessions.
    /// Called while the app runs, when a request closes and when a session is seen.
    func removeDelivered(requests: [RequestID], sessions: [SessionID]) async
}

/// The network the phone has now.
public struct PhoneNetwork: Sendable, Equatable {
    /// There is a path to somewhere.
    public var isUp: Bool
    /// Low Data Mode is on for it.
    public var savesData: Bool
    public init(isUp: Bool, savesData: Bool = false) {
        self.isUp = isUp
        self.savesData = savesData
    }
}

/// Says what network the phone has, and when that changes.
public protocol Reachability: Sendable {
    /// Emits the current value first.
    func changes() -> AsyncStream<PhoneNetwork>
}

/// A finished recording: its bytes, its type and its length.
public struct RecordedAudio: Sendable, Equatable {
    public var data: Data
    public var seconds: Double
    public var mimeType: String
    public init(data: Data, seconds: Double, mimeType: String = "audio/mp4") {
        self.data = data
        self.seconds = seconds
        self.mimeType = mimeType
    }
}

/// Why a recording did not work. The sentences are in `ComposerRules.voiceSentence`.
public enum VoiceFailure: Error, Sendable, Equatable { case permissionDenied, unavailable, tooShort }

/// Records mono AAC. Throws `VoiceFailure`.
public protocol VoiceRecorder: Sendable {
    func start() async throws
    func stop() async throws -> RecordedAudio
    func cancel() async
}

/// One tip the store offers, with its price as the store words it.
public struct TipProduct: Sendable, Equatable, Identifiable {
    public var id: String
    public var name: String
    public var price: String
    public init(id: String, name: String, price: String) {
        self.id = id
        self.name = name
        self.price = price
    }
}

/// How a purchase ended.
public enum TipOutcome: Sendable, Equatable { case thanked, cancelled, pending, failed(String) }

/// The tip jar's products and purchases.
public protocol TipStore: Sendable {
    /// Empty when the store has none: the tip row is then hidden.
    func products() async -> [TipProduct]
    func buy(_ id: String) async -> TipOutcome
}

/// Asks the owner of the device to confirm with Face ID, Touch ID or the passcode.
public protocol DeviceAuth: Sendable {
    /// Face ID, Touch ID or the passcode. True also when the device has none set up.
    func confirm(reason: String) async -> Bool
}

/// Progress of updating a bridge that is too old to connect. `manual`: this bridge cannot update itself, so the
/// sheet shows the command to run on the computer.
public enum BridgeUpdateStep: Sendable, Equatable { case starting, installing, restarting, done(version: String), failed(String), manual }

/// Asks a bridge that is too old for this app to update itself, over the old contract. Implemented in the wire module.
public protocol LegacyBridgeUpdater: Sendable {
    func update(_ endpoint: Endpoint, token: String) -> AsyncStream<BridgeUpdateStep>
}

/// Trades Apple's device token for the token the bridge sends pushes to.
public protocol PushRelay: Sendable {
    /// Trades Apple's device token for the relay token that bridges send to. Throws when the relay refuses.
    func relayToken(deviceToken: Data, deviceID: String, sandbox: Bool) async throws -> String
}

/// What a notification says, in the app's terms. Made by the wire module from the notification's payload.
public struct PushEvent: Sendable, Equatable {
    /// What the notification is about. A plan review never has actions: approving a plan starts the whole work, so
    /// its tap opens the session.
    public enum Kind: String, Sendable { case approval, planReview, question, finished, failed, other }
    /// What the person did with the notification. `.allow` and `.reject` are its two actions.
    public enum Action: String, Sendable { case open, allow, reject }
    public var kind: Kind
    /// Which computer sent it. Nil for a bridge older than 6.0: the app then opens Home.
    public var bridgeID: String?
    public var session: SessionID?
    public var request: RequestID?
    /// The agent's ids of its first "allow once" and first "reject once" option. The actions answer with these.
    public var allowOptionID: String?
    public var rejectOptionID: String?
    public var action: Action
    public init(kind: Kind, bridgeID: String? = nil, session: SessionID? = nil, request: RequestID? = nil, allowOptionID: String? = nil,
                rejectOptionID: String? = nil, action: Action = .open) {
        self.kind = kind
        self.bridgeID = bridgeID
        self.session = session
        self.request = request
        self.allowOptionID = allowOptionID
        self.rejectOptionID = rejectOptionID
        self.action = action
    }
}
