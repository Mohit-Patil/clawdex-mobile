#if canImport(UIKit)
@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
import UIKit

/// The thread's list with real cells of real heights. What a finger does is in `ScrollProbeTests`.
@MainActor struct TimelineListTests {
    /// The list in a window, 300 rows, standing at its end.
    @MainActor private final class Bench {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        let list: TimelineColumnView
        var rows: [TimelineRow]

        init() async throws {
            let model = DemoScene.threadDone.model()
            let ref = try #require(model.router.selectedSession), feed = try #require(model.feed(ref))
            rows = (0..<300).map { Self.row("r\($0)", words: 3 + $0 * 37 % 90) }
            list = TimelineColumnView(feed: feed, look: TimelineLook(model: model, cx: Cx(palette: .resolve(dark: true)), layout: .phone, textSize: .large), list: TimelineListState())
            list.frame = window.bounds
            window.addSubview(list)
            window.isHidden = false
            show()
            list.setInsets(EdgeInsets(top: 116, leading: 0, bottom: 82, trailing: 0))
            try await settle()
        }

        static func row(_ id: String, words: Int) -> TimelineRow {
            TimelineRow(id: id, .prose(ProseRow(item: ItemID(id), block: 0, content: .paragraph([InlineRun((0..<words).map { "word\($0)" }.joined(separator: " "))]))))
        }
        func show() {
            list.show(rows, look: list.look)
            list.layoutIfNeeded()
        }
        /// Until the list takes an offset that a test sets for one a person chose.
        func settle() async throws {
            list.layoutIfNeeded()
            try await Task.sleep(for: .milliseconds(700))
        }
        /// The first row that begins in view, and where it stands below the top of the view.
        func first() throws -> (index: Int, y: Double) {
            let places = list.indexPathsForVisibleItems.compactMap { path in list.cellForItem(at: path).map { (index: path.item, y: Double($0.frame.minY) - list.view.top) } }
            return try #require(places.filter { $0.y >= 0 }.min { $0.y < $1.y })
        }
        func y(_ index: Int) throws -> Double { Double(try #require(list.cellForItem(at: IndexPath(item: index, section: 0))).frame.minY) - list.view.top }
        func move(_ points: Double) {
            list.contentOffset.y += points
            list.layoutIfNeeded()
        }
    }

    /// Rows above are measured for the first time in the same pass in which a new row comes in below.
    @Test func aRowThatArrivesWhileTheListMovesDoesNotMoveTheText() async throws {
        let bench = try await Bench()
        for step in 0..<90 {
            let before = try bench.first()
            bench.list.contentOffset.y -= 97
            if step % 3 == 0 {
                bench.rows.append(Bench.row("new\(step)", words: 1))
                bench.show()
            }
            bench.list.layoutIfNeeded()
            #expect(abs(try bench.y(before.index) - before.y - 97) < 1, "step \(step)")
        }
    }

    /// The device turns and turns back. The system changes the size and the insets one after the other, in either order.
    @Test(arguments: [true, false]) func aTurnThereAndBackKeepsTheRow(sizeFirst: Bool) async throws {
        let bench = try await Bench(), list = bench.list
        bench.move(-3000)
        let before = try bench.first(), index = before.index - 1, y = try bench.y(index)
        func turn(_ size: CGSize, _ insets: EdgeInsets) async throws {
            if sizeFirst { list.frame.size = size; list.layoutIfNeeded() }
            list.setInsets(insets)
            list.frame.size = size
            try await bench.settle()
        }
        try await turn(CGSize(width: 874, height: 402), EdgeInsets(top: 56, leading: 62, bottom: 70, trailing: 62))
        #expect(try bench.y(index) <= 1)
        #expect(try bench.y(index + 1) > 0, "another row is at the top")
        try await turn(CGSize(width: 402, height: 874), EdgeInsets(top: 116, leading: 0, bottom: 82, trailing: 0))
        #expect(abs(try bench.y(index) - y) < 1)
    }

    @Test func theStatusBarGoesToTheTopWhileTextGrows() async throws {
        let bench = try await Bench()
        #expect(!bench.list.scrollViewShouldScrollToTop(bench.list))
        for count in 1...5 {
            bench.rows[299] = Bench.row("r299", words: 60 * count)
            bench.show()
        }
        #expect(abs(bench.list.view.top) < 1)
    }

    /// Nothing around the list reaches a cell by itself: the list has to hand over what the views around it see.
    @Test(arguments: [true, false]) func cellsGetTheSurroundingsOfTheList(dark: Bool) throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1210, height: 834))
        window.rootViewController = UIHostingController(rootView: RootView().environment(DemoScene.threadDone.model()).cxTheme(dark ? .dark : .light))
        window.isHidden = false
        // The shell measures its window first and draws in the pass after it.
        for _ in 0..<10 { RunLoop.main.run(until: .now + 0.05); window.layoutIfNeeded() }
        func find(_ view: UIView) -> TimelineColumnView? { view as? TimelineColumnView ?? view.subviews.lazy.compactMap(find).first }
        let list = try #require(find(window))
        #expect(list.look.cx == Cx(palette: .resolve(dark: dark)))
        #expect(list.look.layout == ShellLayout.resolve(width: 1210, height: 834))
        #expect(!list.visibleCells.isEmpty)
        window.isHidden = true
    }
}
#endif
