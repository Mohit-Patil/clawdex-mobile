import ClawdexDomain
import Foundation
import Observation

/// A file the person attached to a message that has not left the phone yet. Its bytes are in `outbox-files/<id>`.
public struct OutboxAttachment: Sendable, Codable, Equatable, Identifiable {
    /// A UUID made when the file was attached. Every try uploads the bytes under this id.
    public var id: String
    public var kind: AttachmentKind
    public var name: String
    public var mimeType: String
    public var bytes: Int
    /// What the computer called the upload (the answer of `UploadFile`). Nil: the bytes are not there yet. Set by the drain.
    public var upload: UploadID?
    /// For a mention: the path on the computer. Mentions have no bytes.
    public var path: String?
    public init(id: String, kind: AttachmentKind, name: String, mimeType: String = "application/octet-stream", bytes: Int = 0, upload: UploadID? = nil, path: String? = nil) {
        self.id = id
        self.kind = kind
        self.name = name
        self.mimeType = mimeType
        self.bytes = bytes
        self.upload = upload
        self.path = path
    }
}

/// A session that does not exist on the computer yet.
public struct NewSessionPlan: Sendable, Codable, Equatable {
    public var agent: AgentID
    public var cwd: String
    /// Option id to value, as New session showed them. They are sent as they are; the bridge applies them or refuses
    /// to create the session. The mode New session showed is among them.
    public var options: [String: OptionValue]
    /// True when New session told the person how the session starts: it showed a mode (which is then in `options`), or
    /// it said that the agent chooses. False: the phone could not know (the computer was offline and nothing was
    /// saved). Such a session never starts by itself: `Outbox.start` decides.
    public var modeShown: Bool
    public init(agent: AgentID, cwd: String, options: [String: OptionValue] = [:], modeShown: Bool = false) {
        self.agent = agent
        self.cwd = cwd
        self.options = options
        self.modeShown = modeShown
    }
}

/// Whether a waiting first message may create its session now.
public enum SessionStart: Sendable, Equatable {
    /// Create it with these options.
    case go(options: [String: OptionValue])
    /// The entry fails with this copy and waits for the person's tap ("Start", `AppModel.startHeld`). `options` is what
    /// the session is then created with: the plan's, and the mode the copy names when it names one.
    case ask(FailureCopy, options: [String: OptionValue])
}

/// A message that waits on this phone. Its `id` is the client message id, sent unchanged on every try.
public struct OutboxEntry: Sendable, Codable, Equatable, Identifiable {
    /// `.queuedOnBridge`: the bridge has it in its queue. It stays here until its turn starts, because a bridge's queue
    /// does not survive a restart of the bridge. `.unconfirmed`: the bridge had it queued and has restarted since; it
    /// may have run or it may be lost, and the session's own state decides (`Outbox.afterSessionState`).
    public enum State: Sendable, Codable, Equatable { case waiting, sending, queuedOnBridge, unconfirmed, failed(FailureCopy) }
    public var id: String
    public var computer: ComputerID
    /// The session it goes to. For a new session this is the client session id until the bridge answers.
    public var session: SessionID
    /// Set for the first message of a session that still has to be created.
    public var create: NewSessionPlan?
    public var text: String
    public var attachments: [OutboxAttachment]
    public var createdAt: Date
    public var state: State
    /// Set by "Send anyway": the next try tells the bridge to send although the session was just used elsewhere.
    public var force = false
    /// `.auto` unless the person chose "Send now" (`.steer`) or "Queue" (`.queue`) from the send button's menu.
    public var intent = SendIntent.auto
    /// True once the entry went to the computer at least once, answered or not (`Outbox.isStale`).
    public var tried = false
    public init(id: String, computer: ComputerID, session: SessionID, create: NewSessionPlan? = nil, text: String,
                attachments: [OutboxAttachment] = [], createdAt: Date, state: State = .waiting) {
        self.id = id
        self.computer = computer
        self.session = session
        self.create = create
        self.text = text
        self.attachments = attachments
        self.createdAt = createdAt
        self.state = state
    }
    public var ref: SessionRef { SessionRef(computer: computer, session: session) }
}

