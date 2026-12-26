import ClawdexDomain
import Foundation
import Observation

/// What the status slot at the right end of a row shows. One of eight; the view adds glyph, word and colour.
public enum StatusSlot: Equatable, Sendable {
    case approve, answer
    case running(since: Date)
    case done, failed
    /// Messages for this session wait on this phone.
    case queued
    case quiet(at: Date)
    /// The row is a saved copy because its computer cannot be reached: the offline glyph and the age of the session's
    /// own last activity, without a hue.
    case stale(at: Date)

    /// First match wins:
    /// 1. messages wait on this phone -> `.queued` (also when offline; it keeps its gold);
    /// 2. the computer's rows are a saved copy (`isOnline` false) -> `.stale(lastActivityAt)`;
    /// 3. phase needsApproval -> `.approve`; needsAnswer -> `.answer`;
    /// 4. phase working -> `.running` since the turn started (`turnSince`, else `phaseSince`, else `lastActivityAt`), so
    ///    the timer does not start again at every approval;
    /// 5. unread and phase failed -> `.failed`; unread and idle -> `.done`;
    /// 6. anything else -> `.quiet(lastActivityAt)`.
    public static func resolve(_ summary: SessionSummary, waitingOnPhone: Int, isOnline: Bool) -> StatusSlot {
        if waitingOnPhone > 0 { return .queued }
        guard isOnline else { return .stale(at: summary.lastActivityAt) }
        switch summary.phase {
        case .needsApproval: return .approve
        case .needsAnswer: return .answer
        case .working: return .running(since: summary.turnSince ?? summary.phaseSince ?? summary.lastActivityAt)
        case .failed where summary.unread: return .failed
        case .idle where summary.unread: return .done
        default: return .quiet(at: summary.lastActivityAt)
        }
    }

    public var needsPerson: Bool { self == .approve || self == .answer }
}

/// How home groups its rows: by status, by project, or by computer.
public enum HomeGrouping: String, Sendable, Codable, CaseIterable { case status, project, computer }

/// What home shows: one computer, project or agent when the person chose one, and how the rows are grouped.
public struct HomeFilter: Equatable, Sendable {
    public var computer: ComputerID?
    /// A folder path.
    public var project: String?
    public var agent: AgentID?
    public var grouping = HomeGrouping.status
    public var showArchived = false
    public init() {}
    public var isActive: Bool { computer != nil || project != nil || agent != nil }
}

/// One computer's contribution to the home list.
public struct HomeSource: Sendable {
    public var computer: Computer
    /// The rows count as current: the link is online, or still at its first attempt (`ComputerStore.rowsAreCurrent`).
    /// False: they are a saved copy and are drawn as one.
    public var isOnline: Bool
    /// The first connection attempt is on its way, or the bridge is still reading an agent's sessions
    /// (`Agent.isListing`): no rows then means "loading", not "no sessions".
    public var isConnecting: Bool
    /// Rows the computer has not confirmed since its bridge restarted (`ComputerStore.unconfirmed`): drawn as saved copies.
    public var unconfirmed: Set<SessionID> = []
    public var savedAt: Date?
    public var agents: [Agent]
    public var sessions: [SessionSummary]
    /// Messages waiting in this phone's outbox, by session.
    public var waitingOnPhone: [SessionID: Int]
    /// Every open request of the computer. The oldest one of a session is its row's context line.
    public var openRequests: [Request]
    /// Sessions the person pinned on this phone.
    public var pinned: Set<SessionID>
    public init(computer: Computer, isOnline: Bool, savedAt: Date? = nil, agents: [Agent], sessions: [SessionSummary], waitingOnPhone: [SessionID: Int] = [:],
                openRequests: [Request] = [], pinned: Set<SessionID> = [], isConnecting: Bool = false) {
        self.isConnecting = isConnecting
        self.openRequests = openRequests
        self.pinned = pinned
        self.computer = computer
        self.isOnline = isOnline
        self.savedAt = savedAt
        self.agents = agents
        self.sessions = sessions
        self.waitingOnPhone = waitingOnPhone
    }
}

extension HomeSource {
    /// The same source with its unconfirmed rows named.
    public func with(unconfirmed: Set<SessionID>) -> HomeSource {
        var copy = self
        copy.unconfirmed = unconfirmed
        return copy
    }
}

