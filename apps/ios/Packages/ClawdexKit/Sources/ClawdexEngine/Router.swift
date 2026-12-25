import ClawdexDomain
import Foundation
import Observation

/// The three tabs of the dock.
public enum RootTab: String, Sendable, Codable, CaseIterable { case sessions, computers, settings }

/// A screen that is pushed (phone) or shown in a pane (iPad).
public enum Route: Hashable, Sendable {
    case session(SessionRef)
    case changes(SessionRef, ChangeScope, path: String?)
    case computer(ComputerID)
    case prompts
    /// The archived sessions of every computer.
    case archived
    case tipJar
    case licences
}

/// How the pairing sheet starts: the scanner, the form, or an offer from a link.
public enum PairingEntry: Hashable, Sendable { case scan, manual, offer(PairingOffer) }

/// A sheet. One at a time; presenting a new one replaces the old one.
public enum SheetRoute: Hashable, Sendable, Identifiable {
    case newSession(computer: ComputerID?, cwd: String?, text: String?)
    case options(SessionRef)
    case pairing(PairingEntry)
    case plan(SessionRef)
    case commit(SessionRef)
    case branches(SessionRef)
    case signIn(ComputerID, AgentID)
    case bridgeUpdate(ComputerID)
    case stepDetail(SessionRef, ItemID)
    case selectText(String)
    /// An image on the computer, by its path there.
    case image(ComputerID, path: String)
    /// Web servers on the computer that can be opened in Safari.
    case preview(ComputerID)
    case prompts(insertInto: SessionRef?)
    /// Why an agent cannot be used, with the command to run on the computer or the restart button.
    case agentProblem(ComputerID, AgentID)
    /// The one question about notifications, after the first message was sent.
    case allowNotifications
    public var id: SheetRoute { self }
}

/// The one place navigation state lives. Both layouts read it, so turning the device or resizing the window keeps the place.
@MainActor @Observable public final class Router {
    public var tab = RootTab.sessions
    /// The stack of the Sessions tab. At most `[.session]` or `[.session, .changes]`.
    public var sessionsPath: [Route] = []
    public var computersPath: [Route] = []
    public var settingsPath: [Route] = []
    public var sheet: SheetRoute?
    /// iPad: the sidebar is hidden.
    public var sidebarHidden = false

    public init() {}

    /// The session on screen: the conversation pane on iPad, the pushed thread on iPhone.
    public var selectedSession: SessionRef? {
        for route in sessionsPath { if case .session(let ref) = route { return ref } }
        return nil
    }

    /// The Changes route, when one is open. iPad with three panes shows it in the inspector, two panes as a sheet.
    public var changes: Route? { sessionsPath.first { if case .changes = $0 { true } else { false } } }

    /// Where the dock shows: on the Sessions tab only at its root (a thread, Changes and the archive are full screen);
    /// on every screen of the Computers and Settings tabs; never while a sheet is up. The keyboard hides it too (view-side).
    public var dockVisible: Bool { (tab != .sessions || sessionsPath.isEmpty) && sheet == nil }

    /// A tap on a dock tab. Rules: a tap on the selected tab goes back to its root; a tap on Computers while exactly one
    /// computer is paired (`onlyComputer`) and the tab is at its root opens that computer; otherwise the tab is selected
    /// and keeps its stack.
    public func select(_ newTab: RootTab, onlyComputer: ComputerID? = nil) {
        if newTab == tab {
            popToRoot(newTab)
            return
        }
        tab = newTab
        if newTab == .computers, computersPath.isEmpty, let onlyComputer { computersPath = [.computer(onlyComputer)] }
    }

    /// The stack of a tab.
    public func path(for tab: RootTab) -> [Route] {
        switch tab {
        case .sessions: sessionsPath
        case .computers: computersPath
        case .settings: settingsPath
        }
    }

    /// Rule: switch to Sessions, replace the stack with this session, close any sheet.
    public func open(_ ref: SessionRef) {
        tab = .sessions
        sessionsPath = [.session(ref)]
        sheet = nil
    }

    /// Rule: Changes always sits on top of its own session.
    public func showChanges(_ ref: SessionRef, scope: ChangeScope, path: String? = nil) {
        tab = .sessions
        sessionsPath = [.session(ref), .changes(ref, scope, path: path)]
    }

    /// Closes Changes and leaves its session open.
    public func closeChanges() {
        sessionsPath.removeAll { if case .changes = $0 { true } else { false } }
    }

    /// Empties the stack of a tab.
    public func popToRoot(_ tab: RootTab) {
        switch tab {
        case .sessions: sessionsPath = []
        case .computers: computersPath = []
        case .settings: settingsPath = []
        }
    }

    /// Shows a sheet. It replaces the one that is up.
    public func present(_ sheet: SheetRoute) { self.sheet = sheet }

    /// A session made on this phone got its real id from the computer. Rule: every route and sheet that names `old`
    /// names `new` afterwards; nothing else moves, so the thread on screen stays on screen.
    public func replace(_ old: SessionRef, with new: SessionRef) {
        sessionsPath = sessionsPath.map { route in
            switch route {
            case .session(let ref) where ref == old: .session(new)
            case .changes(let ref, let scope, let path) where ref == old: .changes(new, scope, path: path)
            default: route
            }
        }
        guard let current = sheet else { return }
        switch current {
        case .options(let ref) where ref == old: sheet = .options(new)
        case .plan(let ref) where ref == old: sheet = .plan(new)
        case .commit(let ref) where ref == old: sheet = .commit(new)
        case .branches(let ref) where ref == old: sheet = .branches(new)
        case .stepDetail(let ref, let item) where ref == old: sheet = .stepDetail(new, item)
        case .prompts(let ref) where ref == old: sheet = .prompts(insertInto: new)
        default: break
        }
    }
}

/// Which arrangement a window gets. Decided by the window's size alone: never by device, idiom or size class.
public enum ShellLayout: Equatable, Sendable {
    /// One column with the dock.
    case phone
    /// Sidebar and conversation. Changes opens as a sheet.
    case twoPane(sidebar: Double)
    /// Sidebar, conversation, and the Changes inspector when it is open.
    case threePane(sidebar: Double, inspector: Double)

    public static let paneGap: Double = 10
    public static let minimumConversation: Double = 440

    /// Rule: under 700 wide or under 500 high is `.phone`. From 1100 wide it is `.threePane`. In between `.twoPane`.
    /// Sidebar: 27% of the width, clamped to 280...340. Inspector: 30.5% of the width, clamped to 320...420, then cut so the
    /// conversation keeps at least 440 (gaps are 10 at both edges and between panes).
    public static func resolve(width: Double, height: Double) -> ShellLayout {
        guard width >= 700, height >= 500 else { return .phone }
        let sidebar = min(340, max(280, (width * 0.27).rounded()))
        guard width >= 1100 else { return .twoPane(sidebar: sidebar) }
        let room = width - sidebar - 4 * paneGap - minimumConversation
        let inspector = min(min(420, max(320, (width * 0.305).rounded())), room)
        return .threePane(sidebar: sidebar, inspector: inspector)
    }
}
