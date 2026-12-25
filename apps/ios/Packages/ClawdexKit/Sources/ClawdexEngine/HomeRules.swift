import ClawdexDomain
import Foundation

/// What the rows, chips and cards of the session list say.
public enum HomeRules {
    /// What VoiceOver reads for a row: title, status, agent with project, context, computer. "Fix the login test. Needs approval. Codex,
    /// atlas-api. npm test. studio-mac." A running timer is read in whole minutes.
    public static func spoken(_ row: HomeRow, now: Date, calendar: Calendar = .current) -> String {
        let status = switch row.slot {
        case .approve: "Needs approval"
        case .answer: "Needs an answer"
        case .running(let since): now.timeIntervalSince(since) < 60 ? "Running" : "Running, \(spokenAge(of: since, now: now, calendar: calendar))"
        case .done: "Finished"
        case .failed: "Failed"
        case .queued: row.context
        case .quiet(let at): ago(at, now: now, calendar: calendar).capitalizedFirst
        case .stale(let at): "Offline, \(ago(at, now: now, calendar: calendar))"
        }
        let context = row.slot == .queued ? "" : row.context
        return [row.title, status, "\(row.agentName), \(row.project)", context, row.computerName ?? ""].filter { !$0.isEmpty }
            .map { $0.last?.isPunctuation == true ? $0 : $0 + "." }.joined(separator: " ")
    }

    private static func ago(_ date: Date, now: Date, calendar: Calendar) -> String {
        let seconds = now.timeIntervalSince(date)
        if seconds < 60 { return "just now" }
        let age = spokenAge(of: date, now: now, calendar: calendar)
        return seconds < 86_400 ? "\(age) ago" : age
    }

    /// "2 minutes", "3 hours", then the day as the row shows it.
    private static func spokenAge(of date: Date, now: Date, calendar: Calendar) -> String {
        let seconds = Int(now.timeIntervalSince(date))
        if seconds < 3600 { return Wording.count(seconds / 60, "minute") }
        if seconds < 86_400 { return Wording.count(seconds / 3600, "hour") }
        return Wording.age(of: date, now: now, calendar: calendar)
    }

    /// The question before a session is deleted. `unsent`: its messages that are still in the phone's outbox.
    public static func deletes(on computer: String, unsent: Int = 0) -> String {
        ["It is deleted on \(computer) too.", Wording.unsentGoes(unsent), "This cannot be undone."].compactMap { $0 }.joined(separator: " ")
    }

    /// The rows of the Archived list: without a status, each with its computer's name.
    public static func archived(_ rows: [ArchivedRow], agent find: (ArchivedRow) -> Agent?) -> [HomeRow] {
        rows.map { row in
            let agent = find(row), name = agent?.name ?? row.summary.agentID.rawValue
            return HomeRow(ref: row.ref, title: row.summary.displayTitle, agentID: row.summary.agentID, agentName: name,
                           badge: agent?.badge ?? AgentBadge(iconKey: row.summary.agentID.rawValue, name: name), project: row.summary.projectName,
                           context: row.summary.preview, contextIsCode: false, slot: .quiet(at: row.summary.lastActivityAt), computerName: row.computerName,
                           isStale: false, isEmphasised: false, isPinned: false, canDelete: agent?.canDelete ?? false,
                           lastActivityAt: row.summary.lastActivityAt, sortDate: row.summary.lastActivityAt)
        }
    }

    // MARK: - Home's chips and cards

    /// A computer's state in the menu of the computer chip.
    public static func state(_ link: LinkState, savedAt: String?) -> String {
        switch link {
        case .online: "Connected"
        case .idle, .connecting: "Connecting…"
        case .blocked(.bridgeTooOld): "Needs an update"
        case .blocked(.unauthorized): "Pair again"
        case .waiting, .blocked: savedAt.map { "Offline since \($0)" } ?? "Offline"
        }
    }

    /// The computer chip: the name of the only computer, else how many are online. `all`, `some`, `none`: its dot.
    public enum Reach: Sendable, Equatable { case all, some, none }
    public static func computers(_ computers: [(name: String, link: LinkState)]) -> (text: String, reach: Reach) {
        let online = computers.count(where: { $0.link.isOnline })
        let trying = computers.contains { switch $0.link { case .idle, .connecting: true; default: false } }
        let reach: Reach = online == computers.count ? .all : online > 0 || trying ? .some : .none
        return (computers.count == 1 ? computers[0].name : "\(online) of \(computers.count) online", reach)
    }

    /// Folders with the names a chip shows. Rule: the folder's own name; two folders of one name show their parent too.
    public static func projects(_ paths: [String]) -> [(path: String, name: String)] {
        let names = Dictionary(grouping: paths, by: Project.name(ofPath:))
        return paths.map { path in
            let name = Project.name(ofPath: path)
            guard (names[name]?.count ?? 0) > 1 else { return (path, name) }
            return (path, path.split(separator: "/").suffix(2).joined(separator: "/"))
        }
    }

    /// The cards over the list. Rule: a phone that is offline has one card and not one per computer.
    public static func cards(_ notices: [HomeNotice]) -> [HomeNotice] {
        notices.first { $0.failure == .phoneOffline }.map { [$0] } ?? notices
    }

    /// The words of a card: the link's, and when the rows below it were saved.
    public static func card(_ notice: HomeNotice, now: Date, savedAt: String?) -> FailureCopy {
        let seconds = notice.retryAt.map { Int($0.timeIntervalSince(now).rounded(.up)) }
        var copy = Wording.link(notice.failure, computer: notice.computerName, retryIn: seconds)
        if notice.failure != .phoneOffline, let savedAt { copy.detail = [copy.detail, "Showing what was saved at \(savedAt)."].compactMap { $0 }.joined(separator: " ") }
        return copy
    }

    public static func shelf(_ sessions: Int) -> String { "Earlier · \(Wording.count(sessions, "session"))" }

    // MARK: - Archived

    public static func notListed(_ computer: String) -> String { "\(computer) is offline. Its archived sessions are not listed." }
}
