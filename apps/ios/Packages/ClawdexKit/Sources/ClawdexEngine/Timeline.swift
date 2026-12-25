import ClawdexDomain
import ClawdexText
import Foundation
import Observation

/// What a fold says about its run.
public enum FoldState: String, Sendable, Codable { case running, waiting, finished, failed, stopped }

/// A person's message: sent, queued, waiting on the phone, or failed.
public struct UserRow: Equatable, Sendable {
    public var text: String
    public var attachments: [Attachment]
    public var at: Date?
    public var delivery: Delivery
    public var isSteer: Bool
    /// Set for a message that still waits in this phone's outbox: Edit and Delete act on this id.
    public var outboxID: String?
    /// Set for a message that waits in the bridge's queue: "Send now" and Delete act on this id.
    public var queueID: QueueItemID?
    /// Why sending failed, when it did, with the one next action.
    public var failure: FailureCopy?
    public init(text: String, attachments: [Attachment] = [], at: Date? = nil, delivery: Delivery = .sent, isSteer: Bool = false, outboxID: String? = nil,
                queueID: QueueItemID? = nil, failure: FailureCopy? = nil) {
        self.queueID = queueID
        self.text = text
        self.attachments = attachments
        self.at = at
        self.delivery = delivery
        self.isSteer = isSteer
        self.outboxID = outboxID
        self.failure = failure
    }
}

/// Text an agent wrote.
public struct ProseRow: Equatable, Sendable {
    public var item: ItemID
    /// The whole text for a finished item. For a streaming item this is what had arrived when the row was derived:
    /// the view reads `SessionFeed.liveText(item)` instead.
    public var text: String
    public var isStreaming: Bool
    public var isReasoning: Bool
    public var isTruncated: Bool
    public init(item: ItemID, text: String, isStreaming: Bool = false, isReasoning: Bool = false, isTruncated: Bool = false) {
        self.item = item
        self.text = text
        self.isStreaming = isStreaming
        self.isReasoning = isReasoning
        self.isTruncated = isTruncated
    }
}

/// The one line that stands for a run's steps.
public struct FoldRow: Equatable, Sendable {
    public var turn: TurnID
    public var state: FoldState
    /// Nil for history the bridge did not see: the fold then shows no duration.
    public var startedAt: Date?
    /// Nil while it runs: the view counts from `startedAt`.
    public var endedAt: Date?
    public var steps: Int
    public var isExpanded: Bool
    public init(turn: TurnID, state: FoldState, startedAt: Date? = nil, endedAt: Date? = nil, steps: Int, isExpanded: Bool) {
        self.turn = turn
        self.state = state
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.steps = steps
        self.isExpanded = isExpanded
    }
}

/// How a step ended, for its trailing mark.
public enum StepResult: Equatable, Sendable {
    case passed
    /// `1 failed`, `exit 2`.
    case failed(String)
    /// The turn ended while the step ran.
    case cutOff
    case counts(additions: Int, deletions: Int)
}

/// One line of the short diff under an edit step.
public struct DiffPreviewLine: Equatable, Sendable {
    public var kind: DiffLineKind
    public var text: String
    public init(kind: DiffLineKind, text: String) {
        self.kind = kind
        self.text = text
    }
}

/// One step of a run: a verb, a target and a result.
public struct StepRow: Equatable, Sendable {
    /// One item, or several of the same kind merged ("Read 4 files and searched twice").
    public var items: [ItemID]
    public var kind: ToolKind
    /// "Ran", "Edited", "Read 4 files and searched twice", "Thought for 9s".
    public var verb: String
    /// The command, path or address, drawn in mono. Nil when the verb says it all.
    public var target: String?
    public var result: StepResult?
    public var isRunning: Bool
    /// At most 5 lines of the first hunk of an edit.
    public var diffPreview: [DiffPreviewLine]
    /// For an edit: the path Changes opens at.
    public var path: String?
    public var opensDetail: Bool
    public init(items: [ItemID], kind: ToolKind, verb: String, target: String? = nil, result: StepResult? = nil, isRunning: Bool = false,
                diffPreview: [DiffPreviewLine] = [], path: String? = nil, opensDetail: Bool = true) {
        self.items = items
        self.kind = kind
        self.verb = verb
        self.target = target
        self.result = result
        self.isRunning = isRunning
        self.diffPreview = diffPreview
        self.path = path
        self.opensDetail = opensDetail
    }
}

