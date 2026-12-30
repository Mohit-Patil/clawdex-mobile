import ClawdexKit
import SwiftUI

@main
struct ClawdexApp: App {
    // One model for the life of the process. `-ClawdexDemo YES -ClawdexScene <name>` starts in a demo scene with nothing connected.
    @State private var model = ClawdexApp.makeModel()
    @Environment(\.scenePhase) private var phase
    #if canImport(UIKit)
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    #endif

    init() { PhoneTraits.keepTypedPunctuation() }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .cxTheme(model.settings.value.appearance)
                .task { if model.launch == .loading, !Self.hostsTests { await model.start() } }
                .task { await model.runDemoScript() }
                .task {
                    SessionOnScreen.current = { [model] in
                        model.router.tab == .sessions && model.router.sheets.isEmpty ? model.router.selectedSession?.session : nil
                    }
                }
                // A pairing link only fills the pairing card. Nothing connects until the person confirms.
                .onOpenURL { url in model.open(url) }
                .reviewPrompt(due: model.reviewDue) { model.reviewAsked() }
                // One entry for every phase, so a quick trip to the background and back runs in order.
                // A demo scene is a still: its computers exist nowhere, and connecting them would show them offline.
                .onChange(of: phase) { _, new in
                    guard !Self.showsScene else { return }
                    model.phaseChanged(new == .active ? .active : new == .background ? .background : .inactive)
                }
        }
        .commands { AppCommands(model: model) }
    }
}

/// The shortcuts that work in every arrangement, declared once for the window. Send and Stop stay on their buttons.
/// UI spec: 8 Keyboard.
struct AppCommands: Commands {
    let model: AppModel

    @CommandsBuilder var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Session") { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(!model.router.sheets.isEmpty)
        }
        CommandMenu("Go") {
            Button("Sessions") { model.select(.sessions) }.keyboardShortcut("1", modifiers: .command)
            Button("Computers") { model.select(.computers) }.keyboardShortcut("2", modifiers: .command)
            Button("Settings") { model.select(.settings) }.keyboardShortcut(",", modifiers: .command)
        }
    }
}

extension ClawdexApp {
    /// The app only carries the hosted tests: it must not import, connect or write next to them.
    private static let hostsTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil

    private static let showsScene = DemoLaunch.scene(arguments: ProcessInfo.processInfo.arguments) != nil

    /// A demo launch gets its scene in the appearance the arguments ask for; any other launch gets the real services.
    private static func makeModel() -> AppModel {
        let arguments = ProcessInfo.processInfo.arguments
        guard let scene = DemoLaunch.scene(arguments: arguments) else { return AppModel(env: LiveEnvironment.make()) }
        let model = scene.model()
        if let appearance = DemoLaunch.appearance(arguments: arguments) { model.settings.value.appearance = appearance }
        return model
    }
}
