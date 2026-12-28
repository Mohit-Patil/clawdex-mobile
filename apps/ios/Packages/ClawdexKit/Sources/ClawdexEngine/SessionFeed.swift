import ClawdexDomain
import ClawdexText
import Foundation
import Observation

/// One open session: its state, its rows, its composer and the things a person can do in it.
/// Views read it and call its methods. Only the engine and the demo change its state.
@MainActor @Observable public final class SessionFeed: Identifiable {
    public enum Load: Sendable, Equatable {
        case idle
        /// Nothing saved and the first page has not arrived: the skeleton.
        case loading
        /// In step with the computer.
        case live
        /// What this phone saved at that time: the computer cannot be reached, or it refused to open the session and
        /// `problem` says why. `appear()` tries again.
        case saved(at: Date, problem: FailureCopy? = nil)
        /// Nothing is saved and the first page could not be read: the catalogue's sentence with its action, "Retry" when it names none.
        /// For a folder that has to be trusted first the action is "Trust folder" (`AppModel.trustFolder`).
        case failed(FailureCopy)
        /// The session no longer exists on the computer.
        case gone
    }

    public let ref: SessionRef
    public package(set) var load = Load.idle {
        // Whether a background command still runs is known only while the feed is live.
        didSet { if (oldValue == .live) != (load == .live) { rederive() } }
    }
    /// True between `appear()` and `disappear()`: the thread is on screen.
    public package(set) var isOnScreen = false
    /// Everything the phone holds of the session. Not observed: a text delta changes it up to 20 times a second.
    /// Views read `rows`, `summary`, `head`, `plan` and `isStopping`, which change only when their value changes, and
    /// `liveText(for:)` for text that streams. `item(_:)` is a read of the moment.
    @ObservationIgnored public package(set) var state: FeedState { didSet { publish() } }
    public private(set) var summary: SessionSummary
    public private(set) var head: SessionHead
    /// The agent's task list, for the task chip and the plan sheet.
    public private(set) var plan: Plan?
    /// Stop was asked and the agent has not confirmed yet: the button shows the ring.
    public private(set) var isStopping = false
    /// What the list draws. Derived from `state`; never edited by a view.
    public package(set) var rows: [TimelineRow] = []
    public package(set) var isLoadingEarlier = false
    /// The last "Show earlier messages" failed: the row says "Could not load. Try again".
    public package(set) var earlierFailed = false
    /// Counts the messages the outbox took from this thread's composer. The list scrolls to its end when it changes.
    public package(set) var sends = 0
    /// When each open request reached this phone, for the 400 ms tap guard.
    public package(set) var arrivedAt: [RequestID: Date] = [:]
    /// The request being answered right now (its buttons show the ring), and a sentence when answering failed.
    public package(set) var answering: RequestID?
    public package(set) var answerFailure: String?
    /// The folder's branches, for the branch sheet. Nil until `loadBranches()` answered.
    public package(set) var branches: BranchList?
    public let composer = ComposerModel()
    package var live: [ItemID: LiveText] = [:]
    /// Patches already read, by `patchKey`.
    package var patches: [String: FileDiff] = [:]
    /// The first lines (at most 5) of the first hunk of edit steps, by item. The feed reads the patch of the newest
    /// edit of a run in progress and keeps its lines here for the step's short diff.
    package var previews: [ItemID: [DiffPreviewLine]] = [:]
    /// What the person did to this session's folds.
    package var folds = FoldChoices()
    /// Rows whose inside the person opened: "Show more" of a long message, wrapped lines of a code block. By row id. Kept here
    /// and not in the row's view: the list gives a row's cell to another row as soon as it is out of view.
    public private(set) var openRows: Set<String> = []
    /// The blocks of finished texts, parsed once.
    @ObservationIgnored private var parsed: [ItemID: (text: String, blocks: ProseBlocks)] = [:]
    /// How many rows the list holds. Starts at `TimelineDeriver.window`; `loadEarlier()` raises it.
    package var rowLimit = TimelineDeriver.window
    /// Demo only: `rows` were written by hand and are not derived from `state`. A fold then opens and closes in its own row.
    package var rowsAreScripted = false
    package weak var computer: ComputerStore?
    /// Hands a new message to the outbox (`AppModel.enqueue`). Returns the sentence to show when it cannot be taken.
    /// Set by `AppModel.wire`; the feed never builds an outbox entry and never sends a message itself.
    package var submit: @MainActor (_ text: String, _ attachments: [DraftAttachment], _ intent: SendIntent) async -> String? = { _, _, _ in
        "Messages cannot be sent in this state."
    }
    /// A run ended while the thread was on screen; `failed` says how. Set by `AppModel.wire`, which asks for a
    /// review when it is due.
    package var runEnded: @MainActor (_ failed: Bool) -> Void = { _ in }
    /// The messages of this session that wait in the phone's outbox, oldest first. Set by `AppModel.wire`.
    package var waiting: @MainActor () -> [OutboxEntry] = { [] }
    /// Changes of this session is open over its thread. Set by `AppModel.wire`.
    package var isReviewed: @MainActor () -> Bool = { false }
    /// The settings rows depend on (steps open, thoughts shown). Set by `AppModel.wire`.
    package var settings: @MainActor () -> AppSettings = { AppSettings() }
    /// The state of this feed's extension files. Each struct is declared in its file (`FeedLife.swift`,
    /// `FeedPages.swift`, `FeedActions.swift`), which alone adds fields to it, so a file never needs a new stored
    /// property here.
    @ObservationIgnored var lifeWork = FeedLifeWork()
    @ObservationIgnored var pagesWork = FeedPagesWork()
    @ObservationIgnored var actionWork = FeedActionWork()

