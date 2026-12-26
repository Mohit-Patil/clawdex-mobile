import ClawdexEngine
import Testing

struct TimelineColumnTests {
    private typealias View = TimelineColumn.View

    /// `count` measured rows of 50, seen through a view 500 high that stands where the column wants it.
    private func column(_ count: Int = 100, measured: Bool = true) -> TimelineColumn {
        var column = TimelineColumn()
        column.setMeasure(width: 370, textSize: "large")
        column.setRows((0..<count).map { .init(id: "r\($0)", guess: 60) })
        if measured { for index in 0..<count { column.measure(index, 50) } }
        return column
    }
    private func seen(_ top: Double) -> View { View(top: top, bottom: top + 500) }
    /// Where the text of a row stands on the glass once the column's correction was made.
    private func place(_ id: String, _ column: TimelineColumn, _ view: View) -> Double {
        column.top(column.rows.firstIndex { $0.id == id }!) - column.target(view)
    }

    @Test func opensAtItsEnd() {
        let column = column(measured: false)
        #expect(column.target(seen(0)) == 5500)
    }

    @Test func growthKeepsTheEndWhilePinned() {
        var column = column()
        column.look(seen(4500))
        column.measure(99, 90)
        #expect(column.target(seen(4500)) == 4540)
        // The keyboard takes 300 of the view.
        #expect(column.target(View(top: 4500, bottom: 4700)) == 4840)
    }

    @Test func growthBelowMovesNothing() {
        var column = column()
        column.look(seen(1010))
        column.measure(99, 900)
        column.setRows(column.rows + [.init(id: "new", guess: 60)])
        #expect(column.target(seen(1010)) == 1010)
    }

    @Test func aHeightMeasuredAboveMovesNothing() {
        var column = column(measured: false)
        for index in 20..<40 { column.measure(index, 50) }
        column.look(seen(1210)) // row 20 is cut off by 10
        column.measure(19, 187)
        #expect(column.target(seen(1210)) == 1337)
        #expect(place("r20", column, seen(1210)) == -10)
    }

    @Test func olderRowsAboveMoveNothing() {
        var column = column()
        column.look(seen(1010))
        column.setRows((0..<100).map { .init(id: "old\($0)", guess: 60) } + column.rows)
        #expect(place("r20", column, seen(1010)) == -10)
    }

    @Test func aRowThatClosesAboveMovesNothing() {
        var column = column()
        column.look(seen(1010))
        column.setRows(column.rows.filter { !["r5", "r6"].contains($0.id) })
        column.measure(3, 20)
        #expect(place("r20", column, seen(1010)) == -10)
    }

    /// The device turns there and back, and the layout goes through a narrow width in between. The same share of the kept row
    /// is at the top each time, and at the end the very same point.
    @Test func anotherWidthAndAnotherTextSizeKeepTheRow() {
        var column = column()
        column.look(seen(1010)) // a fifth of row 20 is above the top
        var view = seen(1010)
        for (width, size, height) in [(718.0, "large", 40.0), (246, "large", 100), (370, "large", 50), (370, "ax3", 200), (370, "large", 50)] {
            column.setMeasure(width: width, textSize: size)
            view = seen(column.target(view))
            column.look(view) // a layout pass before the row was measured again
            for index in 0..<100 { column.measure(index, height) }
            #expect(abs(place("r20", column, view) + height / 5) < 0.001)
            view = seen(column.target(view))
            column.look(view)
        }
        #expect(view.top == 1010)
    }

    /// While the device turns a row is measured more than once at one width. The last height counts, and the way back ends at the same point.
    @Test func aRowMeasuredTwiceWhileTurningKeepsItsShare() {
        var column = column()
        column.look(seen(1010))
        column.setMeasure(width: 718, textSize: "large")
        for index in 0..<100 { column.measure(index, 40) }
        column.measure(20, 30)
        #expect(abs(place("r20", column, seen(1010)) + 6) < 0.001)
        column.setMeasure(width: 370, textSize: "large")
        for height in [55.0, 50] { for index in 0..<100 { column.measure(index, height) } }
        #expect(abs(place("r20", column, seen(1010)) + 10) < 0.001)
    }

