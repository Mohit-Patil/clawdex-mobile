import ClawdexDomain
import Foundation
import Observation

/// One paired computer: its connection, its agents and its session index. One instance per computer for the life of the app.
@MainActor @Observable public final class ComputerStore: Identifiable {
    public package(set) var computer: Computer
    /// The connection as the UI shows it: trouble appears 0.8 s late, recovery at once, and a failure stays while a new try runs (`TroubleDelay`).
    public package(set) var link = LinkState.idle { didSet { watchFirstAttempt(from: oldValue) } }
    /// A new try runs after the failure in `link`.
    public package(set) var isRetrying = false
    /// The first attempt has taken longer than `firstAttemptGrace`.
    private var firstAttemptIsLate = false
    @ObservationIgnored private var firstAttempt = 0
    public package(set) var bridge: BridgeInfo?
    public package(set) var agents: [Agent] = []
    /// The index, newest activity first.
    public package(set) var sessions: [SessionSummary] = []
    /// Rows of `sessions` that the computer has not confirmed since its bridge restarted: their agent's list has not
    /// been read yet (`IndexRules`). They are drawn as saved copies, and "not found" is not final for them.
    public package(set) var unconfirmed: Set<SessionID> = []
    /// Sessions that exist only on this phone so far: their first message waits in the outbox (`Outbox.placeholder`).
    /// `AppModel` rebuilds this list from the outbox; a handshake never touches it. Home and threads show them like others.
    public package(set) var pending: [SessionSummary] = []
    /// Folders that have sessions, newest first. Saved, and read again after a handshake.
    public package(set) var projects: [Project] = []
    /// Every open request on this computer, also for sessions that are not on screen, and sign-ins.
    /// A request that is not open is never replaced by one that is.
    public package(set) var openRequests: [Request] = []
    /// When the index was last in step with the computer.
    public package(set) var savedAt: Date?
    /// Version and update state, from the bridge. Saved. Nil until the first answer.
    public package(set) var status: BridgeStatus?
    /// True while the index has older rows on the computer.
    public package(set) var hasMoreSessions = false
    /// Progress of "Update the bridge" for a bridge that is too old to connect, when one runs.
    public package(set) var legacyUpdate: BridgeUpdateStep?
    /// Git's status per folder, kept current by the bridge while a session of that folder is open.
    public package(set) var git: [String: ChangeSet] = [:]
    /// Web servers found on the computer by `findPreviews()`.
    public package(set) var previews: [PreviewSuggestion] = []
    /// The agents' settings for new sessions, by `controlsKey`. Shown at once, then refreshed.
    package var controlsCache: [String: SessionControls] = [:]
    package var feeds: [SessionID: SessionFeed] = [:]
    /// The phone is in Low Data Mode. Set by `AppModel`.
    package var savesData = false
    package var liveLink: (any BridgeLink)?
    /// The services this store connects and saves with. Set by `AppModel.makeStore`; nil in demo scenes, which connect nothing.
    package var env: AppEnvironment?
    /// Called after every change of `link`, `bridge`, `agents`, `sessions` or `openRequests`. `AppModel` rebuilds home,
    /// settles the outbox and drains it. This store saves its own index and feeds; it never touches the phone's own files.
    package var onChange: @MainActor () -> Void = {}
    /// Called as the last step of `perform(.open)` after a handshake that passed (`AppModel.afterHandshake`).
    package var onHello: @MainActor (Hello) -> Void = { _ in }
    /// Told when requests closed (answered anywhere, or withdrawn) and when sessions were seen, so their delivered
    /// notifications can go (`AppModel.clearDelivered`).
    package var onClosed: @MainActor (_ requests: [RequestID], _ sessions: [SessionID]) -> Void = { _, _ in }
    /// The store's running work, owned by `perform`: the open attempt, the reader of the link's events, the retry
    /// timer, and the timer for what is shown 0.8 s late.
    @ObservationIgnored package var opening: Task<Void, Never>?
    @ObservationIgnored package var reader: Task<Void, Never>?
    @ObservationIgnored package var retryTimer: Task<Void, Never>?
    @ObservationIgnored package var troubleTimer: Task<Void, Never>?
    @ObservationIgnored package var trouble = TroubleDelay()
    /// Called once for every feed this store makes. `AppModel.wire` gives the feed its draft and its way into the outbox.
    package var onFeedCreated: @MainActor (SessionFeed) -> Void = { _ in }
    /// This computer's connection as a pure machine. Only `handle` changes it. When the computer's addresses change,
    /// `AppModel` stops the connection, replaces the machine and starts again.
    package var machine: ConnectionMachine
    /// A random number in -1...1 for the retry delay. Tests pass `{ 0 }`.
    package var jitter: @Sendable () -> Double = { Double.random(in: -1...1) }
    /// What the next handshake sends as `resume`: from the last hello, or from the saved index.
    package var indexCursor: Cursor?
    /// The state of this store's extension files. Each struct is declared in its file (`LinkPerform.swift`,
    /// `LinkActions.swift`), which alone adds fields to it, so a file never needs a new stored property here.
    @ObservationIgnored var linkWork = LinkWork()
    @ObservationIgnored var actionWork = LinkActionWork()

