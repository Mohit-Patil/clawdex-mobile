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
    /// Set for a message that waits in the bridge's queue: "Send now", Edit and Delete act on this id.
    public var queueID: QueueItemID?
    /// False for a queued message this phone cannot write again: another device sent it, and the bridge cut its text
    /// or it carries files. Its menu then has no Edit.
    public var canEdit = true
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

/// One Markdown block of a text an agent wrote. A long answer is one row per block, so the list measures and keeps in place
/// small pieces. The menu of every block is the whole message's (`SessionFeed.messageText`).
public struct ProseRow: Equatable, Sendable {
    public var item: ItemID
    /// Position in the message; 0 brings the space above a message, a later block the space between blocks.
    public var block: Int
    /// The block. For a streaming one this is what had arrived when the row was derived: the view draws
    /// `SessionFeed.block(of:)`, which follows the text.
    public var content: MarkdownBlock
    /// This block can still change. Blocks before it are final and never drawn again.
    public var isStreaming: Bool
    /// The message's last block: while it streams it ends with the caret.
    public var isLast: Bool
    /// Only on the last block: the phone holds only the first part of the message, and the row ends with "Show the whole answer".
    public var isTruncated: Bool
    public init(item: ItemID, block: Int, content: MarkdownBlock, isStreaming: Bool = false, isLast: Bool = true, isTruncated: Bool = false) {
        self.item = item
        self.block = block
        self.content = content
        self.isStreaming = isStreaming
        self.isLast = isLast
        self.isTruncated = isTruncated
    }

    /// The rows of one message, `p:<item>:<block>`. Empty for a text without a block.
    public static func rows(_ item: ItemID, _ prose: ProseBlocks, isTruncated: Bool = false) -> [TimelineRow] {
        prose.blocks.enumerated().map { index, block in
            let isLast = index == prose.blocks.count - 1
            return TimelineRow(id: "p:\(item):\(index)", .prose(ProseRow(item: item, block: index, content: block, isStreaming: index >= prose.finalCount,
                                                                       isLast: isLast, isTruncated: isLast && isTruncated)))
        }
    }
}

/// A message's text as blocks. The first `finalCount` cannot change any more.
public struct ProseBlocks: Equatable, Sendable {
    public var blocks: [MarkdownBlock]
    public var finalCount: Int
    /// `isStreaming`: the message still grows.
    public init(_ markdown: StreamingMarkdown, isStreaming: Bool) {
        blocks = markdown.blocks
        finalCount = isStreaming ? markdown.finalCount : markdown.blocks.count
    }
    public init(_ item: Item) { self.init(StreamingMarkdown(item.text), isStreaming: item.status == .running) }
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
    /// "Ran", "Edited", "Read 4 files and searched twice", "Thought".
    public var verb: String
    /// The command, path or address, drawn in mono. Nil when the verb says it all.
    public var target: String?
    public var result: StepResult?
    public var isRunning: Bool
    /// At most 5 lines of the first hunk of an edit. Filled only for the newest edit of a run that has not ended.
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

/// What the buttons of an error row do. `.tryAgain` calls `SessionFeed.tryAgain(ErrorRow.turn)`.
public enum ErrorAction: Equatable, Sendable {
    case signIn(AgentID), restartAgent(AgentID), tryAgain, copyDetails, openComputer, updateBridge

