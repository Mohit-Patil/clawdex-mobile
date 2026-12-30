import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct DrainWork {
    /// "Back online" is shown: the messages that waited for the computer, and how many of them it took since.
    var waited: Set<String> = []
    var sent = 0
    /// Counts the banners, so only the last one's timer takes it away.
    var banner = 0
    /// Counts refusals shown, so that a newer one stays its full time.
    var refusals = 0
    /// Sessions that are being asked what became of a message the bridge had queued before it restarted.
    var asking: Set<SessionRef> = []
}

/// Sending what waits in the outbox, and keeping the outbox in step with what a computer shows.
extension AppModel {
    /// Sends what `Outbox.ready` names for the computers whose `isOnline` is true: per entry the uploads
    /// (each answer goes into `OutboxAttachment.upload`; `.uploadNotFound` clears them, so Retry uploads again), then
    /// `CreateSession` or `SendMessage`, then what the receipt or the failure says (design 6.4). One call per session
    /// at a time (`draining`); safe to call at any moment. An attachment whose bytes are no longer on the phone fails
    /// the entry with "An attachment of this message is no longer on this phone." and no action. A `CreateSession`
    /// answer without a receipt counts as started. An entry that `Outbox.isStale` names is not sent: it fails with
    /// its sentence under a new id. Before `CreateSession` the entry passes `Outbox.start`, with the agent's controls
    /// read just then (`LoadControls`) when the plan did not show how the session starts; an `.ask` fails the entry
    /// with its copy and writes the options it names into the entry's plan, so "Start" creates the session with
    /// what the bubble said. Every entry that goes out is marked `tried`. A `.removed` receipt gives the entry a new
    /// id (`OutboxStore.renew`). When a failure leaves the entry `.waiting` while the link is still up (a timeout, a
    /// bridge that is shutting down), the link is dropped with `.lost(.timedOut)`, so the next try follows the next
    /// handshake. After a receipt that says the computer took a message: `askAboutNotificationsIfDue()`.
    package func drain() {
        // A link that broke is still shown as online for a moment; only a live one can send.
        let online = Set(computers.filter { $0.isOnline && $0.liveLink != nil }.map(\.id))
        let ready = Outbox.ready(outbox.entries, online: online).filter { !draining.contains($0.ref) }
        guard !ready.isEmpty else { return }
        for entry in ready {
            draining.insert(entry.ref)
            edit(entry.id) { $0.state = .sending }
        }
        outboxChanged()
        for entry in ready { Task { await send(entry) } }
    }

    /// What this model does after a computer's handshake; the store has applied the hello before it calls. In this
    /// order: `computers.json` is saved (the store may have learned its bridge id or moved an address to the front);
    /// when another paired computer has the same bridge id, the two are merged (`mergeComputers`); entries of this
    /// computer that were `.sending` wait again; when `hello.isNewInstance`, `Outbox.afterBridgeRestart` marks what
    /// the bridge had queued as unconfirmed, and every session that has such an entry and no feed on screen is opened
    /// once and left again, so `settle` can decide; `settle`; the outbox is drained; `registerPush(with:)`.
    package func afterHandshake(_ store: ComputerStore, _ hello: Hello) {
        saveSoon(Storage.computers)
        for index in outbox.entries.indices where outbox.entries[index].computer == store.id && outbox.entries[index].state == .sending {
            outbox.entries[index].state = .waiting
        }
        if hello.isNewInstance { outbox.entries = Outbox.afterBridgeRestart(outbox.entries, computer: store.id) }
        if let twin = computers.first(where: { $0.id != store.id && $0.computer.bridgeID == hello.bridge.bridgeID }) {
            // The computer that stays connects anew, and its handshake does the rest.
            let isFirst = computers.first { $0.id == store.id || $0.id == twin.id }?.id == store.id
            Task { await mergeComputers(isFirst ? twin.id : store.id, into: isFirst ? store.id : twin.id) }
            return
        }
        if store.linkWork.wasAway {
            drainWork.waited = Set(outbox.entries.filter { $0.computer == store.id && $0.state == .waiting }.map(\.id))
            drainWork.sent = 0
            showBackOnline()
        }
        for session in Set(outbox.entries.filter { $0.computer == store.id && $0.state == .unconfirmed }.map(\.session)) {
            Task { await askWhatBecame(of: session, on: store) }
        }
        settle(store)
        outboxChanged() // saves what changed here, and drains
        Task { await registerPush(with: store) }
    }

