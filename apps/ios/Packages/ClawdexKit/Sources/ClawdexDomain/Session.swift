import Foundation

/// The bridge's verdict on what a session is doing. The app never guesses a phase from items.
public enum SessionPhase: String, Sendable, Codable, CaseIterable {
    case needsApproval, needsAnswer, working, failed, idle
}

/// `.bridge`: made through this bridge. `.elsewhere`: found in the agent's own list, for example started in a terminal.
public enum SessionOrigin: String, Sendable, Codable { case bridge, elsewhere }

/// Who holds the agent's session for writing. `.elsewhere` is known only after a send was refused.
public enum SessionLock: String, Sendable, Codable { case none, here, elsewhere }

/// How much an agent may do without asking. The app colours by tier and prints the agent's own name of the mode.
public enum AccessTier: String, Sendable, Codable, CaseIterable { case ask, auto, full, plan, unknown }

/// How the last finished run of a session ended, for the home row ("Done", "Stopped").
public struct TurnEnd: Sendable, Codable, Equatable {
    public var state: TurnState
    public var reason: TurnEndReason?
    public var at: Date?
    /// Why a failed run failed, so a home row can say it ("Codex is signed out on studio-mac.") without opening the session.
    public var errorCode: BridgeError.Code?
    public init(state: TurnState, reason: TurnEndReason? = nil, at: Date? = nil, errorCode: BridgeError.Code? = nil) {
        self.state = state
        self.reason = reason
        self.at = at
        self.errorCode = errorCode
    }
}

/// One row of a computer's session index. Replaced whole on every change. The wire module drops rows older than the one held.
public struct SessionSummary: Sendable, Codable, Equatable, Identifiable {
    /// `<agent>:<the agent's own id>`, the same id the old app knew the conversation by. Opaque: never parsed.
    public var id: SessionID
    public var agentID: AgentID
    /// May be empty for a new session: rows then show "New session".
    public var title: String
    public var cwd: String
    public var phase: SessionPhase
    /// Start of the current phase. Drives "longest wait first". It starts again each time a request opens or is answered.
    public var phaseSince: Date?
    public var lastActivityAt: Date
    /// The turn that is not ended, if any. While it is set, the composer's button stops instead of sends.
    public var activeTurnID: TurnID?
    /// When that turn started. Drives the running timer, which therefore does not start again at every approval.
    public var turnSince: Date?
    public var lastTurn: TurnEnd?
    /// Something that deserves attention happened after the person last looked: a run ended or a request opened.
    public var unread: Bool
    public var archived: Bool
    public var openApprovals: Int
    public var openQuestions: Int
    /// Messages waiting in the bridge's queue.
    public var queued: Int
    /// The end of the last assistant text, one line, at most 200 characters. May be empty.
    public var preview: String
    public var origin: SessionOrigin
    public var lock: SessionLock
    /// Last time the bridge saw activity in this session that it did not cause.
    public var elsewhereAt: Date?

    public init(id: SessionID, agentID: AgentID, title: String, cwd: String, phase: SessionPhase = .idle, phaseSince: Date? = nil,
                lastActivityAt: Date, activeTurnID: TurnID? = nil, turnSince: Date? = nil, lastTurn: TurnEnd? = nil, unread: Bool = false,
                archived: Bool = false, openApprovals: Int = 0, openQuestions: Int = 0, queued: Int = 0, preview: String = "",
                origin: SessionOrigin = .bridge, lock: SessionLock = .none, elsewhereAt: Date? = nil) {
        self.id = id
        self.agentID = agentID
        self.title = title
        self.cwd = cwd
        self.phase = phase
        self.phaseSince = phaseSince
        self.lastActivityAt = lastActivityAt
        self.activeTurnID = activeTurnID
        self.turnSince = turnSince
        self.lastTurn = lastTurn
        self.unread = unread
        self.archived = archived
        self.openApprovals = openApprovals
        self.openQuestions = openQuestions
        self.queued = queued
        self.preview = preview
        self.origin = origin
        self.lock = lock
        self.elsewhereAt = elsewhereAt
    }

