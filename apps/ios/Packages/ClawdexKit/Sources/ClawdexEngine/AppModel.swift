import ClawdexDomain
import Foundation
import Observation

/// What the root view shows at launch.
public enum LaunchState: Sendable, Equatable {
    /// Files are being read. Shown for less than a frame in practice: the launch screen stays.
    case loading
    /// No computer paired and nothing to import.
    case firstRun
    /// Data of the old app was imported just now. The Import screen shows what came over.
    case imported(ImportReport)
    case ready
}

/// The scene's phase, as the app passes it on.
public enum AppPhase: Sendable, Equatable { case active, inactive, background }

/// An answer chosen on a notification ("Allow once", "Reject") that has not reached the computer yet.
public struct PushAnswer: Sendable, Equatable {
    public enum State: Sendable, Equatable {
        /// Waiting for the computer: the thread shows the ring and "Allowing once… waiting for studio-mac".
        case waiting
        /// It was not sent. The card, when it is there, shows this sentence above its choices.
        case failed(String)
    }
    public var ref: SessionRef
    public var request: RequestID
    public var allow: Bool
    public var state: State
    public init(ref: SessionRef, request: RequestID, allow: Bool, state: State = .waiting) {
        self.ref = ref
        self.request = request
        self.allow = allow
        self.state = state
    }
}

/// A short message above the composer or at the top of home: "Back online · 1 queued message sent."
public struct AppBanner: Sendable, Equatable {
    public enum Tone: Sendable { case good, trouble }
    public var title: String
    public var text: String
    public var tone: Tone
    public init(title: String, text: String, tone: Tone = .trouble) {
        self.title = title
        self.text = text
        self.tone = tone
    }
}

/// A row of the Archived list.
public struct ArchivedRow: Identifiable, Equatable, Sendable {
    public var ref: SessionRef
    public var summary: SessionSummary
    public var computerName: String
    public init(ref: SessionRef, summary: SessionSummary, computerName: String) {
        self.ref = ref
        self.summary = summary
        self.computerName = computerName
    }
    public var id: SessionRef { ref }
}

/// The root object. The app makes exactly one and puts it into the environment.
@MainActor @Observable public final class AppModel {
    public let env: AppEnvironment
    public let router = Router()
    public let settings = SettingsStore()
    public let drafts = DraftStore()
    public let prompts = PromptStore()
    public let pins = PinStore()
    public let outbox = OutboxStore()
    public let home = HomeStore()
    public package(set) var launch = LaunchState.loading
    /// Paired computers in pairing order. At most 8.
    public package(set) var computers: [ComputerStore] = []
    public package(set) var phoneOnline = true
    /// Low Data Mode is on: the computers send growing text less often.
    package var phoneSavesData = false
    /// Sample sessions are shown: the "Sample" pill sits beside the title.
    public package(set) var isSample = false
    /// The old app's settings were found at launch but none of its pairings could be read: First run shows
    /// `LegacyImport.lostPairingNote` above its actions. Set by `start()`; pairing a computer clears it.
    public package(set) var lostPairing = false
    /// How many waiting messages went with a list of computers that could not be read.
    package var lostMessages = 0
    /// What first run says about an earlier pairing that is gone. Nil: there was none.
    public var lostNote: String? {
        lostPairing ? LegacyImport.lostPairingNote + (lostMessages > 0 ? " " + Wording.neverSent(lostMessages) : "") : nil
    }
    public package(set) var pushAuthorization = PushAuthorization.notDetermined
    public package(set) var banner: AppBanner?
    /// What the tip jar offers. Empty until `loadTips()` answered, and when the store has none.
    public package(set) var tips: [TipProduct] = []
    /// The Archived list, newest first. Filled by `loadArchived()`; nil while the first answer is on its way.
    public package(set) var archived: [ArchivedRow]?
    /// True when the rating prompt should be shown now (`ReviewRules.isDue`). The view asks the system and calls `reviewAsked()`.
    public package(set) var reviewDue = false
    /// Set while an answer from a notification is on its way or could not be sent. Cleared when the request closes or
    /// the person answers on the card.
    public package(set) var pushAnswer: PushAnswer?
    package var changesStores: [String: ChangesStore] = [:]
    /// The timers of `saveSoon`, one per file.
    @ObservationIgnored package var saveTimers: [StoredFile: Task<Void, Never>] = [:]
    /// The sessions `drain` has a call in flight for: one call per session at a time.
    @ObservationIgnored package var draining: Set<SessionRef> = []
    /// The last scene phase still being handled; the next one waits for it.
    @ObservationIgnored package var phaseWork: Task<Void, Never>?
    /// The state of this model's extension files. Each struct is declared in its file (`OutboxDrain.swift`,
    /// `AppLaunch.swift`, `AppLife.swift`, `AppImport.swift`, `AppComputers.swift`, `AppPush.swift`,
    /// `AppSessions.swift`, `ChangesActions.swift`), which alone adds fields to it, so a file never needs a new
    /// stored property here.
    @ObservationIgnored var drainWork = DrainWork()
    @ObservationIgnored var launchWork = LaunchWork()
    @ObservationIgnored var lifeWork = LifeWork()
    @ObservationIgnored var importWork = ImportWork()
    @ObservationIgnored var computersWork = ComputersWork()
    @ObservationIgnored var pushWork = PushWork()
    @ObservationIgnored var sessionsWork = SessionsWork()
    @ObservationIgnored var changesWork = ChangesWork()
    /// Demo only: something that keeps happening after launch (text that streams). Set by a demo scene.
    package var demoScript: (@MainActor () async -> Void)?

