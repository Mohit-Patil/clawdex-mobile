import ClawdexDomain
import Foundation

/// The envelope of every stored file except `settings.json`: `{"v":1,"data":…}`. A file with another `v` is treated like
/// one that does not decode.
public struct Stored<Value: Codable & Sendable>: Codable, Sendable {
    public var v = 1
    public var data: Value
    public init(_ data: Value) { self.data = data }
}

/// Where everything is kept, with its cap. JSON, UTF-8, keys sorted, written atomically; dates are milliseconds since 1970.
/// A file in the support area that fails to decode is renamed to `<name>.bad` and the app goes on with defaults; a cache
/// file that fails to decode is deleted.
public enum Storage {
    // Application Support/Clawdex: what the person would miss. Backed up.
    public static let settings = StoredFile(.support, "settings.json") // AppSettings, cap 16 KiB
    public static let computers = StoredFile(.support, "computers.json") // [Computer], at most 8, cap 64 KiB; no tokens
    public static let drafts = StoredFile(.support, "drafts.json") // [String: String] by "computer/session" or "new", 200 entries, 32 KiB each
    public static let outbox = StoredFile(.support, "outbox.json") // [OutboxEntry], at most 50, cap 1 MiB
    public static let prompts = StoredFile(.support, "prompts.json") // [SavedPrompt], at most 200, cap 256 KiB
    public static let importRecord = StoredFile(.support, "import-v1.json") // ImportReport: written once, also keeps what was not used
    public static let viewed = StoredFile(.support, "viewed.json") // files marked viewed in Changes, 500 entries
    public static let push = StoredFile(.support, "push.json") // PushRegistration: Apple's token, the relay's token, when they were traded
    public static let pins = StoredFile(.support, "pins.json") // [String]: pinned sessions as "computer/session", newest first, at most 100
    /// Bytes of an attachment that waits in the outbox. At most 20 MiB each and 100 MiB together.
    public static func outboxFile(_ id: String) -> StoredFile { StoredFile(.support, "outbox-files/\(safe(id))") }

    // Caches/Clawdex: what the bridge can give again. Not backed up; iOS may delete it.
    /// The session index of one computer with `savedAt`. At most 500 rows, cap 512 KiB.
    public static func index(_ computer: ComputerID) -> StoredFile { StoredFile(.cache, "index/\(safe(computer.rawValue)).json") }
    /// The newest page of one session with its cursor and `savedAt`. Cap 256 KiB each; 40 sessions and 20 MiB together, oldest dropped.
    public static func feed(_ ref: SessionRef) -> StoredFile {
        StoredFile(.cache, "feeds/\(safe(ref.computer.rawValue))/\(safe(ref.session.rawValue)).json")
    }
    /// A copy of `KeptFiles`: one line of JSON (`KeptFiles.Facts`), then the bytes. The name is a digest (FNV-1a, twice), because a
    /// path can be longer than a file name may be; the line holds the key itself.
    static func kept(_ key: String, of computer: ComputerID) -> StoredFile {
        func digest(_ start: UInt64) -> String {
            let hash = key.utf8.reduce(start) { ($0 ^ UInt64($1)) &* 0x100_0000_01b3 }
            return String(hash, radix: 16).leftPadded(to: 16)
        }
        return StoredFile(.cache, keptFolder(computer) + digest(0xcbf2_9ce4_8422_2325) + digest(0x9e37_79b9_7f4a_7c15))
    }
    static func keptFolder(_ computer: ComputerID? = nil) -> String { "kept/" + (computer.map { safe($0.rawValue) + "/" } ?? "") }

    /// A file name made from an id. Rule: letters, digits, `-` and `_` stay; everything else becomes `%XX` (UTF-8, upper case hex).
    public static func safe(_ id: String) -> String {
        var out = ""
        for byte in id.utf8 {
            let scalar = Unicode.Scalar(byte)
            if (byte < 128) && (Character(scalar).isLetter || Character(scalar).isNumber || byte == UInt8(ascii: "-") || byte == UInt8(ascii: "_")) {
                out.unicodeScalars.append(scalar)
            } else {
                out += "%" + String(byte, radix: 16, uppercase: true).leftPadded(to: 2)
            }
        }
        return out
    }

    /// The one encoder for stored files: sorted keys, dates as milliseconds.
    public static func encoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        encoder.outputFormatting = [.sortedKeys]
        return encoder
    }

    /// The one decoder for stored files.
    public static func decoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return decoder
    }
}

extension String {
    func leftPadded(to length: Int) -> String { count >= length ? self : String(repeating: "0", count: length - count) + self }
}

/// `push.json`: the last trade of Apple's device token for the relay's token.
public struct PushRegistration: Sendable, Codable, Equatable {
    /// Apple's token as lower-case hex.
    public var apnsToken: String
    public var relayToken: String
    public var exchangedAt: Date
    public init(apnsToken: String, relayToken: String, exchangedAt: Date) {
        self.apnsToken = apnsToken
        self.relayToken = relayToken
        self.exchangedAt = exchangedAt
    }
    /// Rule: trade again when Apple's token changed or the last trade is older than 7 days.
    public func isCurrent(apnsToken: String, now: Date) -> Bool {
        self.apnsToken == apnsToken && now.timeIntervalSince(exchangedAt) < 7 * 86_400
    }
}

