import XCTest

/// Probe for decision I5 of the design: the thread stays at the newest row while text streams and when the keyboard rises,
/// and stays put once the person has scrolled away. The demo scene `threadStreaming` never stops writing, 20 words a second.
/// "Scroll to latest" shows exactly when the end of the text is out of view. If this fails: design I5, "would change".
final class ScrollProbeTests: XCTestCase {
    @MainActor func testListFollowsStreamingTextOnlyWhilePinned() {
        continueAfterFailure = true
        let app = XCUIApplication.started(in: "threadStreaming")
        let list = app.element("thread.list"), latest = app.element("thread.latest"), field = app.element("composer.field")
        XCTAssertTrue(list.waitForExistence(timeout: 10))

        // 1. At the newest row: the list follows.
        for second in 1...3 {
            sleep(1)
            XCTAssertFalse(latest.exists, "the list fell behind the streaming text after \(second) s")
        }
        keepPicture("probe-stream-pinned")

        // 2. The keyboard takes a third of the screen: the list still follows.
        field.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "no keyboard on screen")
        sleep(2)
        XCTAssertFalse(latest.exists, "the keyboard covers the newest row")
        keepPicture("probe-stream-keyboard")

        // 3. Scrolled away: the button appears, and what is on screen does not move while text keeps arriving.
        let anchor = app.element(reading: "Read 4 files and searched twice")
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
        keepPicture("probe-stream-scrolled-away")

        // 4. Back to the end: the list follows again.
        latest.tap()
        sleep(2)
        XCTAssertFalse(latest.exists, "the list did not return to the newest row")
        keepPicture("probe-stream-back")
    }
}
