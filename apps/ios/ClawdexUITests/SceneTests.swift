import XCTest

/// Launches the app in demo scenes, waits for each scene's landmark and keeps a picture named
/// `<scene>-<device>-<appearance>-<size>`. The lists and what a person checks on the pictures are in docs/ios-ui-spec.md,
/// section 10. A scene that fails does not stop the others.
final class SceneTests: XCTestCase {
    /// Scene name and the accessibility identifier that must be on screen (`AccessID` in the app).
    static let scenes: [(scene: String, landmark: String)] = [
        ("home", "home.list"), ("homeEmpty", "home.list"), ("homeOffline", "home.list"), ("homeNeedsUpdate", "home.list"),
        ("homeNoResults", "home.list"),
        ("archived", "archived.list"), ("firstRun", "firstRun"), ("imported", "import"),
        ("threadRunning", "thread.list"), ("threadDone", "thread.list"), ("threadFailed", "thread.list"), ("threadOffline", "thread.list"),
        ("threadLong", "thread.list"), ("threadElsewhere", "thread.list"), ("threadLoading", "thread.list"), ("threadQueued", "thread.list"), ("threadMade", "thread.list"), ("threadWriting", "composer.field"), ("attach", "attach.sheet"),
        ("approvalCommand", "request.approval"), ("approvalEdit", "request.approval"), ("planReview", "request.approval"),
        ("question", "request.question"),
        ("changes", "changes.list"), ("changesEmpty", "changes.list"), ("commit", "commit.sheet"), ("branches", "branches.sheet"),
        ("options", "options.sheet"), ("newSession", "newSession.sheet"), ("newSessionNeedsSignIn", "newSession.sheet"),
        ("newSessionOffline", "newSession.sheet"),
        ("signIn", "signIn.sheet"), ("plan", "plan.sheet"), ("stepDetail", "stepDetail.sheet"), ("preview", "preview.sheet"),
        ("computers", "computers.list"), ("computer", "computer.detail"), ("computerOffline", "computer.detail"), ("computerNeedsUpdate", "computer.detail"),
        ("bridgeUpdate", "bridgeUpdate.sheet"), ("pairingOffer", "pairing.card"), ("pairingFailed", "pairing.card"),
        ("pairingManual", "pairing.card"), ("settings", "settings.list"), ("prompts", "prompts.list"), ("tipJar", "tipJar.list"),
    ]
    static let light = ["home", "threadDone", "threadRunning", "approvalCommand", "question", "changes", "options", "newSession", "computer",
                        "settings", "firstRun", "pairingOffer"]
    static let largeText = ["home", "threadDone", "threadRunning", "threadLong", "approvalCommand", "question", "changes", "newSession", "settings"]
    static let smoke = ["home", "threadRunning", "approvalCommand", "changes", "firstRun"]
    static let pad = ["home", "threadDone", "changes", "approvalEdit", "newSession", "settings", "computers"]

    @MainActor func testScenesDark() {
        for entry in SceneTests.scenes { shoot(entry.scene) }
    }

    @MainActor func testScenesLight() {
        for scene in SceneTests.light { shoot(scene, appearance: "light") }
    }

    @MainActor func testScenesLargeText() {
        for scene in SceneTests.largeText { shoot(scene, size: .ax3) }
    }

    /// The short list for the second Xcode, the foldable and the iPad.
    @MainActor func testScenesSmoke() {
        for scene in SceneTests.smoke { shoot(scene) }
    }

    /// For the iPad: three panes in landscape, two in portrait.
    @MainActor func testScenesPad() {
        XCUIDevice.shared.orientation = .landscapeLeft
        for scene in SceneTests.pad { shoot(scene) }
        XCUIDevice.shared.orientation = .portrait
        for scene in SceneTests.pad { shoot(scene) }
    }

    /// Every arrangement reaches the three tabs and New session by the same identifiers: the dock on a phone, the
    /// sidebar's foot bar and header in panes. Run on the iPhone and on the iPad.
    @MainActor func testEveryArrangementReachesTheTabsAndNewSession() {
        let app = XCUIApplication.started(in: "home")
        XCTAssertTrue(app.element("home.list").waitForExistence(timeout: 10))
        app.element("dock.computers").tap()
        XCTAssertTrue(app.element("computer.detail").waitForExistence(timeout: 5), "Computers did not open on the one computer")
        app.element("dock.settings").tap()
        XCTAssertTrue(app.element("settings.list").waitForExistence(timeout: 5), "Settings did not open")
        app.element("dock.new").tap()
        XCTAssertTrue(app.element("newSession.sheet").waitForExistence(timeout: 5), "New session did not open")
        app.terminate()
    }

    /// The text size of a picture: its name in the file, and the system's name for it. As a launch argument it reaches
    /// sheets too, which an environment value of the root view does not.
    private enum TextSize: String {
        case large, ax3
        var category: String { self == .large ? "UICTContentSizeCategoryL" : "UICTContentSizeCategoryAccessibilityXL" }
    }

    @MainActor private func shoot(_ scene: String, appearance: String = "dark", size: TextSize = .large) {
        continueAfterFailure = true
        guard let landmark = SceneTests.scenes.first(where: { $0.scene == scene })?.landmark else {
            XCTFail("no landmark listed for \(scene)")
            return
        }
        let app = XCUIApplication.started(in: scene, "-ClawdexAppearance", appearance, "-UIPreferredContentSizeCategoryName", size.category)
        XCTAssertTrue(app.element(landmark).waitForExistence(timeout: 10), "\(scene): \(landmark) is not on screen")
        // A thread opens at its newest row, whatever covers its end and at every text size.
        XCTAssertFalse(app.element("thread.latest").exists, "\(scene): the thread did not open at its end")
        // The workflow names the device (`TEST_RUNNER_CLAWDEX_SHOT_DEVICE=duo xcodebuild test ...`); without a name the
        // window's width decides, by the same limits as `ShellLayout.resolve`.
        let width = app.windows.firstMatch.frame.width
        let device = ProcessInfo.processInfo.environment["CLAWDEX_SHOT_DEVICE"] ?? (width >= 1100 ? "ipad" : width >= 700 ? "ipadp" : "iphone")
        keepPicture("\(scene)-\(device)-\(appearance)-\(size)")
        app.terminate()
    }
}