/// The outbox's pure rules and limits. The table is design 6.4.
public enum Outbox {
    public static let maxEntries = 50
    /// The phone's own cap. The bridge's limit (`BridgeLimits.uploadBytes`, 25 MiB) is checked when the file is attached.
    public static let maxAttachmentBytes = 20 * 1024 * 1024
    public static let maxTotalBytes = 100 * 1024 * 1024

    /// The row a session shows before it exists on the computer. Rule: nil unless the entry creates a session; id = the
    /// entry's session (the client's id); title = the first line of the text, at most 80 characters; idle; activity at
    /// the entry's time.
    public static func placeholder(for entry: OutboxEntry) -> SessionSummary? {
        guard let plan = entry.create else { return nil }
        let line = entry.text.split(separator: "\n", omittingEmptySubsequences: true).first.map(String.init) ?? ""
        return SessionSummary(id: entry.session, agentID: plan.agent, title: String(line.prefix(80)), cwd: plan.cwd, lastActivityAt: entry.createdAt)
    }

    /// What goes to the computer for an entry. Rules: the client message id is the entry's id; a mention carries its path;
    /// a file or an image from the phone carries the id the computer gave its upload, so every upload comes first.
    public static func message(for entry: OutboxEntry) -> OutgoingMessage {
        let attachments = entry.attachments.map { attachment in
            attachment.kind == .mention
                ? Attachment(id: attachment.id, kind: .mention, name: attachment.name, path: attachment.path)
                : Attachment(id: attachment.id, kind: attachment.kind, name: attachment.name, upload: attachment.upload,
                             mimeType: attachment.mimeType, bytes: attachment.bytes)
        }
        return OutgoingMessage(clientMessageID: entry.id, text: entry.text, attachments: attachments)
    }

    /// The bubble of a message that waits on this phone. Rule: `.waiting`, `.sending` and `.unconfirmed` show as waiting
    /// on the phone, `.queuedOnBridge` as queued on the bridge, `.failed` as failed with its sentence and action. The row's
    /// id is `m:<entry id>` (`outboxID`), so the bubble keeps its place when the computer's own copy of the message arrives.
    public static func row(for entry: OutboxEntry) -> UserRow {
        var row = UserRow(text: entry.text, at: entry.createdAt, delivery: .waitingOnPhone, outboxID: entry.id)
        row.attachments = entry.attachments.map { Attachment(id: $0.id, kind: $0.kind, name: $0.name, path: $0.path, mimeType: $0.mimeType, bytes: $0.bytes) }
        switch entry.state {
        case .waiting, .sending, .unconfirmed: break
        case .queuedOnBridge: row.delivery = .queuedOnBridge
        case .failed(let copy):
            row.delivery = .failed
            row.failure = copy
        }
        return row
    }

    /// The entries to send now. Rules: only for computers that are online; entries the bridge already holds are skipped;
    /// per session only the oldest remaining entry, and only when it is `.waiting` (so order holds and nothing overtakes
    /// a failed, an unconfirmed or an in-flight message); oldest first overall.
    public static func ready(_ entries: [OutboxEntry], online: Set<ComputerID>) -> [OutboxEntry] {
        var seen = Set<SessionRef>()
        var out: [OutboxEntry] = []
        for entry in entries.sorted(by: { $0.createdAt < $1.createdAt }) where entry.state != .queuedOnBridge {
            guard seen.insert(entry.ref).inserted else { continue }
            if entry.state == .waiting, online.contains(entry.computer) { out.append(entry) }
        }
        return out
    }

    /// What a failed send does to its entry. Rule: a lost link, a timeout or a bridge that is shutting down leaves it
    /// `.waiting`; the engine then drops the link (`AppModel.drain`), so the message goes out again after the next
    /// handshake, with the same id, and never in a loop. Anything else is `.failed` with the catalogue's sentence; an
    /// error the bridge calls retryable gets "Retry" when the catalogue names no action.
    public static func afterFailure(_ error: BridgeError, agent: String = "The agent", computer: String = "the computer") -> OutboxEntry.State {
        switch error.code {
        case .offline, .timeout, .shuttingDown: return .waiting
        default:
            var copy = Wording.failure(error, agent: agent, computer: computer)
            if error.retryable, copy.action == .none { copy.action = .retry }
            return .failed(copy)
        }
    }

