import XCTest

/// Launches the app in demo scenes, waits for each scene's landmark and keeps a screenshot named
/// `<scene>-<device>-<appearance>-<size>`. The lists and what a person checks on the pictures are in ios-work-order.md,
/// section 7. A scene that fails does not stop the others.
final class SceneTests: XCTestCase {
    /// Scene name and the accessibility identifier that must be on screen (`AccessID` in the app).
    static let scenes: [(scene: String, landmark: String)] = [
        ("home", "home.list"), ("homeEmpty", "home.list"), ("homeOffline", "home.list"), ("homeNoResults", "home.list"),
        ("archived", "archived.list"), ("firstRun", "firstRun"), ("imported", "import"),
        ("threadRunning", "thread.list"), ("threadDone", "thread.list"), ("threadFailed", "thread.list"), ("threadOffline", "thread.list"),
        ("threadLong", "thread.list"), ("threadElsewhere", "thread.list"), ("threadLoading", "thread.list"), ("threadQueued", "thread.list"),
        ("approvalCommand", "request.approval"), ("approvalEdit", "request.approval"), ("planReview", "request.approval"),
        ("question", "request.question"),
        ("changes", "changes.list"), ("changesEmpty", "changes.list"), ("commit", "commit.sheet"), ("branches", "branches.sheet"),
        ("options", "options.sheet"), ("newSession", "newSession.sheet"), ("newSessionNeedsSignIn", "newSession.sheet"),
        ("signIn", "signIn.sheet"), ("plan", "plan.sheet"), ("stepDetail", "stepDetail.sheet"), ("preview", "preview.sheet"),
        ("computers", "computers.list"), ("computer", "computer.detail"), ("computerNeedsUpdate", "computer.detail"),
        ("bridgeUpdate", "bridgeUpdate.sheet"), ("pairingOffer", "pairing.card"), ("pairingFailed", "pairing.card"),
        ("pairingManual", "pairing.card"), ("settings", "settings.list"), ("prompts", "prompts.list"), ("tipJar", "tipJar.list"),
    ]
    static let light = ["home", "threadDone", "threadRunning", "approvalCommand", "question", "changes", "options", "newSession", "computer",
                        "settings", "firstRun", "pairingOffer"]
    static let largeText = ["home", "threadDone", "approvalCommand", "question", "changes", "newSession", "settings"]
    static let smoke = ["home", "threadRunning", "approvalCommand", "changes", "firstRun"]
    static let pad = ["home", "threadDone", "changes", "approvalEdit", "newSession", "settings", "computers"]

    @MainActor func testScenesDark() {
        for entry in SceneTests.scenes { shoot(entry.scene, appearance: "dark", size: "large") }
    }

    @MainActor func testScenesLight() {
        for scene in SceneTests.light { shoot(scene, appearance: "light", size: "large") }
    }

    @MainActor func testScenesLargeText() {
        for scene in SceneTests.largeText { shoot(scene, appearance: "dark", size: "accessibility3") }
    }

    /// The short list for the second Xcode, the foldable and the iPad.
    @MainActor func testScenesSmoke() {
        for scene in SceneTests.smoke { shoot(scene, appearance: "dark", size: "large") }
    }

    /// For the iPad: three panes in landscape, two in portrait.
    @MainActor func testScenesPad() {
        XCUIDevice.shared.orientation = .landscapeLeft
        for scene in SceneTests.pad { shoot(scene, appearance: "dark", size: "large") }
        XCUIDevice.shared.orientation = .portrait
        for scene in SceneTests.pad { shoot(scene, appearance: "dark", size: "large") }
    }

    @MainActor private func shoot(_ scene: String, appearance: String, size: String) {
        continueAfterFailure = true
        guard let landmark = SceneTests.scenes.first(where: { $0.scene == scene })?.landmark else {
            XCTFail("no landmark listed for \(scene)")
            return
        }
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", scene, "-ClawdexAppearance", appearance, "-ClawdexTextSize", size]
        app.launch()
        let found = app.descendants(matching: .any).matching(identifier: landmark).firstMatch.waitForExistence(timeout: 10)
        XCTAssertTrue(found, "\(scene): \(landmark) is not on screen")
        // The workflow names the device (`TEST_RUNNER_CLAWDEX_SHOT_DEVICE=duo xcodebuild test ...`); without a name the
        // window's width decides, by the same limits as `ShellLayout.resolve`.
        let width = app.windows.firstMatch.frame.width
        let device = ProcessInfo.processInfo.environment["CLAWDEX_SHOT_DEVICE"] ?? (width >= 1100 ? "ipad" : width >= 700 ? "ipadp" : "iphone")
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "\(scene)-\(device)-\(appearance)-\(size == "accessibility3" ? "ax3" : size)"
        shot.lifetime = .keepAlways
        add(shot)
        app.terminate()
    }
}
