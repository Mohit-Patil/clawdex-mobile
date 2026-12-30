import ClawdexDomain
import Foundation
import Synchronization

/// The computer behind the sample sessions: it answers every call from memory and plays short runs. Nothing runs anywhere.
/// It outlives its links, so what a person did is still there after the app was in the background.
final class SampleWorld: Sendable {
    typealias F = DemoFixtures

    /// The sentence for what only a real computer can do.
    static let refusal = BridgeError(.unsupported, message: "Sample sessions cannot do this. Pair a computer to try it.")

    /// One session with its whole timeline.
    struct Session {
        var summary: SessionSummary
        var head: SessionHead
        var turns: [Turn] = []
        var items: [Item] = []

        mutating func put(_ item: Item) -> FeedEvent {
            var item = item
            if let index = items.firstIndex(where: { $0.id == item.id }) {
                item.seq = items[index].seq
                items[index] = item
            } else {
                item.seq = (items.last?.seq ?? 0) + 1
                items.append(item)
            }
            return .item(item)
        }

        mutating func put(_ turn: Turn) -> FeedEvent {
            if let index = turns.firstIndex(where: { $0.id == turn.id }) { turns[index] = turn } else { turns.append(turn) }
            return .turn(turn)
        }
    }

    private struct State {
        var sessions: [SessionID: Session] = [:]
        var requests: [Request] = []
        var agents: [Agent] = []
        var changes: [String: ChangeSet] = [:]
        /// What became of every message and every new session, by the phone's id: a repeat starts nothing.
        var receipts: [String: SendReceipt] = [:]
        var created: [String: SessionID] = [:]
        /// Sessions that were running from the start and go on once somebody looks.
        var resting: Set<SessionID> = []
        var revision = 0
        var made = 0
        var link: ScriptedLink?

        mutating func newID(_ prefix: String) -> String {
            made += 1
            return "\(prefix)-sample-\(made)"
        }
    }

    private let state: Mutex<State>
    private let instance = UUID().uuidString.lowercased()
    private let now: @Sendable () -> Date
    private let sleep: @Sendable (Double) async -> Void
    private let deviceID: String
    /// Moves the sample world's fixed times to today.
    private let shift: Double

    init(now: @escaping @Sendable () -> Date, sleep: @escaping @Sendable (Double) async -> Void, deviceID: String) {
        self.now = now
        self.sleep = sleep
        self.deviceID = deviceID
        shift = now().timeIntervalSince(F.now)
        var state = State()
        let histories = SampleHistories(shift: shift)
        for summary in F.studioSessions() + F.archivedSessions() { state.sessions[summary.id] = histories.session(summary) }
        state.requests = [F.commandRequest, F.storageQuestion, F.migrateQuestion].map { [shift] request in
            var request = request
            request.createdAt += shift
            return request
        }
        state.resting = Set(state.sessions.values.map(\.summary).filter { $0.phase == .working }.map(\.id))
        state.agents = F.agents.map { [shift] agent in
            var agent = agent
            for index in agent.quota.indices { agent.quota[index].resetsAt? += shift }
            return agent
        }
        state.changes = [
            F.atlas: ChangeSet(cwd: F.atlas, branch: "feature/rate-limits", files: ChangesScenes.files, upstream: "origin/feature/rate-limits"),
            F.storefront: ChangeSet(cwd: F.storefront, branch: "fix/flaky-checkout", files: [ChangedFile(path: "src/checkout/useCheckout.test.ts", additions: 9, deletions: 3)]),
            F.harbor: ChangeSet(cwd: F.harbor, branch: "release/2.4", files: [ChangedFile(path: "Package.resolved", additions: 38, deletions: 38), ChangedFile(path: "Package.swift", additions: 2)]),
        ]
        self.state = Mutex(state)
    }

    // MARK: - Links