    /// Whether the first message of a new session may create it now. `controls`: the agent's options for a new session
    /// in that folder as the computer reports them now (nil: they could not be read). Rule, first match wins:
    /// 1. New session told the person how the session starts (`plan.modeShown`): go with the plan's options, unchanged;
    /// 2. the controls could not be read: ask, "<Agent> on <computer> does not say which mode a new session gets.";
    /// 3. the controls name a mode to start in (`SessionControls.initialMode` with the access the person set for new
    ///    sessions): ask, "This session starts in <mode> on <computer>.", and Start creates it with that mode;
    /// 4. else ask, "<Agent> chooses the mode when this session starts on <computer>."
    /// A session therefore never starts in a mode the phone did not show, and never with more access than it showed.
    public static func start(_ plan: NewSessionPlan, controls: SessionControls?, wanted: AccessTier?, agent: String, computer: String) -> SessionStart {
        if plan.modeShown { return .go(options: plan.options) }
        guard let controls else {
            return .ask(FailureCopy(text: "\(agent) on \(computer) does not say which mode a new session gets.", action: .start), options: plan.options)
        }
        guard let option = controls.option(.mode), let mode = controls.initialMode(phoneChoice: wanted) else {
            return .ask(FailureCopy(text: "\(agent) chooses the mode when this session starts on \(computer).", action: .start), options: plan.options)
        }
        var options = plan.options
        options[option.id] = .text(mode.value)
        return .ask(FailureCopy(text: "This session starts in \(mode.name) on \(computer).", action: .start), options: options)
    }

    /// What an answered send does to its entry (nil: remove it, the timeline has the message). Rule: started or
    /// steered -> nil; queued -> `.queuedOnBridge`; removed (only a repeat can say so: another device took the message
    /// out of the queue) -> `.failed`, "Removed from the queue on another device.", with Retry. The engine gives such
    /// an entry a new id at once (`OutboxStore.renew`).
    public static func afterReceipt(_ receipt: SendReceipt) -> OutboxEntry.State? {
        switch receipt.outcome {
        case .started, .steered: nil
        case .queued: .queuedOnBridge
        case .removed: .failed(FailureCopy(text: "Removed from the queue on another device.", action: .retry))
        }
    }

    /// What a new bridge instance does to the entries of its computer. Rule: every `.queuedOnBridge` entry becomes
    /// `.unconfirmed`: the queue is gone, and the message may have run before the restart. Other entries are untouched.
    public static func afterBridgeRestart(_ entries: [OutboxEntry], computer: ComputerID) -> [OutboxEntry] {
        entries.map { entry in
            guard entry.computer == computer, entry.state == .queuedOnBridge else { return entry }
            var copy = entry
            copy.state = .unconfirmed
            return copy
        }
    }

    /// What the state of its session means for an entry the bridge had queued (nil: remove it). `started`: the client
    /// message ids on the turns and user items the phone holds; `queued`: the ids in the bridge's queue. Rule, first
    /// match wins:
    /// 1. the entry is neither `.queuedOnBridge` nor `.unconfirmed`: unchanged;
    /// 2. its id is in `started`: nil, it was sent;
    /// 3. its id is in `queued`: `.queuedOnBridge`;
    /// 4. it was `.unconfirmed`: `.failed`, "Not sent. The bridge restarted first.", with Retry (the same id is safe:
    ///    had the message run, the bridge would answer the repeat as a duplicate);
    /// 5. else `.waiting`: the bridge no longer shows the message, and the phone does not guess why. The next drain
    ///    sends it again as it is; the bridge answers a repeat with what became of the message and runs nothing
    ///    (`afterReceipt`).
    /// The engine applies it when the answer to `OpenSession` was applied, and after a `.session` event for the
    /// entries whose id that event took out of the queue.
    public static func afterSessionState(_ entry: OutboxEntry, started: Set<String>, queued: Set<String>) -> OutboxEntry.State? {
        guard entry.state == .queuedOnBridge || entry.state == .unconfirmed else { return entry.state }
        if started.contains(entry.id) { return nil }
        if queued.contains(entry.id) { return .queuedOnBridge }
        return entry.state == .unconfirmed ? .failed(FailureCopy(text: "Not sent. The bridge restarted first.", action: .retry)) : .waiting
    }

