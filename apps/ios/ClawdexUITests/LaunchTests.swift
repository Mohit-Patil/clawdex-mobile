import XCTest

final class LaunchTests: XCTestCase {
    @MainActor func testDemoShowsThreads() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES"]
        app.launch()
        XCTAssertTrue(app.navigationBars["Clawdex"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Fix the reconnect loop"].exists)

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "home"
        shot.lifetime = .keepAlways
        add(shot)
    }
}