    /// Makes `link` the one that hears of changes, and answers with the hello.
    func connect(_ link: ScriptedLink, resume: Cursor?) -> Hello {
        state.withLock { state in
            state.link = link
            var bridge = F.studioBridge
            bridge.instanceID = instance
            return Hello(bridge: bridge, agents: state.agents, sessions: rows(state) { !$0.archived }, openRequests: state.requests.filter { $0.state == .open },
                         cursor: cursor(state), isNewInstance: resume?.fields["instance"] != instance)
        }
    }

    private func cursor(_ state: State) -> Cursor { Cursor(["instance": instance, "revision": "\(state.revision)"]) }

    private func rows(_ state: State, where isWanted: (SessionSummary) -> Bool) -> [SessionSummary] {
        state.sessions.values.map(\.summary).filter(isWanted).sorted { $0.lastActivityAt > $1.lastActivityAt }
    }

    /// Changes one session and tells the link: what `body` answers, then the session's row and head. Nil: no such session.
    @discardableResult private func change(_ id: SessionID, in state: inout State, _ body: (inout Session) -> [FeedEvent]) -> Bool {
        guard var session = state.sessions[id] else { return false }
        let events = body(&session)
        session.summary.queued = session.head.queue.count
        session.head.can.stop = session.summary.activeTurnID != nil
        state.sessions[id] = session
        state.revision += 1
        state.link?.emit(.feed(id, events + [.session(session.summary, session.head), .position(cursor(state))]))
        state.link?.emit(.sessions(changed: [session.summary], removed: [], cursor: cursor(state)))
        return true
    }

    // MARK: - Calls

    /// The answer to a call. Throws `refusal` for what a sample cannot do.
    func answer(_ call: any BridgeCall) throws -> Any {
        switch call {
        case let call as OpenSession: return try open(call.session)
        case is LeaveSession, is SetPresence, is RegisterPush, is TrustFolder, is ReleaseSession, is ClosePreview: return NoReply()
        case is LoadEarlier: return FeedPage()
        case let call as LoadSessions: return list(call)
        case let call as CreateSession: return try create(call)
        case let call as ForkSession: return try copy(call)
        case let call as SendMessage: return try send(call)
        case let call as StopTurn: return stop(call.session)
        case let call as AnswerRequest: return try answerRequest(call)
        case let call as EditQueue: return try editQueue(call)
        case let call as ChangeSession: return try changeSession(call)
        case let call as DeleteSession: return try delete(call.session)
        case let call as MarkSeen: return markSeen(call.session)
        case is LoadControls: return F.controls()
        case let call as LoadBody: return try body(call)
        case let call as ChangeAgent: return try changeAgent(call)
        case is LoadBridgeStatus: return F.studioStatus
        case is ListProjects:
            return F.projects.map { project in
                var project = project
                project.lastActivityAt? += shift
                return project
            }
        case let call as ListFolder: return try folder(call.path)
        case let call as SearchFiles: return files(matching: call)
        case let call as LoadChanges: return try changes(in: call.cwd)
        case let call as LoadFileDiff: return SampleHistories.diff(call.path, in: (try? changes(in: call.cwd))?.files ?? [])
        case let call as RunGit: return try git(call)
        case let call as ListBranches:
            var list = ChangesScenes.branches
            list.current = try changes(in: call.cwd).branch
            return list
        case let call as UploadFile: return UploadedFile(id: call.id)
        case is FindPreviews: return [PreviewSuggestion(targetURL: "http://127.0.0.1:5173", name: "Vite")]
        default: throw SampleWorld.refusal
        }
    }

    private static let gone = BridgeError(.sessionGone, message: "This sample session does not exist.")

    private func open(_ id: SessionID) throws -> FeedOpening {
        try state.withLock { state in
            if state.resting.remove(id) != nil, let turn = state.sessions[id]?.summary.activeTurnID {
                play(id, turn, answer: "That was the last step, and all tests pass.\n\nThis is a sample session, so nothing ran on a computer.")
            }
            return try opening(of: id, in: state)
        }
    }