/// One session row of home, ready to draw.
public struct HomeRow: Identifiable, Equatable, Sendable {
    public var id: SessionRef { ref }
    public var ref: SessionRef
    public var title: String
    public var agentID: AgentID
    public var agentName: String
    public var badge: AgentBadge
    public var project: String
    /// The line under the title, already worded.
    public var context: String
    /// Draw `context` in mono (it is a command).
    public var contextIsCode: Bool
    public var slot: StatusSlot
    /// Nil when only one computer is paired.
    public var computerName: String?
    public var isStale: Bool
    /// Semibold title: needs the person, or unread.
    public var isEmphasised: Bool
    /// Pinned on this phone: the leading swipe says "Unpin".
    public var isPinned: Bool
    /// False: the session's agent cannot delete sessions, so the row offers Archive only.
    public var canDelete: Bool
    public var lastActivityAt: Date
    public var sortDate: Date
}

/// One section of home with its rows.
public struct HomeSection: Identifiable, Equatable, Sendable {
    /// The sections. Grouped by status they show in this order; `group` is a project or a computer.
    public enum Kind: Hashable, Sendable { case needsYou, running, pinned, recent, earlier, group(String) }
    public var id: Kind { kind }
    public var kind: Kind
    public var title: String
    public var rows: [HomeRow]
}

