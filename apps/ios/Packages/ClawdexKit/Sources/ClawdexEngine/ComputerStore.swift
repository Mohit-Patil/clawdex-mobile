import ClawdexDomain
import Foundation
import Observation

/// One paired computer: its connection, its agents and its session index. One instance per computer for the life of the app.
@MainActor @Observable public final class ComputerStore: Identifiable {
    public package(set) var computer: Computer
    /// The connection as the UI shows it: trouble appears 0.8 s late, recovery at once.
    public package(set) var link = LinkState.idle
    public package(set) var bridge: BridgeInfo?
    public package(set) var agents: [Agent] = []
    /// The index, newest activity first.
    public package(set) var sessions: [SessionSummary] = []
    /// Sessions that exist only on this phone so far: their first message waits in the outbox (`Outbox.placeholder`).
    /// `AppModel` rebuilds this list from the outbox; a handshake never touches it. Home and threads show them like others.
    public package(set) var pending: [SessionSummary] = []
    /// Folders that have sessions, newest first. Loaded after every handshake.
    public package(set) var projects: [Project] = []
    /// Every open request on this computer, also for sessions that are not on screen, and sign-ins.
    /// A request that is not open is never replaced by one that is.
    public package(set) var openRequests: [Request] = []
    /// When the index was last in step with the computer.
    public package(set) var savedAt: Date?
    /// Version and update state, from the bridge. Nil until the first answer.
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
    package var liveLink: (any BridgeLink)?
    /// The services this store connects and saves with. Set by `AppModel.makeStore`; nil in demo scenes, which connect nothing.
    package var env: AppEnvironment?
    /// Called after every change of `link`, `bridge`, `agents`, `sessions` or `openRequests`. `AppModel` rebuilds home,
    /// settles the outbox and drains it. This store saves its own index and feeds; it never touches the phone's own files.
    package var onChange: @MainActor () -> Void = {}
    /// Called after a hello was applied, that is after every handshake that passed. `AppModel` registers for push, fails
    /// the messages a restarted bridge lost (`Outbox.afterBridgeRestart` when `isNewInstance`), sends presence and drains
    /// the outbox.
    package var onHello: @MainActor (Hello) -> Void = { _ in }
    /// Called once for every feed this store makes. `AppModel.wire` gives the feed its draft and its way into the outbox.
    package var onFeedCreated: @MainActor (SessionFeed) -> Void = { _ in }
    /// This computer's connection as a pure machine. Only `handle` changes it. When the computer's addresses change,
    /// `AppModel` stops the connection, replaces the machine and starts again.
    package var machine: ConnectionMachine
    /// A random number in -1...1 for the retry delay. Tests pass `{ 0 }`.
    package var jitter: @Sendable () -> Double = { Double.random(in: -1...1) }
    /// What the next handshake sends as `resume`: from the last hello, or from the saved index.
    package var indexCursor: Cursor?

    public nonisolated let id: ComputerID

    public init(_ computer: Computer) {
        self.computer = computer
        id = computer.id
        machine = ConnectionMachine(endpointCount: computer.endpoints.count)
    }

    public var isOnline: Bool { link.isOnline }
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
            let upload = UploadID(self.env?.newID() ?? UUID().uuidString.lowercased())
            _ = try await self.call(UploadFile(id: upload, name: "voice.m4a", mimeType: audio.mimeType, data: audio.data))
            return try await self.call(Transcribe(audio: upload))
        }
        if let env {
            composer.now = env.now
            composer.sleep = env.sleep
        }
    }

    /// Takes a session the bridge just created (or forked) into the index and makes its feed, filled from the reply.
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

    /// Carries out what the machine asked for. `.open(endpoint)`: open a link to that address with its token from the
    /// Keychain and `indexCursor`; when it answers, apply the hello and send `.opened`; when it fails, send `.lost` with
    /// the failure's class. `.close`: close the live link; its waiting calls fail with `.offline`. `.schedule(after)`:
    /// send `.retryDue` after that many seconds. `.cancelSchedule`: drop that timer. Afterwards `link` follows
    /// `machine.state` through `TroubleDelay`, and `onChange()` is called.
    package func perform(_ effects: [ConnectionEffect]) {
        // Seam body. The links piece implements it.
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
        onChange()
    }

    /// The Earlier shelf reached its end: loads the next page of the index.
    public func loadMoreSessions() async {}

    /// Asks the computer for sessions that match `query` and merges them into `sessions`, so that home's search also
    /// finds sessions older than the index the phone holds.
    public func search(_ query: String) async {}

    /// Rename, archive or unarchive, or one of the agent's settings, for a session by id (it need not be open).
    /// Returns the sentence to show when it failed.
    @discardableResult public func changeSession(_ session: SessionID, _ change: SessionChange) async -> String? { nil }

    /// Deletes a session on the computer. Returns the sentence to show when it failed.
    @discardableResult public func deleteSession(_ session: SessionID) async -> String? { nil }

    /// Refresh, sign in, sign out, restart. The new state arrives in `agents` and `openRequests`.
    /// Returns the sentence to show on failure.
    @discardableResult public func changeAgent(_ agent: AgentID, _ action: AgentAction) async -> String? { nil }

    /// Updates or restarts the bridge. A bridge that is too old to connect is asked over the old contract; progress is
    /// then in `legacyUpdate`, else in `status`.
    public func changeBridge(_ action: BridgeAction) async {}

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

    /// Reads the agent's settings for a new session in `cwd` and keeps them. Returns the sentence to show when it failed.
    @discardableResult public func loadControls(agent: AgentID, cwd: String) async -> String? {
        do {
            controlsCache[ComputerStore.controlsKey(agent, cwd)] = try await call(LoadControls(agent: agent, cwd: cwd))
            return nil
        } catch {
            return Wording.failure(error as? BridgeError ?? BridgeError(.other), agent: self.agent(agent)?.name ?? "The agent", computer: computer.name).text
        }
    }

    /// A file's bytes by its path on the computer, from the image cache or the computer.
    public func file(_ path: String) async -> Data? { try? await call(FetchFile(path: path)) }

    /// Looks for web servers on the computer and puts them into `previews`.
    public func findPreviews() async {
        previews = (try? await call(FindPreviews())) ?? previews
    }

    /// Opens a preview of a web server on the computer. The reply's `url` is opened in Safari.
    public func openPreview(_ targetURL: String) async throws -> WebPreview { try await call(OpenPreview(targetURL: targetURL)) }
}