    private func opening(of id: SessionID, in state: State) throws -> FeedOpening {
        guard let session = state.sessions[id] else { throw SampleWorld.gone }
        return FeedOpening(cursor: cursor(state), summary: session.summary, head: session.head, turns: session.turns, items: session.items,
                           requests: state.requests.filter { $0.sessionID == id && $0.state == .open })
    }

    private func list(_ call: LoadSessions) -> SessionPage {
        let words = (call.query ?? "").lowercased().split(separator: " ")
        return SessionPage(sessions: state.withLock { state in
            rows(state) { row in
                let text = "\(row.title) \(row.cwd) \(row.preview)".lowercased()
                return row.archived == call.archived && words.allSatisfy { text.contains($0) }
            }
        })
    }

    private func create(_ call: CreateSession) throws -> SessionCreated {
        try state.withLock { state in
            if let known = state.created[call.clientSessionID] {
                return SessionCreated(opening: try opening(of: known, in: state), receipt: call.first.flatMap { state.receipts[$0.clientMessageID] }, duplicate: true)
            }
            let id = SessionID(state.newID(call.agent.rawValue))
            let title = call.first?.text.split(separator: "\n").first.map { String($0.prefix(80)) } ?? ""
            var session = Session(summary: SessionSummary(id: id, agentID: call.agent, title: title, cwd: call.cwd, lastActivityAt: now()), head: F.head(usage: nil))
            for (option, value) in call.options { session.head.options.set(option, to: value) }
            state.created[call.clientSessionID] = id
            state.sessions[id] = session
            let receipt = call.first.map { start($0, in: id, &state) }
            if receipt == nil { change(id, in: &state) { _ in [] } }
            return SessionCreated(opening: try opening(of: id, in: state), receipt: receipt)
        }
    }

    private func copy(_ call: ForkSession) throws -> SessionCopied {
        try state.withLock { state in
            if let known = state.created[call.clientSessionID].flatMap({ state.sessions[$0] }) { return SessionCopied(summary: known.summary, duplicate: true) }
            guard var copy = state.sessions[call.session] else { throw SampleWorld.gone }
            let id = SessionID(state.newID(copy.summary.agentID.rawValue))
            copy.summary = SessionSummary(id: id, agentID: copy.summary.agentID, title: copy.summary.title, cwd: copy.summary.cwd, lastActivityAt: now(), preview: copy.summary.preview)
            copy.turns = copy.turns.filter(\.isSettled)
            let kept = Set(copy.turns.map(\.id))
            copy.items = copy.items.filter { $0.turnID.map(kept.contains) ?? true }
            copy.head = F.head()
            state.created[call.clientSessionID] = id
            state.sessions[id] = copy
            change(id, in: &state) { _ in [] }
            return SessionCopied(summary: copy.summary)
        }
    }

    private func changeSession(_ call: ChangeSession) throws -> NoReply {
        let found = state.withLock { state in
            change(call.session, in: &state) { session in
                switch call.change {
                case .rename(let title): session.summary.title = title
                case .archive(let archived): session.summary.archived = archived
                case .option(let id, let value): session.head.options.set(id, to: value)
                }
                return []
            }
        }
        guard found else { throw SampleWorld.gone }
        return NoReply()
    }

    private func delete(_ id: SessionID) throws -> NoReply {
        try state.withLock { state in
            guard state.sessions.removeValue(forKey: id) != nil else { throw SampleWorld.gone }
            state.requests.removeAll { $0.sessionID == id }
            state.revision += 1
            state.link?.emit(.sessions(changed: [], removed: [id], cursor: cursor(state)))
            return NoReply()
        }
    }

    private func markSeen(_ id: SessionID) -> NoReply {
        state.withLock { state in
            if state.sessions[id]?.summary.unread == true {
                change(id, in: &state) { session in
                    session.summary.unread = false
                    return []
                }
            }
            return NoReply()
        }
    }

