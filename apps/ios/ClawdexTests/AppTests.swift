@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
#if canImport(UIKit)
import UIKit
#endif

/// Hosted tests: they run inside the app on a simulator. On Linux they are type-checked only.
@MainActor struct AppTests {
    @Test(arguments: DemoScene.allCases) func everySceneBuildsItsRootView(scene: DemoScene) {
        let model = scene.model()
        _ = RootView().environment(model).cxTheme(.dark)
    }

    @Test func paletteBecomesColours() {
        let cx = Cx(palette: .resolve(dark: true))
        #expect(cx.textPrimary == Color(RGBA(0xF3F4F8)))
    }

    #if canImport(UIKit)
    @Test(arguments: AgentBadge.bundledMarks.sorted()) func everyBundledMarkHasATemplatePicture(mark: String) throws {
        let picture = try #require(UIImage(named: "Agents/\(mark)"))
        #expect(picture.renderingMode == .alwaysTemplate)
    }
    #endif
}