    public nonisolated let id: ComputerID

    public init(_ computer: Computer) {
        self.computer = computer
        id = computer.id
        machine = ConnectionMachine(endpointCount: computer.endpoints.count)
    }

    public var isOnline: Bool { link.isOnline }
    /// How long a first attempt keeps the saved rows as current.
    public nonisolated static let firstAttemptGrace = 2.0
    /// Home draws this computer's rows as current, not as a saved copy. Rule: true while the link is online, idle or in
    /// the first `firstAttemptGrace` seconds of its first attempt; false after them and once an attempt failed (waiting,
    /// blocked, or connecting again). So a launch and a return to the app do not move the rows twice, and a computer that
    /// does not answer shows no old "Needs you" as if it were true now.
    public var rowsAreCurrent: Bool {
        switch link {
        case .online, .idle: true
        case .connecting(let attempt): attempt <= 1 && !firstAttemptIsLate
        case .waiting, .blocked: false
        }
    }
    private func watchFirstAttempt(from old: LinkState) {
        guard link != old else { return }
        firstAttempt += 1
        firstAttemptIsLate = false
        guard case .connecting(let attempt) = link, attempt <= 1, let env else { return }
        let mine = firstAttempt
        Task { [weak self] in
            await env.sleep(ComputerStore.firstAttemptGrace)
            guard let self, self.firstAttempt == mine else { return }
            self.firstAttemptIsLate = true
            self.onChange()
        }
    }
    /// Whether the bridge says it has a feature. False until the first handshake.
    public func has(_ feature: BridgeFeature) -> Bool { bridge?.features.contains(feature) ?? false }
    /// An agent of this computer, by id.
    public func agent(_ id: AgentID) -> Agent? { agents.first { $0.id == id } }
    /// A session's row by id: from the index, or one that waits to be created.
    public func session(_ id: SessionID) -> SessionSummary? { sessions.first { $0.id == id } ?? pending.first { $0.id == id } }

    /// Sends one call over the live link. Throws `BridgeError(.offline)` when there is none.
    public func call<C: BridgeCall>(_ call: C) async throws -> C.Reply {
        guard let liveLink else { throw BridgeError(.offline, message: "\(computer.name) cannot be reached.") }
        return try await liveLink.call(call)
    }

    /// The feed of a session in the index, made on first use. Nil for an id the index does not hold.
    public func feed(_ session: SessionID) -> SessionFeed? {
        if let feed = feeds[session] { return feed }
        guard let summary = self.session(session) else { return nil }
        let feed = SessionFeed(ref: SessionRef(computer: id, session: session), summary: summary)
        feed.computer = self
        wire(feed.composer, cwd: summary.cwd) { [weak feed] in feed?.head.commands ?? [] }
        feeds[session] = feed
        onFeedCreated(feed)
        feed.rederive() // messages that wait on the phone show before anything was read
        return feed
    }

