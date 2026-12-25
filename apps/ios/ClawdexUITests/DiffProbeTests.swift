import XCTest

/// Probe for the Changes view (design decision I5, "Changes"): one open file with 5,000 changed lines, the most the view
/// ever draws, in a `List`. It may take at most 3 s longer to appear than a small diff, which leaves out what the simulator
/// and the test tool need for a launch; on a machine that needs more than 6 s for the small one, half as long again. And it
/// must survive 25 fast swipes. Pictures: `probe-diff-top`, `probe-diff-end`.
/// If it fails or the pictures show blank rows: design 2.2, "Changes".
final class DiffProbeTests: XCTestCase {
    @MainActor func testLargeDiffScrolls() {
        _ = open("changes") // the first launch after an install is slower than the next ones
        let small = open("changes").seconds
        let (app, list, large) = open("changesLarge")
        XCTAssertLessThan(large - small, max(3, small / 2), "the large diff took \(large) s to appear, a small one \(small) s")
        keepPicture("probe-diff-top")
        for _ in 0..<25 { list.swipeUp(velocity: .fast) }
        XCTAssertEqual(app.state, .runningForeground)
        keepPicture("probe-diff-end")
    }

    /// Starts the app in a scene and waits for the Changes list.
    @MainActor private func open(_ scene: String) -> (app: XCUIApplication, list: XCUIElement, seconds: Double) {
        let started = Date()
        let app = XCUIApplication.started(in: scene)
        let list = app.element("changes.list")
        XCTAssertTrue(list.waitForExistence(timeout: 30), "\(scene): the Changes list is not on screen")
        return (app, list, Date().timeIntervalSince(started))
    }
}
