#if DEBUG
/// D, the arithmetic: heights, positions and the one correction of a column of rows. No UIKit.
///
/// The rule: pinned, the end stays at the end; otherwise the first row in view stays where it is.
nonisolated struct LabColumn {
    /// What the reader sees of the list: from `top` to `bottom`, in the column's coordinates.
    struct View: Equatable { var top = 0.0, bottom = 0.0 }
    /// The first row in view, and how far below its top the view begins. `of`: the row's height at the time, kept only when
    /// the width changed, so that the same part of the row is found again.
    private struct Anchor { var id: String, cut: Double, of: Double? }

    private(set) var ids: [String] = []
    private(set) var width = 0.0
    /// The end is in view.
    var isPinned = true
    /// A finger is on the list or it coasts: the end is not pulled into view against it.
    var isTouched = false
    let spacing = 12.0, guess = 60.0
    private var heights: [String: Double] = [:]
    private var measured: Set<String> = []
    private var places: [String: Int] = [:]
    /// The top of every row, and after the last one the end plus one spacing.
    private var tops: [Double] = [0]
    private var anchor: Anchor?

    var total: Double { max(tops[ids.count] - spacing, 0) }
    func top(_ i: Int) -> Double { tops[i] }
    func height(_ i: Int) -> Double { heights[ids[i]] ?? guess }
    func isMeasured(_ i: Int) -> Bool { measured.contains(ids[i]) }

    /// The rows between two heights.
    func rows(from top: Double, to bottom: Double) -> Range<Int> {
        var low = 0, high = ids.count
        while low < high { let mid = (low + high) / 2; if tops[mid + 1] - spacing <= top { low = mid + 1 } else { high = mid } }
        var end = low
        while end < ids.count, tops[end] < bottom { end += 1 }
        return low..<end
    }

    mutating func setRows(_ new: [String]) {
        ids = new
        places = Dictionary(uniqueKeysWithValues: new.enumerated().map { ($1, $0) })
        place(from: 0)
    }

    /// At another width every height is a guess again: the old one.
    mutating func setWidth(_ new: Double) {
        guard new != width else { return }
        width = new
        measured = []
        if let a = anchor, a.of == nil { anchor?.of = heights[a.id] }
    }

    mutating func measure(_ i: Int, _ height: Double) {
        measured.insert(ids[i])
        guard heights[ids[i]] != height else { return }
        heights[ids[i]] = height
        place(from: i)
    }

    /// The person moved the list: remembers the place. A row whose height is a guess is no hold, so the first measured one counts.
    mutating func look(_ view: View) {
        isPinned = total - view.bottom <= 24
        let seen = rows(from: view.top, to: view.bottom)
        guard let i = seen.first(where: isMeasured) ?? seen.first else { return }
        anchor = Anchor(id: ids[i], cut: view.top - tops[i], of: nil)
    }

    /// Where the view has to begin now. Called after every change; the difference to before is the correction.
    func target(_ view: View) -> Double {
        let end = max(total - (view.bottom - view.top), 0)
        if isPinned, !isTouched { return end }
        guard let anchor, let i = places[anchor.id] else { return view.top }
        let cut = anchor.of.map { $0 > 0 ? anchor.cut / $0 * height(i) : 0 } ?? anchor.cut
        return isTouched ? tops[i] + cut : min(max(tops[i] + cut, 0), end)
    }

    private mutating func place(from first: Int) {
        if tops.count != ids.count + 1 { tops = Array(repeating: 0, count: ids.count + 1) }
        for i in first..<ids.count { tops[i + 1] = tops[i] + height(i) + spacing }
    }
}
#endif