/// The pure rules that turn computers and sessions into home's sections.
public enum HomeSections {
    /// Builds the home list. Rules:
    /// - A row passes when it matches the computer, project and agent filters, is not archived (unless shown), and every
    ///   word of `search` occurs in the title it shows, its project name or context, ignoring case.
    /// - `onlyStartedHere` (a setting) leaves out sessions that were started in another program, except one that waits for the
    ///   person or holds a message of this phone: the person must be able to find it.
    /// - Grouping by status: Needs you (approve, answer; longest wait first), Running (newest start first), Pinned (pinned
    ///   rows that are in neither section above, newest first), Recent (the rest with activity in the last 7 days, newest
    ///   first), Earlier (the rest, newest first). A row is in exactly one section. Empty sections are left out.
    /// - Grouping by project or computer: one section per name, sections ordered by their newest row, rows newest first.
    /// - The computer's name is on a row only when more than one computer is paired.
    public static func build(_ sources: [HomeSource], filter: HomeFilter, search: String, onlyStartedHere: Bool = false, now: Date) -> [HomeSection] {
        let words = search.lowercased().split(separator: " ")
        var rows: [HomeRow] = []
        for source in sources where filter.computer == nil || filter.computer == source.computer.id {
            let agents = Dictionary(source.agents.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            for summary in source.sessions {
                guard filter.showArchived || !summary.archived else { continue }
                guard filter.project == nil || filter.project == summary.cwd else { continue }
                guard filter.agent == nil || filter.agent == summary.agentID else { continue }
                let waiting = source.waitingOnPhone[summary.id] ?? 0
                let isCurrent = source.isOnline && !source.unconfirmed.contains(summary.id)
                let slot = StatusSlot.resolve(summary, waitingOnPhone: waiting, isOnline: isCurrent)
                guard !onlyStartedHere || summary.origin != .elsewhere || slot.needsPerson || slot == .queued else { continue }
                let request = source.openRequests.filter { $0.sessionID == summary.id && $0.state == .open }.min { $0.createdAt < $1.createdAt }
                let agent = agents[summary.agentID]
                let context = context(for: summary, slot: slot, waiting: waiting, request: request, agent: agent?.name ?? "The agent",
                                      computer: source.computer.name)
                let haystack = "\(summary.displayTitle) \(summary.projectName) \(context.text)".lowercased()
                guard words.allSatisfy({ haystack.contains($0) }) else { continue }
                rows.append(HomeRow(
                    ref: SessionRef(computer: source.computer.id, session: summary.id), title: summary.displayTitle, agentID: summary.agentID,
                    agentName: agent?.name ?? summary.agentID.rawValue, badge: agent?.badge ?? AgentBadge(iconKey: summary.agentID.rawValue, name: summary.agentID.rawValue), project: summary.projectName,
                    context: context.text, contextIsCode: context.isCode, slot: slot, computerName: sources.count > 1 ? source.computer.name : nil,
                    isStale: !isCurrent, isEmphasised: slot.needsPerson || slot == .done || slot == .failed || slot == .queued,
                    isPinned: source.pinned.contains(summary.id), canDelete: agent?.canDelete ?? false, lastActivityAt: summary.lastActivityAt, sortDate: summary.phaseSince ?? summary.lastActivityAt))
            }
        }
        let newestFirst: (HomeRow, HomeRow) -> Bool = { $0.lastActivityAt > $1.lastActivityAt }
        switch filter.grouping {
        case .status:
            let needsYou = rows.filter { $0.slot.needsPerson }.sorted { $0.sortDate < $1.sortDate }
            let running = rows.filter { if case .running = $0.slot { true } else { false } }.sorted { $0.sortDate > $1.sortDate }
            let others = rows.filter { row in !row.slot.needsPerson && !running.contains { $0.id == row.id } }.sorted(by: newestFirst)
            let rest = others.filter { !$0.isPinned }
            let weekAgo = now.addingTimeInterval(-7 * 86_400)
            return [
                HomeSection(kind: .needsYou, title: "Needs you", rows: needsYou),
                HomeSection(kind: .running, title: "Running", rows: running),
                HomeSection(kind: .pinned, title: "Pinned", rows: others.filter(\.isPinned)),
                HomeSection(kind: .recent, title: "Recent", rows: rest.filter { $0.lastActivityAt >= weekAgo }),
                HomeSection(kind: .earlier, title: "Earlier", rows: rest.filter { $0.lastActivityAt < weekAgo }),
            ].filter { !$0.rows.isEmpty }
        case .project, .computer:
            let names = Dictionary(sources.map { ($0.computer.id, $0.computer.name) }, uniquingKeysWith: { first, _ in first })
            let key: (HomeRow) -> String = { row in filter.grouping == .project ? row.project : (names[row.ref.computer] ?? "") }
            return Dictionary(grouping: rows, by: key)
                .map { HomeSection(kind: .group($0.key), title: $0.key, rows: $0.value.sorted(by: newestFirst)) }
                .sorted { ($0.rows.first?.lastActivityAt ?? .distantPast) > ($1.rows.first?.lastActivityAt ?? .distantPast) }
        }
    }

    /// The sessions New session offers under "Pick up a session from the terminal". Rule: started elsewhere, not archived,
    /// active in the last 24 hours; newest first.
    public static func startedElsewhere(_ sessions: [SessionSummary], now: Date) -> [SessionSummary] {
        sessions.filter { $0.origin == .elsewhere && !$0.archived && now.timeIntervalSince($0.lastActivityAt) < 86_400 }
            .sorted { $0.lastActivityAt > $1.lastActivityAt }
    }

    /// The context line of a row. First match wins:
    /// 1. messages wait on this phone -> "1 message waits" / "3 messages wait";
    /// 2. the computer is not online -> what was going on when the phone last heard: "Was running", "Was waiting for your
    ///    answer", else the saved preview;
    /// 3. the session waits for the person and its oldest open request is known -> that request's title, in mono when it
    ///    is a command;
    /// 4. the last run failed -> why: the catalogue's sentence for `lastTurn.errorCode` ("Codex is signed out on
    ///    studio-mac."), else `Wording.endReason` when it has a sentence for the reason;
    /// 5. else the bridge's preview: the end of the last assistant text. It may be empty.
    static func context(for summary: SessionSummary, slot: StatusSlot, waiting: Int, request: Request?, agent: String = "The agent",
                        computer: String = "the computer") -> (text: String, isCode: Bool) {
        switch slot {
        case .queued: return (waiting == 1 ? "1 message waits" : "\(waiting) messages wait", false)
        case .stale:
            switch summary.phase {
            case .working: return ("Was running", false)
            case .needsApproval, .needsAnswer: return ("Was waiting for your answer", false)
            default: return (summary.preview, false)
            }
        case .approve, .answer:
            guard let request else { return (summary.preview, false) }
            if case .approval(let detail, _) = request.body, detail.command != nil { return (request.title, true) }
            return (request.title, false)
        case .failed:
            if let code = summary.lastTurn?.errorCode { return (Wording.failure(BridgeError(code), agent: agent, computer: computer).text, false) }
            return (Wording.endReason(summary.lastTurn?.reason) ?? summary.preview, false)
        default: return (summary.preview, false)
        }
    }
}

/// A computer that is not connected, as a card at the top of the home list. Its sentence, its second line and its
/// button are `Wording.link(failure, computer: computerName, retryIn:)`: the same words as the thread's banner.
public struct HomeNotice: Identifiable, Equatable, Sendable {
    public var id: ComputerID
    public var computerName: String
    public var failure: LinkFailure
    /// When the rows on screen were saved: the card adds "Showing what was saved at 9:36." Nil: none are shown.
    public var savedAt: Date?
    /// When the next automatic try happens, for the countdown. Nil when none is planned.
    public var retryAt: Date?
    public init(id: ComputerID, computerName: String, failure: LinkFailure, savedAt: Date? = nil, retryAt: Date? = nil) {
        self.id = id
        self.computerName = computerName
        self.failure = failure
        self.savedAt = savedAt
        self.retryAt = retryAt
    }
}

/// What home shows in place of the list when it has no rows.
public enum HomeEmpty: Equatable, Sendable {
    /// Search or a filter hides every row: "No sessions match" with "Clear".
    case noResults
    /// Only the setting "Only sessions from Clawdex" hides every row: it says so, with "Show all sessions".
    case noneStartedHere
    /// No computer can be reached and nothing was saved: the notice's own sentence and button. Never "New session".
    case unreachable(HomeNotice)
    /// A first connection is on its way and nothing was saved: six skeleton rows.
    case connecting
    /// Connected, and there are no sessions yet: "No sessions yet" with "New session".
    case noSessions