    public var projectName: String { Project.name(ofPath: cwd) }
    /// Rule: the title, or "New session" when it is empty or only white space.
    public var displayTitle: String { title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "New session" : title }
}

/// What is possible in a session right now. A control whose ability is false is not drawn.
public struct SessionAbilities: Sendable, Codable, Equatable {
    public var send: Bool, steer: Bool, stop: Bool, queue: Bool, fork: Bool, rename: Bool, delete: Bool, images: Bool, release: Bool, setOptions: Bool
    public init(send: Bool = true, steer: Bool = false, stop: Bool = false, queue: Bool = true, fork: Bool = false, rename: Bool = true,
                delete: Bool = true, images: Bool = true, release: Bool = false, setOptions: Bool = true) {
        self.send = send
        self.steer = steer
        self.stop = stop
        self.queue = queue
        self.fork = fork
        self.rename = rename
        self.delete = delete
        self.images = images
        self.release = release
        self.setOptions = setOptions
    }
}

/// How full the agent's context window is.
public struct ContextUsage: Sendable, Codable, Equatable {
    public var used: Int
    /// 0 means unknown: the ring is then not drawn.
    public var size: Int
    public init(used: Int, size: Int) {
        self.used = used
        self.size = size
    }
}

/// The bridge's queue is paused. The next send, or "Send queued messages", releases it.
public struct QueueHold: Sendable, Codable, Equatable {
    /// Why the queue is held.
    public enum Reason: String, Sendable, Codable { case stopped, failed, declined, agentExited, openElsewhere, unknown }
    public var reason: Reason
    /// The bridge's sentence.
    public var message: String
    public init(reason: Reason, message: String) {
        self.reason = reason
        self.message = message
    }
}

/// Whether the bridge could read the session's history from the agent.
public enum HistoryState: Sendable, Codable, Equatable {
    case ready
    /// The bridge is still reading. The answer holds what the bridge has in memory, often nothing; a `FeedEvent.reset`
    /// follows when the read ends.
    case loading
    /// The agent could not be asked. The sentence says why.
    case unavailable(message: String)
}

/// Per-session state that only an open thread needs. Replaced whole.
public struct SessionHead: Sendable, Codable, Equatable {
    /// The agent's settings for this session, as the agent describes them.
    public var options: [SessionOption]
    public var commands: [SlashCommand]
    public var can: SessionAbilities
    public var usage: ContextUsage?
    /// Messages waiting on the bridge, in order.
    public var queue: [QueueItem]
    public var queueHold: QueueHold?
    public var history: HistoryState
    /// Lists that the computer left out because they are as the phone has them. Empty in what the phone holds, and not stored.
    public var omits: Lists = []
    private enum CodingKeys: String, CodingKey { case options, commands, can, usage, queue, queueHold, history }

    /// The long lists of the detail.
    public struct Lists: OptionSet, Sendable, Equatable {
        public var rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let options = Lists(rawValue: 1), commands = Lists(rawValue: 2)
    }

    public init(options: [SessionOption] = [], commands: [SlashCommand] = [], can: SessionAbilities = SessionAbilities(), usage: ContextUsage? = nil,
                queue: [QueueItem] = [], queueHold: QueueHold? = nil, history: HistoryState = .ready, omits: Lists = []) {
        self.options = options
        self.commands = commands
        self.can = can
        self.usage = usage
        self.queue = queue
        self.queueHold = queueHold
        self.history = history
        self.omits = omits
    }

    /// This detail with the lists it left out, taken from the one the phone holds.
    public func filled(from held: SessionHead) -> SessionHead {
        var whole = self
        if omits.contains(.options) { whole.options = held.options }
        if omits.contains(.commands) { whole.commands = held.commands }
        whole.omits = []
        return whole
    }

    public var controls: SessionControls { SessionControls(options: options, commands: commands) }
    /// The current approval mode, for the composer's chip and its tint.
    public var mode: OptionChoice? { controls.option(.mode)?.current }
    public var model: OptionChoice? { controls.option(.model)?.current }
}