    private func changeAgent(_ call: ChangeAgent) throws -> AgentReply {
        try state.withLock { state in
            switch call.action {
            case .refresh: break
            case .restart:
                guard let index = state.agents.firstIndex(where: { $0.id == call.agent }) else { throw BridgeError(.notFound) }
                state.agents[index].state = .ready
                state.agents[index].problem = nil
            case .signIn, .signOut: throw SampleWorld.refusal
            }
            state.link?.emit(.agents(state.agents))
            return AgentReply()
        }
    }

    // MARK: - Runs

    private func send(_ call: SendMessage) throws -> SendReceipt {
        try state.withLock { state in
            guard let session = state.sessions[call.session] else { throw SampleWorld.gone }
            let message = call.message
            if var known = state.receipts[message.clientMessageID] {
                known.duplicate = true
                return known
            }
            guard let turn = session.summary.activeTurnID else { return start(message, in: call.session, &state) }
            let receipt: SendReceipt
            if call.intent == .steer {
                let item = userItem(message, turn: turn, isSteer: true, &state)
                change(call.session, in: &state) { [$0.put(item)] }
                receipt = SendReceipt(outcome: .steered, turn: turn, item: item.id)
            } else {
                let waiting = QueueItem(id: QueueItemID(state.newID("q")), turnID: TurnID(state.newID("t")), clientMessageID: message.clientMessageID, text: message.text,
                                        attachments: message.attachments, createdAt: now())
                change(call.session, in: &state) { session in
                    session.head.queue.append(waiting)
                    return []
                }
                receipt = SendReceipt(outcome: .queued, turn: waiting.turnID ?? turn, queueItem: waiting.id)
            }
            state.receipts[message.clientMessageID] = receipt
            return receipt
        }
    }

    private func userItem(_ message: OutgoingMessage, turn: TurnID, isSteer: Bool = false, _ state: inout State) -> Item {
        Item(id: ItemID(state.newID("i")), turnID: turn, at: now(), title: message.text, text: message.text,
             content: .user(UserMessage(clientMessageID: message.clientMessageID, attachments: message.attachments, isSteer: isSteer)))
    }

    /// Starts a run with a message and lets it play.
    @discardableResult private func start(_ message: OutgoingMessage, in id: SessionID, turn: TurnID? = nil, _ state: inout State) -> SendReceipt {
        let turn = turn ?? TurnID(state.newID("t")), user = userItem(message, turn: turn, &state), at = now()
        change(id, in: &state) { session in
            session.summary.phase = .working
            session.summary.phaseSince = at
            session.summary.turnSince = at
            session.summary.lastActivityAt = at
            session.summary.activeTurnID = turn
            return [session.put(user), session.put(Turn(id: turn, state: .running, startedAt: at, clientMessageID: message.clientMessageID))]
        }
        let receipt = SendReceipt(outcome: .started, turn: turn, item: user.id)
        state.receipts[message.clientMessageID] = receipt
        let agent = state.agents.first { $0.id == state.sessions[id]?.summary.agentID }?.name ?? "the agent"
        play(id, turn, answer: """
        This is a sample session, so nothing ran on a computer.

        With your own computer paired, \(agent) would now:

        - read the parts of the project your message is about,
        - make the change and run the tests,
        - ask you here before it does anything you want to decide yourself.

        Pair a computer under **Computers** to try it on your own code.
        """)
        return receipt
    }

    /// Plays the rest of a run: two steps, then an answer that grows. It ends early when the run was stopped.
    private func play(_ id: SessionID, _ turn: TurnID, answer: String) {
        Task {
            let steps = [ToolCall(kind: .read, locations: [FileLocation(path: "README.md")]), ToolCall(kind: .execute, command: "npm test", exitCode: 0, outputTail: "48 passed\n", outputBytes: 10)]
            await sleep(0.4)
            for step in steps {
                guard let item = insert(Item(id: "", turnID: turn, status: .running, at: now(), title: step.command ?? "Read README.md", content: .tool(step)), in: id) else { return }
                await sleep(0.8)
                guard finish(item, in: id) else { return }
            }
            guard let text = insert(Item(id: "", turnID: turn, status: .running, at: now(), title: "Answer", content: .assistant), in: id) else { return }
            for piece in SampleWorld.pieces(of: answer) {
                await sleep(0.05)
                guard grow(text, by: piece, in: id) else { return }
            }
            guard finish(text, in: id) else { return }
            end(id, turn, .completed, .endTurn, final: text)
        }
    }

