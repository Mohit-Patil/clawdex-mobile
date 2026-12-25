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

/// A short message above the composer or at the top of home: "Back online · 1 queued message sent."
public struct AppBanner: Sendable, Equatable {
    public var title: String
    public var text: String
    public init(title: String, text: String) {
        self.title = title
        self.text = text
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
    /// Sample sessions are shown: the "Sample" pill sits beside the title.
    public package(set) var isSample = false
    public package(set) var pushAuthorization = PushAuthorization.notDetermined
    public package(set) var banner: AppBanner?
    /// What the tip jar offers. Empty until `loadTips()` answered, and when the store has none.
    public package(set) var tips: [TipProduct] = []
    /// The Archived list, newest first. Filled by `loadArchived()`; nil while the first answer is on its way.
    public package(set) var archived: [ArchivedRow]?
    /// True when the rating prompt should be shown now (`ReviewRules.isDue`). The view asks the system and calls `reviewAsked()`.
    public package(set) var reviewDue = false
    package var changesStores: [String: ChangesStore] = [:]
    /// Demo only: something that keeps happening after launch (text that streams). Set by a demo scene.
    package var demoScript: (@MainActor () async -> Void)?

    public init(env: AppEnvironment) {
        self.env = env
        home.now = env.now
        outbox.changed = { [weak self] in self?.outboxChanged() }
        settings.changed = { [weak self] in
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

    /// Marks one of the phone's own files as changed. It is written 500 ms after the last change, and at once when the
    /// app leaves the front (`enteredBackground`). Format and caps: design 7.
    package func saveSoon(_ file: StoredFile) {
        // Seam body. The app model piece implements it.
    }

    /// Sends what `Outbox.ready` names: per entry the uploads, then `CreateSession` or `SendMessage`, then what the
    /// receipt or the failure says (design 6.4). One call per session at a time; safe to call at any moment.
    package func drain() {
        // Seam body. The app model piece implements it.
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
        store.onChange = { [weak self] in self?.refreshHome() }
        store.onFeedCreated = { [weak self] feed in self?.wire(feed) }
        return store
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
        feed.settings = { [weak self] in self?.settings.value ?? AppSettings() }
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

    /// The feed of a session, made on first use. Nil when the computer or the session is unknown.
    public func feed(_ ref: SessionRef) -> SessionFeed? { computer(ref.computer)?.feed(ref.session) }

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

    /// Reads storage, imports the old app's data on the first launch, then connects every computer.
    public func start() async {
        // Seam body. The engine piece implements the launch table of the design document.
        launch = computers.isEmpty ? .firstRun : .ready
        refreshHome()
    }

    /// Runs the demo scene's script, if it has one. The app calls it once after launch; it does nothing in a real launch.
    public func runDemoScript() async { await demoScript?() }

    /// The scene became active: reconnect at once, send presence, flush the outbox, refresh the push registration.
    public func becameActive() async {}

    /// The scene went to the background: save everything now; links close 30 s later.
    public func enteredBackground() async {}

    /// A new pairing attempt. The flow adds the computer when the handshake passes.
    public func pairing() -> PairingFlow {
        let flow = PairingFlow()
        flow.parse = env.parsePairing
        return flow
    }

    /// Removes a computer, its token, its caches, its drafts and its waiting messages. Nothing changes on the computer.
    public func forget(_ id: ComputerID) async {
        computers.removeAll { $0.id == id }
        refreshHome()
    }

    /// Renames a computer on this phone only. An empty name is ignored.
    public func rename(_ id: ComputerID, to name: String) {
        guard let store = computer(id), !name.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        store.computer.name = name.trimmingCharacters(in: .whitespaces)
        refreshHome()
    }

    /// Creates a session with its first message and opens it. Works offline: the row shows Queued and the session
    /// starts when the computer is back. Returns nil with `banner` set when it cannot even be queued.
    public func startSession(on computer: ComputerID, plan: NewSessionPlan, text: String, attachments: [DraftAttachment] = []) async -> SessionRef? { nil }

    /// A notification was tapped: open its session with the card in view. Unknown session: open Sessions.
    /// With `push.action` allow or reject: also answer the request with the option id the notification carried, once the
    /// computer is connected; when that fails the card stays open and says why.
    public func open(_ push: PushEvent) async {}

    /// A `clawdex://` link was opened: a pairing link presents the pairing card; anything else is ignored.
    public func open(_ url: URL) {
        guard let offer = env.parsePairing(url.absoluteString) else { return }
        router.present(.pairing(.offer(offer)))
    }

    /// Reads the tip jar's products into `tips`. Without a store (demo, Linux) `tips` stays as it is.
    public func loadTips() async {
        guard let store = env.tips else { return }
        tips = await store.products()
    }

    /// Buys one tip. Without a store the outcome is a failure with its sentence.
    public func buyTip(_ id: String) async -> TipOutcome { await env.tips?.buy(id) ?? .failed("Purchases are not available.") }

    /// The system was asked for a rating: records the date, so it is never asked again.
    public func reviewAsked() {
        reviewDue = false
        settings.value.reviewAskedAt = env.now()
    }

    /// Reads the archived sessions of every computer that is online into `archived`.
    public func loadArchived() async {}

    /// "Look around with sample sessions".
    public func useSamples() {}

    /// The Import screen's "Continue". When the report asks the approvals question (`needsAccessChoice`), `access` must be
    /// the person's answer (`.ask`, `.auto` or `.full`): without one the call does nothing and the screen stays.
    public func finishImport(access: AccessTier?) {
        if case .imported(let report) = launch, report.needsAccessChoice {
            guard let access, access == .ask || access == .auto || access == .full else { return }
            settings.value.newSessionAccess = access
        }
        launch = computers.isEmpty ? .firstRun : .ready
    }

    /// Asks for notification permission (once, after the first message was sent) and registers with every computer.
    public func enableNotifications() async {}

    /// Plain text for "Copy diagnostics": app version, iOS version, and per computer the bridge version, link state and
    /// last failure. Never a token, a path or a message.
    public func diagnostics() -> String {
        (["Clawdex \(env.appVersion)"] + computers.map { "\($0.computer.name): bridge \($0.bridge?.version ?? "unknown"), \($0.link)" }).joined(separator: "\n")
    }

    /// Rebuilds the home list's inputs from the computers and the outbox. Called by the engine after every index change.
    package func refreshHome() {
        home.sources = computers.map { store in
            HomeSource(computer: store.computer, isOnline: store.isOnline, savedAt: store.savedAt, agents: store.agents,
                       sessions: store.pending + store.sessions, waitingOnPhone: outbox.counts(for: store.id), openRequests: store.openRequests,
                       pinned: pins.sessions(of: store.id))
        }
        home.notices = computers.compactMap { store in
            let kind: HomeNotice.Kind? = switch store.link {
            case .blocked(.unauthorized), .blocked(.bridgeHasNoToken): .pairAgain
            case .blocked(.bridgeTooOld): .needsUpdate
            case .waiting(_, .phoneOffline): .phoneOffline
            case .waiting, .blocked: .offline(savedAt: store.savedAt)
            case .idle, .connecting, .online: nil
            }
            return kind.map { HomeNotice(id: store.id, computerName: store.computer.name, kind: $0) }
        }
        home.computerTrouble = !home.notices.isEmpty || computers.contains { store in
            store.agents.contains { $0.problem != nil }
        }
    }
}
