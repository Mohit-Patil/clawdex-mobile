import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LaunchWork {
    var hasStarted = false
    /// The phone's files are being read: what changes now comes from them and is not written back.
    var isReading = false
    /// Files that exist and could not be read. They are left alone until the next launch.
    var unreadable: Set<StoredFile> = []
    /// Files that did not decode and were set aside.
    var setAside: Set<StoredFile> = []
    /// Files that changed since they were last written.
    var changed: Set<StoredFile> = []
    /// The last write; the next one waits for it, so the files keep their order.
    var filing: Task<Bool, Never>?
    /// The drafts as last written, and their keys with the one written longest ago first.
    var savedDrafts: [String: String] = [:]
    var draftOrder: [String] = []
}

/// Launch, and saving the phone's own files.
extension AppModel {
    /// Reads storage, imports the old app's data on the first launch (`importLegacyData()`), then connects every
    /// computer. From then on it listens to `env.reachability` (no path: every computer gets `.phoneOffline`; a path:
    /// `.retryNow`) and to `env.push?.taps()` (each tap goes to `open(_:)`).
    public func start() async {
        guard !launchWork.hasStarted else { return }
        launchWork.hasStarted = true
        launchWork.isReading = true
        if let saved = await load(Storage.settings, as: { try Storage.decoder().decode(AppSettings.self, from: $0) }) { settings.value = saved }
        if let saved: [String: String] = await stored(Storage.drafts) { drafts.texts = saved }
        launchWork.savedDrafts = drafts.texts
        launchWork.draftOrder = drafts.texts.keys.sorted()
        if let saved: [OutboxEntry] = await stored(Storage.outbox) { outbox.entries = saved }
        if let saved: [SavedPrompt] = await stored(Storage.prompts) { prompts.prompts = saved }
        if let saved: [String] = await stored(Storage.pins) { pins.keys = saved }
        if let saved: [Computer] = await stored(Storage.computers) { computers = saved.map { makeStore($0) } }
        var report = await importLegacyData()
        if report == nil { report = await unansweredImport() }
        dropOrphans()
        isSample = computers.contains { $0.computer.isSample }
        for store in computers { await store.restore() }
        outboxChanged() // sessions that wait to be created get their rows
        launchWork.isReading = false
        if lostMessages > 0 { saveSoon(Storage.outbox) }
        launch = report.map(LaunchState.imported) ?? (computers.isEmpty ? .firstRun : .ready)
        refreshHome()
        launchEnded()
        if !lifeWork.isAway {
            countTimeInFront()
            for store in computers { store.handle(.start) }
        }
        listen()
    }

    /// The list of computers was set aside because it could not be understood. What waited for them can never be sent and
    /// has no thread to show it in: it goes, and first run says so.
    private func dropOrphans() {
        guard launchWork.setAside.contains(Storage.computers), computers.isEmpty else { return }
        lostPairing = true
        lostMessages = outbox.entries.count
        for entry in outbox.entries { drop(entry) }
    }

    /// Marks one of the phone's own files as changed. It is written 500 ms after the last change, and at once when the
    /// app leaves the front (`enteredBackground`). Format and caps: design 7.
    package func saveSoon(_ file: StoredFile) {
        guard !launchWork.isReading else { return }
        launchWork.changed.insert(file)
        saveTimers[file]?.cancel()
        saveTimers[file] = Task { [weak self, env] in
            // A message is on disk before anything else happens to it; the rest waits for the end of the typing.
            if file != Storage.outbox { await env.sleep(0.5) }
            guard !Task.isCancelled, let self else { return }
            self.saveTimers[file] = nil
            await self.write(file)
        }
    }

    /// Writes every file that `saveSoon` still holds back, now. `enteredBackground` calls it.
    package func saveNow() async {
        for timer in saveTimers.values { timer.cancel() }
        saveTimers = [:]
        for file in launchWork.changed.sorted(by: { $0.path < $1.path }) { await write(file) }
        _ = await launchWork.filing?.value
    }