    /// Whether an entry is too old to be sent again without asking. Rule: the bridge remembers a message id for
    /// `lifetime` seconds (`BridgeLimits.messageIDLifetime`); a send that was tried before and is older than that could
    /// run a second time. The engine fails such an entry with "This message waited too long to be sent again by
    /// itself." and Retry, under a new id (`OutboxStore.renew`). An entry that was never tried is not stale.
    public static func isStale(_ entry: OutboxEntry, now: Date, lifetime: Double) -> Bool {
        entry.tried && now.timeIntervalSince(entry.createdAt) > lifetime
    }

    /// Why a new entry cannot be added, or nil. Rules: at most 50 entries; an attachment at most 20 MiB; all waiting
    /// attachments together at most 100 MiB.
    public static func refusal(adding attachments: [OutboxAttachment], to entries: [OutboxEntry]) -> String? {
        if entries.count >= maxEntries { return "50 messages are waiting. Send or delete some first." }
        if let big = attachments.first(where: { $0.bytes > maxAttachmentBytes }) { return "\(big.name) is larger than 20 MB." }
        let waiting = entries.flatMap(\.attachments).reduce(0) { $0 + $1.bytes } + attachments.reduce(0) { $0 + $1.bytes }
        return waiting > maxTotalBytes ? "The waiting attachments are larger than 100 MB together." : nil
    }
}

/// Messages that wait on this phone, kept in `outbox.json`. The engine sends them; views read them and edit or delete them.
@MainActor @Observable public final class OutboxStore {
    public package(set) var entries: [OutboxEntry] = []
    /// Called after every change, so the engine can save and try to send.
    package var changed: @MainActor () -> Void = {}

    public init() {}

    /// The messages of one session that are still on this phone, oldest first.
    public func waiting(for ref: SessionRef) -> [OutboxEntry] {
        entries.filter { $0.ref == ref }.sorted { $0.createdAt < $1.createdAt }
    }

    /// Messages waiting on this phone per session of one computer, for the Queued status. Entries the bridge holds do
    /// not count; unconfirmed ones do.
    public func counts(for computer: ComputerID) -> [SessionID: Int] {
        Dictionary(entries.filter { $0.computer == computer && $0.state != .queuedOnBridge }.map { ($0.session, 1) }, uniquingKeysWith: +)
    }

    /// Adds a message. Returns the sentence to show when it cannot be added.
    @discardableResult public func add(_ entry: OutboxEntry) -> String? {
        if let refusal = Outbox.refusal(adding: entry.attachments, to: entries) { return refusal }
        entries.append(entry)
        changed()
        return nil
    }

    /// The person takes a message back (Edit or Delete on its bubble). Rule: when it was to create its session and other
    /// messages wait for that session, the plan passes to the oldest of them, so the session is still created.
    @discardableResult public func withdraw(_ id: String) -> OutboxEntry? {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return nil }
        let entry = entries.remove(at: index)
        if let plan = entry.create,
           let next = entries.indices.filter({ entries[$0].ref == entry.ref }).min(by: { entries[$0].createdAt < entries[$1].createdAt }) {
            entries[next].create = plan
        }
        changed()
        return entry
    }

    /// The engine removes a message that was sent (or settled). Nothing else changes.
    @discardableResult public func remove(_ id: String) -> OutboxEntry? {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return nil }
        let entry = entries.remove(at: index)
        changed()
        return entry
    }

    /// Try a failed message again, with the same id, so a send whose answer was lost is not run twice. `force` is
    /// "Send anyway" after `.sessionActiveElsewhere`.
    public func retry(_ id: String, force: Bool = false) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].state = .waiting
        if force { entries[index].force = true }
        changed()
    }

    /// Gives a message a new id: the bridge remembers the old one as removed from its queue (`Outbox.afterReceipt`) or
    /// has forgotten it (`Outbox.isStale`), so the next try has to be a new message. Its date becomes `now` and it
    /// counts as never tried. Its state is untouched.
    public func renew(_ id: String, as newID: String, now: Date) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].id = newID
        entries[index].createdAt = now
        entries[index].tried = false
        changed()
    }
}