    public init(env: AppEnvironment) {
        self.env = env
        home.now = env.now
        outbox.changed = { [weak self] in self?.outboxChanged() }
        settings.changed = { [weak self] in
            if let self { home.onlyStartedHere = settings.value.onlyStartedHere }
            self?.saveSoon(Storage.settings)
            self?.rederiveFeeds()
        }
        drafts.changed = { [weak self] in self?.saveSoon(Storage.drafts) }
        prompts.changed = { [weak self] in self?.saveSoon(Storage.prompts) }
        pins.changed = { [weak self] in
            self?.saveSoon(Storage.pins)
            self?.refreshHome()
        }
    }

    /// After every change of the outbox, in this order: sessions that exist only as a waiting first message get their
    /// rows (`ComputerStore.pending`, newest first), every feed derives its rows again, home is rebuilt, the file is
    /// saved, and what can go out is sent.
    package func outboxChanged() {
        for store in computers {
            store.pending = outbox.entries.filter { $0.computer == store.id }.compactMap(Outbox.placeholder)
                .sorted { $0.lastActivityAt > $1.lastActivityAt }
        }
        rederiveFeeds()
        refreshHome()
        saveSoon(Storage.outbox)
        drain()
    }

    /// Derives the rows of every feed again: the outbox, or a setting that rows depend on, changed.
    package func rederiveFeeds() {
        for store in computers { for feed in store.feeds.values { feed.rederive() } }
    }

    /// "Start" on a first message that waits for the person because the phone could not show how its session starts
    /// (`Outbox.start` answered `.ask`). Rule: the plan counts as shown from now on (`modeShown`), the entry waits
    /// again, and the next drain creates the session with the plan's options.
    public func startHeld(_ id: String) {
        guard let index = outbox.entries.firstIndex(where: { $0.id == id }), outbox.entries[index].create != nil else { return }
        outbox.entries[index].create?.modeShown = true
        outbox.retry(id)
    }

