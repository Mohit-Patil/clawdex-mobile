import ClawdexDomain
import Foundation

/// The copies of files that the phone keeps: pictures, documents, drawn pages, patches, the libraries of charts. They lie in
/// the cache area: in no backup, and the system may delete them. Together they take at most `limit`; what was not used for
/// the longest time goes first.
public actor KeptFiles {
    public static let limit = 100_000_000
    /// A larger file is read again every time. It would push out everything else.
    public static let largest = 20_000_000
    /// The owner of copies that are of no computer.
    public static let web: ComputerID = "web"

    /// What is known about a copy besides its bytes.
    public struct Facts: Sendable, Codable, Equatable {
        var key: String
        /// The computer's name for this state of the file.
        public var tag: String?
        /// The phone's name for it: what showed it.
        public var version: String?
        public var type: String?
        public var at: Date?
        public init(_ key: String, tag: String? = nil, version: String? = nil, type: String? = nil, at: Date? = nil) {
            self.key = key
            self.tag = tag
            self.version = version
            self.type = type
            self.at = at
        }
    }

    private let files: any FileStore
    private let limit: Int
    /// The size of every copy and when it was used, as a number that rises with every use.
    private var copies: [String: (bytes: Int, use: Int)] = [:]
    private var uses = 0
    private var isRead = false

    public init(_ files: any FileStore, limit: Int = KeptFiles.limit) {
        self.files = files
        self.limit = limit
    }

    public func read(_ key: String, of computer: ComputerID) async -> (data: Data, facts: Facts)? {
        let file = Storage.kept(key, of: computer)
        guard let stored = try? await files.read(file), let end = stored.firstIndex(of: UInt8(ascii: "\n")),
              let facts = try? Storage.decoder().decode(Facts.self, from: stored[..<end]), facts.key == key else { return nil }
        try? await files.touch(file)
        if let bytes = copies[file.path]?.bytes { use(file.path, bytes: bytes) }
        return (Data(stored[(end + 1)...]), facts)
    }

    public func keep(_ data: Data, of computer: ComputerID, _ facts: Facts) async {
        guard data.count <= KeptFiles.largest, let head = try? Storage.encoder().encode(facts) else { return }
        await readSizes()
        let file = Storage.kept(facts.key, of: computer), whole = head + [UInt8(ascii: "\n")] + data
        guard (try? await files.write(whole, to: file)) != nil else { return }
        use(file.path, bytes: whole.count)
        var total = copies.values.reduce(0) { $0 + $1.bytes }
        guard total > limit else { return }
        // A little more than needed, so that not every picture from now on has to clear up.
        for (path, copy) in copies.sorted(by: { $0.value.use < $1.value.use }) where total > limit / 10 * 9 && path != file.path {
            total -= copy.bytes
            await remove(path)
        }
    }

    /// Deletes the copies of one computer, or all of them.
    public func clear(_ computer: ComputerID? = nil) async {
        await readSizes()
        let folder = Storage.keptFolder(computer)
        for path in copies.keys where path.hasPrefix(folder) { await remove(path) }
    }

    public func size() async -> Int {
        await readSizes()
        return copies.values.reduce(0) { $0 + $1.bytes }
    }

    private func use(_ path: String, bytes: Int) {
        uses += 1
        copies[path] = (bytes, uses)
    }

    private func remove(_ path: String) async {
        copies[path] = nil
        try? await files.remove(StoredFile(.cache, path))
    }

    private func readSizes() async {
        guard !isRead else { return }
        let found = (try? await files.list(.cache, prefix: Storage.keptFolder())) ?? []
        guard !isRead else { return }
        isRead = true
        for file in found.sorted(by: { $0.modified < $1.modified }) { use(file.path, bytes: file.bytes) }
    }
}

/// Files of a computer, from the phone's copies as far as they are right.
extension ComputerStore {
    /// The version of a file that never changes.
    private static let final = "*"

    /// A file's bytes by its path on the computer. `maxPixel`: a picture, no larger than it is drawn. `version` names the state
    /// that is wanted: a copy with the same one is used without asking. Else the computer is asked, and sends an unchanged file
    /// not again. Without an answer an older copy is better than none, also when the file is gone by now.
    public func file(_ path: String, maxPixel: Int? = nil, version: String? = nil) async -> Data? {
        if let sample = sampleFiles[path] { return sample }
        func key(_ maxPixel: Int?) -> String { "file \(maxPixel.map(String.init) ?? "whole") \(path)" }
        let held = await env?.kept.read(key(maxPixel), of: id)
        if let held, held.facts.version == ComputerStore.final || (version != nil && held.facts.version == version) { return held.data }
        if maxPixel != nil, let own = await env?.kept.read(key(nil), of: id), own.facts.version == ComputerStore.final { return own.data }
        guard let answer = try? await call(FetchFile(path: path, maxPixel: maxPixel, tag: held?.facts.tag)), let data = answer.data ?? held?.data else { return held?.data }
        if answer.data != nil || (version != nil && held?.facts.version != version) {
            await keep(data, KeptFiles.Facts(key(maxPixel), tag: answer.tag ?? held?.facts.tag, version: version))
        }
        return data
    }

    /// A file that this phone sent: it has it already, and an upload never changes.
    func keepOwn(_ data: Data, at path: String) async { await keep(data, KeptFiles.Facts("file whole \(path)", version: ComputerStore.final)) }

    /// Something the phone made of this computer's data, for example the picture of a page.
    public func kept(_ key: String) async -> Data? { await env?.kept.read(key, of: id)?.data }
    public func keep(_ data: Data, as key: String) async { await keep(data, KeptFiles.Facts(key)) }

    /// A library that a page loads. A copy is good for 30 days, and longer when the web does not answer.
    public func library(_ address: URL, fetch: @Sendable (URL) async -> (data: Data, type: String)?) async -> (data: Data, type: String)? {
        guard let env else { return await fetch(address) }
        let held = await env.kept.read(address.absoluteString, of: KeptFiles.web)
        let copy = held.map { (data: $0.data, type: $0.facts.type ?? "text/javascript") }
        if let copy, let at = held?.facts.at, env.now().timeIntervalSince(at) < 30 * 86_400 { return copy }
        guard let fresh = await fetch(address) else { return copy }
        await env.kept.keep(fresh.data, of: KeptFiles.web, KeptFiles.Facts(address.absoluteString, type: fresh.type, at: env.now()))
        return fresh
    }

    private func keep(_ data: Data, _ facts: KeptFiles.Facts) async {
        guard !linkWork.isRemoved else { return }
        await env?.kept.keep(data, of: id, facts)
    }
}

/// The setting "Storage".
extension AppModel {
    /// What saved chats and copies of files take on this phone.
    public func savedBytes() async -> Int {
        let chats = (try? await env.files.list(.cache, prefix: "feeds/")) ?? []
        return await env.kept.size() + chats.reduce(0) { $0 + $1.bytes }
    }

    /// Deletes them. Everything is still on the computers and is read again when it is looked at.
    public func clearSaved() async {
        await env.kept.clear()
        for chat in (try? await env.files.list(.cache, prefix: "feeds/")) ?? [] { try? await env.files.remove(StoredFile(.cache, chat.path)) }
    }
}