    /// Brings the outbox in step with what the computer shows (`Outbox.afterSessionState`). For a session whose feed
    /// was opened: `started` from the feed's turns and user items, `queued` from its head's queue. For a session
    /// without a feed: an entry the bridge had queued whose row reports nothing queued waits again, so the bridge is
    /// asked what became of it. An entry the rule ends is removed.
    package func settle(_ store: ComputerStore) {
        var changed = false
        for entry in outbox.entries where entry.computer == store.id && (entry.state == .queuedOnBridge || entry.state == .unconfirmed) {
            let next: OutboxEntry.State?
            if let feed = store.feeds[entry.session], feed.isCurrent, feed.state.head.history != .loading {
                next = Outbox.afterSessionState(entry, started: SentMessages.ids(feed.state.turns, feed.state.items),
                                                queued: Set(feed.state.head.queue.compactMap(\.clientMessageID)))
            } else if entry.state == .queuedOnBridge, let row = store.session(entry.session), row.queued == 0 {
                next = .waiting
            } else {
                continue
            }
            changed = settle(entry, as: next) || changed
        }
        if changed { outboxChanged() }
    }

    /// Gives an entry the state the computer showed; nil removes it with its files. True when that changed something.
    private func settle(_ entry: OutboxEntry, as next: OutboxEntry.State?) -> Bool {
        guard next != entry.state else { return false }
        if let next { edit(entry.id) { $0.state = next } } else { drop(entry) }
        return true
    }

    /// Opens a session whose thread is not in use, only to learn what became of its unconfirmed messages.
    private func askWhatBecame(of session: SessionID, on store: ComputerStore) async {
        let ref = SessionRef(computer: store.id, session: session), link = store.linkNumber
        func isInUse() -> Bool { store.feeds[session]?.isInUse ?? false } // such a feed opens by itself, and settles then
        guard !isInUse(), drainWork.asking.insert(ref).inserted else { return }
        defer { drainWork.asking.remove(ref) }
        for _ in 0..<5 {
            guard store.linkNumber == link, let opening = try? await store.call(OpenSession(session: session)), !isInUse() else { return }
            _ = try? await store.call(LeaveSession(session: session))
            // While the bridge still reads the session, a message that is missing may have run all the same.
            if opening.head.history == .loading {
                await env.sleep(2)
                continue
            }
            let started = SentMessages.ids(opening.turns, opening.items), queued = Set(opening.head.queue.compactMap(\.clientMessageID))
            var changed = false
            for entry in outbox.entries where entry.ref == ref {
                changed = settle(entry, as: Outbox.afterSessionState(entry, started: started, queued: queued)) || changed
            }
            if changed { outboxChanged() }
            return
        }
    }

    // MARK: - One message

