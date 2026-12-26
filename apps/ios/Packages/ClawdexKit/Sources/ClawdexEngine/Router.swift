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

/// A sheet. Sheets stack (`Router.sheets`): the root view presents the lowest one, and the content of each sheet
/// presents the one above it. So no presenter ever holds two sheets. Every sheet of the app goes through this stack,
/// in every arrangement. A level changes its sheet in one step (`show`), never by closing first and opening a
/// moment later: a sheet that is refilled while it slides away shows the new content with the old sheet's state.
public enum SheetRoute: Hashable, Sendable, Identifiable {
    case newSession(computer: ComputerID?, cwd: String?, text: String?)
    case options(SessionRef)
    /// What can be added to the message of a session.
    case attach(SessionRef)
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
    /// A page or a diagram, alive: it can be used and zoomed. `url`: where the agent published it.
    case page(PageSource, title: String, url: URL?)
    /// Web servers on the computer that can be opened in Safari.
    case preview(ComputerID)
    case prompts(insertInto: SessionRef?)
    /// The editor of one saved prompt; nil makes a new one.
    case promptEditor(String?)
    /// Why an agent cannot be used, with the command to run on the computer or the restart button.
    case agentProblem(ComputerID, AgentID)
    /// The one question about notifications, after the first message was sent.
    case allowNotifications

    /// The kind of sheet, without what it is about. It is the sheet's identity for the presenter: a route that only
    /// changes the session it names (`Router.replace`) stays the same sheet and is never closed and opened again.
    public var id: String {
        switch self {
        case .newSession: "newSession"
        case .options: "options"
        case .attach: "attach"
        case .pairing: "pairing"
        case .plan: "plan"
        case .commit: "commit"
        case .branches: "branches"
        case .signIn: "signIn"
        case .bridgeUpdate: "bridgeUpdate"
        case .stepDetail: "stepDetail"
        case .selectText: "selectText"
        case .image: "image"
        case .page: "page"
        case .preview: "preview"
        case .prompts: "prompts"
        case .promptEditor: "promptEditor"
        case .agentProblem: "agentProblem"
        case .allowNotifications: "allowNotifications"
        }
    }
}

/// The one place navigation state lives. Both layouts read it, so turning the device or resizing the window keeps the place.
@MainActor @Observable public final class Router {
    public var tab = RootTab.sessions
    /// The stack of the Sessions tab. At most `[.session]` or `[.session, .changes]`.
    public var sessionsPath: [Route] = []
    public var computersPath: [Route] = []
    public var settingsPath: [Route] = []
    /// The sheets that are up, the lowest first. Level 0 is presented by the root view, level n by the content of
    /// level n - 1 (`View.sheetLevel`). Only `present` adds a level; only closing removes one.
    public private(set) var sheets: [SheetRoute] = []
    /// The sheet on top; nil when none is up.
    public var sheet: SheetRoute? { sheets.last }
    /// Home's search field has the keyboard: the dock gives way, and the list keeps the keyboard's inset.
    public var searchFocused = false
    /// iPad: the sidebar is hidden.
    public var sidebarHidden = false

    public init() {}

    /// Only a thread has the button that brings the sidebar back.
    public var canHideSidebar: Bool { tab == .sessions && selectedSession != nil }

    /// The session on screen: the conversation pane on iPad, the pushed thread on iPhone.
    public var selectedSession: SessionRef? {
        for route in sessionsPath { if case .session(let ref) = route { return ref } }
        return nil
    }

    /// The Changes route, when one is open. Three panes show it in the inspector; two panes push it over the
    /// conversation, as a phone does.
    public var changes: Route? { sessionsPath.first { if case .changes = $0 { true } else { false } } }

