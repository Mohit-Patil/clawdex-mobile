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
        /// The computer cannot be reached: what this phone saved at that time.
        case saved(at: Date)
        /// The first page could not be read. The sentence to show, with "Try again".
        case failed(String)
        /// The session no longer exists on the computer.
        case gone
    }

    public let ref: SessionRef
    public package(set) var load = Load.idle
    public package(set) var state: FeedState
    /// What the list draws. Derived from `state`; never edited by a view.
    public package(set) var rows: [TimelineRow] = []
    public package(set) var isLoadingEarlier = false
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
    package var expanded: Set<String> = []
    /// Demo only: `rows` were written by hand and are not derived from `state`. A fold then opens and closes in its own row.
    package var rowsAreScripted = false
    package weak var computer: ComputerStore?
    /// Hands a new message to the outbox (`AppModel.enqueue`). Returns the sentence to show when it cannot be taken.
    /// Set by `AppModel.wire`; the feed never builds an outbox entry and never sends a message itself.
    package var submit: @MainActor (_ text: String, _ attachments: [DraftAttachment], _ intent: SendIntent) async -> String? = { _, _, _ in
        "Messages cannot be sent in this state."
    }
    /// The messages of this session that wait in the phone's outbox, oldest first. Set by `AppModel.wire`.
    package var waiting: @MainActor () -> [OutboxEntry] = { [] }
    /// The settings rows depend on (steps open, thoughts shown). Set by `AppModel.wire`.
    package var settings: @MainActor () -> AppSettings = { AppSettings() }

    public nonisolated var id: SessionRef { ref }

    public init(ref: SessionRef, summary: SessionSummary) {
        self.ref = ref
        state = FeedState(summary: summary)
    }

    public var summary: SessionSummary { state.summary }
    public var head: SessionHead { state.head }
    /// The agent's settings and commands of this session, for the options sheet and the composer's menus.
    public var controls: SessionControls { state.head.controls }
    /// Open requests of this session, oldest first, from the computer's list. The first one is the card above the composer.
    public var openRequests: [Request] {
        (computer?.openRequests ?? []).filter { $0.sessionID == ref.session && $0.state == .open }.sorted { $0.createdAt < $1.createdAt }
    }
    public var turnRunning: Bool { state.summary.activeTurnID != nil }
    /// Stop was asked and the agent has not confirmed yet: the button shows the ring.
    public var isStopping: Bool { state.turns.contains { $0.id == state.summary.activeTurnID && $0.state == .stopping } }
    public var isOnline: Bool { computer?.isOnline ?? false }
    /// The agent's task list, for the task chip and the plan sheet.
    public var plan: Plan? { state.plan }
    /// Git's status of the session's folder; nil when it is no repository or not known yet.
    public var git: ChangeSet? { computer?.git[state.summary.cwd] }

    /// An item the phone holds, by id: the step a request is about, or the step a detail sheet shows.
    public func item(_ id: ItemID) -> Item? { state.items.first { $0.id == id } }

    /// The key of `patches`: item and path.
    package static func patchKey(_ item: ItemID, _ path: String) -> String { "\(item.rawValue)\n\(path)" }

    /// The patch of one file of an edit step, from what was read before or from the computer. Nil when it cannot be read now.
    public func patch(of item: ItemID, path: String) async -> FileDiff? {
        // Seam body: the engine piece reads a missing patch with `LoadBody(.diff(path:))` and keeps it.
        patches[SessionFeed.patchKey(item, path)]
    }

    /// The growing text of a streaming item. The row that shows it is the only observer.
    public func liveText(for item: ItemID) -> LiveText? { live[item] }

    /// Opens or closes a fold. `rowID` is the fold row's id.
    public func toggleFold(_ rowID: String) {
        if !expanded.insert(rowID).inserted { expanded.remove(rowID) }
        if rowsAreScripted, let index = rows.firstIndex(where: { $0.id == rowID }), case .fold(var fold) = rows[index].content {
            fold.isExpanded.toggle()
            rows[index].content = .fold(fold)
        }
        rederive()
    }

    /// The thread came on screen: subscribe, show saved rows at once, then the live page.
    public func appear() async {}

    /// The thread left the screen. The subscription is kept for the three most recent sessions.
    public func disappear() async {}

    /// Sends what is in the composer. Rule: every message goes into the outbox first (`submit`), online or not; the outbox
    /// sends it at once when the computer is online (the bridge queues it while a turn runs) and keeps it when it is not.
    /// The composer is emptied only when the outbox took the message. Returns the sentence to show when it did not.
    @discardableResult public func send(_ intent: SendIntent = .auto) async -> String? {
        guard composer.hasDraft else { return nil }
        let draft = composer.take()
        guard let refusal = await submit(draft.text, draft.attachments, intent) else { return nil }
        composer.restore(text: draft.text, attachments: draft.attachments)
        return refusal
    }

    /// "Try again" on a failed run: sends the message that started `turn` again, as a new message with a new id.
    /// Returns the sentence to show when there is no such message on the phone any more.
    @discardableResult public func tryAgain(_ turn: TurnID) async -> String? { nil }

    /// Stops the running turn. Safe to repeat. Returns the sentence to show when the call failed.
    @discardableResult public func stop() async -> String? { nil }

    /// Answers a request. Needs the link: an answer is never queued. The card closes when the bridge confirms; when
    /// another device was first, the closed row says who answered.
    public func answer(_ request: RequestID, _ choice: RequestChoice) async {}

    /// "Show earlier messages": reads the page before the oldest one held. The row being read keeps its place.
    public func loadEarlier() async {}

    /// Rename, archive, or one of the agent's settings. Returns the sentence to show when it failed.
    @discardableResult public func change(_ change: SessionChange) async -> String? { await computer?.changeSession(ref.session, change) }

    /// Remove a queued message, send it now, send the held queue, or clear it.
    public func editQueue(_ edit: QueueEdit) async {}

    /// "Continue in a copy": a new session with the same history. Returns it, or nil with `load` unchanged on failure.
    public func fork() async -> SessionRef? { nil }

    /// "Hand back to the terminal". Returns the sentence to show when it failed.
    @discardableResult public func release() async -> String? { nil }

    /// Deletes the session on the computer. Returns the sentence to show when it failed.
    @discardableResult public func delete() async -> String? { await computer?.deleteSession(ref.session) }

    /// Reads the folder's branches into `branches`.
    public func loadBranches() async {}

    /// Called when the newest row is on screen while the app is active.
    public func markSeen() async {}

    /// The whole text of a truncated message, a tool's whole output or input, or one file's patch.
    public func fullText(of item: ItemID, part: BodyPart) async -> BodyChunk? { nil }

    /// Derives `rows` again from the state, the outbox, the settings and the fold marks. Called after every applied
    /// batch that changed structure, after a fold was toggled, and by `AppModel` when the outbox or the settings changed.
    package func rederive() {
        guard !rowsAreScripted else { return }
        let look = settings()
        let agent = computer?.agent(state.summary.agentID)?.name ?? "The agent"
        rows = TimelineDeriver.rows(state, waitingOnPhone: waiting().map(Outbox.row), expanded: expanded, stepsOpen: look.steps == .open,
                                    showReasoning: look.showReasoning, agentName: agent, thisDevice: computer?.env?.deviceName ?? "")
    }
}
