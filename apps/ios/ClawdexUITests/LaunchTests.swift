import XCTest

/// Starts the app in four scenes and checks the one element without which the screen is useless.
final class LaunchTests: XCTestCase {
    @MainActor private func check(_ scene: String, shows element: (XCUIApplication) -> XCUIElement) {
        let app = XCUIApplication.started(in: scene)
        XCTAssertTrue(element(app).waitForExistence(timeout: 10), "\(scene): the element is not on screen")
    }

    @MainActor func testHome() {
        check("home") { $0.element(reading: "Add rate limiting to the upload API") }
    }

    @MainActor func testThread() {
        check("threadDone") { $0.element("composer.field") }
    }

    @MainActor func testApproval() {
        check("approvalCommand") { $0.buttons["request.choice.approved"] }
    }

    @MainActor func testFirstRun() {
        check("firstRun") { $0.buttons["Scan QR code"] }
    }
}
