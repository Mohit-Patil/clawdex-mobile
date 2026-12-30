import Foundation

/// Where a turn is. Only the bridge moves it.
public enum TurnState: String, Sendable, Codable { case starting, running, stopping, completed, interrupted, failed }

/// Who started a run. `.agent`: work the agent began by itself (a goal, a late answer). `.elsewhere`: done in another client.
public enum TurnOrigin: String, Sendable, Codable { case user, agent, elsewhere }

/// Why a turn ended, when the agent said.
public enum TurnEndReason: String, Sendable, Codable {
    case endTurn, stopped, declined, refusal, maxTokens, maxTurnRequests, error, agentExited, bridgeRestarted, unknown
}

/// Why a run failed. Screen copy is chosen by `code` (design doc, error catalogue); `message` is the bridge's sentence.
public struct TurnError: Sendable, Codable, Equatable {
    public var code: BridgeError.Code
    public var message: String
    public var retryable: Bool
    public var retryAt: Date?
    public init(code: BridgeError.Code, message: String, retryable: Bool = false, retryAt: Date? = nil) {
        self.code = code
        self.message = message
        self.retryable = retryable
        self.retryAt = retryAt
    }
}

/// One run of the agent: from a message (or the agent's own start) to its end. Replaced whole by id.
public struct Turn: Sendable, Codable, Equatable, Identifiable {
    public var id: TurnID
    public var origin: TurnOrigin
    public var state: TurnState
    /// Missing for history the bridge did not see: the fold then shows no duration.
    public var startedAt: Date?
    public var endedAt: Date?
    public var endReason: TurnEndReason?
    public var error: TurnError?
    /// The phone's id of the message that started the run. Matches an outbox entry.
    public var clientMessageID: String?
    /// The assistant item that is the run's answer. Everything of the run before it folds.
    public var finalItem: ItemID?
    /// Files changed by the run so far: the union of its edit steps.
    public var files: [FileChange]
    /// How many steps the run has, as the bridge counted them: its tool items that are not a sub-agent's. Exact once the
    /// run has ended; while it runs it can lag, so rows show the larger of this and the steps the phone holds.
    public var steps: Int

    public init(id: TurnID, origin: TurnOrigin = .user, state: TurnState, startedAt: Date? = nil, endedAt: Date? = nil, endReason: TurnEndReason? = nil,
                error: TurnError? = nil, clientMessageID: String? = nil, finalItem: ItemID? = nil, files: [FileChange] = [], steps: Int = 0) {
        self.id = id
        self.origin = origin
        self.state = state
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.endReason = endReason
        self.error = error
        self.clientMessageID = clientMessageID
        self.finalItem = finalItem
        self.files = files
        self.steps = steps
    }

    public var isSettled: Bool { state == .completed || state == .interrupted || state == .failed }
}

/// What a tool call does. It picks the step's verb and symbol.
public enum ToolKind: String, Sendable, Codable { case execute, read, edit, search, fetch, think, agent, mcp, other }

/// Where an item stands. Failure is decided by the bridge: a non-zero exit code is `.failed` whatever the agent said.
public enum ItemStatus: String, Sendable, Codable { case pending, running, done, failed, declined, interrupted }

/// What happened to a file.
public enum FileChangeKind: String, Sendable, Codable { case add, modify, delete, rename }

/// One file an edit touched, with its counts.
public struct FileChange: Sendable, Codable, Equatable, Identifiable {
    public var id: String { path }
    /// Relative to the session's folder when inside it.
    public var path: String
    public var oldPath: String?
    public var change: FileChangeKind
    public var additions: Int
    public var deletions: Int
    /// The patch was above the bridge's limit and is cut.
    public var tooLarge: Bool
    /// The agent sent no patch for this file: the counts are 0 and there is nothing to read. The row says "No diff".
    public var noDiff: Bool
    public init(path: String, oldPath: String? = nil, change: FileChangeKind = .modify, additions: Int = 0, deletions: Int = 0, tooLarge: Bool = false,
                noDiff: Bool = false) {
        self.path = path
        self.oldPath = oldPath
        self.change = change
        self.additions = additions
        self.deletions = deletions
        self.tooLarge = tooLarge
        self.noDiff = noDiff
    }
}

/// A place in a file that a tool call points at.
public struct FileLocation: Sendable, Codable, Equatable {
    public var path: String
    public var line: Int?
    public init(path: String, line: Int? = nil) {
        self.path = path
        self.line = line
    }
}

/// The verdict of the agent's own reviewer on a call.
public struct ToolReview: Sendable, Codable, Equatable {
    /// The reviewer's verdict so far.
    public enum Status: String, Sendable, Codable { case approved, denied, pending }
    public var status: Status
    public var rationale: String?
    public init(status: Status, rationale: String? = nil) {
        self.status = status
        self.rationale = rationale
    }
}

