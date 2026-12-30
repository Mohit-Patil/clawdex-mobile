import XCTest

extension XCUIApplication {
    /// Starts the app in a demo scene: no network, nothing saved.
    static func started(in scene: String, _ arguments: String...) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", scene] + arguments
        app.launch()
        return app
    }

    /// The element with an accessibility identifier (`AccessID` in the app), whatever kind of element it is.
    func element(_ identifier: String) -> XCUIElement {
        descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    /// The first element whose spoken label contains `text`, whatever kind of element it is.
    func element(reading text: String) -> XCUIElement {
        descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }
}

extension XCTestCase {
    /// Attaches a picture of the whole screen. It is drawn again because the system hands over the picture of a turned
    /// iPad lying on its side.
    @MainActor func keepPicture(_ name: String) {
        let shot = XCUIScreen.main.screenshot().image
        let format = UIGraphicsImageRendererFormat()
        format.scale = shot.scale
        let upright = UIGraphicsImageRenderer(size: shot.size, format: format).image { _ in shot.draw(at: .zero) }
        let attachment = XCTAttachment(image: upright)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