    /// "Edit" on a message the bridge holds in its queue. A queued message cannot be changed in place, so it is taken
    /// out of the queue and written again. Rule: `EditQueue(.remove)` first; only when that call removed the message
    /// does it come back: through `editWaiting` when it also waits in this phone's outbox (its files come back with
    /// it), else its text goes into the composer in front of what is there. When the message had already left the
    /// queue nothing changes. Returns the sentence to show when nothing came back.
    @discardableResult public func editQueued(_ item: QueueItemID, in ref: SessionRef) async -> String? {
        guard let store = computer(ref.computer), let feed = feed(ref), let queued = feed.head.queue.first(where: { $0.id == item }) else { return nil }
        do {
            guard try await store.call(EditQueue(session: ref.session, edit: .remove(item))).removed else { return Wording.alreadyStarted }
        } catch {
            return Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: store.computer.name).text
        }
        if let id = queued.clientMessageID, outbox.entries.contains(where: { $0.id == id }) {
            await editWaiting(id)
        } else {
            let rest = feed.composer.text.trimmingCharacters(in: .whitespacesAndNewlines)
            feed.composer.restore(text: rest.isEmpty ? queued.text : queued.text + "\n\n" + rest, attachments: feed.composer.attachments)
        }
        return nil
    }

    /// "Delete" on a message the bridge holds in its queue; without `item` "Clear", which empties the queue. Rule: once the
    /// bridge took a message out, it leaves this phone's outbox too. An entry that stayed would be sent again, and come back
    /// as removed by another device. Returns the sentence to show when the message was not removed.
    @discardableResult public func deleteQueued(_ item: QueueItemID? = nil, in ref: SessionRef) async -> String? {
        guard let store = computer(ref.computer), let feed = feed(ref) else { return nil }
        let messages = feed.head.queue.filter { item == nil || $0.id == item }.compactMap(\.clientMessageID)
        do {
            let receipt = try await store.call(EditQueue(session: ref.session, edit: item.map(QueueEdit.remove) ?? .clear))
            if item != nil, !receipt.removed { return Wording.alreadyStarted }
        } catch {
            return Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: store.computer.name).text
        }
        for id in messages { await deleteWaiting(id) }
        return nil
    }

    /// "Trust folder" after `.folderUntrusted`: records the trust on the computer, then repeats what was refused.
    /// `retry` is that repeat: the outbox entry waits again, the feed opens again, or New session reads the agent's
    /// settings again. Returns the sentence to show when the trust could not be recorded.
    @discardableResult public func trustFolder(agent: AgentID, cwd: String, on computer: ComputerID, then retry: @MainActor () async -> Void) async -> String? {
        guard let store = self.computer(computer) else { return "This computer is no longer paired." }
        do {
            _ = try await store.call(TrustFolder(agent: agent, cwd: cwd))
        } catch {
            return Wording.failure(error as? BridgeError ?? BridgeError(.other), agent: store.agent(agent)?.name ?? "The agent", computer: store.computer.name).text
        }
        await retry()
        return nil
    }

    /// "Edit" on a bubble that waits on this phone or failed. The message leaves the outbox and goes back to where it
    /// was written. Rules: its files come back with their bytes; text already in the composer follows after an empty
    /// line. When it was the only message of a session that was never created, New session opens again with the same
    /// computer, folder and text (its files are dropped) and the empty thread closes.
    public func editWaiting(_ id: String) async {
        guard let entry = outbox.withdraw(id) else { return }
        var attachments: [DraftAttachment] = []
        for file in entry.attachments {
            if file.kind == .mention {
                attachments.append(DraftAttachment(id: file.id, kind: .mention, name: file.name, path: file.path))
            } else if let data = try? await env.files.read(Storage.outboxFile(file.id)) {
                attachments.append(DraftAttachment(id: file.id, kind: file.kind, name: file.name, mimeType: file.mimeType, data: data))
                try? await env.files.remove(Storage.outboxFile(file.id))
            }
        }
        if let plan = entry.create, outbox.waiting(for: entry.ref).isEmpty {
            if router.selectedSession == entry.ref { router.popToRoot(.sessions) }
            router.present(.newSession(computer: entry.computer, cwd: plan.cwd, text: entry.text))
            return
        }
        guard let composer = feed(entry.ref)?.composer else { return }
        let rest = composer.text.trimmingCharacters(in: .whitespacesAndNewlines)
        composer.restore(text: rest.isEmpty ? entry.text : entry.text + "\n\n" + rest, attachments: attachments + composer.attachments)
    }

    /// "Delete" on such a bubble: the message and its files are removed. The thread of a session that was never created
    /// closes with its last message.
    public func deleteWaiting(_ id: String) async {
        guard let entry = outbox.withdraw(id) else { return }
        for file in entry.attachments where file.kind != .mention { try? await env.files.remove(Storage.outboxFile(file.id)) }
        if entry.create != nil, outbox.waiting(for: entry.ref).isEmpty, router.selectedSession == entry.ref { router.popToRoot(.sessions) }
    }

    /// The store of a paired computer, by id.
    public func computer(_ id: ComputerID) -> ComputerStore? { computers.first { $0.id == id } }

    /// Makes the store of a paired computer and wires it to this model: its services, and what happens when it changes.
    /// Every real store is made here (launch, import, pairing); demo scenes make bare stores.
    package func makeStore(_ computer: Computer) -> ComputerStore {
        let store = ComputerStore(computer)
        store.env = env
        store.savesData = phoneSavesData
        store.onChange = { [weak self, weak store] in
            guard let self, let store else { return }
            self.refreshHome()
            self.settle(store)
            self.drain()
            self.followRun(on: store)
        }
        store.linkWork.onDeleted = { [weak self] in self?.forgetMessages(of: $0, on: computer.id) }
        store.onHello = { [weak self, weak store] hello in
            guard let self, let store else { return }
            self.afterHandshake(store, hello)
        }
        store.onClosed = { [weak self] requests, sessions in self?.clearDelivered(requests: requests, sessions: sessions) }
        store.onFeedCreated = { [weak self] feed in self?.wire(feed) }
        return store
    }

    /// A request closed or a session was seen: their notifications leave Notification Centre, so nobody answers
    /// from a notification what is already answered.
    package func clearDelivered(requests: [RequestID], sessions: [SessionID]) {
        guard let push = env.push, !(requests.isEmpty && sessions.isEmpty) else { return }
        Task { await push.removeDelivered(requests: requests, sessions: sessions) }
    }

    /// Gives a new feed what is this phone's own: its draft, saving the draft as the person types, and the outbox.
    package func wire(_ feed: SessionFeed) {
        let key = DraftStore.key(feed.ref)
        feed.composer.text = drafts.text(for: key)
        feed.composer.onTextChange = { [weak self] text in self?.drafts.set(text, for: key) }
        let ref = feed.ref
        feed.submit = { [weak self] text, attachments, intent in
            guard let self else { return "Messages cannot be sent in this state." }
            return await self.enqueue(text: text, attachments: attachments, intent: intent, to: ref)
        }
        feed.waiting = { [weak self] in self?.outbox.waiting(for: ref) ?? [] }
        feed.runEnded = { [weak self] failed in self?.runEndedOnScreen(failed: failed) }
        feed.settings = { [weak self] in self?.settings.value ?? AppSettings() }
        feed.isReviewed = { [weak self] in
            guard let router = self?.router, router.tab == .sessions, case .changes(let reviewed, _, _)? = router.changes else { return false }
            return reviewed == ref
        }
    }

    /// Takes a new message into the outbox. Rules: `Outbox.refusal` is asked first and nothing is written when it refuses;
    /// the bytes of every attachment are written to `outbox-files/<attachment id>` before the entry is added, so an entry
    /// never points at bytes that are not on disk; the entry's id is new (`env.newID()`) and is the client message id on
    /// every try. `create` is set for the first message of a session that does not exist yet; `ref.session` is then the
    /// client session id (also from `env.newID()`). Returns the sentence to show when the message was not taken.
    package func enqueue(text: String, attachments: [DraftAttachment], intent: SendIntent = .auto, to ref: SessionRef,
                         create: NewSessionPlan? = nil) async -> String? {
        let files = attachments.map {
            OutboxAttachment(id: $0.id, kind: $0.kind, name: $0.name, mimeType: $0.mimeType, bytes: $0.data?.count ?? 0, path: $0.path)
        }
        if let refusal = Outbox.refusal(adding: files, to: outbox.entries) { return refusal }
        for attachment in attachments {
            guard let data = attachment.data else { continue }
            do { try await env.files.write(data, to: Storage.outboxFile(attachment.id)) } catch { return "\(attachment.name) could not be saved on this phone." }
        }
        var entry = OutboxEntry(id: env.newID(), computer: ref.computer, session: ref.session, create: create, text: text, attachments: files,
                                createdAt: env.now())
        entry.intent = intent
        return outbox.add(entry)
    }

    /// Gives the composer of New session its draft, and saves the draft as the person types. `text` is what the sheet was
    /// opened with; a draft that waits follows it after an empty line.
    public func wireNewSession(_ composer: ComposerModel, text: String?) {
        let key = DraftStore.newSessionKey
        composer.onTextChange = { [weak self] text in self?.drafts.set(text, for: key) }
        guard !composer.hasDraft else { return }
        composer.text = [text ?? "", drafts.text(for: key)].filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    /// The feed of a session, made on first use. Nil when the computer or the session is unknown.
    public func feed(_ ref: SessionRef) -> SessionFeed? { computer(ref.computer)?.feed(ref.session) }

    /// The button of a home notice, and of home's state for a computer that cannot be reached. Rule, by the action
    /// `Wording.link` gives the notice's failure: Retry connects now; Pair again opens pairing; Update bridge opens
    /// that computer's update sheet; every other action opens the computer's page, which holds the rest (the command
    /// to copy, the App Store button, the checks).
    public func act(on notice: HomeNotice) {
        switch Wording.link(notice.failure, computer: notice.computerName).action {
        case .retry: computer(notice.id)?.retryNow()
        case .pairAgain: router.present(.pairing(.scan))
        case .updateBridge: router.present(.bridgeUpdate(notice.id))
        default:
            router.open(computer: notice.id)
        }
    }

    /// A tap on a tab: in the dock, in the sidebar's foot bar, or its shortcut. With exactly one computer paired the
    /// Computers tab opens on that computer (`Router.select`).
    public func select(_ tab: RootTab) {
        router.select(tab, onlyComputer: computers.count == 1 ? computers.first?.id : nil)
    }

    /// The Changes store of a session and scope, made on first use.
    public func changes(_ ref: SessionRef, scope: ChangeScope) -> ChangesStore {
        let key = "\(ref)#\(scope)"
        if let store = changesStores[key] { return store }
        let store = ChangesStore(ref: ref, scope: scope)
        store.perform = { [weak self, weak store] action in
            guard let self, let store else { return }
            await self.performChanges(action, in: store)
        }
        store.viewedChanged = { [weak self, weak store] in
            guard let self, let store else { return }
            self.saveViewed(of: store)
        }
        changesStores[key] = store
        return store
    }

    /// Runs the demo scene's script, if it has one. The app calls it once after launch; it does nothing in a real launch.
    public func runDemoScript() async { await demoScript?() }

    /// The one way scene phases reach the model. Phases are handled one after the other, in the order they arrive, so
    /// a short trip to the background can never close the links after the return.
    public func phaseChanged(_ phase: AppPhase) {
        let previous = phaseWork
        phaseWork = Task { [weak self] in
            await previous?.value
            switch phase {
            case .active: await self?.becameActive()
            case .background: await self?.enteredBackground()
            case .inactive: break
            }
        }
    }

    /// Renames a computer on this phone only. An empty name is ignored.
    public func rename(_ id: ComputerID, to name: String) {
        guard let store = computer(id), !name.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        store.computer.name = name.trimmingCharacters(in: .whitespaces)
        saveSoon(Storage.computers)
        refreshHome()
    }

    /// A `clawdex://` link was opened: a pairing link presents the pairing card; anything else is ignored.
    public func open(_ url: URL) {
        guard case .offer(let offer)? = env.parsePairing(url.absoluteString) else { return }
        router.show(.pairing(.offer(offer)))
    }

    /// Reads the tip jar's products into `tips`. Without a store (the demo) `tips` stays as it is.
    public func loadTips() async {
        guard let store = env.tips else { return }
        tips = await store.products()
    }

    /// Buys one tip. Without a store the outcome is a failure with its sentence.
    public func buyTip(_ id: String) async -> TipOutcome { await env.tips?.buy(id) ?? .failed("Purchases are not available.") }

    /// A run ended in the thread on screen. `reviewDue` turns true when `ReviewRules.isDue` says so.
    package func runEndedOnScreen(failed: Bool) {
        guard !failed, ReviewRules.isDue(foregroundSeconds: settings.value.foregroundSeconds, askedAt: settings.value.reviewAskedAt,
                                         runFinishedOnScreen: true) else { return }
        reviewDue = true
    }

    /// The system was asked for a rating: records the date, so it is never asked again.
    public func reviewAsked() {
        reviewDue = false
        settings.value.reviewAskedAt = env.now()
    }

    /// "Mark all as seen" in home's filter menu: every Done and Failed row becomes quiet, on every computer that is online.
    public func markAllSeen() async {
        for store in computers where store.isOnline {
            await store.markSeen(store.sessions.filter { $0.unread && ($0.phase == .idle || $0.phase == .failed) }.map(\.id))
        }
    }

    /// The Import screen's "Continue". When the report asks the approvals question (`needsAccessChoice`), `access` must be
    /// the person's answer (`.ask`, `.auto` or `.full`): without one the call does nothing and the screen stays.
    public func finishImport(access: AccessTier?) {
        if case .imported(let report) = launch, report.needsAccessChoice {
            guard let access, access == .ask || access == .auto || access == .full else { return }
            settings.value.newSessionAccess = access
        }
        launch = computers.isEmpty ? .firstRun : .ready
    }

    /// Plain text for "Copy diagnostics": app version, iOS version, and per computer the bridge version, link state and
    /// last failure. Never a token, a path or a message.
    public func diagnostics() -> String {
        (["Clawdex \(env.appVersion)"] + computers.map { "\($0.computer.name): bridge \($0.bridge?.version ?? "unknown"), \($0.link)" }).joined(separator: "\n")
    }

    /// Rebuilds the home list's inputs from the computers and the outbox. Called by the engine after every index change.
    package func refreshHome() {
        home.sources = computers.map { store in
            HomeSource(computer: store.computer, isOnline: store.rowsAreCurrent, savedAt: store.savedAt, agents: store.agents,
                       sessions: store.pending + store.sessions, waitingOnPhone: outbox.counts(for: store.id), openRequests: store.openRequests,
                       pinned: pins.sessions(of: store.id),
                       isConnecting: store.link == .connecting(attempt: 1) || (store.isOnline && store.agents.contains(where: \.isListing)))
                .with(unconfirmed: store.unconfirmed)
        }
        home.notices = computers.compactMap { store in
            let saved = store.sessions.isEmpty ? nil : store.savedAt
            switch store.link {
            case .waiting(let retryAt, let cause):
                return HomeNotice(id: store.id, computerName: store.computer.name, failure: cause, savedAt: saved, retryAt: retryAt == .distantFuture ? nil : retryAt)
            case .blocked(let cause):
                return HomeNotice(id: store.id, computerName: store.computer.name, failure: cause, savedAt: saved)
            case .idle, .connecting, .online:
                return nil
            }
        }
        home.computerTrouble = !home.notices.isEmpty || computers.contains { store in
            store.agents.contains { $0.problem != nil }
        }
    }
}
