import ClawdexDomain
import ClawdexText
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedLifeWork {
    /// Counts opens and what ends them (a lost link, a dropped feed). An answer to an earlier open is ignored.
    var attempt = 0
    var isOpening = false
    /// The computer answered the open on this link, so its events follow the state. False again when the link is gone.
    var isSubscribed = false
    /// When the live text was given up because nobody looks at the thread any more. Nil: it was not, or it is back.
    var leftAt: Date?
    var leaveTimer: Task<Void, Never>?
    /// The computer answered on this link, also with a refusal: nothing is asked again by itself.
    var isAnswered = false
    /// The open answered "not found" before the agent's list was read.
    var waitsForList = false
    /// Events that arrived while an open is on its way. The answer and the events after it can reach the main actor in
    /// either order.
    var early: [FeedEvent] = []
    /// Rises with every thread that is shown: the highest is the most recent. 0: never shown, or dropped since.
    var shown = 0
    var isDirty = false
    var saveTimer: Task<Void, Never>?
    /// The write of a feed that was dropped. Coming back waits for it, then reads the file.
    var lastWrite: Task<Void, Never>?
    var hasFile = false
    var flushing: Set<ItemID> = []
    /// Edits whose first lines were asked for.
    var previewed: Set<ItemID> = []
}

/// A session's feed from the moment its thread shows to the moment it leaves: opening, staying current, saving.
extension SessionFeed {
    /// The thread came on screen (`isOnScreen` turns true): show saved rows at once, give a request card that is
    /// already there its arrival time (`requestsChanged()`), tell the computer that the session was seen
    /// (`markSeen()`), then subscribe (`OpenSession` with the cursor the phone holds). The answer goes through
    /// `FeedState.apply`, its requests through `ComputerStore.replaceRequests`; then the store's `onChange` is
    /// called, which settles the outbox. `load` afterwards: `.live`; `.gone` when the computer answers that the
    /// session does not exist and its agent's list has been read (`IndexRules.isGone`), else the saved copy stays
    /// and the feed opens again after the next agent list; for any other error the catalogue's copy, in `.failed` when
    /// nothing is saved and else in `.saved`.
    public func appear() async {
        isOnScreen = true
        lifeWork.leaveTimer?.cancel()
        lifeWork.leaveTimer = nil
        guard !rowsAreScripted, let computer else { return }
        lifeWork.shown = 1 + (computer.feeds.values.map(\.lifeWork.shown).max() ?? 0)
        if !lifeWork.isSubscribed {
            await lifeWork.lastWrite?.value
            if !holdsContent { await readSnapshot() }
            if let row = computer.session(ref.session), !lifeWork.isSubscribed { state.summary = row }
        }
        requestsChanged()
        Task { await markSeen() } // opening does not wait for its answer
        guard isOnScreen, !lifeWork.isSubscribed, load != .gone else { return }
        // It exists only on this phone until its first message was sent: there is nothing to open.
        if isOnlyHere { return load = .live }
        if holdsContent {
            // Without a saved time the state came with a session this phone just made: it is current.
            if load == .idle { load = computer.isOnline ? .live : .saved(at: now) }
        } else {
            load = .loading
        }
        if computer.isOnline {
            await open()
        } else if !holdsContent {
            await giveUpWhenOffline()
        }
    }

