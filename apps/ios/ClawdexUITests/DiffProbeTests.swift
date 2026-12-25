import XCTest

/// Probe for the Changes view (design decision I5, "Changes"): one open file with 5,000 changed lines, the most the view
/// ever draws, in a `List`. It must appear within 5 s and survive 25 fast swipes. Pictures: `probe-diff-top`, `probe-diff-end`.
/// If it fails or the pictures show blank rows: design 2.2, "Changes".
final class DiffProbeTests: XCTestCase {
    @MainActor func testLargeDiffScrolls() {
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", "changesLarge"]
        let started = Date()
        app.launch()
        let list = app.descendants(matching: .any).matching(identifier: "changes.list").firstMatch
        XCTAssertTrue(list.waitForExistence(timeout: 10), "the Changes list is not on screen")
        XCTAssertLessThan(Date().timeIntervalSince(started), 5, "the large diff took too long to appear")
        keep(app, "probe-diff-top")
        for _ in 0..<25 { list.swipeUp(velocity: .fast) }
        XCTAssertEqual(app.state, .runningForeground)
        keep(app, "probe-diff-end")
    }

    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