    /// Sends one entry that `drain` marked, then lets the next one of its session go.
    private func send(_ entry: OutboxEntry) async {
        guard let store = computer(entry.computer) else { return finish(entry.ref) }
        let link = store.linkNumber
        do {
            guard let entry = try await prepared(entry, on: store) else { return finish(entry.ref) }
            edit(entry.id) { $0.tried = true }
            saveSoon(Storage.outbox) // known on disk too: after a day this id must not be sent again by itself
            let message = Outbox.message(for: entry)
            if let plan = entry.create {
                let created = try await store.call(CreateSession(clientSessionID: entry.session.rawValue, agent: plan.agent, cwd: plan.cwd,
                                                                 options: plan.options, first: message))
                move(entry.ref, to: created, on: store)
                took(entry.id, created.receipt)
            } else {
                took(entry.id, try await store.call(SendMessage(session: entry.session, message: message, intent: entry.intent, force: entry.force)))
            }
            if !store.computer.isSample { Task { await askAboutNotificationsIfDue() } }
        } catch {
            let error = error as? BridgeError ?? BridgeError(.other)
            if error.code == .notFound, entry.create == nil, isDeleted(entry.session, on: store) { forgetMessages(of: [entry.session], on: store.id) }
            let agent = entry.create?.agent ?? store.session(entry.session)?.agentID
            let next = Outbox.afterFailure(error, agent: agent.flatMap(store.agent)?.name ?? "The agent", computer: store.computer.name)
            edit(entry.id) {
                $0.state = next
                if error.code == .uploadNotFound { for index in $0.attachments.indices { $0.attachments[index].upload = nil } }
            }
            // The next try follows a handshake, so a computer that does not answer is not asked in a loop.
            if next == .waiting, store.liveLink != nil, store.linkNumber == link { store.handle(.lost(.timedOut)) }
        }
        finish(entry.ref)
    }

    /// Everything that comes before the message itself: is it still safe to send, may its session start, are its files
    /// on the computer. Nil: the entry failed and says why, or the person took it back.
    private func prepared(_ entry: OutboxEntry, on store: ComputerStore) async throws -> OutboxEntry? {
        if Outbox.isStale(entry, now: env.now(), lifetime: (store.bridge?.limits ?? BridgeLimits()).messageIDLifetime) {
            return failAnew(entry.id, FailureCopy(text: "This message waited too long to be sent again by itself.", action: .retry))
        }
        if let plan = entry.create, !plan.modeShown {
            var controls: SessionControls?
            do { controls = try await store.call(LoadControls(agent: plan.agent, cwd: plan.cwd)) } catch let error as BridgeError {
                switch error.code {
                case .offline, .timeout, .shuttingDown, .folderUntrusted: throw error
                default: break
                }
            }
            let start = Outbox.start(plan, controls: controls, wanted: settings.value.newSessionAccess, agent: store.agent(plan.agent)?.name ?? "The agent",
                                     computer: store.computer.name)
            if case .ask(let copy, let options) = start {
                edit(entry.id) {
                    $0.create?.options = options
                    $0.state = .failed(copy)
                }
                return nil
            }
        }
        for file in entry.attachments where file.kind != .mention && file.upload == nil {
            guard let data = try? await env.files.read(Storage.outboxFile(file.id)) else {
                edit(entry.id) { $0.state = .failed(FailureCopy(text: "An attachment of this message is no longer on this phone.", action: .none)) }
                return nil
            }
            let upload = try await store.call(UploadFile(id: UploadID(file.id), name: file.name, mimeType: file.mimeType, data: data))
            edit(entry.id) { entry in
                if let index = entry.attachments.firstIndex(where: { $0.id == file.id }) { entry.attachments[index].upload = upload.id }
            }
            // The message names this path: its picture is on the phone already.
            if let path = upload.path { await store.keepOwn(data, at: path) }
        }
        return outbox.entries.first { $0.id == entry.id }
    }

    /// The computer answered. No receipt (a created session without one) counts as started.
    private func took(_ id: String, _ receipt: SendReceipt?) {
        guard let entry = outbox.entries.first(where: { $0.id == id }) else { return }
        switch receipt.map(Outbox.afterReceipt) ?? nil {
        case nil: drop(entry)
        case .failed(let copy)?: return _ = failAnew(id, copy)
        case let next?: edit(id) { $0.state = next }
        }
        if drainWork.waited.remove(id) != nil {
            drainWork.sent += 1
            showBackOnline()
        }
    }