    /// Events of this session arrived, in wire order (`LinkEvent.feed`; the store calls this). Each goes through
    /// `FeedState.apply`. Then, once for the batch: text deltas grow the item's `LiveText`, made on its first delta
    /// and released when the item settles; a structural change derives the rows, and so does a delta that began or ended a
    /// block (`LiveText.append` and `flush` say so); a position is stored; lost frames
    /// open the session again with its cursor, a reset empties turns, items and cursors and opens it without one.
    /// A run that ends while the thread is on screen is reported (`runEnded`) and seen (`markSeen()`).
    package func apply(_ events: [FeedEvent]) {
        if lifeWork.isOpening { return lifeWork.early += events }
        guard lifeWork.isSubscribed || (load == .live && lifeWork.leftAt == nil) else { return }
        let wasUnread = summary.unread
        var derives = false, changed = false, ended: TurnState?, reopens: Bool?
        for event in events {
            if case .textDelta(let id, let output, let offset, let text) = event {
                changed = true
                derives = grow(id, output: output, offset: offset, text: text) || derives
                continue
            }
            if case .turn(let turn) = event, turn.isSettled, state.turns.contains(where: { $0.id == turn.id && !$0.isSettled }) { ended = turn.state }
            if case .item(let item) = event { arrives(item) }
            switch state.apply(event) {
            case .structure: derives = true; changed = true
            case .textOnly, .none: break
            case .reopen(let withCursor): reopens = withCursor
            }
            if case .item(let item) = event { settleText(of: item.id) }
            if reopens != nil { break } // what follows belongs to a state the phone does not have
        }
        if changed { lifeWork.isDirty = true }
        if derives {
            if load == .loading, !state.items.isEmpty { load = .live }
            rederive()
            saveSoon()
            readPreview()
        }
        if let reopens {
            if !reopens {
                // The rows stay until the answer brings the new ones, so the thread does not go blank in between.
                state.turns = []
                state.items = []
                state.earlier = nil
                state.cursor = nil
                state.cut = nil
                state.incomplete = []
                live = [:]
            }
            lifeWork.isSubscribed = false
            lifeWork.isOpening = true
            Task { await open() }
        }
        guard isOnScreen else { return }
        if let ended { runEnded(ended != .completed) }
        if ended != nil || (summary.unread && !wasUnread) { Task { await markSeen() } }
    }

    /// The computer's link is gone (the store calls this): `load` becomes `.saved(at: now)`, rows and live text stay.
    package func linkLost() {
        lifeWork.attempt += 1
        lifeWork.isOpening = false
        lifeWork.isSubscribed = false
        lifeWork.isAnswered = false
        lifeWork.early = []
        switch load {
        case .live where !isOnlyHere: load = .saved(at: lifeWork.leftAt ?? now)
        case .saved(let at, _?): load = .saved(at: at)
        case .loading: load = .failed(offlineCopy)
        default: break
        }
    }

    /// Opens the session again when somebody looks at it (the store calls this); every other one opens when its thread
    /// shows. After a handshake, without the session's cursors when `dropCursors` (the bridge restarted), and after an agent's list
    /// was read when an earlier open answered "not found".
    package func reopen(dropCursors: Bool = false) async {
        if dropCursors {
            state.cursor = nil
            state.earlier = nil
            state.cut = nil
        }
        guard !rowsAreScripted, isOnScreen || isReviewed(), load != .gone, !isOnlyHere, let computer else { return }
        if !dropCursors {
            guard !lifeWork.isOpening, !lifeWork.isSubscribed else { return }
            guard !lifeWork.isAnswered || (lifeWork.waitsForList && IndexRules.isGone(summary, agents: computer.agents)) else { return }
        }
        if !holdsContent { load = .loading }
        await open()
    }

    /// The thread left the screen (`isOnScreen` turns false). After `leavesAfter` seconds the computer stops sending its text;
    /// its row in the list still says how it stands. The three most recent sessions stay in memory.
    public func disappear() async {
        isOnScreen = false
        guard !rowsAreScripted, let computer else { return }
        leaveSoon()
        let recent = computer.feeds.values.filter { $0.lifeWork.shown > 0 }.sorted { $0.lifeWork.shown > $1.lifeWork.shown }
        for feed in recent.dropFirst(SessionFeed.keptFeeds) where !feed.isOnScreen { await feed.drop() }
    }

    /// Writes `feeds/<computer>/<session>.json` (`FeedSnapshot.trimmed`) when the feed changed since the last write.
    /// The feed calls it at most every 5 s after a structural change; `ComputerStore.saveNow` calls it when the app
    /// leaves the front.
    package func saveSnapshot() async {
        guard lifeWork.isDirty, let write = snapshotWrite() else { return }
        await write()
    }

    // MARK: - Opening

    /// How many of the threads shown last stay in memory.
    private static let keptFeeds = 3
    /// So a look at the list and back costs nothing.
    package static let leavesAfter = 10.0
    private var now: Date { computer?.env?.now() ?? Date() }
    private var isOnlyHere: Bool { computer?.pending.contains { $0.id == ref.session } ?? false }
    private var holdsContent: Bool { !state.items.isEmpty || !state.turns.isEmpty || state.cursor != nil }
    private var offlineCopy: FailureCopy { Wording.failure(BridgeError(.offline), computer: computer?.computer.name ?? "the computer") }