/// The files a run changed, under its answer.
public struct FilesRow: Equatable, Sendable {
    public var turn: TurnID
    public var files: [FileChange]
    public var branch: String?
    public var canCommit: Bool
    public init(turn: TurnID, files: [FileChange], branch: String? = nil, canCommit: Bool = false) {
        self.turn = turn
        self.files = files
        self.branch = branch
        self.canCommit = canCommit
    }
}

/// The line under a finished run: when it ended, how long it took, and Copy for the answer.
public struct FooterRow: Equatable, Sendable {
    public var turn: TurnID
    /// The answer's Markdown source, for Copy.
    public var copyText: String
    public var endedAt: Date?
    public var seconds: Double?
    public init(turn: TurnID, copyText: String, endedAt: Date? = nil, seconds: Double? = nil) {
        self.turn = turn
        self.copyText = copyText
        self.endedAt = endedAt
        self.seconds = seconds
    }
}

/// What the buttons of an error row do.
public enum ErrorAction: Equatable, Sendable { case signIn(AgentID), restartAgent(AgentID), tryAgain, copyDetails, openComputer, updateBridge }

/// A failed run: what happened, what it means, what to do.
public struct ErrorRow: Equatable, Sendable {
    public var title: String
    public var explanation: String
    /// The raw message for the mono box, at most 4 lines shown.
    public var detail: String?
    /// The first action is the small primary button; `.copyDetails` is always last and a text button.
    public var actions: [ErrorAction]
    public init(title: String, explanation: String, detail: String? = nil, actions: [ErrorAction]) {
        self.title = title
        self.explanation = explanation
        self.detail = detail
        self.actions = actions
    }
}

/// A sub-agent's work: one row that stands for all the items it made.
public struct SubagentRow: Equatable, Sendable {
    /// The tool item of kind `.agent`. Step detail lists its children.
    public var item: ItemID
    public var title: String
    public var status: ItemStatus
    /// The title of the newest item it made.
    public var lastLine: String
    public var steps: Int
    public init(item: ItemID, title: String, status: ItemStatus, lastLine: String = "", steps: Int = 0) {
        self.item = item
        self.title = title
        self.status = status
        self.lastLine = lastLine
        self.steps = steps
    }
}

/// One row of the thread. Row ids are stable for the life of the session, so the list never rebuilds a row that did not change:
/// `m:<client message id>` a person's message that has one (it keeps this id while it waits on the phone, waits in the
/// bridge's queue and after it became an item, so the bubble is never replaced); `u:<item>` a person's message without one;
/// `q:<queue item>` a queued message without one; `p:<item>` agent text; `fold:<turn>`; `s:<first item>` step (the id does
/// not change when more items merge into it); `files:<turn>`; `foot:<turn>`; `req:<request>`; `err:<turn>`; `n:<item>` notice;
/// `sub:<item>`; `x:<item>` unknown kind; `earlier`; `working`.
public struct TimelineRow: Identifiable, Equatable, Sendable {
    /// The kinds of rows the list draws.
    public enum Content: Equatable, Sendable {
        case user(UserRow)
        case prose(ProseRow)
        case fold(FoldRow)
        case step(StepRow)
        case files(FilesRow)
        case footer(FooterRow)
        /// A closed request: "Approved: `npm run db:migrate`", "Rejected", "Answered on studio-mac".
        case request(text: String, allowed: Bool?)
        case error(ErrorRow)
        /// A line from the bridge or the agent: "Retrying (2)", "Context was compacted". `retryAt` drives a countdown.
        case notice(text: String, level: Notice.Level, retryAt: Date?)
        case subagent(SubagentRow)
        case unknown(title: String, text: String)
        /// "Show earlier messages", or a spinner while they load.
        case earlier(isLoading: Bool)
        /// The agent is busy and nothing is streaming: the ring and "Thinking".
        case working(label: String)
    }
    public var id: String
    public var content: Content
    public init(id: String, _ content: Content) {
        self.id = id
        self.content = content
    }
}

/// Text that is still arriving. Only the row that shows it observes it, so a delta redraws one row and nothing else.
///
/// Rule for a long open block (a big code fence): while the tail that has to be parsed again is larger than
/// `slowTailBytes`, new text is held back and parsed at most every `slowInterval` seconds, so one huge block cannot
/// take the main actor 20 times a second. `flush()` parses what is held; the feed calls it `slowInterval` after the last
/// delta and when the item settles.
@MainActor @Observable public final class LiveText {
    public nonisolated static let slowTailBytes = 8_192
    public nonisolated static let slowInterval = 0.2