    /// After a turn the text of the kept row grows: what was above the top stays there.
    @Test func aKeptRowThatGrowsAfterATurnKeepsItsText() {
        var column = column()
        column.look(seen(1010))
        column.setMeasure(width: 718, textSize: "large")
        for index in 0..<100 { column.measure(index, 40) }
        column.setRows(column.rows, changed: ["r20"])
        column.measure(20, 400)
        #expect(abs(place("r20", column, seen(1010)) + 8) < 0.001)
    }

    @Test func aRowBelowTheTopKeepsItsDistanceAtAnotherWidth() {
        var column = column(measured: false)
        column.measure(20, 40)
        column.look(seen(1130)) // rows 18 and 19 are guesses, so row 20 is kept, 70 below the top
        #expect(column.keptRow == "r20")
        column.setMeasure(width: 246, textSize: "large")
        column.measure(20, 100)
        #expect(place("r20", column, seen(1130)) == 70)
    }

    /// The last move of a swipe brings a new row to the top. It is measured after the look, so the row below it is the kept one.
    /// At another width the text at the top counts all the same.
    @Test func aRowMeasuredAfterTheLookKeepsItsShareAtAnotherWidth() {
        var column = column(measured: false)
        for index in 20..<40 { column.measure(index, 50) }
        column.look(seen(1190))
        #expect(column.keptRow == "r20")
        column.measure(19, 50)
        let view = seen(column.target(seen(1190)))
        #expect(place("r19", column, view) == -40)
        column.look(view)
        column.setMeasure(width: 718, textSize: "large")
        for index in 0..<100 { column.measure(index, 25) }
        #expect(abs(place("r19", column, view) + 20) < 0.001)
        column.setMeasure(width: 370, textSize: "large")
        for index in 0..<100 { column.measure(index, 50) }
        #expect(abs(place("r19", column, view) + 40) < 0.001)
    }

    @Test func theEndIsWithin24Points() {
        var column = column()
        column.look(seen(4476))
        #expect(column.isPinned)
        column.look(seen(4475))
        #expect(!column.isPinned)
        var short = self.column(3)
        short.look(seen(0))
        #expect(short.isPinned)
    }

    @Test func aFingerWinsOverTheEnd() {
        var column = column()
        column.look(seen(4500))
        column.look(seen(4490), isTouched: true)
        column.measure(99, 90)
        #expect(column.target(seen(4490)) == 4490)
        // Past the end, too.
        column.look(seen(4600), isTouched: true)
        #expect(column.target(seen(4600)) == 4600)
    }

    @Test func theStatusBarUnpins() {
        var column = column(measured: false)
        column.goToTop()
        #expect(!column.isPinned)
        column.measure(99, 900)
        #expect(column.target(seen(5500)) == 0)
    }

    @Test func theEndIsReachedFromAnywhere() {
        var column = column(measured: false)
        column.look(seen(0), isTouched: true)
        column.goToEnd()
        #expect(column.target(seen(0)) == 5500)
        // The rows at the end are measured there for the first time.
        column.measure(99, 400)
        #expect(column.target(seen(5500)) == 5840)
    }

    @Test func theKeptRowIsNeverShowEarlier() {
        let earlier = TimelineRow(id: "earlier", .earlier(isLoading: false, failed: false)).columnRow
        var column = TimelineColumn()
        let rows = (0..<20).map { TimelineColumn.Row(id: "r\($0)", guess: 60) }
        column.setRows([earlier] + rows)
        column.measure(0, 52)
        column.look(seen(0))
        #expect(column.keptRow == "r0")
        column.setRows([earlier] + (0..<10).map { .init(id: "old\($0)", guess: 60) } + rows)
        #expect(column.target(seen(0)) == 600)
    }

    @Test func aKeptRowThatIsGoneHandsOver() {
        var column = column()
        column.look(seen(1010))
        column.setRows(column.rows.filter { $0.id != "r20" })
        #expect(column.keptRow == "r21")
        #expect(place("r21", column, seen(1010)) == 40)
    }
}
