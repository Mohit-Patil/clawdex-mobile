import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

/// Lets everything run until `condition` holds. For steps that pass through other threads, where a fixed number of turns
/// is a guess. False when it never held.
@MainActor func until(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<200_000 {
        if condition() { return true }
        await Task.yield()
    }
    return condition()
}

/// Files in memory that count writes and can refuse to be read.
final class WatchedFiles: FileStore {
    private struct State { var written: [StoredFile] = []; var locked: Set<StoredFile> = [] }
    private let state = Mutex(State()), store = MemoryFileStore()
    var written: [StoredFile] { state.withLock { $0.written } }
    func lock(_ file: StoredFile) { state.withLock { _ = $0.locked.insert(file) } }
    func read(_ file: StoredFile) async throws -> Data? {
        if state.withLock({ $0.locked.contains(file) }) { throw CocoaError(.fileReadNoPermission) }
        return try await store.read(file)
    }
    func write(_ data: Data, to file: StoredFile) async throws {
        state.withLock { $0.written.append(file) }
        try await store.write(data, to: file)
    }
    func remove(_ file: StoredFile) async throws { try await store.remove(file) }
    func touch(_ file: StoredFile) async throws { try await store.touch(file) }
    func list(_ area: StoredFile.Area, prefix: String) async throws -> [(path: String, bytes: Int, modified: Date)] { try await store.list(area, prefix: prefix) }
    /// Puts a file there without counting it.
    func put<Value: Codable & Sendable>(_ value: Value, at file: StoredFile) async throws { try await store.write(Storage.encoder().encode(Stored(value)), to: file) }
    func stored<Value: Codable & Sendable>(_ file: StoredFile, as type: Value.Type = Value.self) async throws -> Value? {
        try await store.read(file).map { try Storage.decoder().decode(Stored<Value>.self, from: $0).data }
    }
}

final class FakePaths: Reachability {
    let stream = AsyncStream<PhoneNetwork>.makeStream()
    func changes() -> AsyncStream<PhoneNetwork> { stream.stream }
}

/// A model that has not started, with everything around it replaced.
@MainActor struct Phone {
    let clock = FakeClock()
    let files = WatchedFiles()
    let secrets = MemorySecretStore()
    let links: TestLinks
    let model: AppModel
    static let session = SessionSummary(id: "codex:s1", agentID: "codex", title: "Dates", cwd: "/x", lastActivityAt: Date(timeIntervalSince1970: 999_000))
    static let bridge = BridgeInfo(bridgeID: "b1", instanceID: "i1", version: "6.0.0", name: "studio-mac", features: [.push])

    init(legacy: (any LegacyDataSource)? = nil, push: (any PushService)? = nil, relay: (any PushRelay)? = nil, paths: FakePaths? = nil, secrets other: (any SecretStore)? = nil) {
        links = TestLinks(hello: Hello(bridge: Phone.bridge, agents: [Agent(id: "codex", name: "Codex")], sessions: [Phone.session], cursor: Cursor(["index": "7"]), isNewInstance: true))
        let clock = clock, ids = Mutex(0)
        var env = AppEnvironment(links: links, secrets: other ?? secrets, files: files, legacy: legacy, push: push, relay: relay, reachability: paths, now: { clock.now },
                                 sleep: { await clock.sleep($0) }, newID: { ids.withLock { $0 += 1; return "id\($0)" } })
        env.deviceID = "device"
        model = AppModel(env: env)
    }

    func computer(_ id: String = "c1") -> Computer {
        Computer(id: ComputerID(id), name: "studio-mac", endpoints: [Endpoint(id: "e1", url: URL(string: "http://10.0.0.1:8787")!)], bridgeID: "b1", pairedAt: clock.now)
    }

    /// Saves a paired computer the way an earlier launch did.
    func pair() async throws {
        try secrets.write("tok", for: .token("c1", endpoint: "e1"))
        try await files.put([computer()], at: Storage.computers)
    }

    func startOnline() async throws -> ComputerStore {
        try await pair()
        await model.start()
        let store = try #require(model.computers.first)
        #expect(await until { store.isOnline })
        return store
    }
}

