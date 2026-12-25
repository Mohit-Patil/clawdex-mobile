import ClawdexKit
import SwiftUI

private struct ShellLayoutKey: EnvironmentKey {
    static let defaultValue = ShellLayout.phone
}

extension EnvironmentValues {
    /// The arrangement of the window this view is in. Screens read it to decide small things (dock, back button, side padding).
    var shellLayout: ShellLayout {
        get { self[ShellLayoutKey.self] }
        set { self[ShellLayoutKey.self] = newValue }
    }
}

/// Picks the arrangement from the window's size and nothing else. Navigation state lives in `Router`, so a change of
/// arrangement (rotation, Split View, a folding phone) keeps the place.
struct RootShell: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @State private var window: CGSize?

    var body: some View {
        // A ZStack, not a Group: a Group without content is no view at all, so its background would never measure anything.
        ZStack {
            if let window {
                let layout = ShellLayout.resolve(width: window.width, height: window.height)
                Group {
                    switch layout {
                    case .phone: PhoneShell()
                    case .twoPane(let sidebar): PaneShell(sidebar: sidebar, inspector: nil)
                    case .threePane(let sidebar, let inspector): PaneShell(sidebar: sidebar, inspector: inspector)
                    }
                }
                .environment(\.shellLayout, layout)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            // Measures the whole window. It ignores every safe area, so the keyboard never changes the arrangement.
            cx.bgScreen.ignoresSafeArea().onGeometryChange(for: CGSize.self) { $0.size } action: { window = $0 }
        }
    }
}

/// One column. Each tab keeps its own stack; root screens carry the dock, so a pushed screen has none.
/// The system's tab bar is hidden: `TabView` is here to keep the other tabs alive but out of sight of VoiceOver and shortcuts.
struct PhoneShell: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var router = model.router
        TabView(selection: $router.tab) {
            Tab(value: RootTab.sessions) { stack($router.sessionsPath) { HomeScreen() } }
            Tab(value: RootTab.computers) { stack($router.computersPath) { ComputersScreen() } }
            Tab(value: RootTab.settings) { stack($router.settingsPath) { SettingsScreen() } }
        }
    }

    private func stack<Root: View>(_ path: Binding<[Route]>, @ViewBuilder root: () -> Root) -> some View {
        NavigationStack(path: path) {
            root().navigationDestination(for: Route.self) { RouteView(route: $0) }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
    }
}

/// Floating panes: sidebar, conversation and, with enough width, the Changes inspector.
struct PaneShell: View {
    let sidebar: Double
    /// Nil: two panes; Changes opens as a sheet.
    let inspector: Double?
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        @Bindable var router = model.router
        HStack(spacing: ShellLayout.paneGap) {
            if !router.sidebarHidden {
                NavigationStack { HomeScreen() }
                    .frame(width: sidebar)
                    .background(cx.bgSheet)
                    .clipShape(.rect(cornerRadius: Radius.pane))
            }
            NavigationStack {
                if let ref = router.selectedSession, let feed = model.feed(ref) {
                    ThreadScreen(feed: feed)
                } else {
                    EmptyState(title: "No session open", message: "Pick a session from the list, or start a new one.") {}
                }
            }
            .frame(maxWidth: .infinity)
            if let inspector, case .changes(let ref, let scope, let path)? = router.changes {
                NavigationStack { ChangesScreen(store: model.changes(ref, scope: scope), focus: path) }
                    .frame(width: inspector)
                    .background(cx.bgSheet)
                    .clipShape(.rect(cornerRadius: Radius.pane))
            }
        }
        .padding(ShellLayout.paneGap)
        .sheet(isPresented: Binding(get: { inspector == nil && router.changes != nil }, set: { if !$0 { router.closeChanges() } })) {
            if case .changes(let ref, let scope, let path)? = router.changes {
                NavigationStack { ChangesScreen(store: model.changes(ref, scope: scope), focus: path) }.environment(model)
            }
        }
        .sheet(isPresented: Binding(get: { router.tab != .sessions }, set: { if !$0 { router.tab = .sessions } })) {
            Group {
                if router.tab == .computers {
                    NavigationStack(path: $router.computersPath) { ComputersScreen().navigationDestination(for: Route.self) { RouteView(route: $0) } }
                } else {
                    NavigationStack(path: $router.settingsPath) { SettingsScreen().navigationDestination(for: Route.self) { RouteView(route: $0) } }
                }
            }
            .environment(model)
        }
    }
}

/// The screen of a pushed route.
struct RouteView: View {
    let route: Route
    @Environment(AppModel.self) private var model

    var body: some View {
        switch route {
        case .session(let ref):
            if let feed = model.feed(ref) { ThreadScreen(feed: feed) } else { EmptyState(title: "This session is gone", message: "It no longer exists on the computer.") {} }
        case .changes(let ref, let scope, let path): ChangesScreen(store: model.changes(ref, scope: scope), focus: path)
        case .computer(let id):
            if let store = model.computer(id) { ComputerDetailScreen(store: store) } else { EmptyState(title: "This computer was removed", message: "Pair it again from Computers.") {} }
        case .prompts: PromptsScreen(insertInto: nil)
        case .archived: ArchivedScreen()
        case .tipJar: TipJarScreen()
        case .licences: LicencesScreen()
        }
    }
}

/// The view of a sheet route.
struct SheetHost: View {
    let route: SheetRoute
    @Environment(AppModel.self) private var model

    var body: some View {
        switch route {
        case .newSession(let computer, let cwd, let text): NewSessionSheet(computer: computer, cwd: cwd, text: text)
        case .options(let ref): if let feed = model.feed(ref) { OptionsSheet(feed: feed) }
        case .pairing(let entry): PairingScreen(entry: entry)
        case .plan(let ref): if let feed = model.feed(ref) { PlanSheet(feed: feed) }
        case .commit(let ref): CommitSheet(store: model.changes(ref, scope: .uncommitted))
        case .branches(let ref): if let feed = model.feed(ref) { BranchSheet(feed: feed) }
        case .signIn(let computer, let agent): if let store = model.computer(computer) { SignInSheet(store: store, agent: agent) }
        case .bridgeUpdate(let computer): if let store = model.computer(computer) { BridgeUpdateSheet(store: store) }
        case .stepDetail(let ref, let item): if let feed = model.feed(ref) { StepDetailSheet(feed: feed, item: item) }
        case .selectText(let text): SelectTextSheet(text: text)
        case .image(let computer, let path): if let store = model.computer(computer) { ImageViewer(store: store, path: path) }
        case .preview(let computer): if let store = model.computer(computer) { PreviewSheet(store: store) }
        case .prompts(let ref): NavigationStack { PromptsScreen(insertInto: ref) }
        case .agentProblem(let computer, let agent): if let store = model.computer(computer) { AgentProblemSheet(store: store, agent: agent) }
        case .allowNotifications: AllowNotificationsSheet()
        }
    }
}
