import ClawdexKit
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// The thread's rows in a column that never jumps. Design 2.2, "Timeline container". Why not SwiftUI alone: on iOS 26 its lazy
/// stack loses the reader's place when rows above are made for the first time. The rules are `TimelineColumn`'s; this file
/// carries them out. Without UIKit it is a plain stack.
struct TimelineCollection: View {
    let rows: [TimelineRow]
    let feed: SessionFeed
    /// What covers the list: bars, the bottom stack, the keyboard.
    let insets: EdgeInsets
    let look: TimelineLook
    let list: TimelineListState

    var body: some View {
        #if canImport(UIKit)
        TimelineCollectionView(rows: rows, feed: feed, insets: insets, look: look, list: list)
        #else
        ScrollView {
            VStack(alignment: .leading, spacing: 0) { ForEach(rows) { TimelineCell(row: $0, feed: feed, look: look) } }
                .padding(.horizontal, look.sidePadding)
        }
        .accessibilityIdentifier(AccessID.threadList)
        #endif
    }
}

/// What a cell needs from the views around the list. Nothing of it reaches a cell by itself; when it changes, every cell on
/// screen is configured again.
struct TimelineLook: Equatable {
    let model: AppModel
    let cx: Cx
    let layout: ShellLayout
    let textSize: DynamicTypeSize

    var sidePadding: Double { layout == .phone ? Space.page : Space.x20 }

    static func == (a: Self, b: Self) -> Bool { a.model === b.model && a.cx == b.cx && a.layout == b.layout && a.textSize == b.textSize }
}

/// What the list and the views over it tell each other.
@Observable final class TimelineListState {
    var isPinned = true
    @ObservationIgnored var goToEnd: () -> Void = {}
}

/// One row with its surroundings.
struct TimelineCell: View {
    let row: TimelineRow
    let feed: SessionFeed
    let look: TimelineLook

    var body: some View {
        TimelineRowView(row: row, feed: feed)
            .frame(maxWidth: .infinity, alignment: .leading)
            .environment(look.model)
            .environment(\.cx, look.cx)
            .environment(\.shellLayout, look.layout)
            .environment(\.dynamicTypeSize, look.textSize)
            .tint(look.cx.accent)
    }
}

#if canImport(UIKit)
private struct TimelineCollectionView: UIViewRepresentable {
    let rows: [TimelineRow]
    let feed: SessionFeed
    let insets: EdgeInsets
    let look: TimelineLook
    let list: TimelineListState

    func makeUIView(context: Context) -> TimelineColumnView { TimelineColumnView(feed: feed, look: look, list: list) }

    func updateUIView(_ view: TimelineColumnView, context: Context) {
        view.show(rows, look: look)
        guard view.insets != insets else { return }
        // The keyboard and a card bring their own animation.
        if context.transaction.animation != nil { context.animate { view.setInsets(insets) } } else { view.setInsets(insets) }
    }
}

final class TimelineColumnView: UICollectionView, UICollectionViewDelegate {
    private let feed: SessionFeed, list: TimelineListState
    fileprivate let layout = TimelineColumnLayout()
    private var source: UICollectionViewDiffableDataSource<Int, String>!
    private var rows: [TimelineRow] = [], byID: [String: TimelineRow] = [:]
    private(set) var look: TimelineLook
    private(set) var insets = EdgeInsets()
    /// A change of ours is being laid out. The system moves the offset on its own then (other insets, other rows), sometimes on
    /// top of the correction, and none of that is a place a person chose.
    private(set) var isChanging = false
    /// The size or the insets changed a moment ago: until then an offset that no finger moved is still the system's.
    private var settlesAt = 0.0
    #if DEBUG
    private var probe: TimelineProbe?
    #endif

    init(feed: SessionFeed, look: TimelineLook, list: TimelineListState) {
        self.feed = feed
        self.look = look
        self.list = list
        super.init(frame: .zero, collectionViewLayout: layout)
        backgroundColor = .clear
        contentInsetAdjustmentBehavior = .never
        keyboardDismissMode = .interactive
        alwaysBounceVertical = true
        allowsSelection = false
        accessibilityIdentifier = AccessID.threadList
        delegate = self
        let cell = UICollectionView.CellRegistration<TimelineCollectionCell, String> { [weak self] cell, _, id in
            guard let self, let row = byID[id] else { return }
            cell.contentConfiguration = UIHostingConfiguration { TimelineCell(row: row, feed: self.feed, look: self.look) }
                .margins(.all, 0)
                .minSize(width: 0, height: 0)
        }
        source = UICollectionViewDiffableDataSource(collectionView: self) { $0.dequeueConfiguredReusableCell(using: cell, for: $1, item: $2) }
        list.goToEnd = { [weak self] in self?.goToEnd() }
        #if DEBUG
        if let path = ProcessInfo.processInfo.environment["CLAWDEX_SCROLL_PROBE"] { probe = TimelineProbe(self, path) }
        #endif
    }

