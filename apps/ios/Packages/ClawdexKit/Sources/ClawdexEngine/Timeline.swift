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

/// Pictures, pages and files that a run made, next to each other.
public struct MadeRow: Equatable, Sendable {
    public struct Thing: Equatable, Sendable, Identifiable {
        public var made: Made
        /// The item that made it. A file that is written again is another picture under the same name.
        public var version: ItemID
        /// Only named in the answer: nobody knows yet whether the file is there. It is drawn once it is.
        public var isGuess: Bool
        public var id: String { "\(version) \(made.path ?? made.url?.absoluteString ?? made.name)" }
        public init(_ made: Made, version: ItemID, isGuess: Bool = false) {
            self.made = made
            self.version = version
            self.isGuess = isGuess
        }
    }
    public var things: [Thing]
    public init(things: [Thing]) { self.things = things }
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
/// `made:<item>` what a step made, `made:<turn>:named` what only the answer names; `sub:<item>`; `x:<item>` unknown kind; `more:<turn>` the steps a running fold does not show; `earlier`; `working`.
public struct TimelineRow: Identifiable, Equatable, Sendable {
    /// The kinds of rows the list draws.
    public enum Content: Equatable, Sendable {
        case user(UserRow)
        case prose(ProseRow)
        case fold(FoldRow)
        case step(StepRow)
        case made(MadeRow)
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
    /// Set in a saved copy that lost its older items to the size of a file: the oldest one that is left. The next answer that
    /// holds only changes says how to get the others again (`OpenSession.oldest`).
    public var cut: ItemID?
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
    /// - an answer that holds only changes stores its turns by id and its items by `store`; `earlier` is kept, or taken from the
    ///   answer when the phone's part was cut.
    /// A list that the computer left out stays as the phone has it (`SessionHead.omits`).
    /// The session's open requests are not kept here: the store replaces its own with `opening.requests`.
    public mutating func apply(_ opening: FeedOpening) {
        summary = opening.summary
        head = opening.head.filled(from: head)
        cursor = opening.cursor
        if opening.replaces {
            guard opening.head.history == .ready else { return }
            turns = opening.turns
            items = opening.items
            earlier = opening.earlier
            cut = nil
            incomplete = []
        } else {
            if cut != nil { earlier = opening.earlier }
            cut = nil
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
            head = newHead.filled(from: head)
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
    /// The feed is in step with the computer: what it calls running does run.
    public var isLive = false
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
    ///    assistant item of the run), every other text that draws something (`MadeRules.drawing`), closed requests (`RequestRules.closedText` with `context.deviceID`), error rows,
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
    ///    ended -> `.cutOff`, but a background command runs on while `context.isLive`; an edit -> `.counts`, or no result
    ///    when it has no patch; a command that passed -> `.passed`. `diffPreview` comes from
    ///    `context.previews` and only for the newest edit step of a turn that has not ended.
    ///    What a step made (`ToolCall.made`; not what a read looked at) follows the step as a `made` row, outside the fold;
    ///    `made` rows that become neighbours are one. The same file made twice is shown where it was made last.
    /// 6. After a settled turn: a `made` row with the pictures, pages and documents that only the answer names
    ///    (`MadeRules.named`), then a `files` row when `Turn.files` is not empty and the turn did not fail (branch and
    ///    `canCommit` from the context), then a `footer` row when it has an answer, then an `error` row when it failed:
    ///    title `Wording.failure(...).text` for `TurnError.code` (`.other` when the turn carries no error), explanation
    ///    `Wording.failedRun` (the cut-off step named by its command, else its path, else its title), detail the
    ///    error's own message, left out when the title already is that message. Actions, in this order: the catalogue's action when it is sign in, restart agent, open
    ///    computer or update bridge (sign in and restart are left out when `context.agentReady`); `.tryAgain` when a
    ///    message started the turn (`Turn.clientMessageID` or a leading user item); `.copyDetails`.
    ///    A notice that says the same as this row is left out. A stopped turn without a step, which has no fold to say
    ///    it, ends with the notice "You stopped it" under its footer.
    /// 7. While a turn has not ended, no request item of it is open, and no row of its run is streaming text, a running
    ///    step or a running sub-agent, a `working` row follows the run: "Stopping" when the turn is stopping, "Waiting
    ///    to retry" when its newest notice carries a `retryAt`, else "Thinking". A turn that has no item yet has its
    ///    `working` row after the rows of every other run. Queued and waiting messages follow it.
    /// 8. Keep the newest `context.rowLimit` rows; put an `earlier` row first when rows were cut or `state.earlier` is
    ///    set, with the context's loading and failure marks.
    public static func rows(_ state: FeedState, waitingOnPhone: [UserRow] = [], folds: FoldChoices = FoldChoices(),
                            context: RowContext = RowContext(), blocks: (Item) -> ProseBlocks = { ProseBlocks($0) }) -> [TimelineRow] {
        var children: [ItemID: [Item]] = [:]
        for item in state.items { if let parent = item.parent { children[parent, default: []].append(item) } }
        let turns = Dictionary(state.turns.map { ($0.id, $0) }, uniquingKeysWith: { _, newer in newer })
        var chunks: [(turn: TurnID?, items: [Item])] = []
        var places: [TurnID: Int] = [:]
        for item in state.items where item.parent == nil {
            if let turn = item.turnID, let place = places[turn] {
                chunks[place].items.append(item)
            } else {
                if let turn = item.turnID { places[turn] = chunks.count }
                chunks.append((item.turnID, [item]))
            }
        }

        var rows: [TimelineRow] = []
        for chunk in chunks {
            var run = RunBuilder(turn: chunk.turn.flatMap { turns[$0] }, isLoose: chunk.turn == nil, context: context, children: children)
            var items = chunk.items[...]
            while let first = items.first, case .user(let message) = first.content {
                rows.append(userRow(first, message))
                run.hasMessage = true
                items = items.dropFirst()
            }
            for item in items { run.add(item) }
            run.flush()
            run.keepNewestMade()
            if let id = chunk.turn {
                rows += run.rows(id, items: chunk.items, isLast: id == state.turns.last?.id, agent: state.summary.agentID, folder: state.summary.cwd, folds: folds, blocks: blocks)
            } else {
                rows += run.parts.flatMap { $0.rows(blocks) }
            }
        }
        if let turn = state.turns.last(where: { !$0.isSettled && places[$0.id] == nil }) {
            rows.append(TimelineRow(id: "working", .working(label: turn.state == .stopping ? "Stopping" : "Thinking")))
        }
        // One sign of work is enough, and a row id must not come twice.
        if let last = rows.lastIndex(where: { $0.id == "working" }) {
            rows = rows.enumerated().filter { $0.element.id != "working" || $0.offset == last }.map(\.element)
        }
        addWaiting(state.head.queue, waitingOnPhone, to: &rows)
        if state.earlier != nil || rows.count > context.rowLimit {
            rows = [TimelineRow(id: "earlier", .earlier(isLoading: context.isLoadingEarlier, failed: context.earlierFailed))] + rows.suffix(context.rowLimit)
        }
        return rows
    }

    private static func userRow(_ item: Item, _ message: UserMessage) -> TimelineRow {
        TimelineRow(id: message.clientMessageID.map { "m:\($0)" } ?? "u:\(item.id)",
                    .user(UserRow(text: item.text, attachments: message.attachments, at: item.at, isSteer: message.isSteer)))
    }

    /// Rule 1, second half: the bridge's queue and the phone's outbox, each message once.
    private static func addWaiting(_ queue: [QueueItem], _ waitingOnPhone: [UserRow], to rows: inout [TimelineRow]) {
        guard !queue.isEmpty || !waitingOnPhone.isEmpty else { return }
        var places: [String: Int] = [:]
        for (index, row) in rows.enumerated() { places[row.id] = index }
        func add(_ id: String, _ row: UserRow) {
            if let place = places[id], case .user(var shown) = rows[place].content {
                shown.queueID = shown.queueID ?? row.queueID
                shown.outboxID = shown.outboxID ?? row.outboxID
                if shown.outboxID != nil { shown.canEdit = true }
                rows[place].content = .user(shown)
            } else {
                places[id] = rows.count
                rows.append(TimelineRow(id: id, .user(row)))
            }
        }
        for item in queue {
            var row = UserRow(text: item.text, attachments: item.attachments, at: item.createdAt, delivery: .queuedOnBridge, queueID: item.id)
            row.canEdit = !item.isTruncated && item.attachments.allSatisfy { $0.kind == .mention }
            add(item.clientMessageID.map { "m:\($0)" } ?? "q:\(item.id)", row)
        }
        for (index, row) in waitingOnPhone.enumerated() { add("m:\(row.outboxID ?? String(index))", row) }
    }

    /// What an item, or neighbours that merged, puts into the list.
    private struct Part {
        enum Content { case row(TimelineRow), text(Item) }
        var content: Content
        /// A closed fold hides it.
        var folds: Bool
        /// How many steps of the run it stands for.
        var steps = 0

        func rows(_ blocks: (Item) -> ProseBlocks) -> [TimelineRow] {
            switch content {
            case .row(let row): [row]
            case .text(let item): ProseRow.rows(item.id, blocks(item), isTruncated: item.isTruncated)
            }
        }
    }

    /// Collects the parts of one run in item order, then draws them with the fold and what follows the run.
    private struct RunBuilder {
        let turn: Turn?
        /// An item without a turn: nothing ended, so a step of it can still run.
        let isLoose: Bool
        let context: RowContext
        let children: [ItemID: [Item]]
        var hasMessage = false
        var parts: [Part] = []
        /// Reads and searches that wait to become one row.
        private var group: [(item: Item, tool: ToolCall)] = []
        private var hasOpenRequest = false
        /// The name of the last step the end of the turn cut off.
        private var cutOff: String?
        /// The place in `parts` of the newest edit, and its item.
        private var newestEdit: (place: Int, item: ItemID)?
        private var retries = false

        init(turn: Turn?, isLoose: Bool, context: RowContext, children: [ItemID: [Item]]) {
            self.turn = turn
            self.isLoose = isLoose
            self.context = context
            self.children = children
        }

        private var isSettled: Bool { !isLoose && (turn?.isSettled ?? true) }

        mutating func add(_ item: Item) {
            switch item.content {
            case .user(let message):
                put(TimelineDeriver.userRow(item, message))
            case .assistant:
                guard item.text.contains(where: { !$0.isWhitespace }) else { return }
                flush()
                parts.append(Part(content: .text(item), folds: true))
            case .thought:
                guard context.showReasoning else { return }
                put(TimelineRow(id: "s:\(item.id)", .step(StepRow(items: [item.id], kind: .think, verb: "Thought", isRunning: item.status == .running && !isSettled))), folds: true)
            case .tool(let tool):
                guard item.status != .pending else { return }
                add(item, tool)
            case .plan:
                return
            case .request(let request):
                guard request.state != .open else { hasOpenRequest = true; return }
                let closed = RequestRules.closedText(request, thisDevice: context.deviceID)
                put(TimelineRow(id: "req:\(request.id)", .request(text: closed.text, allowed: closed.allowed)))
            case .notice(let notice):
                retries = notice.retryAt != nil
                put(TimelineRow(id: "n:\(item.id)", .notice(text: item.text, level: notice.level, retryAt: notice.retryAt)))
            case .unknown:
                put(TimelineRow(id: "x:\(item.id)", .unknown(title: item.title, text: item.text)))
            }
        }

        private mutating func put(_ row: TimelineRow, folds: Bool = false, steps: Int = 0) {
            flush()
            parts.append(Part(content: .row(row), folds: folds, steps: steps))
        }

        private mutating func add(_ item: Item, _ tool: ToolCall) {
            defer { addMade([item] + (children[item.id] ?? [])) }
            let result = result(item, tool)
            if result == .cutOff { cutOff = tool.command ?? tool.files.first?.path ?? tool.locations.first?.path ?? item.title }
            switch tool.kind {
            case .read, .search:
                group.append((item, tool))
            case .agent:
                let made = children[item.id] ?? []
                let status = result == .cutOff ? .interrupted : item.status
                put(TimelineRow(id: "sub:\(item.id)", .subagent(SubagentRow(item: item.id, title: item.title, status: status, lastLine: made.last?.title ?? "", steps: made.count))), folds: true, steps: 1)
            default:
                var row = StepRow(items: [item.id], kind: tool.kind, verb: item.title, result: result, isRunning: isRunning(item, tool))
                switch tool.kind {
                case .execute:
                    row.verb = "Ran"
                    row.target = tool.command ?? item.title
                case .edit:
                    row.path = tool.files.first?.path ?? tool.locations.first?.path
                    row.verb = tool.files.count > 1 ? "Edited \(Wording.count(tool.files.count, "file"))" : "Edited"
                    if tool.files.count <= 1 { row.target = row.path.map { $0.split(separator: "/").last.map(String.init) ?? $0 } ?? item.title }
                case .fetch:
                    row.verb = "Fetched"
                    row.target = item.title
                default: break
                }
                put(TimelineRow(id: "s:\(item.id)", .step(row)), folds: true, steps: 1)
                if tool.kind == .edit { newestEdit = (parts.count - 1, item.id) }
            }
        }

        private mutating func addMade(_ items: [Item]) {
            let things = items.flatMap { item -> [MadeRow.Thing] in
                guard case .tool(let tool) = item.content, tool.kind != .read else { return [] }
                return (tool.made ?? []).map { MadeRow.Thing($0, version: item.id) }
            }
            if let first = items.first, !things.isEmpty { put(TimelineRow(id: "made:\(first.id)", .made(MadeRow(things: things)))) }
        }

        /// Leaves only the newest of what was made more than once.
        mutating func keepNewestMade() {
            var seen: Set<String> = []
            for index in parts.indices.reversed() {
                guard case .row(var row) = parts[index].content, case .made(var made) = row.content else { continue }
                made.things = made.things.reversed().filter { seen.insert($0.made.path ?? $0.made.url?.absoluteString ?? $0.made.name).inserted }.reversed()
                row.content = .made(made)
                parts[index].content = .row(row)
            }
            parts.removeAll { if case .row(let row) = $0.content, case .made(let made) = row.content { made.things.isEmpty } else { false } }
            // The numbers in `newestEdit` are places in `parts`.
            newestEdit = newestEdit.flatMap { edit in
                parts.firstIndex { if case .row(let row) = $0.content { row.id == "s:\(edit.item)" } else { false } }.map { ($0, edit.item) }
            }
        }

        private func isRunning(_ item: Item, _ tool: ToolCall) -> Bool { item.status == .running && (!isSettled || (tool.isBackground && context.isLive)) }

        private func result(_ item: Item, _ tool: ToolCall) -> StepResult? {
            switch item.status {
            case .failed: .failed(tool.exitCode.map { "exit \($0)" } ?? "failed")
            case .declined: .failed("declined")
            case .interrupted: .cutOff
            case .running: isRunning(item, tool) ? nil : .cutOff
            case .pending: nil
            case .done:
                switch tool.kind {
                case .edit where tool.files.allSatisfy(\.noDiff): nil
                case .edit: .counts(additions: tool.files.reduce(0) { $0 + $1.additions }, deletions: tool.files.reduce(0) { $0 + $1.deletions })
                case .execute: .passed
                default: nil
                }
            }
        }

        /// Turns the waiting reads and searches into one row.
        mutating func flush() {
            guard let first = group.first else { return }
            let reads = group.filter { $0.tool.kind == .read }
            let files = reads.reduce(0) { $0 + max(1, $1.tool.locations.count) }
            let searches = group.count - reads.count
            let times = searches == 1 ? "once" : searches == 2 ? "twice" : "\(searches) times"
            var row = StepRow(items: group.map(\.item.id), kind: first.tool.kind, verb: "", isRunning: group.contains { isRunning($0.item, $0.tool) })
            if group.count == 1 {
                row.verb = searches == 1 ? "Searched" : files > 1 ? "Read \(files) files" : "Read"
                if files <= 1 { row.target = searches == 1 ? first.item.title : first.tool.locations.first?.path ?? first.item.title }
                row.result = result(first.item, first.tool)
            } else if searches == 0 {
                row.verb = "Read \(files) files"
            } else {
                row.verb = files == 0 ? "Searched \(times)" : "Read \(Wording.count(files, "file")) and searched \(times)"
            }
            parts.append(Part(content: .row(TimelineRow(id: "s:\(first.item.id)", .step(row))), folds: true, steps: group.count))
            group = []
        }

        /// The rows of the run after its message.
        func rows(_ id: TurnID, items: [Item], isLast: Bool, agent: AgentID, folder: String, folds: FoldChoices, blocks: (Item) -> ProseBlocks) -> [TimelineRow] {
            let answer = (turn?.finalItem).flatMap { final in items.first { $0.id == final } } ?? items.last { $0.content == .assistant }
            var parts = parts
            for index in parts.indices {
                if case .text(let item) = parts[index].content, item.id == answer?.id || draws(item, blocks) { parts[index].folds = false }
            }
            if !isSettled, let newestEdit, let lines = context.previews[newestEdit.item], case .row(var row) = parts[newestEdit.place].content,
               case .step(var step) = row.content {
                step.diffPreview = lines
                row.content = .step(step)
                parts[newestEdit.place].content = .row(row)
            }

            let failure = isSettled ? turn.flatMap { $0.state == .failed ? errorRow($0, agent: agent) : nil } : nil
            if let failure { parts.removeAll { repeats($0, failure) } }

            var rows: [TimelineRow] = []
            let steps = max(turn?.steps ?? 0, parts.reduce(0) { $0 + $1.steps })
            if steps > 0 {
                let foldID = "fold:\(id)"
                let state: FoldState = switch turn?.state {
                case .starting?, .running?, .stopping?: hasOpenRequest ? .waiting : .running
                case .failed?: .failed
                case .interrupted?: .stopped
                case .completed?, nil: .finished
                }
                let byTurn = !isSettled || (isLast && (state == .failed || state == .stopped))
                let isExpanded = folds.open[foldID] ?? (byTurn || context.stepsOpen)
                rows.append(TimelineRow(id: foldID, .fold(FoldRow(turn: id, state: state, startedAt: turn?.startedAt, endedAt: turn?.endedAt, steps: steps, isExpanded: isExpanded))))
                if !isExpanded {
                    parts.removeAll(where: \.folds)
                } else if folds.open[foldID] == nil, !context.stepsOpen, !folds.whole.contains(foldID) {
                    let foldable = parts.indices.filter { parts[$0].folds }
                    if foldable.count > TimelineDeriver.runningTail {
                        let firstShown = foldable[foldable.count - TimelineDeriver.runningTail]
                        parts = parts.enumerated().filter { !$0.element.folds || $0.offset >= firstShown }.map(\.element)
                        rows.append(TimelineRow(id: "more:\(id)", .hiddenSteps(turn: id, count: max(0, steps - parts.reduce(0) { $0 + $1.steps }))))
                    }
                }
            }
            for part in parts {
                let new = part.rows(blocks)
                if let first = new.first, case .made(let more) = first.content, let last = rows.last, case .made(var made) = last.content {
                    made.things += more.things
                    rows[rows.count - 1].content = .made(made)
                } else {
                    rows += new
                }
            }

            guard isSettled else {
                let isBusy = rows.contains { row in
                    switch row.content {
                    case .prose(let prose): prose.isStreaming
                    case .step(let step): step.isRunning
                    case .subagent(let agent): agent.status == .running
                    default: false
                    }
                }
                if !hasOpenRequest, !isBusy {
                    rows.append(TimelineRow(id: "working", .working(label: turn?.state == .stopping ? "Stopping" : retries ? "Waiting to retry" : "Thinking")))
                }
                return rows
            }
            if let answer {
                let text = blocks(answer).blocks
                let shown = rows.flatMap { if case .made(let made) = $0.content { made.things.compactMap(\.made.path) } else { [String]() } }
                let changed = (turn?.files ?? []).filter { $0.change != .add }.compactMap { MadeRules.path($0.path, in: folder) }
                let named = MadeRules.named(in: text, folder: folder, except: Set(shown + changed))
                if !named.isEmpty { rows.append(TimelineRow(id: "made:\(id):named", .made(MadeRow(things: named.map { MadeRow.Thing($0, version: answer.id, isGuess: true) })))) }
            }
            if let turn, !turn.files.isEmpty, turn.state != .failed {
                rows.append(TimelineRow(id: "files:\(id)", .files(FilesRow(turn: id, files: turn.files, branch: context.branch, canCommit: context.canCommit))))
            }
            if let answer, !answer.text.isEmpty {
                let seconds: Double? = if let start = turn?.startedAt, let end = turn?.endedAt { end.timeIntervalSince(start) } else { nil }
                rows.append(TimelineRow(id: "foot:\(id)", .footer(FooterRow(turn: id, copyText: answer.text, endedAt: turn?.endedAt, seconds: seconds))))
            }
            if let failure { rows.append(failure) }
            if steps == 0, turn?.state == .interrupted {
                rows.append(TimelineRow(id: "stopped:\(id)", .notice(text: Wording.fold(.stopped, seconds: nil, steps: 0).lead, level: .info, retryAt: nil)))
            }
            return rows
        }

        /// Whether a text holds a diagram or a picture: that is something to look at, not a word between two steps.
        private func draws(_ item: Item, _ blocks: (Item) -> ProseBlocks) -> Bool {
            guard item.text.contains("```") || item.text.contains("~~~") else { return false }
            return blocks(item).blocks.contains { block in
                if case .code(let language, let text, isOpen: false) = block { MadeRules.drawing(language: language, code: text) != nil } else { false }
            }
        }

        /// Whether a part is the notice of the error that the last row shows.
        private func repeats(_ part: Part, _ failure: TimelineRow) -> Bool {
            guard case .row(let row) = part.content, case .notice(let text, .error, _) = row.content, case .error(let error) = failure.content else { return false }
            let said = text.trimmingCharacters(in: .whitespacesAndNewlines)
            return said.isEmpty || error.title.contains(said) || error.detail?.contains(said) == true
        }

        private func errorRow(_ turn: Turn, agent: AgentID) -> TimelineRow {
            let error = turn.error ?? TurnError(code: .other, message: "")
            let copy = Wording.failure(BridgeError(error.code, message: error.message, retryable: error.retryable, retryAt: error.retryAt),
                                       agent: context.agentName, computer: context.computerName)
            var actions: [ErrorAction] = []
            switch copy.action {
            case .signIn where !context.agentReady: actions = [.signIn(agent)]
            case .restartAgent where !context.agentReady: actions = [.restartAgent(agent)]
            case .openComputer: actions = [.openComputer]
            case .updateBridge: actions = [.updateBridge]
            default: break
            }
            if turn.clientMessageID != nil || hasMessage { actions.append(.tryAgain) }
            actions.append(.copyDetails)
            return TimelineRow(id: "err:\(turn.id)", .error(ErrorRow(turn: turn.id, title: copy.text, explanation: Wording.failedRun(cutOffStep: cutOff, changedFiles: turn.files.count),
                                                                      detail: error.message.isEmpty || error.message == copy.text ? nil : error.message, actions: actions)))
        }
    }
}
