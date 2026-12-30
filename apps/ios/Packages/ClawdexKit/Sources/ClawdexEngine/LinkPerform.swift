import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LinkWork {
    /// Counts opens and closes. Work that was started for an earlier value does nothing when it finishes.
    var attempt = 0
    /// A hello is being applied: `onChange` is called once, after `onHello`, so nothing acts on half of it.
    var isGreeting = false
    /// Trouble was shown since the link was last online.
    var wasAway = false
    var indexIsDirty = false
    var indexTimer: Task<Void, Never>?
    /// The last write or removal of this computer's saved files; the next one waits for it, so they keep their order.
    var filing: Task<Void, Never>?
    /// When the status and the folders were last read.
    var listsReadAt: Date?
    /// The computer was removed: nothing of it is saved any more.
    var isRemoved = false
    /// Sessions that no longer exist on the computer, deleted here or elsewhere (`AppModel.forgetMessages`). Set by `AppModel.makeStore`.
    var onDeleted: @MainActor ([SessionID]) -> Void = { _ in }
}

/// What a computer's store does with its connection: carrying out the machine's effects and applying what the link delivers.
extension ComputerStore {
    /// Carries out what the machine asked for.
    /// `.open(endpoint)`: read that address's token from the Keychain (none stored: `.lost(.unauthorized)`; the Keychain
    /// cannot be read: `.lost(.unreachable)`), open a link with it and `indexCursor`. When that fails, send `.lost`
    /// with the error's `linkFailure` (`.unreachable` when it has none). When it answers, in this order: apply the hello
    /// (bridge, agents, the index by `IndexRules.merge`, open requests, `indexCursor`, `savedAt`); set
    /// `computer.bridgeID`, stamp the address's `lastConnectedAt` and move it to the front of `computer.endpoints`;
    /// send `.opened`; send `SetPresence(active: true)`; tell every feed that the requests changed
    /// (`SessionFeed.requestsChanged`) and to open again (`SessionFeed.reopen`, dropping its cursors when the hello
    /// is a new bridge instance); call `onHello`; then, without holding anything up, `LoadBridgeStatus` and
    /// `ListProjects`, unless this bridge answered them in the last `listsAreFresh` seconds.
    /// `.close`: close the live link; its waiting calls fail with `.offline`. `.schedule(after)`: send `.retryDue` after
    /// that many seconds. `.cancelSchedule`: drop that timer. Afterwards `link` follows `machine.state` through
    /// `trouble`, and `onChange()` is called when what is shown changed. A link that was online and is not any more tells
    /// every feed (`SessionFeed.linkLost`).
    package func perform(_ effects: [ConnectionEffect]) {
        for effect in effects {
            switch effect {
            case .open(let index): open(index)
            case .close: closeLink()
            case .schedule(let seconds): retry(after: seconds)
            case .cancelSchedule:
                retryTimer?.cancel()
                retryTimer = nil
            }
        }
        showLink()
    }

    /// Applies what the link delivers while it is up. Rules:
    /// - `.sessions`: rows are inserted or replaced by id and removed ids dropped; a row that arrives is confirmed.
    ///   A row is never copied into the feed of an open session: the feed gets the same change as its own event.
    /// - `.agents`: the list is replaced; then `IndexRules.settle` drops the unconfirmed rows of agents whose list
    ///   has been read; every feed is told to open again (`SessionFeed.reopen`), which a feed does when its open
    ///   answered "not found" while its agent was not listed.
    /// - `.request`: stored by id; a request that is not open is never replaced by one that is; a request that
    ///   closed is reported through `onClosed`; the session's feed is told (`SessionFeed.requestsChanged`).
    /// - `.feed`: handed to the session's feed (`SessionFeed.apply`). `.git`, `.bridge`: stored. `.closed`:
    ///   `handle(.lost(failure))`.
    package func apply(_ event: LinkEvent) {
        switch event {
        case .sessions(let changed, let removed, let cursor):
            let replaced = Set(removed + changed.map(\.id))
            sessions = IndexRules.sorted(sessions.filter { !replaced.contains($0.id) } + changed)
            unconfirmed.subtract(replaced)
            indexCursor = cursor
            linkWork.onDeleted(removed)
        case .agents(let list):
            agents = list
            (sessions, unconfirmed) = IndexRules.settle(sessions, unconfirmed: unconfirmed, agents: list)
            for feed in feeds.values {
                feed.rederive() // a failed run's card offers what its agent can do now
                Task { await feed.reopen() }
            }
        case .request(let request):
            guard take(request) else { return }
        case .feed(let session, let events):
            feeds[session]?.apply(events)
            // A message the bridge had queued may have started: the outbox is settled.
            guard events.contains(where: \.concernsTheOutbox) else { return }
            return onChange()
        case .git(let changes):
            guard git[changes.cwd] != changes else { return }
            git[changes.cwd] = changes
            for feed in feeds.values where feed.summary.cwd == changes.cwd { feed.rederive() }
            return
        case .bridge(let status):
            self.status = status
            return saveIndexSoon()
        case .closed(let failure):
            return handle(.lost(failure))
        }
        savedAt = env?.now()
        saveIndexSoon()
        onChange()
    }

