import ClawdexKit
import SwiftUI

/// Chooses between first run, the import screen and the shell, and presents the lowest sheet.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        // A ZStack, not a Group: the background and the sheet need a view that exists whatever is inside.
        ZStack {
            switch model.launch {
            case .loading: cx.bgScreen
            case .firstRun: FirstRunScreen()
            case .imported(let report): ImportScreen(report: report)
            case .ready: RootShell()
            }
        }
        .background(cx.bgScreen)
        .sheetLevel(0)
    }
}

extension View {
    /// Presents the sheet of one level of `Router.sheets`. The sheet's content presents the next level, so every
    /// presenter holds at most one sheet and no sheet is swapped for another. This is the only `.sheet` of the app.
    func sheetLevel(_ level: Int) -> some View { modifier(SheetLevel(level: level)) }
}

private struct SheetLevel: ViewModifier {
    let level: Int
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        let router = model.router
        // The setter only ever closes: when SwiftUI passes nil (a swipe down, Done), the stack is cut at this level.
        content.sheet(item: Binding(get: { router.sheet(at: level) }, set: { if $0 == nil { router.closeSheets(from: level) } })) { route in
            // The id keeps one kind of sheet from inheriting the view state of the kind that was up before it.
            SheetHost(route: route).id(route.id).environment(model).sheetLevel(level + 1)
        }
    }
}