    /// Connects a composer to this computer: file search for mentions under `cwd`, the commands to offer, the recorder,
    /// and transcription on the computer. New session calls it whenever its computer or folder changes.
    public func wire(_ composer: ComposerModel, cwd: String, commands: @escaping @MainActor () -> [SlashCommand] = { [] }) {
        composer.searchFiles = { [weak self] query in
            (try? await self?.call(SearchFiles(cwd: cwd, query: query, limit: ComposerRules.mentionResults))) ?? []
        }
        composer.commands = commands
        composer.recorder = env?.recorder
        composer.transcribe = { [weak self] audio in
            guard let self else { throw BridgeError(.offline) }
            let id = UploadID(self.env?.newID() ?? UUID().uuidString.lowercased())
            do {
                let upload = try await self.call(UploadFile(id: id, name: "voice.m4a", mimeType: audio.mimeType, data: audio.data))
                return try await self.call(Transcribe(audio: upload.id))
            } catch let error as BridgeError where error.code == .transcriptionUnavailable {
                self.bridge?.features.remove(.voice) // the microphone hides until the next handshake offers it again
                throw error
            }
        }
        if let env {
            composer.now = env.now
            composer.sleep = env.sleep
        }
    }

    /// Takes a copy the bridge just made (`ForkSession`) into the index. The link is not subscribed to it: its feed
    /// opens it when the thread comes on screen. Returns the copy's address.
    @discardableResult public func adopt(_ copied: SessionCopied) -> SessionRef {
        let summary = copied.summary
        if let index = sessions.firstIndex(where: { $0.id == summary.id }) { sessions[index] = summary } else { sessions.insert(summary, at: 0) }
        onChange()
        return SessionRef(computer: id, session: summary.id)
    }

    /// Takes a session the bridge just created into the index and makes its feed, filled from the reply.
    /// `clientID` is the id the phone used until now (the outbox entry's session): the feed kept under it is dropped;
    /// the caller moves the draft and the route. Returns the session's address.
    @discardableResult public func adopt(_ created: SessionCreated, replacing clientID: SessionID? = nil) -> SessionRef {
        let summary = created.opening.summary
        if let index = sessions.firstIndex(where: { $0.id == summary.id }) { sessions[index] = summary } else { sessions.insert(summary, at: 0) }
        if let clientID, clientID != summary.id {
            feeds.removeValue(forKey: clientID)
            pending.removeAll { $0.id == clientID }
        }
        let feed = self.feed(summary.id)
        feed?.state.apply(created.opening)
        feed?.rederive()
        onChange()
        return SessionRef(computer: id, session: summary.id)
    }

    /// The open sign-in of an agent, if one runs.
    public func signIn(for agent: AgentID) -> Request? { openRequests.first { $0.agentID == agent && $0.isSignIn && $0.state == .open } }

    /// "Retry" on a banner, and "Check connection" in the menu.
    public func retryNow() { handle(.retryNow) }

    /// The one way into this computer's connection: feeds the event to `machine` and carries out the effects.
    /// `AppModel` sends `.start`, `.stop`, `.phoneOffline` and `.retryNow`; the store sends itself `.opened`, `.lost` and
    /// `.retryDue`. Design 6.2.
    package func handle(_ event: ConnectionEvent) {
        perform(machine.handle(event, now: env?.now() ?? Date(), jitter: jitter()))
    }