    /// Where the dock shows: on the Sessions tab only at its root (a thread, Changes and the archive are full screen
    /// and have their own bottom bar); on every screen of the Computers and Settings tabs; never while a sheet is up
    /// and never while home's search field has the keyboard.
    public var dockVisible: Bool { (tab != .sessions || sessionsPath.isEmpty) && sheets.isEmpty && !searchFocused }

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

    /// "Open computer". Rule: that computer's page and nothing else, also when the tab was left on another one.
    public func open(computer: ComputerID) {
        tab = .computers
        computersPath = [.computer(computer)]
    }

    /// The stack of a tab.
    public func path(for tab: RootTab) -> [Route] {
        switch tab {
        case .sessions: sessionsPath
        case .computers: computersPath
        case .settings: settingsPath
        }
    }

    /// Rule: switch to Sessions, replace the stack with this session, close every sheet.
    public func open(_ ref: SessionRef) {
        tab = .sessions
        sessionsPath = [.session(ref)]
        sheets = []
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

    /// Shows a sheet on top of whatever is up; the sheets under it stay as they are. A route that is on top already
    /// is not shown twice.
    public func present(_ route: SheetRoute) {
        if sheets.last != route { sheets.append(route) }
    }

    /// Closes every sheet and shows this one, as one change: the lowest level goes from its sheet to the new one
    /// directly. For what follows a finished sheet ("Paired" to New session, a card's "Pair again").
    public func show(_ route: SheetRoute) {
        if sheets != [route] { sheets = [route] }
    }

    /// The route one level presents; nil when the stack does not reach that level.
    public func sheet(at level: Int) -> SheetRoute? { sheets.indices.contains(level) ? sheets[level] : nil }

    /// A level's sheet went away: the person swiped it down or tapped Done, or the system told the level's binding
    /// so. Rule: the stack is cut at that level, which closes every sheet above it as well.
    public func closeSheets(from level: Int = 0) {
        if level < sheets.count { sheets.removeSubrange(max(0, level)...) }
    }

    /// Closes the sheet on top.
    public func dismissSheet() { closeSheets(from: sheets.count - 1) }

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
        func renamed(_ route: SheetRoute) -> SheetRoute {
            switch route {
            case .options(let ref) where ref == old: .options(new)
            case .plan(let ref) where ref == old: .plan(new)
            case .commit(let ref) where ref == old: .commit(new)
            case .branches(let ref) where ref == old: .branches(new)
            case .stepDetail(let ref, let item) where ref == old: .stepDetail(new, item)
            case .prompts(let ref) where ref == old: .prompts(insertInto: new)
            default: route
            }
        }
        let now = sheets.map(renamed)
        if now != sheets { sheets = now }
    }
}

/// Which arrangement a window gets. Decided by the window's size alone: never by device, idiom or size class.
public enum ShellLayout: Equatable, Sendable {
    /// One column with the dock.
    case phone
    /// Sidebar and conversation. Changes is pushed over the conversation.
    case twoPane(sidebar: Double)
    /// Sidebar, conversation, and the Changes inspector when it is open.
    case threePane(sidebar: Double, inspector: Double)

    public static let paneGap: Double = 10
    public static let minimumConversation: Double = 440

    /// The widths of the panes beside the conversation; nil for the phone arrangement. Both pane arrangements are
    /// drawn by one view from these two numbers, so crossing 1100 points keeps the conversation's state.
    public var panes: (sidebar: Double, inspector: Double?)? {
        switch self {
        case .phone: nil
        case .twoPane(let sidebar): (sidebar, nil)
        case .threePane(let sidebar, let inspector): (sidebar, inspector)
        }
    }

    /// The width of one dock tab. Rule: a third of what the window leaves after the margins (21 each side), the
    /// capsule's padding (8), the gap (24) and the New session circle (62), clamped to 60...104. From 388 points of
    /// width a tab is 84 or more; at 320 it is 61.
    public static func dockTabWidth(window width: Double) -> Double {
        min(104, max(60, ((width - 136) / 3).rounded(.down)))
    }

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
