import ClawdexKit
import SwiftUI

@main
struct ClawdexApp: App {
    // One model for the life of the process. `-ClawdexDemo YES -ClawdexScene <name>` starts in a demo scene with nothing connected.
    @State private var model = ClawdexApp.makeModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .cxTheme(model.settings.value.appearance)
                .task { if model.launch == .loading { await model.start() } }
                .task { await model.runDemoScript() }
                // A pairing link only fills the pairing card. Nothing connects until the person confirms.
                .onOpenURL { url in model.open(url) }
                .reviewPrompt(due: model.reviewDue) { model.reviewAsked() }
                .onChange(of: phase) { _, new in
                    Task {
                        if new == .active { await model.becameActive() }
                        if new == .background { await model.enteredBackground() }
                    }
                }
        }
    }
}

extension ClawdexApp {
    /// A demo launch gets its scene in the appearance the arguments ask for; any other launch gets the real services.
    private static func makeModel() -> AppModel {
        let arguments = ProcessInfo.processInfo.arguments
        guard let scene = DemoLaunch.scene(arguments: arguments) else { return AppModel(env: LiveEnvironment.make()) }
        let model = scene.model()
        if let appearance = DemoLaunch.appearance(arguments: arguments) { model.settings.value.appearance = appearance }
        return model
    }
}