    /// Opens the session with the cursor the phone holds. Its own task: a thread that leaves the screen cancels the task
    /// it called `appear()` from, and the subscription must not depend on that.
    private func open() async {
        lifeWork.isOpening = true
        await Task { await self.openNow() }.value
    }

    private func openNow() async {
        guard let computer else { return }
        lifeWork.attempt += 1
        lifeWork.isOpening = true
        lifeWork.waitsForList = false
        let attempt = lifeWork.attempt
        do {
            var opening = try await computer.call(OpenSession(session: ref.session, have: state.cursor, oldest: state.cut))
            if state.cut != nil, !opening.replaces, opening.earlier == nil {
                // The computer no longer knows the place where the saved part begins.
                opening = try await computer.call(OpenSession(session: ref.session))
            }
            guard attempt == lifeWork.attempt else { return }
            opened(opening, on: computer)
        } catch {
            guard attempt == lifeWork.attempt else { return }
            refused(error as? BridgeError ?? BridgeError(.other), by: computer)
        }
    }

    private func opened(_ opening: FeedOpening, on computer: ComputerStore) {
        let early = endOpening()
        lifeWork.isSubscribed = true
        lifeWork.leftAt = nil
        lifeWork.isDirty = true
        state.apply(opening)
        live = [:]
        load = state.head.history == .loading && state.items.isEmpty ? .loading : .live
        rederive()
        computer.replaceRequests(of: ref.session, with: opening.requests)
        saveSoon()
        readPreview()
        // Events up to the answer's own position are in the answer already; what comes after them continues it.
        let covered = early.lastIndex { if case .position(let cursor) = $0 { cursor == opening.cursor } else { false } }
        let rest = Array(early.dropFirst(covered.map { $0 + 1 } ?? 0))
        if !rest.isEmpty {
            apply(rest)
            computer.onChange()
        }
        if isOnScreen { Task { await markSeen() } }
    }

    private func refused(_ error: BridgeError, by computer: ComputerStore) {
        _ = endOpening()
        if error.code == .offline { lifeWork.isAnswered = false }
        let copy = Wording.failure(error, agent: computer.agent(summary.agentID)?.name ?? "The agent", computer: computer.computer.name)
        switch error.code {
        case .notFound, .sessionGone:
            guard IndexRules.isGone(summary, agents: computer.agents) else { return lifeWork.waitsForList = true }
            load = .gone
            // After "session gone" the row and its history stay, and with them the messages.
            if error.code == .notFound { computer.linkWork.onDeleted([ref.session]) }
        default:
            guard holdsContent else {
                load = .failed(copy)
                return rederive()
            }
            // A link that is gone is not this session's problem: the connection's own banner says so.
            let problem = error.code == .offline ? nil : copy
            if case .saved(let at, _) = load { load = .saved(at: at, problem: problem) } else { load = .saved(at: lifeWork.leftAt ?? now, problem: problem) }
        }
    }

    /// In step with the computer. A thread that nobody looks at keeps `.live` for its rows and is not.
    var isCurrent: Bool { load == .live && lifeWork.leftAt == nil }
    /// Its thread opens it, or did.
    var isInUse: Bool { isOnScreen || lifeWork.isSubscribed || lifeWork.isOpening }

    private func leaveSoon() {
        guard lifeWork.leaveTimer == nil, let env = computer?.env else { return }
        lifeWork.leaveTimer = Task { [weak self] in
            // Changes follows the folder of its session, so the session under it stays live; nobody tells when it closes.
            repeat { await env.sleep(SessionFeed.leavesAfter) } while !Task.isCancelled && self?.staysLive == true
            guard let self, !Task.isCancelled else { return }
            self.lifeWork.leaveTimer = nil
            await self.leave()
        }
    }

    private var staysLive: Bool { isReviewed() || lifeWork.isOpening }

