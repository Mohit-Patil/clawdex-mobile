import ClawdexDomain
import ClawdexText

/// The arithmetic of the thread's list: heights, places, and the one rule of reading. No view knows this rule, the
/// collection view of the app carries it out.
///
/// The rule: pinned, the end of the column stays at the end of the view; otherwise the first row in view stays where it is.
/// Every change (rows, a height, the width, the text size, what covers the list) is followed by `target`, which says where
/// the view has to begin now. Only `look` takes a place of the view as the person's own.
public struct TimelineColumn: Sendable {
    /// One row as the column sees it.
    public struct Row: Equatable, Sendable {
        public var id: String
        /// Its height until it was measured, the space above it included.
        public var guess: Double
        /// False for "Show earlier messages": it stays the first row when older rows come in under it, so holding on to it
        /// would lose the text.
        public var canHold: Bool
        public init(id: String, guess: Double, canHold: Bool = true) {
            self.id = id
            self.guess = guess
            self.canHold = canHold
        }
    }

    /// What the reader sees of the list, in the column's coordinates. What covers the list is not seen.
    public struct View: Equatable, Sendable {
        public var top: Double, bottom: Double
        public init(top: Double, bottom: Double) {
            self.top = top
            self.bottom = bottom
        }
    }

    /// The row that is kept, and how far below its top the view begins (negative: the row begins below the top of the view).
    private struct Hold: Sendable {
        var id: String, cut: Double
        /// The row's height when the place was taken, once the width or the text size changed since: the same part of the text
        /// is found again at the same share of the height. It stays until the person moves the list, so a turn of the device
        /// there and back ends at the very same point.
        var of: Double?
    }

    /// The end counts as in view when it is at most this far below the end of the view.
    public static let pinDistance = 24.0

    public private(set) var rows: [Row] = []
    public private(set) var width = 0.0
    public private(set) var textSize = ""
    /// The end is in view and stays there.
    public private(set) var isPinned = true
    /// A finger is on the list, or it coasts: the end is not pulled into view against it.
    public private(set) var isTouched = false
    private var heights: [String: Double] = [:]
    private var measured: Set<String> = []
    private var places: [String: Int] = [:]
    /// The top of every row, and last the end of the column.
    private var tops: [Double] = [0]
    private var hold: Hold?

    public init() {}

    public var total: Double { tops[rows.count] }
    public func top(_ index: Int) -> Double { tops[index] }
    public func height(_ index: Int) -> Double { heights[rows[index].id] ?? rows[index].guess }
    public func isMeasured(_ index: Int) -> Bool { measured.contains(rows[index].id) }
    /// The id of the row that keeps its place while the list is not pinned.
    public var keptRow: String? { hold?.id }

    /// The rows between two heights.
    public func rows(from top: Double, to bottom: Double) -> Range<Int> {
        var low = 0, high = rows.count
        while low < high {
            let middle = (low + high) / 2
            if tops[middle + 1] <= top { low = middle + 1 } else { high = middle }
        }
        var end = low
        while end < rows.count, tops[end] < bottom { end += 1 }
        return low..<end
    }

    // MARK: Changes

    /// Other rows; `changed` are those that say something else now. When the kept row is one of them (its text grew), what is above
    /// its cut stays, and there is no share to go by any more. A kept row that is gone hands over to the next one below it that is still there, else to the nearest above.
    public mutating func setRows(_ new: [Row], changed: Set<String> = []) {
        if let held = hold, changed.contains(held.id) { hold = Hold(id: held.id, cut: cut(held)) }
        var seen: Set<String> = []
        let unique = new.filter { seen.insert($0.id).inserted }
        if let old = hold, !seen.contains(old.id), let from = places[old.id] {
            let begin = tops[from] + cut(old)
            let next = rows.indices[from...].first { seen.contains(rows[$0].id) && rows[$0].canHold }
                ?? rows.indices[..<from].last { seen.contains(rows[$0].id) && rows[$0].canHold }
            hold = next.map { Hold(id: rows[$0].id, cut: begin - tops[$0]) }
        }
        rows = unique
        places = Dictionary(uniqueKeysWithValues: unique.enumerated().map { ($1.id, $0) })
        heights = heights.filter { seen.contains($0.key) }
        measured.formIntersection(seen)
        place(from: 0)
    }

    /// At another width or text size every height is a guess again: the old one. Returns whether anything changed.
    @discardableResult public mutating func setMeasure(width newWidth: Double, textSize newSize: String) -> Bool {
        guard newWidth != width || newSize != textSize else { return false }
        width = newWidth
        textSize = newSize
        keepTopRow()
        measured = []
        if var held = hold, held.of == nil, let index = places[held.id] {
            held.of = height(index)
            hold = held
        }
        return true
    }