    /// What an update or a restart of the bridge would stop, or a restart or sign-out of one agent (`agent` set):
    /// runs in progress, open requests and queued messages, from the index. The sentence is `Wording.stops`.
    public func activeWork(agent: AgentID? = nil) -> (runs: Int, requests: Int, queued: Int) {
        let rows = sessions.filter { agent == nil || $0.agentID == agent }
        return (rows.filter { $0.activeTurnID != nil }.count, rows.reduce(0) { $0 + $1.openApprovals + $1.openQuestions }, rows.reduce(0) { $0 + $1.queued })
    }

    /// "Mark as seen" on a Done or Failed row: clears `unread` without opening the session. Failures are ignored; the
    /// row then stays as it is.
    public func markSeen(_ sessions: [SessionID]) async {
        for session in sessions { _ = try? await call(MarkSeen(session: session)) }
    }

    /// Fills this store from `index/<computer>.json`, so home shows saved rows before any link is up. Called once at
    /// launch, before `.start`. Rules: a file that does not decode, has another version, or belongs to another bridge than
    /// the one this computer was paired with is deleted and nothing is shown.
    package func restore() async {
        guard let env else { return }
        let file = Storage.index(id)
        guard let data = try? await env.files.read(file) else { return }
        guard let stored = try? Storage.decoder().decode(Stored<IndexSnapshot>.self, from: data), stored.v == 1,
              computer.bridgeID == nil || computer.bridgeID == stored.data.bridgeID else {
            try? await env.files.remove(file)
            return
        }
        bridge = stored.data.bridge
        agents = stored.data.agents
        sessions = stored.data.sessions
        savedAt = stored.data.savedAt
        indexCursor = stored.data.cursor
        projects = stored.data.projects ?? []
        status = stored.data.status
        onChange()
    }

    /// One folder for "Other folder…". Nil lists the bridge's root.
    public func folder(_ path: String?) async throws -> FolderListing { try await call(ListFolder(path: path)) }

    /// Clones a repository into a new folder inside `parent`. Returns the new folder's path, or the failure to show
    /// (Git's own words as its detail). The folder picker then opens the new folder.
    public func clone(url: String, into parent: String?, name: String) async -> (path: String?, failure: FailureCopy?) {
        do {
            let result = try await call(CloneRepository(url: url, parent: parent, name: name))
            if result.ok, let path = result.path { return (path, nil) }
            return (nil, FailureCopy(text: "Git could not clone this repository.", action: .copyDetails, detail: result.output))
        } catch {
            return (nil, Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: computer.name))
        }
    }

    /// The key of `controlsCache`: agent and folder.
    package static func controlsKey(_ agent: AgentID, _ cwd: String) -> String { "\(agent.rawValue)\n\(cwd)" }

    /// The agent's settings for a session that does not exist yet, as last read. Nil until `loadControls` answered once.
    public func controls(agent: AgentID, cwd: String) -> SessionControls? { controlsCache[ComputerStore.controlsKey(agent, cwd)] }

    /// Shows the saved settings for a new session in `cwd` first, then reads the agent's and keeps them. Returns what to show when it failed: for
    /// a folder that has to be trusted first, the files that ask for it and the action "Trust folder".
    @discardableResult public func loadControls(agent: AgentID, cwd: String) async -> FailureCopy? {
        let key = ComputerStore.controlsKey(agent, cwd), file = "controls \(key)"
        if controlsCache[key] == nil, let saved = await kept(file), let controls = try? Storage.decoder().decode(SessionControls.self, from: saved), controlsCache[key] == nil {
            controlsCache[key] = controls
        }
        do {
            let fresh = try await call(LoadControls(agent: agent, cwd: cwd))
            if controlsCache[key] != fresh, let data = try? Storage.encoder().encode(fresh) { Task { await keep(data, as: file) } }
            controlsCache[key] = fresh
            return nil
        } catch {
            return Wording.failure(error as? BridgeError ?? BridgeError(.other), agent: self.agent(agent)?.name ?? "The agent", computer: computer.name)
        }
    }

    /// The answer to `OpenSession` names every open request of its session: they replace the ones held for it.
    /// A request that is no longer among them closed while the phone was away, and is reported through `onClosed`.
    package func replaceRequests(of session: SessionID, with requests: [Request]) {
        let fresh = Set(requests.map(\.id))
        let closed = openRequests.filter { $0.sessionID == session && !fresh.contains($0.id) }.map(\.id)
        openRequests = openRequests.filter { $0.sessionID != session } + requests
        if !closed.isEmpty { onClosed(closed, []) }
        onChange()
        feeds[session]?.requestsChanged()
    }

    /// Files of a demo, which has no computer.
    @ObservationIgnored public var sampleFiles: [String: Data] = [:]

    /// Looks for web servers on the computer and puts them into `previews`.
    public func findPreviews() async {
        previews = (try? await call(FindPreviews())) ?? previews
    }

    /// Opens a preview of a web server on the computer. The reply's `url` is opened in Safari.
    public func openPreview(_ targetURL: String) async throws -> WebPreview { try await call(OpenPreview(targetURL: targetURL)) }
}