    /// Three words at a time, with the white space after them.
    private static func pieces(of text: String) -> [String] {
        var pieces = [""], words = 0
        for character in text {
            pieces[pieces.count - 1].append(character)
            guard character.isWhitespace else { continue }
            words += 1
            if words.isMultiple(of: 3) { pieces.append("") }
        }
        return pieces.filter { !$0.isEmpty }
    }

    /// Adds an item to a run that is still going. Its id is made here. Nil: the run is over.
    private func insert(_ item: Item, in id: SessionID) -> ItemID? {
        state.withLock { state in
            guard item.turnID != nil, state.sessions[id]?.summary.activeTurnID == item.turnID else { return nil }
            var item = item
            item.id = ItemID(state.newID("i"))
            change(id, in: &state) { [$0.put(item)] }
            return item.id
        }
    }

    private func finish(_ item: ItemID, in id: SessionID) -> Bool {
        state.withLock { state in
            guard var done = running(item, in: id, state) else { return false }
            done.status = .done
            return change(id, in: &state) { [$0.put(done)] }
        }
    }

    private func running(_ item: ItemID, in id: SessionID, _ state: State) -> Item? {
        state.sessions[id]?.items.first { $0.id == item && $0.status == .running }
    }

    /// One delta. Only the text changes, so the index hears nothing.
    private func grow(_ item: ItemID, by piece: String, in id: SessionID) -> Bool {
        state.withLock { state in
            guard running(item, in: id, state) != nil, let index = state.sessions[id]?.items.firstIndex(where: { $0.id == item }) else { return false }
            let offset = state.sessions[id]?.items[index].text.utf8.count ?? 0
            state.sessions[id]?.items[index].text += piece
            state.revision += 1
            state.link?.emit(.feed(id, [.textDelta(item: item, output: false, offset: offset, text: piece), .position(cursor(state))]))
            return true
        }
    }

    private func end(_ id: SessionID, _ turn: TurnID, _ how: TurnState, _ reason: TurnEndReason, final: ItemID? = nil) {
        state.withLock { end(id, turn, how, reason, final: final, &$0) }
    }

    /// Ends a run. The next message of the queue starts, unless the person stopped the run.
    private func end(_ id: SessionID, _ turn: TurnID, _ how: TurnState, _ reason: TurnEndReason, final: ItemID? = nil, _ state: inout State) {
        guard state.sessions[id]?.summary.activeTurnID == turn else { return }
        let at = now()
        for index in state.requests.indices where state.requests[index].sessionID == id && state.requests[index].state == .open {
            state.requests[index].state = .withdrawn
            state.requests[index].resolvedAt = at
            state.link?.emit(.request(state.requests[index]))
        }
        change(id, in: &state) { session in
            var events: [FeedEvent] = []
            for var item in session.items where item.turnID == turn && (item.status == .running || item.status == .pending) {
                item.status = .interrupted
                events.append(session.put(item))
            }
            if var ended = session.turns.first(where: { $0.id == turn }) {
                ended.state = how
                ended.endedAt = at
                ended.endReason = reason
                ended.finalItem = final
                ended.steps = session.items.count { item in if item.turnID == turn, case .tool = item.content { true } else { false } }
                events.append(session.put(ended))
            }
            session.summary.phase = .idle
            session.summary.phaseSince = at
            session.summary.lastActivityAt = at
            session.summary.activeTurnID = nil
            session.summary.turnSince = nil
            session.summary.openApprovals = 0
            session.summary.openQuestions = 0
            session.summary.lastTurn = TurnEnd(state: how, reason: reason, at: at)
            session.summary.unread = how == .completed
            if let final, let text = session.items.first(where: { $0.id == final })?.text {
                session.summary.preview = String(text.split(separator: "\n").last?.suffix(200) ?? "")
            }
            if how == .interrupted, !session.head.queue.isEmpty {
                session.head.queueHold = QueueHold(reason: .stopped, message: "You stopped the run. The queue waits.")
            }
            return events
        }
        startQueued(id, &state)
    }