/// What the phone keeps of one session between launches: the newest part of its state.
public struct FeedSnapshot: Sendable, Codable, Equatable {
    /// At most this many of the newest items are saved, with their turns.
    public static let maxItems = 200

    public var bridgeID: String
    /// The bridge process the cursor belongs to. Another instance: the cursor is not sent.
    public var instanceID: String
    public var savedAt: Date
    /// `state.cursor` is what `OpenSession` sends back.
    public var state: FeedState
    public init(bridgeID: String, instanceID: String, savedAt: Date, state: FeedState) {
        self.bridgeID = bridgeID
        self.instanceID = instanceID
        self.savedAt = savedAt
        self.state = state
    }

    /// The state cut to what is saved: the newest `maxItems` items.
    public static func trimmed(_ state: FeedState) -> FeedState { state.newest(maxItems) }
}

extension FeedState {
    /// The newest `count` items with their turns. Rule: the cursor stays, so the next open asks only for what changed, and `cut`
    /// says where the part begins. Without an item there is no such place, and the cursor goes too.
    func newest(_ count: Int) -> FeedState {
        guard count < items.count else { return self }
        var copy = self
        copy.items = Array(items.suffix(count))
        let kept = Set(copy.items.compactMap(\.turnID))
        copy.turns = turns.filter { kept.contains($0.id) }
        copy.earlier = nil
        copy.cut = copy.items.first?.id
        if copy.cut == nil { copy.cursor = nil }
        copy.incomplete.formIntersection(copy.items.map(\.id))
        return copy
    }
}

/// What the phone keeps of one computer's index between launches.
public struct IndexSnapshot: Sendable, Codable, Equatable {
    public var bridgeID: String
    /// Sent back in the next handshake. The bridge then answers with only what changed, or with the whole index when its
    /// process is another one.
    public var cursor: Cursor?
    public var savedAt: Date
    public var bridge: BridgeInfo
    public var agents: [Agent]
    /// At most 500 rows, newest activity first.
    public var sessions: [SessionSummary]
    public var projects: [Project]?
    public var status: BridgeStatus?
    public init(bridgeID: String, cursor: Cursor?, savedAt: Date, bridge: BridgeInfo, agents: [Agent], sessions: [SessionSummary],
                projects: [Project]? = nil, status: BridgeStatus? = nil) {
        self.bridgeID = bridgeID
        self.cursor = cursor
        self.savedAt = savedAt
        self.bridge = bridge
        self.agents = agents
        self.sessions = sessions
        self.projects = projects
        self.status = status
    }
}

/// The real `FileStore`: plain files under two folders the app passes in (Application Support/Clawdex and Caches/Clawdex).
/// Foundation only, so it is tested on Linux. An actor: one writer at a time. Writes are atomic (a temporary file, then a rename).
public actor DiskFileStore: FileStore {
    private let roots: [StoredFile.Area: URL]

    public init(support: URL, cache: URL) {
        roots = [.support: support, .cache: cache]
    }

    private func url(_ file: StoredFile) -> URL {
        (roots[file.area] ?? URL(fileURLWithPath: NSTemporaryDirectory())).appendingPathComponent(file.path)
    }

    public func read(_ file: StoredFile) async throws -> Data? {
        let target = url(file)
        guard FileManager.default.fileExists(atPath: target.path) else { return nil }
        return try Data(contentsOf: target)
    }

    public func write(_ data: Data, to file: StoredFile) async throws {
        let target = url(file)
        try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: target, options: .atomic)
    }

    public func remove(_ file: StoredFile) async throws {
        let target = url(file)
        if FileManager.default.fileExists(atPath: target.path) { try FileManager.default.removeItem(at: target) }
    }

    public func touch(_ file: StoredFile) async throws {
        try FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url(file).path)
    }

    public func list(_ area: StoredFile.Area, prefix: String) async throws -> [(path: String, bytes: Int, modified: Date)] {
        guard let root = roots[area] else { return [] }
        let base = root.appendingPathComponent(prefix)
        guard let walker = FileManager.default.enumerator(at: base, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey, .isRegularFileKey]) else { return [] }
        var out: [(path: String, bytes: Int, modified: Date)] = []
        let rootPath = root.standardizedFileURL.path
        while let entry = walker.nextObject() as? URL {
            let values = try entry.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey, .isRegularFileKey])
            guard values.isRegularFile == true else { continue }
            let path = String(entry.standardizedFileURL.path.dropFirst(rootPath.count).drop { $0 == "/" })
            out.append((path, values.fileSize ?? 0, values.contentModificationDate ?? Date(timeIntervalSince1970: 0)))
        }
        return out.sorted { $0.path < $1.path }
    }
}
