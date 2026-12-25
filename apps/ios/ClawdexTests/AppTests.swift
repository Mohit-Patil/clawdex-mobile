@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
#if canImport(UIKit)
import UIKit
#endif

/// Hosted tests: they run inside the app on a simulator.
@MainActor struct AppTests {
    @Test(arguments: DemoScene.allCases) func everySceneDrawsItsRootView(scene: DemoScene) {
        let model = scene.model()
        let root = RootView().environment(model).cxTheme(.dark)
        #if canImport(UIKit)
        // In a window and laid out, so the bodies on screen run: a missing environment value or a trap fails here.
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: root)
        window.isHidden = false
        window.layoutIfNeeded()
        window.isHidden = true
        #else
        _ = root
        #endif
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