    /// The computer stops sending the session's text. The phone keeps its rows and its place, so coming back brings only what changed.
    private func leave() async {
        guard lifeWork.isSubscribed else { return }
        lifeWork.isSubscribed = false
        lifeWork.isAnswered = false
        lifeWork.leftAt = now
        _ = try? await computer?.call(LeaveSession(session: ref.session))
    }

    private func endOpening() -> [FeedEvent] {
        lifeWork.isOpening = false
        lifeWork.isAnswered = true
        defer { lifeWork.early = [] }
        return lifeWork.early
    }

    /// Nothing is saved and there is no link. While the first attempt may still pass the thread shows that it loads; the
    /// handshake then opens it.
    private func giveUpWhenOffline() async {
        guard let computer else { return }
        if computer.rowsAreCurrent, let env = computer.env { await env.sleep(ComputerStore.firstAttemptGrace) }
        if load == .loading, !computer.isOnline { load = .failed(offlineCopy) }
    }

    // MARK: - Text that arrives

    /// Applies one text delta to the state and to the item's `LiveText`. Returns true when the rows have to be derived.
    /// A tool's output is no Markdown: its `LiveText` only carries the tail, for the step's detail sheet.
    private func grow(_ id: ItemID, output: Bool, offset: Int, text: String) -> Bool {
        guard let held = item(id)?.text.utf8.count else { return false }
        _ = state.apply(.textDelta(item: id, output: output, offset: offset, text: text))
        guard let item = item(id) else { return false }
        if output {
            guard case .tool(let tool) = item.content else { return false }
            let tail = live[id] ?? LiveText()
            tail.held = tool.outputTail
            if live[id] == nil { live[id] = tail }
            return false
        }
        guard let growing = live[id] else {
            live[id] = LiveText(item.text)
            return true
        }
        let derives = growing.append(FeedState.piece(of: text, offset: offset, held: held), now: now)
        if !growing.held.isEmpty { flushSoon(id) }
        return derives
    }

    /// Text held back for a long open block is drawn at the latest `LiveText.slowInterval` after it came.
    private func flushSoon(_ id: ItemID) {
        guard let env = computer?.env, lifeWork.flushing.insert(id).inserted else { return }
        Task { [weak self] in
            await env.sleep(LiveText.slowInterval)
            guard let self else { return }
            self.lifeWork.flushing.remove(id)
            if self.live[id]?.flush() == true { self.rederive() }
        }
    }

    /// An edit that arrives again can have other files: what was read of it before is void.
    private func arrives(_ item: Item) {
        guard case .tool(let new) = item.content, new.kind == .edit, case .tool(let old)? = self.item(item.id)?.content, old.files != new.files else { return }
        patches = patches.filter { !$0.key.hasPrefix(SessionFeed.patchKey(item.id, "")) }
        previews[item.id] = nil
        lifeWork.previewed.remove(item.id)
    }

    /// A whole item arrived: once it settled its text is read from the state; one that still runs goes on from there.
    private func settleText(of id: ItemID) {
        guard let growing = live[id], let item = item(id) else { return }
        if item.status != .running {
            live[id] = nil
        } else if case .tool(let tool) = item.content {
            growing.held = tool.outputTail
        } else if growing.text != item.text {
            live[id] = LiveText(item.text)
        }
    }

    /// Reads the first lines of the newest edit of the run in progress, once, for the short diff under its step.
    private func readPreview() {
        guard isOnScreen, let running = state.turns.last, !running.isSettled else { return }
        let edits = state.items.reversed().lazy.compactMap { item -> (ItemID, ToolCall)? in
            guard item.turnID == running.id, item.parent == nil, item.status != .pending, case .tool(let tool) = item.content, tool.kind == .edit else { return nil }
            return (item.id, tool)
        }
        guard let (id, tool) = edits.first, let file = tool.files.first, !file.noDiff, lifeWork.previewed.insert(id).inserted else { return }
        Task {
            guard let diff = await patch(of: id, path: file.path), let hunk = UnifiedDiff.parse(diff.text).first?.hunks.first else { return }
            previews[id] = hunk.lines.prefix(5).map { DiffPreviewLine(kind: $0.kind, text: $0.text) }
            rederive()
        }
    }

    // MARK: - The saved copy

    /// The most one file holds, and how many files are kept.
    private static let maxFileBytes = 262_144
    private static let maxFiles = 40