    public package(set) var markdown = StreamingMarkdown()
    /// Text that arrived but is not parsed into `blocks` yet.
    public package(set) var held = ""
    private var parsedAt = Date.distantPast

    /// Everything that arrived, for Copy.
    public var text: String { markdown.text + held }
    public var blocks: [MarkdownBlock] { markdown.blocks }

    public init(_ text: String = "") {
        markdown = StreamingMarkdown(text)
    }

    /// Adds a delta. Rule: a tail longer than `slowTailBytes` is parsed at most every `slowInterval` seconds; the rest is held.
    package func append(_ delta: String, now: Date = Date()) {
        if markdown.tailBytes > LiveText.slowTailBytes, now.timeIntervalSince(parsedAt) < LiveText.slowInterval {
            held += delta
            return
        }
        markdown.append(held + delta)
        held = ""
        parsedAt = now
    }

    /// Parses what `append` held back. Called when the item settles.
    package func flush() {
        guard !held.isEmpty else { return }
        markdown.append(held)
        held = ""
    }
}

/// The state of one session as the bridge described it. A value: copy it, apply events, compare.
public struct FeedState: Sendable, Codable, Equatable {
    /// The most output the phone keeps per running command. Older output is dropped from the front; the whole is read with `LoadBody`.
    public static let maxOutputTail = 65_536

    public var summary: SessionSummary
    public var head = SessionHead()
    public var turns: [Turn] = []
    /// In timeline order.
    public var items: [Item] = []
    /// Continues towards older items through `LoadEarlier`. Nil: the phone holds the beginning.
    public var earlier: String?
    /// The position of this state on the bridge, sent back in the next `OpenSession`.
    public var cursor: Cursor?
    /// Items whose text or output the phone holds only in part. Opening one reads it with `LoadBody`.
    public var incomplete: Set<ItemID> = []

    public init(summary: SessionSummary) { self.summary = summary }

    /// The agent's task list: the newest plan item that has entries.
    public var plan: Plan? {
        for item in items.reversed() {
            if case .plan(let plan) = item.content, !plan.entries.isEmpty { return plan }
        }
        return nil
    }

    /// Takes the answer to `OpenSession`. Rule: `replaces` -> turns, items, `earlier` and `incomplete` are replaced;
    /// else turns and items are inserted or replaced by id (new items go to the end). Summary, head and cursor are always replaced.
    public mutating func apply(_ opening: FeedOpening) {
        summary = opening.summary
        head = opening.head
        cursor = opening.cursor
        if opening.replaces {
            turns = opening.turns
            items = opening.items
            earlier = opening.earlier
            incomplete = []
        } else {
            for turn in opening.turns { upsert(turn, into: &turns) }
            for item in opening.items { upsert(item, into: &items) }
        }
    }

    /// Puts a page of older items in front. Items the phone already holds are skipped.
    public mutating func prepend(_ page: FeedPage) {
        let held = Set(items.map(\.id))
        items = page.items.filter { !held.contains($0.id) } + items
        let heldTurns = Set(turns.map(\.id))
        turns = page.turns.filter { !heldTurns.contains($0.id) } + turns
        earlier = page.earlier
    }

    /// Applies one event. Rules:
    /// - `.session`, `.turn`, `.item`: replace by id; a new turn or item goes to the end; a replaced item keeps its place
    ///   and is no longer incomplete.
    /// - `.textDelta`: ignored for an item the phone does not hold. With `n` the UTF-8 bytes held for that field (an item's
    ///   text, or a tool's `outputBytes`): `offset == n` appends; `offset < n` drops the first `n - offset` bytes of the
    ///   delta on a character boundary and appends the rest; `offset > n` appends and marks the item incomplete.
    ///   A tool's tail is cut from the front to `maxOutputTail`.
    /// - `.position`: stores the cursor. `.lost`: `.reopen(withCursor: true)`. `.reset`: `.reopen(withCursor: false)`.
    /// Returns what the caller must do next.
    public mutating func apply(_ event: FeedEvent) -> FeedEffect {
        switch event {
        case .session(let newSummary, let newHead):
            summary = newSummary
            head = newHead
            return .structure
        case .turn(let turn):
            upsert(turn, into: &turns)
            return .structure
        case .item(let item):
            upsert(item, into: &items)
            incomplete.remove(item.id)
            return .structure
        case .textDelta(let id, let output, let offset, let text):
            guard let index = items.firstIndex(where: { $0.id == id }) else { return .none }
            if output {
                guard case .tool(var tool) = items[index].content else { return .none }
                let piece = FeedState.piece(of: text, offset: offset, held: tool.outputBytes)
                if offset > tool.outputBytes { incomplete.insert(id); tool.outputTruncated = true }
                tool.outputTail += piece
                tool.outputBytes = max(tool.outputBytes, offset + text.utf8.count)
                if tool.outputTail.utf8.count > FeedState.maxOutputTail {
                    tool.outputTail = FeedState.piece(of: tool.outputTail, offset: 0, held: tool.outputTail.utf8.count - FeedState.maxOutputTail)
                    tool.outputTruncated = true
                }
                items[index].content = .tool(tool)
            } else {
                let held = items[index].text.utf8.count
                if offset > held { incomplete.insert(id) }
                items[index].text += FeedState.piece(of: text, offset: offset, held: held)
            }
            return .textOnly
        case .position(let position):
            cursor = position
            return .none
        case .lost: return .reopen(withCursor: true)
        case .reset: return .reopen(withCursor: false)
        }
    }