    /// The bridge created the session: its real id replaces the phone's own in the entries, the draft, the pins and the
    /// routes. The new feed is made last, so it finds its draft and its waiting messages.
    private func move(_ old: SessionRef, to created: SessionCreated, on store: ComputerStore) {
        let new = SessionRef(computer: old.computer, session: created.opening.summary.id)
        for index in outbox.entries.indices where outbox.entries[index].ref == old {
            outbox.entries[index].session = new.session
            outbox.entries[index].create = nil
        }
        guard old != new else { return _ = store.adopt(created) }
        let from = DraftStore.key(old), to = DraftStore.key(new)
        let text = drafts.text(for: from)
        drafts.set("", for: from)
        if !text.isEmpty { drafts.set(text, for: to) }
        if let index = pins.keys.firstIndex(of: from) {
            pins.keys[index] = to
            pins.changed()
        }
        let written = store.feeds[old.session]?.composer.attachments ?? []
        store.adopt(created, replacing: old.session)
        if !written.isEmpty { store.feed(new.session)?.composer.restore(text: text, attachments: written) }
        router.replace(old, with: new)
    }

    private func finish(_ ref: SessionRef) {
        draining.remove(ref)
        outboxChanged()
    }

    private func edit(_ id: String, _ body: (inout OutboxEntry) -> Void) {
        guard let index = outbox.entries.firstIndex(where: { $0.id == id }) else { return }
        body(&outbox.entries[index])
    }

    /// Fails an entry whose id cannot be used again: the next try is a new message.
    private func failAnew(_ id: String, _ copy: FailureCopy) -> OutboxEntry? {
        edit(id) { $0.state = .failed(copy) }
        outbox.renew(id, as: env.newID(), now: env.now())
        return nil
    }

    /// Sessions were deleted: what still waited for them can never be sent and has no thread to show it.
    func forgetMessages(of sessions: [SessionID], on computer: ComputerID) {
        let gone = outbox.entries.filter { $0.computer == computer && sessions.contains($0.session) }
        guard !gone.isEmpty else { return }
        gone.forEach(drop)
        outboxChanged()
    }

    /// Whether "not found" for a message means that its session was deleted (`IndexRules.isGone`).
    private func isDeleted(_ session: SessionID, on store: ComputerStore) -> Bool {
        store.session(session).map { IndexRules.isGone($0, agents: store.agents) } ?? store.agents.allSatisfy(\.isListed)
    }

    func drop(_ entry: OutboxEntry) {
        outbox.entries.removeAll { $0.id == entry.id }
        let files = entry.attachments.filter { $0.kind != .mention }.map { Storage.outboxFile($0.id) }
        if !files.isEmpty { Task { [env] in for file in files { try? await env.files.remove(file) } } }
    }

    /// Says over every screen why something did not start. It leaves after 6 s.
    public func showRefusal(_ sentence: String) {
        banner = AppBanner(title: sentence, text: "")
        drainWork.refusals += 1
        let mine = drainWork.refusals
        Task {
            await env.sleep(6)
            if drainWork.refusals == mine, banner?.tone == .trouble { banner = nil }
        }
    }

    /// "Back online", with the number of messages that went out since. It leaves 2 s after its last change.
    private func showBackOnline() {
        let sent = drainWork.sent
        banner = AppBanner(title: Wording.backOnline, text: sent == 0 ? "" : "\(Wording.count(sent, "queued message")) sent.", tone: .good)
        drainWork.banner += 1
        let mine = drainWork.banner
        Task {
            await env.sleep(2)
            guard drainWork.banner == mine else { return }
            if banner?.tone == .good { banner = nil }
            drainWork.waited = []
        }
    }
}

private enum SentMessages {
    /// The client message ids of what the computer started.
    static func ids(_ turns: [Turn], _ items: [Item]) -> Set<String> {
        Set(turns.compactMap(\.clientMessageID) + items.compactMap { item in
            if case .user(let message) = item.content { message.clientMessageID } else { nil }
        })
    }
}
