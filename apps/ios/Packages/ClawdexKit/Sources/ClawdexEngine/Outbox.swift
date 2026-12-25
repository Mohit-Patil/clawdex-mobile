import ClawdexDomain
import Foundation
import Observation

/// A file the person attached to a message that has not left the phone yet. Its bytes are in `outbox-files/<id>`.
public struct OutboxAttachment: Sendable, Codable, Equatable, Identifiable {
    /// A UUID made when the file was attached. Also the upload's id.
    public var id: String
    public var kind: AttachmentKind
    public var name: String
    public var mimeType: String
    public var bytes: Int
    /// True once the bytes are on the computer. The upload's id is `id`, so a repeat stores nothing new.
    public var isUploaded: Bool
    /// For a mention: the path on the computer. Mentions have no bytes.
    public var path: String?
    public init(id: String, kind: AttachmentKind, name: String, mimeType: String = "application/octet-stream", bytes: Int = 0, isUploaded: Bool = false, path: String? = nil) {
        self.id = id
        self.kind = kind
        self.name = name
        self.mimeType = mimeType
        self.bytes = bytes
        self.isUploaded = isUploaded
        self.path = path
    }
}

/// A session that does not exist on the computer yet.
public struct NewSessionPlan: Sendable, Codable, Equatable {
    public var agent: AgentID
    public var cwd: String
    /// Option id to value, as chosen in New session. Empty: the bridge's default for the agent applies.
    public var options: [String: OptionValue]
    public init(agent: AgentID, cwd: String, options: [String: OptionValue] = [:]) {
        self.agent = agent
        self.cwd = cwd
        self.options = options
    }
}

/// A message that waits on this phone. Its `id` is the client message id, sent unchanged on every try.
public struct OutboxEntry: Sendable, Codable, Equatable, Identifiable {
    /// `.queuedOnBridge`: the bridge has it in its queue. It stays here until its turn starts, because a bridge's queue
    /// does not survive a restart of the bridge.
    public enum State: Sendable, Codable, Equatable { case waiting, sending, queuedOnBridge, failed(FailureCopy) }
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
    /// a file or an image from the phone carries the id of its upload, which is the attachment's own id.
    public static func message(for entry: OutboxEntry) -> OutgoingMessage {
        let attachments = entry.attachments.map { attachment in
            attachment.kind == .mention
                ? Attachment(id: attachment.id, kind: .mention, name: attachment.name, path: attachment.path)
                : Attachment(id: attachment.id, kind: attachment.kind, name: attachment.name, upload: UploadID(attachment.id),
                             mimeType: attachment.mimeType, bytes: attachment.bytes)
        }
        return OutgoingMessage(clientMessageID: entry.id, text: entry.text, attachments: attachments)
    }

    /// The bubble of a message that waits on this phone. Rule: `.waiting` and `.sending` show as waiting on the phone,
    /// `.queuedOnBridge` as queued on the bridge, `.failed` as failed with its sentence and action. The row's id is
    /// `m:<entry id>` (`outboxID`), so the bubble keeps its place when the computer's own copy of the message arrives.
    public static func row(for entry: OutboxEntry) -> UserRow {
        var row = UserRow(text: entry.text, at: entry.createdAt, delivery: .waitingOnPhone, outboxID: entry.id)
        row.attachments = entry.attachments.map { Attachment(id: $0.id, kind: $0.kind, name: $0.name, path: $0.path, mimeType: $0.mimeType, bytes: $0.bytes) }
        switch entry.state {
        case .waiting, .sending: break
        case .queuedOnBridge: row.delivery = .queuedOnBridge
        case .failed(let copy):
            row.delivery = .failed
            row.failure = copy
        }
        return row
    }

    /// The entries to send now. Rules: only for computers that are online; entries the bridge already holds are skipped;
    /// per session only the oldest remaining entry, and only when it is `.waiting` (so order holds and nothing overtakes
    /// a failed or in-flight message); oldest first overall.
    public static func ready(_ entries: [OutboxEntry], online: Set<ComputerID>) -> [OutboxEntry] {
        var seen = Set<SessionRef>()
        var out: [OutboxEntry] = []
        for entry in entries.sorted(by: { $0.createdAt < $1.createdAt }) where entry.state != .queuedOnBridge {
            guard seen.insert(entry.ref).inserted else { continue }
            if entry.state == .waiting, online.contains(entry.computer) { out.append(entry) }
        }
        return out
    }

    /// What a failed send does to its entry. Rule: a lost link, a timeout, a bridge that is shutting down or a
    /// retryable error leaves it `.waiting` (it goes out again after the next handshake, with the same id); anything
    /// else is `.failed` with the catalogue's sentence and action for the error.
    public static func afterFailure(_ error: BridgeError, agent: String = "The agent", computer: String = "the computer") -> OutboxEntry.State {
        switch error.code {
        case .offline, .timeout, .shuttingDown: .waiting
        default: error.retryable ? .waiting : .failed(Wording.failure(error, agent: agent, computer: computer))
        }
    }

    /// What an accepted send does to its entry. Rule: started or steered -> nil (remove it, the timeline has the message);
    /// queued -> `.queuedOnBridge`.
    public static func afterReceipt(_ receipt: SendReceipt) -> OutboxEntry.State? {
        receipt.outcome == .queued ? .queuedOnBridge : nil
    }

    /// What a new bridge instance does to the entries of its computer. Rule: every `.queuedOnBridge` entry becomes
    /// `.failed` with the sentence below; the person sends it again with the same id. Other entries are untouched.
    public static func afterBridgeRestart(_ entries: [OutboxEntry], computer: ComputerID) -> [OutboxEntry] {
        entries.map { entry in
            guard entry.computer == computer, entry.state == .queuedOnBridge else { return entry }
            var copy = entry
            copy.state = .failed(FailureCopy(text: "The bridge restarted before this message was sent.", action: .retry))
            return copy
        }
    }

    /// Which entries the bridge no longer holds. Rule: a `.queuedOnBridge` entry is done when a turn or a user item
    /// carries its id (`started`), or when the session's row reports nothing queued.
    public static func settled(_ entries: [OutboxEntry], computer: ComputerID, session: SessionID, started: Set<String>, queuedOnBridge: Int) -> [String] {
        entries.filter { $0.computer == computer && $0.session == session && $0.state == .queuedOnBridge && (started.contains($0.id) || queuedOnBridge == 0) }.map(\.id)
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

    /// Messages waiting on this phone per session of one computer, for the Queued status. Entries the bridge holds do not count.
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

    /// Try a failed message again, with the same id. `force` is "Send anyway" after `.sessionActiveElsewhere`.
    public func retry(_ id: String, force: Bool = false) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].state = .waiting
        if force { entries[index].force = true }
        changed()
    }
}