    private func startQueued(_ id: SessionID, _ state: inout State) {
        guard let session = state.sessions[id], session.summary.activeTurnID == nil, session.head.queueHold == nil, let next = session.head.queue.first else { return }
        state.sessions[id]?.head.queue.removeFirst()
        start(OutgoingMessage(clientMessageID: next.clientMessageID ?? next.id.rawValue, text: next.text, attachments: next.attachments), in: id, turn: next.turnID, &state)
    }

    private func stop(_ id: SessionID) -> StopReceipt {
        state.withLock { state in
            guard let turn = state.sessions[id]?.summary.activeTurnID else { return StopReceipt(isStopping: false) }
            end(id, turn, .interrupted, .stopped, &state)
            return StopReceipt()
        }
    }

    private func answerRequest(_ call: AnswerRequest) throws -> AnswerReceipt {
        try state.withLock { state in
            guard let index = state.requests.firstIndex(where: { $0.id == call.request }) else { throw BridgeError(.notFound) }
            var request = state.requests[index]
            guard request.state == .open, let id = request.sessionID else { return AnswerReceipt(applied: false, request: request) }
            var resolution = RequestResolution(by: .client, deviceID: deviceID)
            var option: RequestOption?
            switch call.choice {
            case .option(let chosen):
                option = request.options.first { $0.id == chosen }
                guard option != nil else { throw BridgeError(.invalidAnswer) }
                resolution.optionID = chosen
            case .answers: break
            case .decline, .cancel: resolution.declined = true
            }
            request.state = .answered
            request.resolvedAt = now()
            request.resolution = resolution
            state.requests[index] = request
            state.link?.emit(.request(request))
            let rejects = option?.kind == .rejectOnce || option?.kind == .rejectAlways
            let closed = Item(id: ItemID("request:\(request.id)"), turnID: request.turnID, at: now(), title: request.title, content: .request(request))
            let left = state.requests.filter { $0.sessionID == id && $0.state == .open }, at = now()
            change(id, in: &state) { session in
                var events = [session.put(closed)]
                if var step = session.items.first(where: { $0.id == request.aboutItem && $0.status == .pending }) {
                    step.status = rejects ? .declined : .done
                    events.append(session.put(step))
                }
                session.summary.openApprovals = left.count { !$0.isQuestion }
                session.summary.openQuestions = left.count(where: \.isQuestion)
                if left.isEmpty { session.summary.phase = .working }
                session.summary.phaseSince = at
                return events
            }
            guard left.isEmpty, let turn = state.sessions[id]?.summary.activeTurnID else { return AnswerReceipt(applied: true, request: request) }
            if rejects, option?.endsTurn == true {
                end(id, turn, .interrupted, .declined, &state)
            } else {
                play(id, turn, answer: rejects ? "Understood, I left that out. This is a sample session, so nothing ran on a computer."
                    : "Thanks, that was all I needed. This is a sample session, so nothing ran on a computer.\n\nWith your own computer paired, the agent goes on right after your answer.")
            }
            return AnswerReceipt(applied: true, request: request)
        }
    }