/// A step of the agent. Its one-line title and its status are on the `Item`.
public struct ToolCall: Sendable, Codable, Equatable {
    public var kind: ToolKind
    /// The agent's name of the tool.
    public var name: String?
    /// For `.execute`: the command line, without a shell wrapper.
    public var command: String?
    public var cwd: String?
    public var exitCode: Int?
    /// True for a command that outlives its run.
    public var isBackground: Bool
    public var startedAt: Date?
    public var endedAt: Date?
    public var locations: [FileLocation]
    /// The call's arguments as JSON text, at most 8 KiB. The rest is read with `LoadBody(.input)`.
    public var input: String?
    /// The end of the output, at most 8 KiB. The rest is read with `LoadBody(.output)`.
    public var outputTail: String
    /// All output produced so far, in UTF-8 bytes.
    public var outputBytes: Int
    /// True when `outputTail` is not everything.
    public var outputTruncated: Bool
    /// For `.edit`: one entry per file. The patch is read with `LoadBody(.diff)`.
    public var files: [FileChange]
    /// For `.mcp`: the server's name.
    public var server: String?
    public var review: ToolReview?
    /// What the call made for the person to look at. Optional, because a feed that an earlier version of the app saved has none.
    public var made: [Made]?

    public init(kind: ToolKind, name: String? = nil, command: String? = nil, cwd: String? = nil, exitCode: Int? = nil, isBackground: Bool = false,
                startedAt: Date? = nil, endedAt: Date? = nil, locations: [FileLocation] = [], input: String? = nil, outputTail: String = "",
                outputBytes: Int = 0, outputTruncated: Bool = false, files: [FileChange] = [], server: String? = nil, review: ToolReview? = nil, made: [Made]? = nil) {
        self.kind = kind
        self.name = name
        self.command = command
        self.cwd = cwd
        self.exitCode = exitCode
        self.isBackground = isBackground
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.locations = locations
        self.input = input
        self.outputTail = outputTail
        self.outputBytes = outputBytes
        self.outputTruncated = outputTruncated
        self.files = files
        self.server = server
        self.review = review
        self.made = made
    }
}

/// A picture, a page or a file that an agent made. It has a path, an address or both.
public struct Made: Sendable, Codable, Hashable {
    /// `page`: HTML that can be used, not only looked at.
    public enum Kind: String, Sendable, Codable { case image, page, file }
    public var kind: Kind
    public var name: String
    /// Absolute, on the computer. Read with `FetchFile`.
    public var path: String?
    /// Where the agent published it: https only.
    public var url: URL?
    public init(_ kind: Kind, name: String, path: String? = nil, url: URL? = nil) {
        self.kind = kind
        self.name = name
        self.path = path
        self.url = url
    }
}

/// Where one task of the agent's plan is.
public enum PlanEntryState: String, Sendable, Codable { case pending, inProgress, done }

/// One task of the agent's plan.
public struct PlanEntry: Sendable, Codable, Equatable, Identifiable {
    /// Position in the plan.
    public var id: Int
    public var text: String
    public var state: PlanEntryState
    public init(id: Int, text: String, state: PlanEntryState) {
        self.id = id
        self.text = text
        self.state = state
    }
}

/// The agent's task list (`entries`), or a plan proposed for review (`markdown`).
public struct Plan: Sendable, Codable, Equatable {
    public var entries: [PlanEntry]
    public var markdown: String?
    public init(entries: [PlanEntry] = [], markdown: String? = nil) {
        self.entries = entries
        self.markdown = markdown
    }

    /// What the task chip says: "Task 4 of 5" and the task's text. Rule: the first entry in progress; without one, the
    /// last finished entry; nil for a plan without entries or with nothing started.
    public var current: (number: Int, total: Int, text: String)? {
        if let index = entries.firstIndex(where: { $0.state == .inProgress }) { return (index + 1, entries.count, entries[index].text) }
        guard let index = entries.lastIndex(where: { $0.state == .done }) else { return nil }
        return (index + 1, entries.count, entries[index].text)
    }
}

/// `.mention`: a file on the computer named with `@`. `.image` and `.file`: sent from the phone, or already on the computer.
public enum AttachmentKind: String, Sendable, Codable { case image, file, mention }

/// A file, an image or a mention that belongs to a message.
public struct Attachment: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var kind: AttachmentKind
    public var name: String
    /// Its path on the computer, once it is there. Images are fetched from it with `FetchFile`.
    public var path: String?
    /// Set after the bytes were uploaded and before the message was sent.
    public var upload: UploadID?
    public var mimeType: String?
    public var bytes: Int?
    /// Pixel size of an image, so its box is reserved before the bytes arrive.
    public var width: Int?
    public var height: Int?
    public init(id: String, kind: AttachmentKind, name: String, path: String? = nil, upload: UploadID? = nil, mimeType: String? = nil,
                bytes: Int? = nil, width: Int? = nil, height: Int? = nil) {
        self.id = id
        self.kind = kind
        self.name = name
        self.path = path
        self.upload = upload
        self.mimeType = mimeType
        self.bytes = bytes
        self.width = width
        self.height = height
    }
}

