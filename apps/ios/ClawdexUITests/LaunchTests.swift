import XCTest

/// Launches the app in demo scenes, checks the one element each scene must show, and keeps a screenshot.
/// The scene list and the screenshot names are in ios-work-order.md.
final class LaunchTests: XCTestCase {
    @MainActor private func launch(_ scene: String) -> XCUIApplication {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", scene]
        app.launch()
        return app
    }

    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    @MainActor func testHome() {
        let app = launch("home")
        XCTAssertTrue(app.staticTexts["Add rate limiting to the upload API"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["dock.new"].exists)
        keep(app, "home")
    }

    @MainActor func testThread() {
        let app = launch("threadDone")
        XCTAssertTrue(app.textFields["composer.field"].waitForExistence(timeout: 10) || app.textViews["composer.field"].exists)
        keep(app, "threadDone")
    }

    @MainActor func testApproval() {
        let app = launch("approvalCommand")
        XCTAssertTrue(app.buttons["request.choice.approved"].waitForExistence(timeout: 10))
        keep(app, "approvalCommand")
    }

    @MainActor func testFirstRun() {
        let app = launch("firstRun")
        XCTAssertTrue(app.buttons["Scan QR code"].waitForExistence(timeout: 10))
        keep(app, "firstRun")
    }
}
