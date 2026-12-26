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
                // One branch for both pane arrangements: crossing 1100 points changes two widths and not the view's
                // identity, so the conversation keeps its place, its draft and the keyboard when the device turns.
                ZStack {
                    if let panes = layout.panes { PaneShell(sidebar: panes.sidebar, inspector: panes.inspector) } else { PhoneShell() }
                }
                .environment(\.shellLayout, layout)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            // Measured first, then stretched under every safe area. In the other order the size shrinks with the
            // keyboard, and an iPad on its side would fall back to the phone arrangement while someone types.
            cx.bgScreen.onGeometryChange(for: CGSize.self) { $0.size } action: { window = $0 }.ignoresSafeArea()
        }
    }
}

/// One tab's navigation stack. The system's tab bar stays hidden: the dock and the sidebar's foot bar switch tabs.
/// `TabView` is here to keep the other tabs alive but out of sight of VoiceOver and shortcuts.
struct TabStack<Root: View>: View {
    @Binding var path: [Route]
    @ViewBuilder var root: Root

    var body: some View {
        NavigationStack(path: $path) {
            root.navigationDestination(for: Route.self) { RouteView(route: $0) }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
    }
}

/// One column. Each tab keeps its own stack. The dock is under the root screens and under every screen of the
/// Computers and Settings tabs; a thread, Changes and the archive are full screen.
struct PhoneShell: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var router = model.router
        TabView(selection: $router.tab) {
            Tab(value: RootTab.sessions) { TabStack(path: $router.sessionsPath) { HomeScreen() } }
            Tab(value: RootTab.computers) { TabStack(path: $router.computersPath) { ComputersScreen() } }
            Tab(value: RootTab.settings) { TabStack(path: $router.settingsPath) { SettingsScreen() } }
        }
        .sensoryFeedback(.selection, trigger: router.tab)
    }
}

/// Floating panes: the sidebar, the main pane and, with enough width, the Changes inspector. The main pane holds the
/// three tabs: the conversation, Computers and Settings. So no pane needs a sheet of its own, and every sheet goes
/// through `Router.sheets`. The sidebar's header and foot bar do what the dock does on a phone.
struct PaneShell: View {
    let sidebar: Double
    /// Nil: two panes; Changes is pushed over the conversation.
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
            TabView(selection: $router.tab) {
                Tab(value: RootTab.sessions) { conversation }
                Tab(value: RootTab.computers) { TabStack(path: $router.computersPath) { ComputersScreen() } }
                Tab(value: RootTab.settings) { TabStack(path: $router.settingsPath) { SettingsScreen() } }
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
        .onChange(of: router.canHideSidebar, initial: true) { _, can in if !can { router.sidebarHidden = false } }
    }

    /// The selected session. Without an inspector, Changes is pushed over it.
    private var conversation: some View {
        let router = model.router
        let pushed = Binding<[Route]>(get: { inspector == nil ? router.changes.map { [$0] } ?? [] : [] },
                                      set: { if $0.isEmpty { router.closeChanges() } })
        return NavigationStack(path: pushed) {
            ZStack {
                if let ref = router.selectedSession, let feed = model.feed(ref) {
                    // The id makes a new screen per session: its own first load and its own place in the list.
                    ThreadScreen(feed: feed).id(feed.ref)
                } else {
                    EmptyState(title: "No session open", message: "Pick a session from the list, or start a new one.") {}
                }
            }
            .navigationDestination(for: Route.self) { RouteView(route: $0) }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
    }
}

/// The screen of a pushed route.
struct RouteView: View {
    let route: Route
    @Environment(AppModel.self) private var model

    var body: some View {
        switch route {
        case .session(let ref):
            if let feed = model.feed(ref) { ThreadScreen(feed: feed).id(feed.ref) } else { EmptyState(title: "This session is gone", message: "It no longer exists on the computer.") {} }
        case .changes(let ref, let scope, let path): ChangesScreen(store: model.changes(ref, scope: scope), focus: path)
        case .archived: ArchivedScreen()
        // The screens of the Computers and Settings tabs keep the dock.
        case .computer(let id):
            if let store = model.computer(id) { ComputerDetailScreen(store: store).dockBar() } else { EmptyState(title: "This computer was removed", message: "Pair it again from Computers.") {} }
        case .prompts: PromptsScreen(insertInto: nil).dockBar()
        case .tipJar: TipJarScreen().dockBar()
        case .licences: LicencesScreen().dockBar()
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
        case .attach(let ref): if let feed = model.feed(ref) { AttachSheet(feed: feed) }
        case .pairing(let entry): PairingScreen(entry: entry)
        case .plan(let ref): if let feed = model.feed(ref) { PlanSheet(feed: feed) }
        case .commit(let ref): CommitSheet(store: model.changes(ref, scope: .uncommitted))
        case .branches(let ref): if let feed = model.feed(ref) { BranchSheet(feed: feed) }
        case .signIn(let computer, let agent): if let store = model.computer(computer) { SignInSheet(store: store, agent: agent) }
        case .bridgeUpdate(let computer): if let store = model.computer(computer) { BridgeUpdateSheet(store: store) }
        case .stepDetail(let ref, let item): if let feed = model.feed(ref) { StepDetailSheet(feed: feed, item: item) }
        case .selectText(let text): SelectTextSheet(text: text)
        case .image(let computer, let path): if let store = model.computer(computer) { ImageViewer(store: store, path: path) }
        case .page(let source, let title, let url): PageSheet(source: source, title: title, url: url, store: owner(of: source))
        case .preview(let computer): if let store = model.computer(computer) { PreviewSheet(store: store) }
        case .prompts(let ref): NavigationStack { PromptsScreen(insertInto: ref) }
        case .promptEditor(let id): PromptEditorSheet(id: id)
        case .agentProblem(let computer, let agent): if let store = model.computer(computer) { AgentProblemSheet(store: store, agent: agent) }
        case .allowNotifications: AllowNotificationsSheet()
        }
    }

    private func owner(of page: PageSource) -> ComputerStore? { if case .file(let computer, _, _) = page { model.computer(computer) } else { nil } }
}