    /// The part of a delta that is new. `offset` is where the delta starts, `held` how many bytes are already there.
    /// Rule: nothing to drop when `offset >= held`; else the first `held - offset` bytes go, rounded up to a character boundary.
    static func piece(of text: String, offset: Int, held: Int) -> String {
        let drop = held - offset
        guard drop > 0 else { return text }
        var dropped = 0
        var index = text.startIndex
        while index < text.endIndex, dropped < drop {
            dropped += text[index].utf8.count
            index = text.index(after: index)
        }
        return String(text[index...])
    }

    private func upsert<T: Identifiable>(_ value: T, into list: inout [T]) {
        if let index = list.firstIndex(where: { $0.id == value.id }) { list[index] = value } else { list.append(value) }
    }
}

/// What applying one event means for the screen.
public enum FeedEffect: Equatable, Sendable {
    /// Rows may have changed: derive again.
    case structure
    /// Only a text or an output grew: push the delta to the item's `LiveText`, no derive.
    case textOnly
    /// Nothing to draw.
    case none
    /// Open the session again: with the stored cursor after lost frames, without it after a reset (the state is dropped first).
    case reopen(withCursor: Bool)
}

/// Rules of the list itself.
public enum TimelineRules {
    /// The newest row counts as in view when the end of the content is at most this far below the visible end.
    public static let pinDistance = 24.0

    /// What the list does after its geometry changed.
    public enum Follow: Equatable, Sendable {
        case stay, scrollToEnd, setPinned(Bool)
    }

    /// A move of the list this soon after its visible area changed belongs to the layout, not to the person.
    /// A request to go to the end ("Scroll to latest", a sent message) counts as such a change.
    public static let layoutSettle = 0.3

    /// Keeps the newest row in view until the person scrolls away from it. Called after every change of the list's
    /// geometry. `distance`: how far the end of the content is below the visible end, with what covers the list
    /// counted as not visible. `isIdle`: the scroll phase is idle (no finger, no coasting, no animation).
    /// `sinceAreaChanged`: seconds since the list's size or insets last differed from the geometry seen before
    /// (the keyboard, a request card, a turn of the device, a screen that opens).
    /// Rule 1: pinned, idle and within `layoutSettle` of such a change: the layout moved the list, so it goes after
    /// its end and stays pinned. Rule 2, everything else: pinned means "at most `pinDistance` from the end".
    /// The scroll phase alone cannot decide: a tap on the status bar scrolls to the top in the idle phase.
    /// Growing text needs no rule: the size-change anchor keeps the end in view while pinned.
    public static func follow(isPinned: Bool, distance: Double, isIdle: Bool, sinceAreaChanged: Double) -> Follow {
        if isPinned, isIdle, sinceAreaChanged < layoutSettle { return distance > 1 ? .scrollToEnd : .stay }
        let atEnd = distance <= pinDistance
        return atEnd == isPinned ? .stay : .setPinned(atEnd)
    }
}

/// Turns a feed's state into the rows the list draws.
public enum TimelineDeriver {
    /// How many rows the list holds at most. Older rows are behind "Show earlier messages".
    public static let window = 300