    /// The kept row is the first that was measured when the person stopped. A row that came in above it was measured since: the same
    /// place is now said by that one, or its text would move when its height changes with the width.
    private mutating func keepTopRow() {
        guard let held = hold, held.of == nil, held.cut < 0, let kept = places[held.id] else { return }
        let begin = tops[kept] + held.cut
        guard let index = rows(from: begin, to: tops[kept]).first(where: { rows[$0].canHold && isMeasured($0) }) else { return }
        hold = Hold(id: rows[index].id, cut: begin - tops[index])
    }

    public mutating func measure(_ index: Int, _ height: Double) {
        let id = rows[index].id
        measured.insert(id)
        guard heights[id] != height else { return }
        heights[id] = height
        place(from: index)
    }

    // MARK: The person

    /// The view stands at `view` and the layout did not put it there. Remembers the place and whether the end is in view. A row
    /// whose height is a guess is no hold, so the first measured one counts. A view that did not move keeps its hold.
    public mutating func look(_ view: View, isTouched touched: Bool = false) {
        let isUnmoved = !isPinned && hold != nil && abs(target(view) - view.top) < 0.5
        isTouched = touched
        isPinned = total - view.bottom <= Self.pinDistance
        guard !isUnmoved else { return }
        let seen = rows(from: view.top, to: view.bottom).filter { rows[$0].canHold }
        guard let index = seen.first(where: isMeasured) ?? seen.first else { return }
        hold = Hold(id: rows[index].id, cut: view.top - tops[index])
    }

    /// "Scroll to latest", or a message was sent.
    public mutating func goToEnd() {
        isPinned = true
        isTouched = false
    }

    /// A tap on the status bar.
    public mutating func goToTop() {
        guard let index = rows.firstIndex(where: \.canHold) else { return }
        isPinned = false
        isTouched = false
        hold = Hold(id: rows[index].id, cut: -tops[index])
    }

    /// Where the view has to begin now. The difference to where it begins is the correction.
    public func target(_ view: View) -> Double {
        let end = max(total - (view.bottom - view.top), 0)
        if isPinned, !isTouched { return end }
        guard let hold, let index = places[hold.id] else { return view.top }
        let begin = tops[index] + cut(hold)
        // A finger may pull the list past its ends.
        return isTouched ? begin : min(max(begin, 0), end)
    }

    private func cut(_ hold: Hold) -> Double {
        guard let of = hold.of, of > 0, hold.cut > 0, let index = places[hold.id] else { return hold.cut }
        return hold.cut / of * height(index)
    }

    private mutating func place(from first: Int) {
        if tops.count != rows.count + 1 { tops = Array(repeating: 0, count: rows.count + 1) }
        for index in first..<rows.count { tops[index + 1] = tops[index] + height(index) }
    }
}

extension TimelineRow {
    /// The space a row brings above itself (UI spec 5.8). The list adds none.
    public var spaceAbove: Double {
        switch content {
        case .user: 16
        case .fold: 10
        case .step, .subagent, .hiddenSteps: 0
        case .prose(let prose): prose.block > 0 ? 10 : 12
        case .files, .error, .made: 12
        case .footer: 6
        case .notice, .request, .working, .unknown, .earlier: 8
        }
    }

    /// The row for the list's column. The guess goes by the kind of row at the Large text size, 45 letters a line.
    public var columnRow: TimelineColumn.Row {
        func lines(_ text: String) -> Double { min(text.split(separator: "\n", omittingEmptySubsequences: false).reduce(0) { $0 + Double($1.count / 45 + 1) }, 400) }
        let inside: Double = switch content {
        case .user(let user): 38 + 22 * min(lines(user.text), 13)
        case .prose(let prose):
            if case .code(_, let text, _) = prose.content { 54 + 20 * Double(min(text.split(separator: "\n", omittingEmptySubsequences: false).count, 31)) } else { 22 * lines(prose.content.plainText) }
        case .fold: 36
        case .step(let step): 31 + (step.diffPreview.isEmpty ? 0 : 6 + 20 * Double(step.diffPreview.count))
        case .hiddenSteps: 31
        case .subagent: 39
        case .files(let files): 102 + 40 * Double(min(files.files.count, 5))
        case .made(let made):
            if made.things.contains(where: \.isGuess) { 0 } else { made.things.reduce(0) { $0 + ($1.made.kind == .file ? 60 : 0) } + (made.things.contains { $0.made.kind != .file } ? 260 : 0) }
        case .footer: 28
        case .error: 160
        case .notice, .request, .working: 19
        case .unknown: 40
        case .earlier: 44
        }
        let canHold = if case .earlier = content { false } else { true }
        return .init(id: id, guess: spaceAbove + inside, canHold: canHold)
    }
}