/// How a computer's session index is kept in step. The bridge answers a hello before it has asked its agents, so
/// right after a bridge restart the index it sends can lack sessions that exist.
public enum IndexRules {
    /// The index after a hello. `held`: the rows on the phone. Returns the rows, newest activity first, and the ids
    /// among them that the computer has not confirmed. Rules:
    /// - a hello that holds only changes (`replacesIndex` false) inserts or replaces rows by id and drops `removed`;
    ///   what was unconfirmed before stays so, less the rows that arrived;
    /// - a whole index replaces the rows, with one exception: rows the phone held of agents whose list the bridge
    ///   has not read (`Agent.isListed` false) stay, unconfirmed. Their absence says nothing.
    public static func merge(_ hello: Hello, into held: [SessionSummary], unconfirmed: Set<SessionID> = []) -> (rows: [SessionSummary], unconfirmed: Set<SessionID>) {
        var rows: [SessionID: SessionSummary] = [:]
        var open = unconfirmed
        if hello.replacesIndex {
            let unlisted = Set(hello.agents.filter { !$0.isListed }.map(\.id))
            let kept = held.filter { unlisted.contains($0.agentID) }
            for row in kept { rows[row.id] = row }
            open = Set(kept.map(\.id))
        } else {
            for row in held { rows[row.id] = row }
            for id in hello.removed { rows[id] = nil }
        }
        for row in hello.sessions {
            rows[row.id] = row
            open.remove(row.id)
        }
        return (sorted(Array(rows.values)), open.intersection(rows.keys))
    }

    /// An agent list arrived. Rule: the unconfirmed rows of every agent that is listed now are dropped. The bridge
    /// sends an agent's rows before it reports the agent as listed, so what is still unconfirmed then does not exist.
    public static func settle(_ rows: [SessionSummary], unconfirmed: Set<SessionID>, agents: [Agent]) -> (rows: [SessionSummary], unconfirmed: Set<SessionID>) {
        let listed = Set(agents.filter(\.isListed).map(\.id))
        let gone = Set(rows.filter { unconfirmed.contains($0.id) && listed.contains($0.agentID) }.map(\.id))
        return (rows.filter { !gone.contains($0.id) }, unconfirmed.subtracting(gone))
    }

    /// Whether "not found" for a session is final. Rule: only when its agent's list has been read; else the saved
    /// copy stays on screen and the session is opened again after the next agent list.
    public static func isGone(_ session: SessionSummary, agents: [Agent]) -> Bool {
        agents.first { $0.id == session.agentID }?.isListed ?? true
    }

    /// Newest activity first; rows with the same time by id, so the order is the same on every device.
    public static func sorted(_ rows: [SessionSummary]) -> [SessionSummary] {
        rows.sorted { $0.lastActivityAt == $1.lastActivityAt ? $0.id.rawValue < $1.id.rawValue : $0.lastActivityAt > $1.lastActivityAt }
    }
}