    private func editQueue(_ call: EditQueue) throws -> QueueReceipt {
        try state.withLock { state in
            guard let queue = state.sessions[call.session]?.head.queue else { throw SampleWorld.gone }
            var removed = false
            change(call.session, in: &state) { session in
                switch call.edit {
                case .remove(let item):
                    removed = queue.contains { $0.id == item }
                    session.head.queue.removeAll { $0.id == item }
                case .steer(let item):
                    if let index = queue.firstIndex(where: { $0.id == item }) { session.head.queue.insert(session.head.queue.remove(at: index), at: 0) }
                case .resume: session.head.queueHold = nil
                case .clear:
                    session.head.queue = []
                    session.head.queueHold = nil
                }
                return []
            }
            let kept = Set(state.sessions[call.session]?.head.queue.map(\.id) ?? [])
            for item in queue where !kept.contains(item.id) {
                if let id = item.clientMessageID { state.receipts[id]?.outcome = .removed }
            }
            startQueued(call.session, &state)
            return QueueReceipt(removed: removed)
        }
    }

    // MARK: - Files and Git

    private func body(_ call: LoadBody) throws -> BodyChunk {
        guard let item = state.withLock({ $0.sessions[call.session]?.items.first { $0.id == call.item } }) else { throw BridgeError(.notFound) }
        var text = item.text
        if case .tool(let tool) = item.content {
            switch call.part {
            case .text: break
            case .output: text = tool.outputTail
            case .input: text = tool.input ?? ""
            case .diff(let path):
                let files = tool.files.map { ChangedFile(path: $0.path, change: $0.change, additions: $0.additions, deletions: $0.deletions) }
                text = SampleHistories.diff(path, in: files).text
            }
        }
        return BodyChunk(text: text, totalBytes: text.utf8.count)
    }

    private func changes(in cwd: String) throws -> ChangeSet {
        guard let changes = state.withLock({ $0.changes[cwd] }) else { throw BridgeError(.notAGitRepo) }
        return changes
    }

    private func git(_ call: RunGit) throws -> GitResult {
        try state.withLock { state in
            guard var changes = state.changes[call.cwd] else { throw BridgeError(.notAGitRepo) }
            func stage(_ staged: Bool, _ isWanted: (ChangedFile) -> Bool) {
                for index in changes.files.indices where isWanted(changes.files[index]) {
                    changes.files[index].isStaged = staged
                    changes.files[index].isUnstaged = !staged
                }
            }
            switch call.action {
            case .stage(let path): stage(true) { $0.path == path }
            case .unstage(let path): stage(false) { $0.path == path }
            case .stageAll: stage(true) { _ in true }
            case .unstageAll: stage(false) { _ in true }
            case .commit:
                guard changes.files.contains(where: \.isStaged) else { return GitResult(ok: false, output: "nothing to commit") }
                changes.files.removeAll(where: \.isStaged)
                changes.ahead += 1
            case .push: changes.ahead = 0
            case .pull, .fetch: break
            case .switchBranch(let name): changes.branch = name
            case .discard(let path): changes.files.removeAll { $0.path == path }
            }
            changes.total = changes.files.count
            state.changes[call.cwd] = changes
            state.link?.emit(.git(changes))
            return GitResult(ok: true)
        }
    }

    private func folder(_ path: String?) throws -> FolderListing {
        let root = F.studioBridge.root, path = path ?? root
        if path == root { return FolderListing(path: root, entries: F.projects.map { FolderEntry(path: $0.path, name: $0.name, isRepository: true) }) }
        guard F.projects.contains(where: { $0.path == path }) else { throw BridgeError(.pathNotFound) }
        return FolderListing(path: path, parent: root, entries: ["docs", "src"].map { FolderEntry(path: "\(path)/\($0)", name: $0) })
    }

    private func files(matching call: SearchFiles) -> [String] {
        let known = ["README.md", "docs/", "src/", "src/lib/dates.ts"] + ChangesScenes.files.map(\.path)
        return Array(known.filter { call.query.isEmpty || $0.localizedCaseInsensitiveContains(call.query) }.prefix(call.limit))
    }
}

private extension [SessionOption] {
    mutating func set(_ id: String, to value: OptionValue) {
        for index in indices where self[index].id == id { self[index].value = value }
    }
}