@MainActor struct AppLaunchTests {
    @Test func launchShowsSavedComputersBeforeAnyLink() async throws {
        let phone = Phone()
        try await phone.pair()
        let ref = SessionRef(computer: "c1", session: "codex:s1")
        try await phone.files.put(IndexSnapshot(bridgeID: "b1", cursor: nil, savedAt: phone.clock.now, bridge: Phone.bridge, agents: [], sessions: [Phone.session]), at: Storage.index("c1"))
        try await phone.files.put(["c1/codex:s1": "a draft"], at: Storage.drafts)
        try await phone.files.put([DraftStore.key(ref)], at: Storage.pins)
        try await phone.files.put([OutboxEntry(id: "m1", computer: "c1", session: "codex:s1", text: "hi", createdAt: phone.clock.now)], at: Storage.outbox)
        phone.links.refuse(BridgeError(.offline))
        await phone.model.start()
        #expect(phone.model.launch == .ready && phone.model.computers.map(\.sessions) == [[Phone.session]])
        #expect(phone.model.feed(ref)?.composer.text == "a draft" && phone.model.pins.isPinned(ref) && phone.model.outbox.entries.map(\.id) == ["m1"])
        #expect(phone.links.links.isEmpty && phone.files.written.isEmpty) // reading writes nothing back
        phone.links.refuse(nil)
        #expect(await until { phone.links.opens.count == 1 })
    }