    required init?(coder: NSCoder) { nil }

    /// What is seen between the bars, in the column's coordinates.
    var view: TimelineColumn.View { .init(top: contentOffset.y + contentInset.top, bottom: contentOffset.y + bounds.height - contentInset.bottom) }

    // MARK: Changes

    func show(_ new: [TimelineRow], look newLook: TimelineLook) {
        let isNewLook = newLook != look
        guard new != rows || isNewLook else { return }
        let old = byID
        rows = new
        look = newLook
        byID = Dictionary(new.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        change {
            layout.column.setRows(new.map(\.columnRow), changed: Set(new.lazy.filter { row in old[row.id].map { $0 != row } ?? false }.map(\.id)))
            let ids = layout.column.rows.map(\.id)
            var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
            snapshot.appendSections([0])
            snapshot.appendItems(ids)
            snapshot.reconfigureItems(ids.filter { id in old[id].map { isNewLook || $0 != byID[id] } ?? false })
            source.apply(snapshot, animatingDifferences: false)
        }
    }

    func setInsets(_ new: EdgeInsets) {
        insets = new
        settle()
        change(animated: true) {
            contentInset = UIEdgeInsets(top: new.top, left: 0, bottom: new.bottom, right: 0)
            verticalScrollIndicatorInsets = contentInset
        }
    }

    private func goToEnd() {
        stopScrollingAndZooming()
        change { layout.column.goToEnd() }
    }

    private var isSettling: Bool { CACurrentMediaTime() < settlesAt }
    private func settle() { settlesAt = CACurrentMediaTime() + 0.5 }

    /// The one way to change the column. The person's place is read before, and set after the system is done with everything it does on its own.
    private func change(animated: Bool = false, _ body: () -> Void) {
        readPlace()
        func work() {
            isChanging = true
            body()
            layout.invalidateLayout()
            setNeedsLayout()
            // Rows that come into view at the corrected place are measured there, and may move it once more.
            for _ in 0..<4 where bounds.width > 0 {
                layoutIfNeeded()
                if !correct() { break }
            }
            isChanging = false
        }
        if animated { work() } else { UIView.performWithoutAnimation { work() } }
        tell()
    }

    // MARK: The place

    private var isMovedByPerson: Bool { isTracking || isDragging || isDecelerating }

    /// Takes the offset as the person's place, unless the system may have moved it.
    private func readPlace() {
        guard !isChanging, bounds.width > 0, layout.column.width > 0, isMovedByPerson || !isSettling else { return }
        layout.column.look(view, isTouched: isMovedByPerson)
    }

    /// Puts the view where the column wants it. Returns whether it had to move.
    @discardableResult private func correct() -> Bool {
        let y = layout.column.target(view) - contentInset.top
        guard abs(y - contentOffset.y) > 0.2 else { return false }
        contentOffset.y = y
        return true
    }

    override func layoutSubviews() {
        let isNewWidth = layout.column.setMeasure(width: layout.width(in: bounds.width, look: look, insets: insets), textSize: "\(look.textSize)")
        let isOurs = isChanging || isNewWidth, changes = layout.changes
        if isNewWidth {
            settle()
            layout.invalidateLayout()
        }
        readPlace()
        let wasChanging = isChanging
        isChanging = isOurs
        // A cell that grows with its text would slide to its new height; the keyboard and a turn keep their animation.
        if isOurs { super.layoutSubviews() } else { UIView.performWithoutAnimation { super.layoutSubviews() } }
        if isOurs || isSettling || layout.changes != changes { correct() }
        isChanging = wasChanging
        if !isChanging { tell() }
    }

    /// After the pass: a view must not change another one while it is updated.
    private func tell() {
        guard list.isPinned != layout.column.isPinned else { return }
        Task { [weak self] in
            guard let self, list.isPinned != layout.column.isPinned else { return }
            list.isPinned = layout.column.isPinned
        }
    }

    /// A tap on the status bar. At once and not animated: rows that are measured on the way would end the system's animation halfway.
    func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
        stopScrollingAndZooming()
        change { layout.column.goToTop() }
        return false
    }
}

private final class TimelineCollectionCell: UICollectionViewCell {
    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        let size = CGSize(width: attributes.size.width, height: 0)
        attributes.size.height = contentView.systemLayoutSizeFitting(size, withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel).height
        (superview as? TimelineColumnView)?.layout.confirm(attributes)
        return attributes
    }
}

/// One column. Says how far the offset has to move with every new height, so the collection view moves both together.
private final class TimelineColumnLayout: UICollectionViewLayout {
    /// The widest a line of text gets (UI spec 2.3).
    static let maxWidth = 720.0
    var column = TimelineColumn()
    /// Counts the heights that turned out other than they were.
    private(set) var changes = 0
    private var left = 0.0