    /// Writes `index/<computer>.json` when the index changed since the last write, and every feed's snapshot
    /// (`SessionFeed.saveSnapshot`); returns when they are on disk. While the link is up the index is written after
    /// every hello and at most every 2 s after a change. `AppModel.enteredBackground` calls this before it stops
    /// the link.
    package func saveNow() async {
        if liveLink != nil {
            savedAt = env?.now()
            linkWork.indexIsDirty = true
        }
        writeIndex()
        for feed in feeds.values { await feed.saveSnapshot() }
        await linkWork.filing?.value
    }

    /// Names the link that is up. A call that failed on an earlier one says nothing about this one.
    var linkNumber: Int { linkWork.attempt }

    /// The computer leaves this phone: stops its connection and deletes its index and feed files. What was still to be
    /// written is not written any more.
    func removeSaved() async {
        linkWork.isRemoved = true
        handle(.stop)
        for feed in feeds.values { feed.load = .gone } // a feed that is gone saves nothing
        removeFiles()
        await linkWork.filing?.value
        await env?.kept.clear(id)
    }

    // MARK: - The link

    /// `link` and `isRetrying` follow the machine by the rules of `TroubleDelay`.
    private func showLink() {
        let before = trouble, now = env?.now() ?? Date()
        link = trouble.update(machine.state, now: now)
        if isRetrying != trouble.isRetrying { isRetrying = trouble.isRetrying }
        if trouble.due == nil {
            troubleTimer?.cancel()
            troubleTimer = nil
        } else if troubleTimer == nil, let due = trouble.due, let env {
            // To the millisecond: a difference of two dates is not exact.
            let wait = (due.timeIntervalSince(now) * 1000).rounded(.up) / 1000
            troubleTimer = Task { [weak self] in
                await env.sleep(min(wait, Motion.troubleDelay))
                guard let self, !Task.isCancelled else { return }
                self.troubleTimer = nil
                self.showLink()
            }
        }
        switch link {
        case .waiting, .blocked: linkWork.wasAway = true
        case .idle, .connecting, .online: break
        }
        if trouble != before, !linkWork.isGreeting { onChange() }
    }

    private func open(_ index: Int) {
        guard let env else { return }
        closeLink()
        let mine = linkWork.attempt
        let endpoint = computer.endpoints.indices.contains(index) ? computer.endpoints[index] : nil
        opening = Task { [weak self, id, indexCursor] in
            do {
                guard let endpoint else { throw BridgeError(.offline) }
                guard let token = try env.secrets.read(.token(id, endpoint: endpoint.id)) else { throw BridgeError(.unauthorized) }
                let (link, hello) = try await env.links.open(endpoint, token: token, resume: indexCursor)
                guard let self, self.linkWork.attempt == mine else { return await link.close() }
                self.opened(link, hello, at: endpoint)
            } catch {
                guard let self, self.linkWork.attempt == mine else { return }
                self.handle(.lost((error as? BridgeError)?.linkFailure ?? .unreachable))
            }
        }
    }

    /// The handshake passed. Everything up to `onHello` happens in one step.
    private func opened(_ link: any BridgeLink, _ hello: Hello, at endpoint: Endpoint) {
        opening = nil
        liveLink = link
        linkWork.isGreeting = true
        apply(hello)
        computer.bridgeID = hello.bridge.bridgeID
        if let index = computer.endpoints.firstIndex(where: { $0.id == endpoint.id }) {
            var answered = computer.endpoints.remove(at: index)
            answered.lastConnectedAt = env?.now()
            computer.endpoints.insert(answered, at: 0)
        }
        handle(.opened)
        let mine = linkWork.attempt
        reader = Task { [weak self] in
            for await event in link.events() {
                guard let self, self.linkWork.attempt == mine else { return }
                self.apply(event)
            }
        }
        Task { [presence] in _ = try? await link.call(presence) }
        for feed in feeds.values {
            feed.requestsChanged()
            Task { await feed.reopen(dropCursors: hello.isNewInstance) }
        }
        onHello(hello)
        linkWork.isGreeting = false
        linkWork.wasAway = false
        onChange()
        let now = env?.now() ?? Date()
        if !hello.isNewInstance, let read = linkWork.listsReadAt, now.timeIntervalSince(read) < ComputerStore.listsAreFresh { return }
        Task { [weak self] in
            guard let status = try? await link.call(LoadBridgeStatus()), let self, self.linkWork.attempt == mine else { return }
            self.status = status
            self.saveIndexSoon()
        }
        Task { [weak self] in
            guard let projects = try? await link.call(ListProjects()), let self, self.linkWork.attempt == mine else { return }
            self.projects = projects
            self.linkWork.listsReadAt = now
            self.saveIndexSoon()
        }
    }