    @Test func aFreshInstallIsFirstRun() async {
        let phone = Phone()
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && !phone.model.lostPairing && phone.model.prompts.prompts == SavedPrompt.seeds)
    }

    @Test func aFileThatDoesNotDecodeIsSetAside() async throws {
        let phone = Phone(), broken = Data("{broken".utf8)
        try await phone.pair()
        try await phone.files.write(broken, to: Storage.prompts)
        try await phone.files.put([SavedPrompt(id: "p", title: "t", text: "x")], at: Storage.pins) // the right envelope around something else
        phone.files.lock(Storage.drafts)
        await phone.model.start()
        #expect(phone.model.launch == .ready && phone.model.prompts.prompts == SavedPrompt.seeds)
        #expect(try await phone.files.read(StoredFile(.support, "prompts.json.bad")) == broken)
        #expect(try await phone.files.read(Storage.prompts) == nil)
        #expect(try await phone.files.read(StoredFile(.support, "pins.json.bad")) != nil)
        // What exists but cannot be read now is not written over.
        phone.model.drafts.set("new", for: DraftStore.newSessionKey)
        await phone.model.saveNow()
        #expect(!phone.files.written.contains(Storage.drafts))
    }

    @Test func filesAreWrittenHalfASecondAfterTheLastChange() async throws {
        let phone = Phone()
        phone.model.drafts.set("a", for: "new")
        #expect(await until { phone.clock.asked.count == 1 })
        await phone.clock.advance(0.3)
        phone.model.drafts.set("ab", for: "new")
        #expect(await until { phone.clock.asked.count == 2 })
        await phone.clock.advance(0.3)
        #expect(phone.files.written.isEmpty)
        await phone.clock.advance(0.2)
        #expect(await until { phone.files.written == [Storage.drafts] })
        #expect(try await phone.files.stored(Storage.drafts) == ["new": "ab"])
        phone.model.settings.value.wrapCode = true
        await phone.model.saveNow()
        #expect(phone.files.written == [Storage.drafts, Storage.settings])
        // A message is on disk without a wait.
        phone.model.outbox.add(OutboxEntry(id: "m1", computer: "c1", session: "s", text: "hi", createdAt: phone.clock.now))
        #expect(await until { phone.files.written.last == Storage.outbox })
    }

    @Test func theCapsHold() async throws {
        let phone = Phone(), model = phone.model
        try await phone.files.put(Dictionary(uniqueKeysWithValues: (100..<300).map { ("c1/s\($0)", "text") }), at: Storage.drafts)
        await model.start()
        model.drafts.set("kept", for: DraftStore.newSessionKey)
        model.drafts.set("changed", for: "c1/s100")
        for index in 0..<60 { model.outbox.add(OutboxEntry(id: "m\(index)", computer: "c1", session: "s", text: "hi", createdAt: phone.clock.now)) }
        model.pins.keys = (0..<120).map { "c1/s\($0)" }
        model.pins.changed()
        model.prompts.prompts = (0..<220).map { SavedPrompt(id: "\($0)", title: "t", text: "x") }
        model.prompts.changed()
        await model.saveNow()
        let drafts = try #require(try await phone.files.stored(Storage.drafts, as: [String: String].self))
        #expect(drafts.count == 200 && drafts["new"] == "kept" && drafts["c1/s100"] == "changed" && drafts["c1/s101"] == nil && drafts["c1/s102"] != nil)
        #expect(try await phone.files.stored(Storage.outbox, as: [OutboxEntry].self)?.count == 50)
        #expect(try await phone.files.stored(Storage.pins, as: [String].self)?.count == 100)
        #expect(try await phone.files.stored(Storage.prompts, as: [SavedPrompt].self)?.count == 200)
    }

    @Test func reachabilityStopsAndStartsEveryComputer() async throws {
        let paths = FakePaths(), phone = Phone(paths: paths), store = try await phone.startOnline()
        phone.links.setHello(Hello(bridge: BridgeInfo(bridgeID: "sample", instanceID: "i", version: "6.0.0")))
        phone.model.useSamples()
        let sample = try #require(phone.model.computers.last)
        #expect(await until { sample.isOnline })
        paths.stream.continuation.yield(PhoneNetwork(isUp: false))
        #expect(await until { store.machine.state == .waiting(retryAt: .distantFuture, cause: .phoneOffline) })
        #expect(!phone.model.phoneOnline && sample.machine.state == .online)
        paths.stream.continuation.yield(PhoneNetwork(isUp: true))
        #expect(await until { store.machine.state == .online })
        #expect(phone.model.phoneOnline)
    }

    /// Low Data Mode: a computer hears it when it starts, and when a new one connects.
    @Test func lowDataModeReachesTheComputers() async throws {
        let paths = FakePaths(), phone = Phone(paths: paths), store = try await phone.startOnline()
        store.jitter = { 0 }
        func said() -> [Bool] { phone.links.links.flatMap(\.calls).compactMap { ($0 as? SetPresence)?.savesData } }
        #expect(said().isEmpty)
        paths.stream.continuation.yield(PhoneNetwork(isUp: true, savesData: true))
        #expect(await until { said() == [true] })
        phone.links.links[0].emit(.closed(.closedByBridge))
        #expect(await until { phone.clock.asked.contains(1) })
        await phone.clock.advance(1)
        #expect(await until { store.isOnline && said() == [true, true] })
        paths.stream.continuation.yield(PhoneNetwork(isUp: true))
        #expect(await until { said() == [true, true, false] })
    }

    @Test func messagesOfALostListOfComputersAreDroppedAndSaid() async throws {
        let phone = Phone(), file = Storage.outboxFile("a1")
        try await phone.files.write(Data("{broken".utf8), to: Storage.computers)
        try await phone.files.write(Data("abc".utf8), to: file)
        var entry = OutboxEntry(id: "m1", computer: "c1", session: "codex:s1", text: "hi", createdAt: phone.clock.now)
        entry.attachments = [OutboxAttachment(id: "a1", kind: .file, name: "a.txt", bytes: 3)]
        try await phone.files.put([entry], at: Storage.outbox)
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && phone.model.outbox.entries.isEmpty)
        #expect(phone.model.lostNote == LegacyImport.lostPairingNote + " A message that waited to be sent is gone with it.")
        await phone.model.saveNow()
        #expect(try await phone.files.stored(Storage.outbox, as: [OutboxEntry].self) == [])
        #expect(try await phone.files.read(file) == nil)
    }

    @Test func newSessionKeepsItsDraft() async {
        let phone = Phone(), key = DraftStore.newSessionKey, composer = ComposerModel()
        phone.model.drafts.texts = [key: "from before"]
        phone.model.wireNewSession(composer, text: nil)
        #expect(composer.text == "from before")
        composer.text = "more"
        #expect(phone.model.drafts.text(for: key) == "more")
        let other = ComposerModel()
        phone.model.wireNewSession(other, text: "Edited")
        #expect(other.text == "Edited\n\nmore")
        _ = other.take()
        #expect(phone.model.drafts.text(for: key).isEmpty)
    }

    @Test func openComputerLeavesAnotherComputersPage() {
        let router = Router()
        router.computersPath = [.computer("c1")]
        router.open(computer: "c2")
        #expect(router.tab == .computers && router.computersPath == [.computer("c2")])
    }
}