    /// First match wins, when the list has no rows: sessions exist but search or the filter hides them -> `.noResults`,
    /// or only the setting does -> `.noneStartedHere`;
    /// a notice exists and no computer's rows are current -> `.unreachable` with the first notice; a computer is at its
    /// first connection attempt or its bridge is still reading an agent's sessions (`HomeSource.isConnecting`) ->
    /// `.connecting`; else `.noSessions`.
    public static func resolve(_ sources: [HomeSource], notices: [HomeNotice], filter: HomeFilter, search: String, onlyStartedHere: Bool = false) -> HomeEmpty {
        let hidden = filter.isActive || !search.trimmingCharacters(in: .whitespaces).isEmpty
        if hidden, sources.contains(where: { !$0.sessions.isEmpty }) { return .noResults }
        if onlyStartedHere, sources.contains(where: { $0.sessions.contains { !$0.archived } }) { return .noneStartedHere }
        if let notice = notices.first, !sources.contains(where: \.isOnline) { return .unreachable(notice) }
        return sources.contains(where: \.isConnecting) ? .connecting : .noSessions
    }
}

/// The home screen's state. Views read `sections` and write `filter` and `search`; the engine rebuilds on every change.
@MainActor @Observable public final class HomeStore {
    public var filter = HomeFilter() { didSet { rebuild() } }
    public var search = "" { didSet { rebuild() } }
    /// `AppSettings.onlyStartedHere`. `AppModel` keeps it equal.
    public package(set) var onlyStartedHere = false { didSet { if onlyStartedHere != oldValue { rebuild() } } }
    public package(set) var sections: [HomeSection] = []
    /// What to show in place of the list. Nil while it has rows.
    public package(set) var empty: HomeEmpty?
    public package(set) var notices: [HomeNotice] = [] { didSet { rebuild() } }
    /// Gold dot on the Sessions tab.
    public package(set) var somethingNeedsYou = false
    /// Gold dot on the Computers tab: a computer is offline, an agent needs sign-in or a bridge is too old.
    public package(set) var computerTrouble = false
    /// The sources the sections are built from. The engine sets it; the demo sets it directly.
    package var sources: [HomeSource] = [] { didSet { rebuild() } }
    package var now: @Sendable () -> Date = { Date() }

    public init() {}

    /// Projects and agents to offer in the filter chips, from every source.
    public var projects: [String] { Array(Set(sources.flatMap { $0.sessions.map(\.cwd) })).sorted() }

    /// Builds the sections again from the sources and the filter.
    package func rebuild() {
        sections = HomeSections.build(sources, filter: filter, search: search, onlyStartedHere: onlyStartedHere, now: now())
        let nothing = sections.isEmpty ? HomeEmpty.resolve(sources, notices: notices, filter: filter, search: search, onlyStartedHere: onlyStartedHere) : nil
        if empty != nothing { empty = nothing }
        somethingNeedsYou = sources.contains { source in source.isOnline && source.sessions.contains { $0.phase == .needsApproval || $0.phase == .needsAnswer } }
    }
}