    private func readSnapshot() async {
        guard let computer, let env = computer.env else { return }
        let file = Storage.feed(ref)
        guard let data = try? await env.files.read(file), !holdsContent else { return }
        guard let saved = try? Storage.decoder().decode(Stored<FeedSnapshot>.self, from: data), saved.v == 1,
              computer.computer.bridgeID == nil || computer.computer.bridgeID == saved.data.bridgeID else {
            try? await env.files.remove(file)
            return
        }
        state = saved.data.state
        if saved.data.instanceID != computer.bridge?.instanceID {
            state.cursor = nil
            state.earlier = nil
            state.cut = nil
        }
        load = .saved(at: saved.data.savedAt)
        rederive()
    }

    private func saveSoon() {
        guard lifeWork.saveTimer == nil, let env = computer?.env else { return }
        lifeWork.saveTimer = Task { [weak self] in
            await env.sleep(5)
            self?.lifeWork.saveTimer = nil
            await self?.saveSnapshot()
        }
    }

    /// The write of what the feed holds now. Nil when there is nothing to save, or nothing to save it as.
    private func snapshotWrite() -> (@MainActor () async -> Void)? {
        guard let env = computer?.env, let bridge = computer?.bridge, holdsContent, load != .gone else { return nil }
        lifeWork.isDirty = false
        let snapshot = FeedSnapshot(bridgeID: bridge.bridgeID, instanceID: bridge.instanceID, savedAt: now, state: FeedState(summary: summary))
        guard let data = SessionFeed.encode(state, as: snapshot) else { return nil }
        let file = Storage.feed(ref), isNew = !lifeWork.hasFile
        lifeWork.hasFile = true
        return {
            try? await env.files.write(data, to: file)
            guard isNew, let all = try? await env.files.list(.cache, prefix: "feeds/"), all.count > SessionFeed.maxFiles else { return }
            for old in all.filter({ $0.path != file.path }).sorted(by: { $0.modified < $1.modified }).prefix(all.count - SessionFeed.maxFiles) {
                try? await env.files.remove(StoredFile(.cache, old.path))
            }
        }
    }

    /// The newest part of the state that fits into one file.
    private static func encode(_ state: FeedState, as snapshot: FeedSnapshot) -> Data? {
        var snapshot = snapshot
        snapshot.state = FeedSnapshot.trimmed(state)
        // Long outputs are not encoded just to be thrown away.
        var bytes = 0
        let fitting = snapshot.state.items.reversed().prefix { item in
            bytes += item.text.utf8.count
            if case .tool(let tool) = item.content { bytes += tool.outputTail.utf8.count + (tool.input?.utf8.count ?? 0) }
            return bytes <= maxFileBytes
        }.count
        snapshot.state = snapshot.state.newest(fitting)
        while !snapshot.state.items.isEmpty || !snapshot.state.turns.isEmpty {
            guard let data = try? Storage.encoder().encode(Stored(snapshot)) else { return nil }
            if data.count <= maxFileBytes { return data }
            guard !snapshot.state.items.isEmpty else { return nil }
            snapshot.state = snapshot.state.newest(snapshot.state.items.count / 2)
        }
        return nil
    }

    /// Unsubscribes, writes what is held and lets go of it. The next `appear()` reads it back.
    private func drop() async {
        let wasSubscribed = lifeWork.isSubscribed || lifeWork.isOpening
        let write = lifeWork.isDirty ? snapshotWrite() : nil
        lifeWork.saveTimer?.cancel()
        lifeWork.leaveTimer?.cancel()
        let last = Task { () -> Void in await write?() }
        let attempt = lifeWork.attempt + 1, hasFile = lifeWork.hasFile
        lifeWork = FeedLifeWork()
        lifeWork.attempt = attempt
        lifeWork.hasFile = hasFile
        lifeWork.lastWrite = last
        state = FeedState(summary: summary)
        live = [:]
        patches = [:]
        previews = [:]
        rowLimit = TimelineDeriver.window
        if load != .gone { load = .idle }
        rederive()
        if wasSubscribed { _ = try? await computer?.call(LeaveSession(session: ref.session)) }
        await last.value
    }
}