    /// Writes one of the phone's own files as it is now. False when it is not on disk afterwards; it then stays marked
    /// as changed, so the next save tries again.
    @discardableResult func write(_ file: StoredFile) async -> Bool {
        guard !launchWork.unreadable.contains(file), let data = contents(of: file) else { return false }
        launchWork.changed.remove(file)
        let saved = await put(data, to: file)
        if !saved { launchWork.changed.insert(file) }
        if file == Storage.settings { settingsWereSaved() }
        return saved
    }

    /// Writes bytes after every write that was asked for earlier.
    func put(_ data: Data, to file: StoredFile) async -> Bool {
        let last = launchWork.filing, files = env.files
        let task = Task {
            _ = await last?.value
            do { try await files.write(data, to: file) } catch { return false }
            return true
        }
        launchWork.filing = task
        return await task.value
    }

    // MARK: - Reading

    private func stored<Value: Codable & Sendable>(_ file: StoredFile) async -> Value? {
        await load(file) { data in
            let stored = try Storage.decoder().decode(Stored<Value>.self, from: data)
            guard stored.v == 1 else { throw CocoaError(.fileReadCorruptFile) }
            return stored.data
        }
    }

    /// Reads one file. One that does not decode is kept as `<name>.bad`; one that cannot be read now, or not be set
    /// aside, is never written over by this launch.
    private func load<Value>(_ file: StoredFile, as decode: (Data) throws -> Value) async -> Value? {
        do {
            guard let data = try await env.files.read(file) else { return nil }
            if let value = try? decode(data) { return value }
            try await env.files.write(data, to: StoredFile(file.area, file.path + ".bad"))
            try await env.files.remove(file)
            launchWork.setAside.insert(file)
        } catch {
            launchWork.unreadable.insert(file)
        }
        return nil
    }

    // MARK: - Writing

    private func contents(of file: StoredFile) -> Data? {
        let encoder = Storage.encoder()
        switch file {
        case Storage.settings: return try? encoder.encode(settings.value)
        case Storage.computers: return try? encoder.encode(Stored(computers.map(\.computer)))
        case Storage.outbox: return try? encoder.encode(Stored(outbox.entries)) // `Outbox.refusal` keeps the cap: nothing that waits is dropped
        case Storage.prompts: return try? encoder.encode(Stored(Array(prompts.prompts.prefix(PromptStore.maxPrompts))))
        case Storage.pins: return try? encoder.encode(Stored(Array(pins.keys.prefix(PinStore.maxPins))))
        case Storage.drafts:
            dropOldDrafts()
            return try? encoder.encode(Stored(drafts.texts))
        default: return nil
        }
    }

    /// Keeps the drafts written last. The text of New session always stays.
    private func dropOldDrafts() {
        let changed = drafts.texts.filter { launchWork.savedDrafts[$0.key] != $0.value }.keys.sorted()
        launchWork.draftOrder.removeAll { drafts.texts[$0] == nil || changed.contains($0) }
        launchWork.draftOrder += changed
        for key in launchWork.draftOrder.filter({ $0 != DraftStore.newSessionKey }).prefix(max(0, launchWork.draftOrder.count - DraftStore.maxEntries)) {
            drafts.texts[key] = nil
            launchWork.draftOrder.removeAll { $0 == key }
        }
        launchWork.savedDrafts = drafts.texts
    }

    // MARK: - The phone's network, and taps

    private func listen() {
        if let paths = env.reachability?.changes() {
            Task { [weak self] in for await network in paths { self?.phoneChanged(network) } }
        }
        if let taps = env.push?.taps() {
            Task { [weak self] in for await tap in taps { Task { await self?.open(tap) } } }
        }
    }

    func phoneChanged(_ network: PhoneNetwork) {
        phoneOnline = network.isUp
        let saving = network.savesData != phoneSavesData
        phoneSavesData = network.savesData
        for store in computers { store.savesData = network.savesData }
        guard !lifeWork.isAway else { return } // the return connects
        for store in computers where !store.computer.isSample {
            store.handle(network.isUp ? .retryNow : .phoneOffline)
            if saving, store.isOnline { Task { _ = try? await store.call(SetPresence(active: true, savesData: network.savesData)) } }
        }
    }
}
