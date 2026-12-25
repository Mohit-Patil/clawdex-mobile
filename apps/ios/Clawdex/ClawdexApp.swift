import ClawdexKit
import SwiftUI

@main
struct ClawdexApp: App {
    // One model for the life of the process. `-ClawdexDemo YES -ClawdexScene <name>` starts in a demo scene with nothing connected.
    @State private var model = ClawdexApp.makeModel()
    private let look = DemoLaunch.look(arguments: ProcessInfo.processInfo.arguments)
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .cxTheme(model.settings.value.appearance)
                .demoTextSize(look.textSize)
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
    /// A demo launch gets its scene with the look the arguments ask for; any other launch gets the real services.
    private static func makeModel() -> AppModel {
        let arguments = ProcessInfo.processInfo.arguments
        guard let scene = DemoLaunch.scene(arguments: arguments) else { return AppModel(env: LiveEnvironment.make()) }
        let model = scene.model()
        if let appearance = DemoLaunch.look(arguments: arguments).appearance { model.settings.value.appearance = appearance }
        return model
    }
}

private extension View {
    /// Pins the text size for a screenshot. Names: `large`, `xxxLarge`, `accessibility3`. Anything else follows the system.
    @ViewBuilder func demoTextSize(_ name: String?) -> some View {
        switch name {
        case "large": dynamicTypeSize(.large)
        case "xxxLarge": dynamicTypeSize(.xxxLarge)
        case "accessibility3": dynamicTypeSize(.accessibility3)
        default: self
        }
    }
}