/// Where a message of the person stands. `.waitingOnPhone` and `.failed` exist only on this phone (the outbox).
public enum Delivery: String, Sendable, Codable { case waitingOnPhone, queuedOnBridge, sent, failed }

/// What makes an item a person's message.
public struct UserMessage: Sendable, Codable, Equatable {
    /// Made on the phone before sending. The same id is sent again on every retry; the bridge answers a repeat with the first result.
    public var clientMessageID: String?
    public var attachments: [Attachment]
    /// True when the message joined a running turn.
    public var isSteer: Bool
    /// True when it was typed in another client (a terminal).
    public var fromElsewhere: Bool
    public init(clientMessageID: String? = nil, attachments: [Attachment] = [], isSteer: Bool = false, fromElsewhere: Bool = false) {
        self.clientMessageID = clientMessageID
        self.attachments = attachments
        self.isSteer = isSteer
        self.fromElsewhere = fromElsewhere
    }
}

/// A line from the bridge or the agent that is neither a message nor a step.
public struct Notice: Sendable, Codable, Equatable {
    /// How loud the notice is.
    public enum Level: String, Sendable, Codable { case info, warning, error }
    public var level: Level
    /// A word: `retrying`, `compacted`, `agent_crashed`, `mode_not_applied`. Unknown words are shown by the item's text alone.
    public var code: String
    /// For `retrying`: when the next attempt starts, and which attempt it is.
    public var retryAt: Date?
    public var attempt: Int?
    public init(level: Level = .info, code: String = "", retryAt: Date? = nil, attempt: Int? = nil) {
        self.level = level
        self.code = code
        self.retryAt = retryAt
        self.attempt = attempt
    }
}

/// What an item is. Text of every kind is in `Item.text`.
public enum ItemContent: Sendable, Codable, Equatable {
    case user(UserMessage)
    case assistant
    case thought
    case tool(ToolCall)
    case plan(Plan)
    /// The request as it is now. The same object arrives through `LinkEvent.requests`.
    case request(Request)
    case notice(Notice)
    /// A kind this app version does not know. Drawn as a plain row from `title` and `text`. Never dropped.
    case unknown
}

/// One entry of a session's timeline. Replaced whole by id; its place is its `seq`.
/// Text and output grow through `FeedEvent.textDelta` until the next whole item replaces them.
public struct Item: Sendable, Codable, Equatable, Identifiable {
    public var id: ItemID
    /// Position in the session's timeline, from the bridge. Items are drawn in rising order. It never changes, and a
    /// new item gets a higher value than every item the session holds. Values are not dense. Items made on the phone
    /// (tests, the demo) may all carry 0: they then keep the order they arrived in.
    public var seq: Int
    public var turnID: TurnID?
    public var status: ItemStatus
    /// Arrival time at the bridge. Missing for some history read from the agent.
    public var at: Date?
    /// One line, always filled, so that an unknown kind can still be drawn.
    public var title: String
    /// The body: assistant, thought, user and notice text; a text form of a plan; empty for tools.
    public var text: String
    /// True when the bridge cut `text` (above 64 KiB). The rest is read with `LoadBody(.text)`.
    public var isTruncated: Bool
    /// The whole text's length in UTF-8 bytes; larger than `text` when `isTruncated`. 0: not known.
    public var textBytes: Int
    /// Set on items made by a sub-agent: the `.tool` item of kind `.agent` that stands for it. Such items are not rows of their own.
    public var parent: ItemID?
    public var content: ItemContent

    public init(id: ItemID, seq: Int = 0, turnID: TurnID? = nil, status: ItemStatus = .done, at: Date? = nil, title: String = "", text: String = "",
                isTruncated: Bool = false, textBytes: Int = 0, parent: ItemID? = nil, content: ItemContent) {
        self.id = id
        self.seq = seq
        self.turnID = turnID
        self.status = status
        self.at = at
        self.title = title
        self.text = text
        self.isTruncated = isTruncated
        self.textBytes = textBytes
        self.parent = parent
        self.content = content
    }
}

/// A message waiting on the bridge for the running turn to end. It cannot be changed in place: Edit removes it
/// (`EditQueue(.remove)`) and puts its text back into the composer.
public struct QueueItem: Sendable, Codable, Equatable, Identifiable {
    public var id: QueueItemID
    /// The id the turn will have when the message starts one.
    public var turnID: TurnID?
    public var clientMessageID: String?
    public var text: String
    /// The bridge shows at most 4 KiB of a queued message. True: `text` is cut. Only the phone that sent the message
    /// holds all of it (its outbox entry), so no other device offers Edit for it.
    public var isTruncated: Bool
    public var attachments: [Attachment]
    public var createdAt: Date
    public init(id: QueueItemID, turnID: TurnID? = nil, clientMessageID: String? = nil, text: String, isTruncated: Bool = false,
                attachments: [Attachment] = [], createdAt: Date) {
        self.id = id
        self.turnID = turnID
        self.clientMessageID = clientMessageID
        self.text = text
        self.isTruncated = isTruncated
        self.attachments = attachments
        self.createdAt = createdAt
    }
}