    /// A phone that is taken out of the pocket again and again does not read them each time.
    private static let listsAreFresh = 600.0
    /// Says that somebody looks at the app, and in Low Data Mode that text may come less often.
    var presence: SetPresence { SetPresence(active: true, savesData: savesData ? true : nil) }

    private func apply(_ hello: Hello) {
        if let known = computer.bridgeID, known != hello.bridge.bridgeID { dropCaches() }
        bridge = hello.bridge
        agents = hello.agents
        (sessions, unconfirmed) = IndexRules.merge(hello, into: sessions, unconfirmed: unconfirmed)
        linkWork.onDeleted(hello.removed)
        showPages(after: hello)
        let open = Set(hello.openRequests.map(\.id))
        let closed = openRequests.filter { $0.state == .open && !open.contains($0.id) }.map(\.id)
        openRequests = hello.openRequests
        if !closed.isEmpty { onClosed(closed, []) }
        indexCursor = hello.cursor
        savedAt = env?.now()
        linkWork.indexIsDirty = true
        writeIndex()
    }

    /// The address reaches another bridge now: nothing the phone holds of this computer is about it.
    private func dropCaches() {
        sessions = []
        unconfirmed = []
        projects = []
        status = nil
        git = [:]
        previews = []
        controlsCache = [:]
        linkWork.listsReadAt = nil
        if let kept = env?.kept { Task { [id] in await kept.clear(id) } }
        for feed in feeds.values { feed.load = .gone }
        feeds = [:]
        removeFiles()
    }

    /// Ends the open that is on its way, or the live link. Its waiting calls fail with `.offline`.
    private func closeLink() {
        linkWork.attempt += 1
        opening?.cancel()
        opening = nil
        reader?.cancel()
        reader = nil
        guard let old = liveLink else { return }
        liveLink = nil
        savedAt = env?.now()
        saveIndexSoon()
        for feed in feeds.values { feed.linkLost() }
        Task { await old.close() }
    }

    private func retry(after seconds: Double) {
        guard let env else { return }
        retryTimer?.cancel()
        retryTimer = Task { [weak self] in
            await env.sleep(seconds)
            guard let self, !Task.isCancelled else { return }
            self.retryTimer = nil
            self.handle(.retryDue)
        }
    }

    /// Stores a request. Returns false when nothing changed.
    func take(_ request: Request) -> Bool {
        let held = openRequests.firstIndex { $0.id == request.id }
        let wasClosed = held.map { openRequests[$0].state != .open } ?? false
        if let held {
            guard openRequests[held] != request, !(wasClosed && request.state == .open) else { return false }
            openRequests[held] = request
        } else {
            openRequests.append(request)
        }
        if request.state != .open, !wasClosed { onClosed([request.id], []) }
        if let session = request.sessionID { feeds[session]?.requestsChanged() }
        return true
    }

    // MARK: - The saved index

    /// At most this many rows are saved.
    private static let savedRows = 500

    private func saveIndexSoon() {
        linkWork.indexIsDirty = true
        guard linkWork.indexTimer == nil, let env else { return }
        linkWork.indexTimer = Task { [weak self] in
            await env.sleep(2)
            self?.linkWork.indexTimer = nil
            self?.writeIndex()
        }
    }

    private func writeIndex() {
        guard linkWork.indexIsDirty, !linkWork.isRemoved, let bridge, let savedAt else { return }
        linkWork.indexIsDirty = false
        let snapshot = IndexSnapshot(bridgeID: bridge.bridgeID, cursor: indexCursor, savedAt: savedAt, bridge: bridge, agents: agents,
                                     sessions: Array(sessions.prefix(ComputerStore.savedRows)), projects: projects, status: status)
        guard let data = try? Storage.encoder().encode(Stored(snapshot)) else { return }
        let file = Storage.index(id)
        afterFiling { try? await $0.write(data, to: file) }
    }

    private func removeFiles() {
        let index = Storage.index(id), folder = "feeds/\(Storage.safe(id.rawValue))/"
        afterFiling { files in
            try? await files.remove(index)
            for feed in (try? await files.list(.cache, prefix: folder)) ?? [] { try? await files.remove(StoredFile(.cache, feed.path)) }
        }
    }

    func afterFiling(_ work: @escaping @Sendable (any FileStore) async -> Void) {
        guard let files = env?.files else { return }
        let last = linkWork.filing
        linkWork.filing = Task {
            await last?.value
            await work(files)
        }
    }
}

private extension FeedEvent {
    /// The event can say what became of a message the bridge had queued.
    var concernsTheOutbox: Bool {
        switch self {
        case .session, .turn: true
        case .item(let item): if case .user = item.content { true } else { false }
        case .textDelta, .position, .lost, .reset: false
        }
    }
}
