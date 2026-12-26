@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
#if canImport(WebKit) && canImport(UIKit)
import WebKit

/// Pages and diagrams are drawn by the system's web view: only a device or a simulator can say whether they appear.
@MainActor struct PageTests {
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
}
#endif