    /// The button's words.
    public var label: String {
        switch self {
        case .signIn: "Sign in"
        case .restartAgent: "Restart agent"
        case .tryAgain: "Try again"
        case .copyDetails: "Copy details"
        case .openComputer: "Open computer"
        case .updateBridge: "Update bridge"
        }
    }
}

/// A failed run: what happened, what it means, what to do.
public struct ErrorRow: Equatable, Sendable {
    public var turn: TurnID
    public var title: String
    public var explanation: String
    /// The raw message for the mono box, at most 4 lines shown.
    public var detail: String?
    /// The first action is the small primary button, a second one a small secondary button; `.copyDetails` is always
    /// last and a text button.
    public var actions: [ErrorAction]
    public init(turn: TurnID, title: String, explanation: String, detail: String? = nil, actions: [ErrorAction]) {
        self.turn = turn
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
/// `q:<queue item>` a queued message without one; `p:<item>:<n>` block n of an agent's text; `fold:<turn>`; `s:<first item>` step (the id does
/// not change when more items merge into it); `files:<turn>`; `foot:<turn>`; `req:<request>`; `err:<turn>`; `n:<item>` notice;
/// `sub:<item>`; `x:<item>` unknown kind; `more:<turn>` the steps a running fold does not show; `earlier`; `working`.
public struct TimelineRow: Identifiable, Equatable, Sendable {
    /// The kinds of rows the list draws.
    public enum Content: Equatable, Sendable {
        case user(UserRow)
        case prose(ProseRow)
        case fold(FoldRow)
        case step(StepRow)
        case files(FilesRow)
        case footer(FooterRow)
        /// A closed request, one line of plain text: "Approved: npm run db:migrate", "Rejected", "Answered on iPad".
        case request(text: String, allowed: Bool?)
        case error(ErrorRow)
        /// A line from the bridge or the agent: "Retrying (2)", "Context was compacted". `retryAt` drives a countdown.
        case notice(text: String, level: Notice.Level, retryAt: Date?)
        case subagent(SubagentRow)
        case unknown(title: String, text: String)
        /// "Show earlier messages"; a spinner while they load; "Could not load. Try again" after a failure.
        case earlier(isLoading: Bool, failed: Bool)
        /// The steps of a run in progress that are not shown: "112 earlier steps". A tap shows them
        /// (`SessionFeed.showAllSteps`). `count` 0 reads "Earlier in this run".
        case hiddenSteps(turn: TurnID, count: Int)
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

/// Text that is still arriving. Only the rows of blocks that can still change observe it, so a delta redraws one row and nothing else.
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
    /// Returns true when a block was added or became final: the message's rows are then other ones, and the feed derives again.
    @discardableResult package func append(_ delta: String, now: Date = Date()) -> Bool {
        if markdown.tailBytes > LiveText.slowTailBytes, now.timeIntervalSince(parsedAt) < LiveText.slowInterval {
            held += delta
            return false
        }
        parsedAt = now
        return parse(held + delta)
    }

    private func parse(_ text: String) -> Bool {
        let before = (markdown.blocks.count, markdown.finalCount)
        markdown.append(text)
        held = ""
        return before != (markdown.blocks.count, markdown.finalCount)
    }

    /// Parses what `append` held back. Called when the item settles. Returns what `append` does.
    @discardableResult package func flush() -> Bool { held.isEmpty ? false : parse(held) }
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

    /// Takes the answer to `OpenSession` or `CreateSession`. Summary, head and cursor are always replaced. Turns and items:
    /// - a whole answer (`replaces`) whose history is `.ready` replaces turns, items, `earlier` and `incomplete`;
    /// - a whole answer whose history is still loading or unavailable changes nothing else: what the phone saved stays
    ///   on screen, `head.history` says why it may be old, and after a loading one a `.reset` follows;
    /// - an answer that holds only changes stores its turns by id and its items by `store`; `earlier` is kept.
    /// The session's open requests are not kept here: the store replaces its own with `opening.requests`.
    public mutating func apply(_ opening: FeedOpening) {
        summary = opening.summary
        head = opening.head
        cursor = opening.cursor
        if opening.replaces {
            guard opening.head.history == .ready else { return }
            turns = opening.turns
            items = opening.items
            earlier = opening.earlier
            incomplete = []
        } else {
            for turn in opening.turns { upsert(turn, into: &turns) }
            for item in opening.items { store(item) }
        }
    }

    /// Stores one item. Rules:
    /// - an item the phone holds is replaced in place. The whole item wins over what deltas built, with one exception:
    ///   when it is cut (`isTruncated`) and the phone holds at least `textBytes` of its text without a hole, the phone
    ///   keeps its own text, so the end of a long answer does not vanish at the moment it is complete;
    /// - a new item goes where its `seq` puts it: after the last item whose `seq` is not higher;
    /// - a new item whose `seq` is lower than that of every item the phone holds lies in a part of the timeline that
    ///   is not loaded. It is dropped; the page that covers that part brings it.
    private mutating func store(_ item: Item) {
        if let index = items.firstIndex(where: { $0.id == item.id }) {
            var whole = item
            let held = items[index].text
            if item.isTruncated, item.textBytes > 0, !incomplete.contains(item.id), held.utf8.count >= item.textBytes {
                whole.text = held
                whole.isTruncated = false
            } else {
                incomplete.remove(item.id)
            }
            items[index] = whole
            return
        }
        if let first = items.first, item.seq < first.seq { return }
        items.insert(item, at: (items.lastIndex { $0.seq <= item.seq } ?? -1) + 1)
    }

    /// Puts a page of older items in front. A page is not a cut: it never replaces a turn or an item the phone holds.
    public mutating func prepend(_ page: FeedPage) {
        let held = Set(items.map(\.id))
        items = page.items.filter { !held.contains($0.id) } + items
        let heldTurns = Set(turns.map(\.id))
        turns = page.turns.filter { !heldTurns.contains($0.id) } + turns
        earlier = page.earlier
    }

    /// Applies one event. Rules:
    /// - `.session`, `.turn`: replace by id; a new turn goes to the end. `.item`: `store`.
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
            store(item)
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
    /// Only a text or an output grew: push the delta to the item's `LiveText`; derive only when that says so (a new block).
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

/// What the person did to the folds of one session. It wins over every default.
public struct FoldChoices: Sendable, Equatable {
    /// Fold row id to the last tap: open or closed.
    public var open: [String: Bool] = [:]
    /// Folds whose earlier steps the person asked to see (a tap on the `hiddenSteps` row).
    public var whole: Set<String> = []
    public init() {}
}

/// What the deriver needs besides a feed's state: names, settings, and what other stores know.
public struct RowContext: Sendable, Equatable {
    public var agentName = "The agent"
    public var computerName = "the computer"
    /// This phone's id (`AppEnvironment.deviceID`), to tell "answered here" from "answered on another device".
    public var deviceID = ""
    /// The settings "Steps: Open" and "Show thoughts".
    public var stepsOpen = false
    public var showReasoning = false
    /// The folder's branch, and whether there is something to commit, for the files row (`ComputerStore.git`).
    public var branch: String?
    public var canCommit = false
    /// The session's agent has no problem right now: an error row then offers no "Sign in" and no "Restart agent".
    public var agentReady = false
    /// The first lines of edits already read, by item (`SessionFeed.previews`).
    public var previews: [ItemID: [DiffPreviewLine]] = [:]
    public var isLoadingEarlier = false
    public var earlierFailed = false
    /// How many rows the list holds. `SessionFeed.loadEarlier` raises it by `TimelineDeriver.window`.
    public var rowLimit = TimelineDeriver.window
    public init() {}
}

/// Turns a feed's state into the rows the list draws.
public enum TimelineDeriver {
    /// How many rows the list holds at first. Older rows are behind "Show earlier messages".
    public static let window = 300
    /// How many rows of a run in progress an open fold shows; the ones before are one `hiddenSteps` row.
    public static let runningTail = 8

    /// Turns a feed into rows. Pure: same input, same rows. `blocks` gives a message's blocks; the feed keeps them, so a
    /// finished text is parsed once. Runs on the main actor once per applied batch that returned
    /// `.structure` (3,000 items took 0.4 ms on the build machine).
    ///
    /// Rules, in order:
    /// 1. Walk `items` in their order, leaving out items with a `parent` (they belong to a sub-agent's row) and plan
    ///    items (the task chip and the plan sheet show the plan). Items with the same `turnID` are one run; its rows sit
    ///    together where its first item is. An item without a turn is a row of its own between the runs. A person's
    ///    message is a `user` row. After the items come the bridge's queued messages (`head.queue`), then the messages
    ///    waiting in this phone's outbox (`waitingOnPhone`). A message is shown once: of two rows with the same client
    ///    message id the one nearer the top stays and takes the other's `queueID` and `outboxID`. A queued row without
    ///    an `outboxID` has `canEdit` false when its text is cut or it has an attachment that is not a mention.
    /// 2. A run: the person's message first (the user items that lead the run), then a `fold` row when the run has at
    ///    least one step, then its rows. A user item later in the run is a steer and stays in its place. `FoldRow.steps`
    ///    is the larger of `Turn.steps` and the run's tool items without a parent that the phone holds. Fold state:
    ///    turn starting, running or stopping -> `.running`, or `.waiting` while a request item of the run is open;
    ///    completed -> `.finished`; failed -> `.failed`; interrupted -> `.stopped`. Items of a turn the phone holds no
    ///    `Turn` for are a finished run without times.
    /// 3. A fold is open by default while its turn has not ended, when its turn failed or was stopped and is the last
    ///    of `state.turns`, or when `context.stepsOpen` is true. `folds.open[<fold row id>]` overrides the default both
    ///    ways: the person's last tap wins. Open: every row of the run in order. Closed: only the fold row, then what
    ///    rule 4 keeps. A fold that is open only because of its turn (not by a tap, not by `stepsOpen`) shows the newest
    ///    `runningTail` of the rows a closed fold hides; the ones before them become one `hiddenSteps` row directly under
    ///    the fold row, unless `folds.whole` holds the fold's id. Its count is the fold's `steps` less the steps still
    ///    shown, so it is right also when the phone holds only the end of a long run. The blocks of one text count as one
    ///    row here.
    /// 4. Always outside the fold, each in its place: a steer, the run's answer (`Turn.finalItem`; without one, the last
    ///    assistant item of the run), closed requests (`RequestRules.closedText` with `context.deviceID`), error rows,
    ///    notices and items of a kind this version does not know. An open request is no row: it is the card above the
    ///    composer.
    /// 5. Steps: a tool item is a `step` row once it runs or has settled; a pending one is no row. Neighbours of kind read
    ///    and search merge into one row ("Read 4 files and searched twice"); it keeps the id and kind of its first item,
    ///    has no result, and counts a read as its locations (at least one) and a search as one. Items that make no row do
    ///    not split neighbours. Other kinds never merge. A tool of kind agent is a `subagent` row that counts its
    ///    children. A text is one `prose` row per block (`ProseRow.rows`), from `blocks`. A thought is a step with the verb "Thought", kind `.think` and no target; it is left out unless
    ///    `context.showReasoning`. Verb and target: execute "Ran" and the command; edit "Edited" and the path, or
    ///    "Edited 3 files"; read "Read" and the path; search "Searched" and the item's title; fetch "Fetched" and the
    ///    item's title; any other kind the item's title alone. Result: failed -> `.failed("exit N")` with the exit code,
    ///    else `.failed("failed")`; declined -> `.failed("declined")`; interrupted, or still running after its turn
    ///    ended -> `.cutOff`; an edit -> `.counts`; a command that passed -> `.passed`. `diffPreview` comes from
    ///    `context.previews` and only for the newest edit step of a turn that has not ended.
    /// 6. After a settled turn: a `files` row when `Turn.files` is not empty and the turn did not fail (branch and
    ///    `canCommit` from the context), then a `footer` row when it has an answer, then an `error` row when it failed:
    ///    title `Wording.failure(...).text` for `TurnError.code` (`.other` when the turn carries no error), explanation
    ///    `Wording.failedRun` (the cut-off step named by its command, else its path, else its title), detail the
    ///    error's own message. Actions, in this order: the catalogue's action when it is sign in, restart agent, open
    ///    computer or update bridge (sign in and restart are left out when `context.agentReady`); `.tryAgain` when a
    ///    message started the turn (`Turn.clientMessageID` or a leading user item); `.copyDetails`.
    /// 7. While a turn has not ended, no request item of it is open, and no row of its run is streaming text, a running
    ///    step or a running sub-agent, a `working` row follows the run: "Stopping" when the turn is stopping, "Waiting
    ///    to retry" when its newest notice carries a `retryAt`, else "Thinking". A turn that has no item yet has its
    ///    `working` row after the rows of every other run. Queued and waiting messages follow it.
    /// 8. Keep the newest `context.rowLimit` rows; put an `earlier` row first when rows were cut or `state.earlier` is
    ///    set, with the context's loading and failure marks.
    public static func rows(_ state: FeedState, waitingOnPhone: [UserRow] = [], folds: FoldChoices = FoldChoices(),
                            context: RowContext = RowContext(), blocks: (Item) -> ProseBlocks = { ProseBlocks($0) }) -> [TimelineRow] {
        // Seam body: rules 1 and 4 for text only, and rule 8, so a thread shows something. The deriver piece
        // implements the rest; the demo scenes hold rows that obey these rules.
        var rows: [TimelineRow] = []
        for item in state.items where item.parent == nil {
            switch item.content {
            case .user(let message):
                let id = message.clientMessageID.map { "m:\($0)" } ?? "u:\(item.id)"
                rows.append(TimelineRow(id: id, .user(UserRow(text: item.text, attachments: message.attachments, at: item.at, isSteer: message.isSteer))))
            case .assistant:
                rows += ProseRow.rows(item.id, blocks(item), isTruncated: item.isTruncated)
            case .notice(let notice):
                rows.append(TimelineRow(id: "n:\(item.id)", .notice(text: item.text, level: notice.level, retryAt: notice.retryAt)))
            case .unknown:
                rows.append(TimelineRow(id: "x:\(item.id)", .unknown(title: item.title, text: item.text)))
            default:
                continue
            }
        }
        var places: [String: Int] = [:]
        for (index, row) in rows.enumerated() { places[row.id] = index }
        for queued in state.head.queue {
            let id = queued.clientMessageID.map { "m:\($0)" } ?? "q:\(queued.id)"
            guard places[id] == nil else { continue }
            places[id] = rows.count
            rows.append(TimelineRow(id: id, .user(UserRow(text: queued.text, attachments: queued.attachments, at: queued.createdAt, delivery: .queuedOnBridge, queueID: queued.id))))
        }
        for (index, row) in waitingOnPhone.enumerated() {
            let id = "m:\(row.outboxID ?? String(index))"
            if let place = places[id] {
                if case .user(var shown) = rows[place].content, shown.outboxID == nil {
                    shown.outboxID = row.outboxID
                    rows[place].content = .user(shown)
                }
                continue
            }
            places[id] = rows.count
            rows.append(TimelineRow(id: id, .user(row)))
        }
        if state.earlier != nil || rows.count > context.rowLimit {
            rows = [TimelineRow(id: "earlier", .earlier(isLoading: context.isLoadingEarlier, failed: context.earlierFailed))] + rows.suffix(context.rowLimit)
        }
        return rows
    }
}