    public nonisolated var id: SessionRef { ref }

    public init(ref: SessionRef, summary: SessionSummary) {
        self.ref = ref
        self.summary = summary
        head = SessionHead()
        state = FeedState(summary: summary)
    }

    /// Copies what views observe out of `state`. Rule: a property is assigned only when its value differs, so a text
    /// delta, which changes none of them, invalidates no view.
    private func publish() {
        if summary != state.summary { summary = state.summary }
        if head != state.head { head = state.head }
        let newPlan = state.plan
        if plan != newPlan { plan = newPlan }
        let stopping = state.turns.contains { $0.id == state.summary.activeTurnID && $0.state == .stopping }
        if isStopping != stopping { isStopping = stopping }
    }

    /// The agent's settings and commands of this session, for the options sheet and the composer's menus.
    public var controls: SessionControls { head.controls }
    /// Open requests of this session, oldest first, from the computer's list. The first one is the card above the composer.
    public var openRequests: [Request] {
        (computer?.openRequests ?? []).filter { $0.sessionID == ref.session && $0.state == .open }.sorted { $0.createdAt < $1.createdAt }
    }
    public var turnRunning: Bool { summary.activeTurnID != nil }
    public var isOnline: Bool { computer?.isOnline ?? false }
    /// Git's status of the session's folder; nil when it is no repository or not known yet.
    public var git: ChangeSet? { computer?.git[summary.cwd] }

    /// An item the phone holds, by id: the step a request is about, or the step a detail sheet shows. Not observed.
    public func item(_ id: ItemID) -> Item? { state.items.first { $0.id == id } }

    /// The key of `patches`: item and path.
    package static func patchKey(_ item: ItemID, _ path: String) -> String { "\(item.rawValue)\n\(path)" }

    /// The growing text of a streaming item. The row that shows it is the only observer.
    public func liveText(for item: ItemID) -> LiveText? { live[item] }

    /// The block a prose row draws: its own, or for one that can still change the live one. Only such a row observes the text.
    public func block(of row: ProseRow) -> MarkdownBlock {
        guard row.isStreaming, let blocks = live[row.item]?.blocks, row.block < blocks.count else { return row.content }
        return blocks[row.block]
    }

