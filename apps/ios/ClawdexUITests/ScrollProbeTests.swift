import XCTest

/// A probe for decision I5 of the design: does the SwiftUI list stay at the newest row while text streams, and does it
/// stay put once the person has scrolled away? It runs against the demo scene `threadStreaming` (20 words a second).
/// Run it on a Mac before the timeline is built. If it fails, the list container is replaced (design, I5, "would change").
final class ScrollProbeTests: XCTestCase {
    @MainActor func testListFollowsStreamingTextOnlyWhilePinned() {
        continueAfterFailure = true
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", "threadStreaming"]
        app.launch()
        let list = app.scrollViews["thread.list"]
        XCTAssertTrue(list.waitForExistence(timeout: 10))
        let latest = app.buttons["thread.latest"]

        // 1. Pinned: the "Scroll to latest" button appears only when the end of the text is out of view.
        for second in 1...5 {
            sleep(1)
            XCTAssertFalse(latest.exists, "the list fell behind the streaming text after \(second) s")
        }
        keep(app, "probe-stream-pinned")

        // 2. Scrolled away: the button appears and what is on screen does not move while text keeps arriving.
        let anchor = app.staticTexts["Read 4 files and searched twice"]
        list.swipeDown()
        XCTAssertTrue(latest.waitForExistence(timeout: 3), "scrolling away did not unpin the list")
        for _ in 0..<4 where !anchor.isHittable { list.swipeDown() }
        sleep(1) // let the scroll come to rest
        if anchor.isHittable {
            let before = anchor.frame.minY
            sleep(3)
            XCTAssertEqual(anchor.frame.minY, before, accuracy: 1, "content moved while the person was reading higher up")
        } else {
            XCTFail("the anchor row is not on screen after scrolling up")
        }
        keep(app, "probe-stream-scrolled-away")

        // 3. Back to the end: the list follows again.
        latest.tap()
        sleep(2)
        XCTAssertFalse(latest.exists, "the list did not return to the newest row")
        keep(app, "probe-stream-back")
    }

    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
