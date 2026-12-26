import XCTest

/// Probe for decision I5 of the design: the thread stays at the newest row while text streams and when the keyboard rises,
/// and stays put once the person has scrolled away. The demo scene `threadStreaming` never stops writing, 20 words a second.
/// "Scroll to latest" shows exactly when the end of the text is out of view. If this fails: design I5, "would change".
final class ScrollProbeTests: XCTestCase {
    /// What the list wrote about itself (`TimelineProbe` in the app).
    private struct Place {
        var row = "", y = 0.0, height = 0.0
        /// The furthest the text moved up in one frame while the list was away from its end.
        var up = 0.0
        /// How much of the thread is below the view.
        var below = 0.0
        var kept = ""
    }
    private static let file = NSTemporaryDirectory() + "scroll-probe.txt"

    @MainActor private func start() -> XCUIApplication {
        continueAfterFailure = true
        try? FileManager.default.removeItem(atPath: Self.file)
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", "threadStreaming"]
        app.launchEnvironment["CLAWDEX_SCROLL_PROBE"] = Self.file
        app.launch()
        XCTAssertTrue(app.element("thread.list").waitForExistence(timeout: 10))
        return app
    }

    private func place() throws -> Place {
        let parts = try XCTUnwrap(try? String(contentsOfFile: Self.file, encoding: .utf8), "the list wrote nothing").split(separator: " ")
        XCTAssertEqual(parts.count, 7)
        return try Place(row: String(parts[1]), y: XCTUnwrap(Double(parts[2])), height: XCTUnwrap(Double(parts[3])), up: XCTUnwrap(Double(parts[4])),
                         below: XCTUnwrap(Double(parts[5])), kept: String(parts[6]))
    }

    /// Taps the button in its middle. When that does nothing, says what was tapped and whether a tap on its upper edge works: then
    /// something of the bottom bar lies over the button and takes the touch.
    @MainActor private func tapLatest(_ app: XCUIApplication, _ round: Int) {
        let latest = app.element("thread.latest"), field = app.element("composer.field")
        guard latest.waitForExistence(timeout: 3) else { return XCTFail("round \(round): no button after scrolling away") }
        let frame = latest.frame, isHittable = latest.isHittable
        latest.tap()
        if latest.waitForNonExistence(timeout: 1) { return }
        let corner = app.coordinate(withNormalizedOffset: .zero)
        var worked = "nothing"
        for (name, y) in [("its middle, by coordinate", frame.midY), ("its upper edge", frame.minY + 4)] {
            corner.withOffset(CGVector(dx: frame.midX, dy: y)).tap()
            if latest.waitForNonExistence(timeout: 1) { worked = name; break }
        }
        XCTFail("round \(round): the tap on \(frame) did nothing (hittable: \(isHittable), message field: \(field.frame)). What worked: \(worked)")
    }

    @MainActor func testListFollowsStreamingTextOnlyWhilePinned() {
        let app = start()
        let list = app.element("thread.list"), latest = app.element("thread.latest"), field = app.element("composer.field")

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
        // The slower the machine, the more text has come in by now, and the longer the way up.
        for _ in 0..<20 where !anchor.isHittable { list.swipeDown() }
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
        tapLatest(app, 1)
        sleep(2)
        XCTAssertFalse(latest.exists, "the list did not stay at the newest row")
        keepPicture("probe-stream-back")
    }

    /// "Scroll to latest" runs on every tap, with the keyboard down and text growing.
    @MainActor func testLatestGoesToTheEndEveryTime() {
        let app = start()
        for round in 1...3 {
            app.element("thread.list").swipeDown()
            sleep(1)
            tapLatest(app, round)
        }
    }

    /// Fast swipes towards older text while new rows arrive below: in no frame does the text go the other way.
    @MainActor func testAFastSwipeNeverMovesTheTextBack() throws {
        let app = start()
        sleep(8) // a thread several screens long
        for _ in 0..<3 {
            for _ in 0..<5 {
                let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)), to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
                from.press(forDuration: 0.01, thenDragTo: to, withVelocity: .fast, thenHoldForDuration: 0)
            }
            sleep(2)
            XCTAssertGreaterThan(try place().up, -2, "the text moved up while every swipe went down")
            tapLatest(app, 0)
            sleep(3)
        }
    }

    /// The device turns there and back: the same row at the same height, to a point.
    @MainActor func testATurnThereAndBackKeepsTheRow() throws {
        defer { XCUIDevice.shared.orientation = .portrait }
        XCUIDevice.shared.orientation = .portrait
        let app = start()
        sleep(4)
        // Text streams in all the time, so every turn meets it at another moment.
        for round in 1...8 {
            let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
            from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: 130 + 37 * (round % 4))), withVelocity: 400, thenHoldForDuration: 0.3)
            sleep(1)
            let before = try place()
            XCUIDevice.shared.orientation = .landscapeLeft
            sleep(3)
            let turned = try place()
            XCTAssertEqual(turned.row, before.row, "round \(round): another row is at the top after the turn")
            // A row is lower on a wide screen: the same share of it is above the top. Only at its very end the list cannot go so far.
            let wanted = before.y / before.height * turned.height
            let isAtEnd = turned.below < 1 && turned.y > wanted
            XCTAssertTrue(abs(turned.y - wanted) <= 1 || isAtEnd, "round \(round), turned: \(turned), wanted \(wanted), before: \(before)")
            if round == 1 { keepPicture("probe-turned") }
            XCUIDevice.shared.orientation = .portrait
            sleep(3)
            let after = try place()
            XCTAssertEqual(after.row, before.row, "round \(round): another row is at the top after turning back: \(after), turned: \(turned), before: \(before)")
            XCTAssertEqual(after.y, before.y, accuracy: 1, "round \(round), turned back: \(after), turned: \(turned), before: \(before)")
        }
    }
}