    /// The whole Markdown source of the message a prose row belongs to, for Copy, Select text and Share.
    public func messageText(_ item: ItemID) -> String {
        live[item]?.text ?? self.item(item)?.text ?? rows.compactMap { row in
            if case .prose(let prose) = row.content, prose.item == item { prose.content.plainText } else { nil }
        }.joined(separator: "\n\n")
    }

    /// A tap inside a row that shows more of it or draws it the other way ("Show more", "Wrap lines"): the row flips.
    public func toggleOpen(_ rowID: String) {
        if openRows.remove(rowID) == nil { openRows.insert(rowID) }
    }

    /// A tap on a fold row. Rule: the fold becomes the opposite of what it shows now, and stays so whatever its run
    /// does next (`FoldChoices.open`). `rowID` is the fold row's id.
    public func toggleFold(_ rowID: String) {
        guard let index = rows.firstIndex(where: { $0.id == rowID }), case .fold(var fold) = rows[index].content else { return }
        folds.open[rowID] = !fold.isExpanded
        if rowsAreScripted {
            fold.isExpanded.toggle()
            rows[index].content = .fold(fold)
        }
        rederive()
    }

    /// A tap on "112 earlier steps": the fold of that run shows all its rows from now on.
    public func showAllSteps(_ turn: TurnID) {
        folds.whole.insert("fold:\(turn)")
        rederive()
    }

    /// Sends what is in the composer. Rule: every message goes into the outbox first (`submit`), online or not; the outbox
    /// sends it at once when the computer is online (the bridge queues it while a turn runs) and keeps it when it is not.
    /// The composer is emptied only when the outbox took the message. Returns the sentence to show when it did not.
    @discardableResult public func send(_ intent: SendIntent = .auto) async -> String? {
        guard composer.hasDraft else { return nil }
        let draft = composer.take()
        guard let refusal = await submit(draft.text, draft.attachments, intent) else {
            sends += 1
            composer.sentAt = composer.now()
            return nil
        }
        composer.restore(text: draft.text, attachments: draft.attachments)
        return refusal
    }

    /// Rename, archive, or one of the agent's settings. Returns the sentence to show when it failed.
    @discardableResult public func change(_ change: SessionChange) async -> String? { await computer?.changeSession(ref.session, change) }

    /// Deletes the session on the computer. Returns the sentence to show when it failed.
    @discardableResult public func delete() async -> String? { await computer?.deleteSession(ref.session) }

    /// Derives `rows` again from the state, the outbox, the settings and the fold choices. Called after every applied
    /// batch that changed structure, after a fold was toggled, and by `AppModel` when the outbox or the settings changed.
    package func rederive() {
        guard !rowsAreScripted else { return }
        var used: [ItemID: (text: String, blocks: ProseBlocks)] = [:]
        rows = TimelineDeriver.rows(state, waitingOnPhone: waiting().map(Outbox.row), folds: folds, context: rowContext()) { item in
            if let live = live[item.id] { return ProseBlocks(live.markdown, isStreaming: item.status == .running) }
            let blocks = if item.status != .running, let held = parsed[item.id], held.text == item.text { held.blocks } else { ProseBlocks(item) }
            used[item.id] = (item.text, blocks)
            return blocks
        }
        parsed = used
    }

    /// What the deriver is told besides the state. Everything that is not the feed's own comes from the computer's store.
    package func rowContext() -> RowContext {
        let look = settings()
        let agent = computer?.agent(summary.agentID)
        var context = RowContext()
        context.agentName = agent?.name ?? "The agent"
        context.computerName = computer?.computer.name ?? "the computer"
        context.deviceID = computer?.env?.deviceID ?? ""
        context.stepsOpen = look.steps == .open
        context.showReasoning = look.showReasoning
        context.branch = git?.branch
        context.canCommit = !(git?.files.isEmpty ?? true)
        context.agentReady = agent?.problem == nil && agent?.state == .ready
        context.previews = previews
        context.isLive = load == .live
        context.isLoadingEarlier = isLoadingEarlier
        context.earlierFailed = earlierFailed
        context.rowLimit = rowLimit
        return context
    }
}