    /// The system says nothing of a row that is as high as the layout had it: without this it would count as a guess for ever.
    func confirm(_ measured: UICollectionViewLayoutAttributes) {
        let index = measured.indexPath.item
        guard index < column.rows.count, abs(measured.size.width - column.width) < 0.1, abs(measured.size.height - column.height(index)) <= 0.1 else { return }
        column.measure(index, column.height(index))
    }

    private var list: TimelineColumnView? { collectionView as? TimelineColumnView }

    func width(in whole: Double, look: TimelineLook, insets: EdgeInsets) -> Double {
        let sides = Double(insets.leading) + Double(insets.trailing) + 2 * look.sidePadding
        let room = max(whole - sides, 0), width = min(room, Self.maxWidth)
        left = Double(insets.leading) + look.sidePadding + (room - width) / 2
        return width
    }

    override var collectionViewContentSize: CGSize { CGSize(width: collectionView?.bounds.width ?? 0, height: column.total) }

    override func layoutAttributesForItem(at path: IndexPath) -> UICollectionViewLayoutAttributes? {
        guard path.item < column.rows.count else { return nil }
        let attributes = UICollectionViewLayoutAttributes(forCellWith: path)
        attributes.frame = CGRect(x: left, y: column.top(path.item), width: column.width, height: column.height(path.item))
        return attributes
    }
    override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
        column.rows(from: rect.minY, to: rect.maxY).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func shouldInvalidateLayout(forBoundsChange new: CGRect) -> Bool { new.width != collectionView?.bounds.width }

    override func shouldInvalidateLayout(forPreferredLayoutAttributes new: UICollectionViewLayoutAttributes, withOriginalAttributes old: UICollectionViewLayoutAttributes) -> Bool {
        let index = new.indexPath.item
        guard index < column.rows.count else { return false }
        if abs(new.size.height - column.height(index)) > 0.1 { return true }
        column.measure(index, column.height(index))
        return false
    }
    override func invalidationContext(forPreferredLayoutAttributes new: UICollectionViewLayoutAttributes, withOriginalAttributes old: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutInvalidationContext {
        let context = super.invalidationContext(forPreferredLayoutAttributes: new, withOriginalAttributes: old)
        guard let list, new.indexPath.item < column.rows.count else { return context }
        let place = column.target(list.view), total = column.total
        column.measure(new.indexPath.item, new.size.height)
        changes += 1
        context.contentSizeAdjustment.height += column.total - total
        // In a change of ours the list sets the offset itself, once, at the end: an adjustment that the system applies later would count twice.
        if !list.isChanging { context.contentOffsetAdjustment.y += column.target(list.view) - place }
        return context
    }
    override func targetContentOffset(forProposedContentOffset proposed: CGPoint) -> CGPoint {
        guard let list else { return proposed }
        return CGPoint(x: proposed.x, y: column.target(list.view) - list.contentInset.top)
    }
}

#if DEBUG
/// For `ScrollProbeTests`: looks at the list in every frame, because a wrong place that is put right in the next frame is a jump
/// all the same. Ten times a second it writes one line to a file: pinned, the first row in view, how far below the top of
/// the view that row begins, its height, the furthest the text moved up in one frame since the start, how much is below the view, and the row that is kept.
private final class TimelineProbe: NSObject {
    private weak var list: TimelineColumnView?
    private let path: String
    private var link: CADisplayLink?
    private var last: [String: Double] = [:], up = 0.0, frames = 0

    init(_ list: TimelineColumnView, _ path: String) {
        self.list = list
        self.path = path
        super.init()
        link = CADisplayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
    }

    @objc private func tick() {
        guard let list, list.window != nil else {
            link?.invalidate()
            return
        }
        let column = list.layout.column, view = list.view
        var now: [String: Double] = [:]
        var first: (id: String, y: Double, height: Double)?
        for path in list.indexPathsForVisibleItems.sorted() where path.item < column.rows.count {
            guard let cell = list.cellForItem(at: path) else { continue }
            let id = column.rows[path.item].id, y = Double(cell.frame.minY) - view.top, height = Double(cell.frame.height)
            now[id] = y
            if first == nil, y + height > 0 { first = (id, y, height) }
        }
        // At the end text moves up because it grows, and past the top the list springs back.
        if !column.isPinned, view.top > 0 {
            let moves = now.compactMap { id, y in last[id].map { y - $0 } }.sorted()
            if !moves.isEmpty { up = min(up, moves[moves.count / 2]) }
            last = now
        } else {
            last = [:]
        }
        frames += 1
        guard frames % 6 == 0, let first else { return }
        try? "\(column.isPinned) \(first.id) \(first.y) \(first.height) \(up) \(column.total - view.bottom) \(column.keptRow ?? "none")".write(toFile: path, atomically: true, encoding: .utf8)
    }
}
#endif
#endif
