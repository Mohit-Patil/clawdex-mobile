import ClawdexDomain
import Foundation

/// The one banner above a thread's composer (UI spec 5.9).
public enum ThreadBanner: Equatable, Sendable {
    /// The computer is not connected. `retryAt`: when the next try is due; now or earlier while it runs; nil when none is planned.
    case link(LinkFailure, retryAt: Date?)
    /// The computer is connected and would not open the session; the rows are the copy on this phone.
    case problem(FailureCopy)
    /// Another program holds the session.
    case elsewhere
    /// The bridge holds the queued messages back.
    case queue(QueueHold)
    /// The rows are the copy on this phone. `message`: why the bridge has no history; nil while it reads.
    case history(message: String?)

    /// First match wins: the connection, a session that was refused, the lock, the queue, the history. A thread without rows has no
    /// banner for the last three of them that speak of saved rows: it shows the sentence in their place. While a new try runs the
    /// link names no cause: `lastFailure`, the one before it, stays. A first attempt says nothing while the rows count as current.
    public static func resolve(link: LinkState, rowsAreCurrent: Bool, lastFailure: LinkFailure?, load: SessionFeed.Load, hasRows: Bool,
                               lock: SessionLock, hold: QueueHold?, history: HistoryState, now: Date) -> ThreadBanner? {
        switch link {
        case .waiting(let at, let cause): return .link(cause, retryAt: at == .distantFuture ? nil : at)
        case .blocked(let cause): return .link(cause, retryAt: nil)
        case .connecting where !rowsAreCurrent: return .link(lastFailure ?? .unreachable, retryAt: now)
        case .idle, .connecting, .online: break
        }
        if case .saved(_, let problem?) = load { return .problem(problem) }
        if lock == .elsewhere { return .elsewhere }
        if let hold { return .queue(hold) }
        guard hasRows else { return nil }
        switch history {
        case .ready: return nil
        case .loading: return .history(message: nil)
        case .unavailable(let message): return .history(message: message)
        }
    }
}

/// What a thread's header and its sheets say and show.
public enum ThreadRules {
    /// What the Changes button opens and counts. Rule: the folder's changes when it has any; else the newest run in `rows` that changed
    /// files; else the folder's empty list; nil, and no button, when the folder is no repository and no run changed files.
    public static func changes(git: ChangeSet?, rows: [TimelineRow]) -> (scope: ChangeScope, count: Int)? {
        if let git, !git.files.isEmpty { return (.uncommitted, max(git.total, git.files.count)) }
        for row in rows.reversed() { if case .files(let files) = row.content { return (.run(files.turn), files.files.count) } }
        return git == nil ? nil : (.uncommitted, 0)
    }

    /// An open failed with `copy`: whether its own action helps here. Every other failure offers to open the session again.
    public static func keepsAction(_ copy: FailureCopy) -> Bool {
        switch copy.action {
        case .trustFolder, .signIn, .restartAgent, .updateBridge, .openComputer, .pairAgain, .copyCommand: true
        default: false
        }
    }

    /// The order of the options: mode, model, effort, then the others as the agent sent them.
    public static func ordered(_ options: [SessionOption]) -> [SessionOption] {
        let rank: [OptionCategory: Int] = [.mode: 0, .model: 1, .effort: 2, .other: 3]
        return options.enumerated().sorted { (rank[$0.element.category] ?? 3, $0.offset) < (rank[$1.element.category] ?? 3, $1.offset) }.map(\.element)
    }

    /// A path under a home folder with `~` in its place: "/Users/sam/code/api" is "~/code/api".
    public static func shortPath(_ path: String) -> String {
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count > 2, parts[0].isEmpty, parts[1] == "Users" || parts[1] == "home" else { return path }
        return (["~"] + parts.dropFirst(3).map(String.init)).joined(separator: "/")
    }
}

extension Wording {
    public static let backOnline = "Back online"
    /// "1 queued message sent." Empty when none was.
    public static func sentAfterReconnect(_ count: Int) -> String { count > 0 ? "\(Wording.count(count, "queued message")) sent." : "" }
    public static func isOffline(_ computer: String) -> String { "\(computer) is offline" }
    public static func openElsewhere(_ computer: String) -> String { "Open in another program on \(computer)" }
    public static func stillReading(_ computer: String) -> String { "\(computer) is still reading this session." }
    /// In place of the choices of a card while the computer cannot be reached.
    public static func reconnectToAnswer(_ computer: String) -> String { "Reconnect to answer. The agent is waiting on \(computer)." }
    /// On the card while an answer chosen on a notification is on its way.
    public static func answerOnItsWay(allow: Bool, computer: String) -> String { "\(allow ? "Allowing once" : "Rejecting")… waiting for \(computer)" }
    /// The question before a choice with full access.
    public static func fullAccess(agent: String, computer: String) -> (title: String, text: String) {
        ("Let \(agent) work without asking?", "It can run any command on \(computer) in this session.")
    }
    public static func optionRefused(agent: String) -> String { failure(BridgeError(.optionRejected), agent: agent).text }
    /// The line under the agent's name: "studio-mac · signed in · 2.18.0". A part nobody knows is left out.
    public static func agentLine(_ agent: Agent?, computer: String) -> String {
        let auth: String? = switch agent?.auth {
        case .signedIn?: "signed in"
        case .signedOut?: "signed out"
        case .unknown?, nil: nil
        }
        return [computer, auth, agent?.version].compactMap { $0 }.joined(separator: " · ")
    }
    /// A recording's length: "0:07".
    public static func recording(_ seconds: Double) -> String {
        let total = max(0, Int(seconds))
        return "\(total / 60):\(String(total % 60).leftPadded(to: 2))"
    }
}
