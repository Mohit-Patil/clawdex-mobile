import ClawdexKit
import SwiftUI

/// Chooses between first run, the import screen and the shell.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        @Bindable var router = model.router
        Group {
            switch model.launch {
            case .loading: cx.bgScreen
            case .firstRun: FirstRunScreen()
            case .imported(let report): ImportScreen(report: report)
            case .ready:
                #if DEBUG
                if Lab.variant != nil { LabRoot() } else { RootShell() }
                #else
                RootShell()
                #endif
            }
        }
        .background(cx.bgScreen)
        .sheet(item: $router.sheet) { SheetHost(route: $0).environment(model) }
    }
}
