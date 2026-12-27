@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
#if canImport(WebKit) && canImport(UIKit)
import WebKit

/// Pages and diagrams are drawn by the system's web view: only a device or a simulator can say whether they appear.
@MainActor struct PageTests {
    /// The share of the picture that is not of the colour of its first corner.
    private func ink(_ source: PageSource) async throws -> Double {
        let picture = try #require(await PageShots.picture(PageShots.Key(source: source, isDark: false), file: { _ in nil })?.cgImage)
        let side = 100
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        let canvas = try #require(CGContext(data: &pixels, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4, space: CGColorSpaceCreateDeviceRGB(),
                                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        canvas.draw(picture, in: CGRect(x: 0, y: 0, width: side, height: side))
        let other = (0..<side * side).count { pixel in (0..<4).contains { abs(Int(pixels[pixel * 4 + $0]) - Int(pixels[$0])) > 12 } }
        return Double(other) / Double(side * side)
    }

    @Test func aPictureOfADrawingIsNotEmpty() async throws {
        #expect(try await ink(.diagram("flowchart LR\n  A[Phone] --> B{Bridge} --> C[Agent]")) > 0.05)
        let half = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 50\"><rect x=\"50\" width=\"50\" height=\"50\" fill=\"red\"/></svg>"
        #expect(try await ink(.svg(half)) > 0.35)
        // The lower half of the first screen is black. A strip above the page would move it.
        #expect(try await ink(.html("<body style=\"margin:0\"><div style=\"height:50vh\"></div><div style=\"height:50vh;background:#000\"></div>")) > 0.45)
    }

    private func drawn(_ source: PageSource, file: @escaping (String) async -> Data? = { _ in nil }) async -> Double? {
        let key = PageShots.Key(source: source, isDark: false)
        await PageShots.shared.load(key, file: file)
        if case .image(_, let aspect)? = PageShots.shared.entries[key] { return aspect }
        return nil
    }

    @Test func aDiagramIsDrawnWithItsOwnHeight() async throws {
        let wide = try #require(await drawn(.diagram("flowchart LR\n  A[Phone] --> B{Bridge} --> C[Agent]")))
        let tall = try #require(await drawn(.diagram("flowchart TD\n  A[Phone] --> B{Bridge} --> C[Agent] --> D[File]")))
        #expect(wide > tall)
    }

    @Test func aDiagramWithAMistakeIsNotDrawn() async { #expect(await drawn(.diagram("flowchart LR\n  A[[[ -->")) == nil) }

    @Test func aPageOfTheComputerIsDrawnAndAMissingOneIsNot() async {
        let page = PageSource.file("c1", path: "/x/a.html", version: "1")
        #expect(await drawn(page) { $0 == "/x/a.html" ? Data("<h1>Hello</h1>".utf8) : nil } != nil)
        #expect(await drawn(.file("c1", path: "/x/b.html", version: "1")) == nil)
    }

    /// The page's own script runs, a file next to it is read, and the rest of the network is closed.
    @Test func aPageReachesItsNeighboursAndNobodyElse() async throws {
        let html = """
        <!doctype html><body><script src="near.js"></script><script>
        window.far = 'open';
        addEventListener('securitypolicyviolation', e => { window.far = 'closed' });
        fetch('https://example.com/').catch(() => {});
        </script></body>
        """
        let page = LivePage(source: .file("c1", path: "/x/a.html", version: "1"), isDark: false) { path in
            switch path {
            case "/x/a.html": Data(html.utf8)
            case "/x/near.js": Data("window.near = 'read'".utf8)
            default: nil
            }
        }
        #expect(await page.load())
        try await Task.sleep(for: .milliseconds(500))
        #expect(try await page.view.evaluateJavaScript("window.near") as? String == "read")
        #expect(try await page.view.evaluateJavaScript("window.far") as? String == "closed")
    }

    /// A video call would get past the page's policy, and a fresh frame would bring the call back.
    @Test func aPageCannotCall() async throws {
        let page = LivePage(source: .html("<!doctype html><body><p>1</p></body>"), isDark: false) { _ in nil }
        #expect(await page.load())
        #expect(try await page.view.evaluateJavaScript("typeof RTCPeerConnection") as? String == "undefined")
        let frame = "(() => { const f = document.createElement('iframe'); document.body.append(f); return typeof f.contentWindow?.RTCPeerConnection })()"
        #expect(try await page.view.evaluateJavaScript(frame) as? String == "undefined")
    }

    /// A script presses a link: the person is asked, nothing opens by itself.
    @Test func aLinkIsHandedOver() async throws {
        let page = LivePage(source: .html("<!doctype html><body><a id=a href='https://example.com/x'>x</a></body>"), isDark: false) { _ in nil }
        var asked: [URL] = []
        page.onLink = { asked.append($0) }
        #expect(await page.load())
        _ = try? await page.view.evaluateJavaScript("document.getElementById('a').click(); 1")
        try await Task.sleep(for: .milliseconds(500))
        #expect(asked.allSatisfy { $0.absoluteString == "https://example.com/x" })
        #expect(page.view.url?.host() != "example.com")
    }

    @Test func aPageThatNeverEndsDoesNotHoldUpTheNextOne() async {
        let endless = PageShots.Key(source: .html("<!doctype html><script>while (true) {}</script>"), isDark: false)
        #expect(await PageShots.picture(endless, limit: .seconds(3), file: { _ in nil }) == nil)
        #expect(await drawn(.svg("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"9\" height=\"9\"/></svg>")) != nil)
    }
}
#endif