    /// Turns a feed into rows. Pure: same input, same rows. Runs on the main actor once per applied batch that returned
    /// `.structure` (3,000 items took 0.4 ms on the build machine).
    ///
    /// Rules, in order:
    /// 1. Walk `items` in their order, leaving out items with a `parent` (they belong to a sub-agent's row). A person's
    ///    message is a `user` row. After the items come the bridge's queued messages (`head.queue`), then the messages
    ///    waiting in this phone's outbox (`waitingOnPhone`). A message is shown once: a queued or waiting message whose
    ///    client message id already has a row is left out (the row nearer the top wins).
    /// 2. Items with the same `turnID` are one run. A run with at least one step (a tool or a thought) gets a `fold` row
    ///    directly under its person's message, or first when it has none. Fold state: turn starting, running or stopping ->
    ///    `.running`, or `.waiting` while a request of that turn is open; completed -> `.finished`; failed -> `.failed`;
    ///    interrupted -> `.stopped`.
    /// 3. A fold is expanded while its turn runs, when the turn failed or was stopped and is the latest, when `expanded`
    ///    contains its id, or when `stepsOpen` is true. Expanded: every row of the run in order. Folded: only the fold row,
    ///    then what rule 4 keeps.
    /// 4. Always outside the fold: the run's answer (`Turn.finalItem`; without one, the last assistant item of the run),
    ///    closed requests (text from `RequestRules.closedText`), error rows and notices. An open request is no row: it is
    ///    the card above the composer.
    /// 5. Steps: tool items become `step` rows. Neighbours of kind read and search merge into one row ("Read 4 files and
    ///    searched twice"); other kinds never merge. A tool of kind agent is a `subagent` row that counts its children.
    ///    A thought is a step "Thought", left out unless `showReasoning`. Result: status failed -> `.failed` with the exit
    ///    code when there is one; interrupted -> `.cutOff`; an edit -> `.counts`; a command that passed -> `.passed`.
    /// 6. After a settled turn: a `files` row when `Turn.files` is not empty, then a `footer` row when it has an answer,
    ///    then an `error` row when it failed: title `Wording.failure(...).text` by `TurnError.code`, explanation
    ///    `Wording.failedRun`, detail the error's own message, actions the catalogue's action first and `.copyDetails` last.
    /// 7. While a turn runs and its last row is neither streaming text nor a running step, a `working` row ends the list.
    /// 8. Keep the newest `window` rows; put an `earlier` row first when rows were cut or `state.earlier` is set.
    public static func rows(_ state: FeedState, waitingOnPhone: [UserRow] = [], expanded: Set<String> = [], stepsOpen: Bool = false,
                            showReasoning: Bool = false, agentName: String = "The agent", thisDevice: String = "") -> [TimelineRow] {
        // Seam body: rules 1 and 4 for text only, so a thread shows something. The engine piece implements the rest;
        // the demo scenes hold the rows it must produce.
        var rows: [TimelineRow] = []
        for item in state.items where item.parent == nil {
            switch item.content {
            case .user(let message):
                let id = message.clientMessageID.map { "m:\($0)" } ?? "u:\(item.id)"
                rows.append(TimelineRow(id: id, .user(UserRow(text: item.text, attachments: message.attachments, at: item.at, isSteer: message.isSteer))))
            case .assistant:
                rows.append(TimelineRow(id: "p:\(item.id)", .prose(ProseRow(item: item.id, text: item.text, isStreaming: item.status == .running, isTruncated: item.isTruncated))))
            case .notice(let notice):
                rows.append(TimelineRow(id: "n:\(item.id)", .notice(text: item.text, level: notice.level, retryAt: notice.retryAt)))
            case .unknown:
                rows.append(TimelineRow(id: "x:\(item.id)", .unknown(title: item.title, text: item.text)))
            default:
                continue
            }
        }
        var shown = Set(rows.map(\.id))
        for queued in state.head.queue {
            let id = queued.clientMessageID.map { "m:\($0)" } ?? "q:\(queued.id)"
            guard shown.insert(id).inserted else { continue }
            rows.append(TimelineRow(id: id, .user(UserRow(text: queued.text, attachments: queued.attachments, at: queued.createdAt, delivery: .queuedOnBridge, queueID: queued.id))))
        }
        for (index, row) in waitingOnPhone.enumerated() {
            let id = "m:\(row.outboxID ?? String(index))"
            guard shown.insert(id).inserted else { continue }
            rows.append(TimelineRow(id: id, .user(row)))
        }
        if state.earlier != nil || rows.count > window {
            rows = [TimelineRow(id: "earlier", .earlier(isLoading: false))] + rows.suffix(window)
        }
        return rows
    }
}
