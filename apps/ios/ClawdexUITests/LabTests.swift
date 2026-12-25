import XCTest

/// Round K. Runs every container through every test and prints one line per number, all beginning with `LAB`.
/// Settings, as environment variables of the test runner (`TEST_RUNNER_` before the name for xcodebuild):
/// `LAB_VARIANTS` "A B Bn C D", `LAB_PARTS` "still grow drags swipes place", `LAB_RUNS` 1, `LAB_OUT` a file that gets the lines too.
final class LabTests: XCTestCase {
    private static let env = ProcessInfo.processInfo.environment
    private static func list(_ name: String, _ standard: String) -> [String] { (env[name] ?? standard).split(separator: " ").map(String.init) }
    private static let log = NSTemporaryDirectory() + "lab.log"
    private var run = 1, printed = 0

    @MainActor func testLab() {
        continueAfterFailure = true
        for n in 1...(Int(Self.env["LAB_RUNS"] ?? "1") ?? 1) {
            run = n
            for variant in Self.list("LAB_VARIANTS", "A B Bn C D") { for part in Self.list("LAB_PARTS", "still grow drags swipes place") { one(variant, part) } }
        }
    }

    @MainActor private func one(_ variant: String, _ part: String) {
        XCUIDevice.shared.orientation = .portrait
        try? FileManager.default.removeItem(atPath: Self.log); printed = 0
        let app = XCUIApplication()
        app.launchArguments = ["-ClawdexDemo", "YES", "-ClawdexScene", "threadDone", "-LabList", variant, "-LabGrow", part == "still" ? "NO" : "YES"]
        app.launchEnvironment["LAB_LOG"] = Self.log
        app.launch()
        defer { XCUIDevice.shared.orientation = .portrait; show(); app.terminate() }
        guard wait("ready", 20) else { return XCTFail("\(variant) \(part): the app is not ready") }
        sleep(1); send("open")
        guard wait("list_open", 25) else { return XCTFail("\(variant) \(part): the list did not open") }
        switch part {
        case "still": // 1 and 9
            keepPicture("lab-\(variant)-end")
            app.drag(300); sleep(1) // a finger first: a pinned list is put back to its end
            send("travel"); _ = wait("travelled", 80)
            app.point(0.5, 0.45).press(forDuration: 0.05, thenDragTo: app.point(0.5, 0.75), withVelocity: 600, thenHoldForDuration: 0.3); sleep(1)
            keepPicture("lab-\(variant)-away"); send("look"); sleep(1)
        case "grow": // 1, 2 and 8; then the keyboard goes away by dragging, and the status bar takes the list to the top
            send("start"); _ = wait("started", 5)
            app.textFields["composer.field"].firstMatch.exists ? app.textFields["composer.field"].firstMatch.tap() : app.descendants(matching: .any)["composer.field"].firstMatch.tap()
            _ = wait("keyboard=up", 6); sleep(3); send("keyboard"); _ = wait("part=2 keyboard", 5)
            keepPicture("lab-\(variant)-keyboard")
            app.point(0.5, 0.25).press(forDuration: 0.05, thenDragTo: app.point(0.5, 0.95), withVelocity: 1200, thenHoldForDuration: 0.1)
            _ = wait("keyboard=gone", 4); sleep(1)
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.03)).tap(); sleep(4); send("look"); sleep(1)
        case "drags": // 3, and 8 away from the end
            send("start"); _ = wait("started", 5)
            for _ in 0..<10 { app.drag(300) }
            sleep(1); send("drags"); _ = wait("part=3", 10)
            send("words"); _ = wait("part=8 away", 20)
        case "swipes": // 4 and 5
            send("start"); _ = wait("started", 5)
            for _ in 0..<6 { app.point(0.5, 0.3).press(forDuration: 0.01, thenDragTo: app.point(0.5, 0.75), withVelocity: .fast, thenHoldForDuration: 0) }
            sleep(3); send("swipes"); _ = wait("part=4", 10)
            for n in 1...3 {
                if n > 1 { app.drag(400); app.drag(400); sleep(1) }
                send("latest"); _ = wait("armed", 5, times: n); app.buttons["thread.latest"].firstMatch.tap(); _ = wait("part=5", 16, times: n)
            }
        case "place": // 6 and 7
            for _ in 0..<7 { app.drag(330) }
            sleep(1); send("insert"); _ = wait("part=6", 10); sleep(1)
            app.drag(150); sleep(1); send("turn"); _ = wait("before", 5)
            XCUIDevice.shared.orientation = .landscapeLeft; sleep(3); send("turned"); _ = wait("part=7 there", 5); keepPicture("lab-\(variant)-landscape")
            XCUIDevice.shared.orientation = .portrait; sleep(3); send("back"); _ = wait("part=7 back", 5); send("look"); sleep(1)
        default: XCTFail("no such part: \(part)")
        }
    }

    private func send(_ command: String) {
        CFNotificationCenterPostNotification(CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName("clawdex.lab.\(command)" as CFString), nil, nil, true)
    }
    private var lines: [String] { ((try? String(contentsOfFile: Self.log, encoding: .utf8)) ?? "").split(separator: "\n").map(String.init) }
    private func wait(_ text: String, _ seconds: Double, times: Int = 1) -> Bool {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end { if lines.filter({ $0.contains(text) }).count >= times { return true }; usleep(100_000) }
        show("waited \(Int(seconds)) s for: \(text)")
        return false
    }
    /// Hands the app's lines to the test log.
    private func show(_ extra: String? = nil) {
        let v = ProcessInfo.processInfo.operatingSystemVersion, all = lines
        for line in all.dropFirst(printed) + (extra.map { ["LAB " + $0] } ?? []) {
            let text = "LAB ios=\(v.majorVersion).\(v.minorVersion) run=\(run) " + line.dropFirst(4)
            print(text)
            if let path = Self.env["LAB_OUT"] {
                if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(Data((text + "\n").utf8)); try? h.close() } else { try? (text + "\n").write(toFile: path, atomically: false, encoding: .utf8) }
            }
        }
        printed = all.count
    }
}

private extension XCUIApplication {
    func point(_ x: Double, _ y: Double) -> XCUICoordinate { coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)) }
    /// A slow drag down (the list shows older rows), held at the end so that nothing coasts.
    func drag(_ points: Double) {
        let from = point(0.5, 0.25)
        from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: points)), withVelocity: 400, thenHoldForDuration: 0.3)
    }
}
