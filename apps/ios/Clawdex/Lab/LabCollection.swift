#if DEBUG
import ClawdexKit
import SwiftUI
import UIKit

/// D: a `UICollectionView` with a layout of our own. Every block is a cell. The place is kept by `LabColumn`.
struct LabCollection: View {
    let data: LabData
    @State private var list = LabListState()

    var body: some View {
        GeometryReader { space in
            LabCollectionView(blocks: data.rows.flatMap(\.blocks), insets: space.safeAreaInsets, list: list).ignoresSafeArea()
        }
        .overlay(alignment: .bottom) { if !list.isPinned { LabLatest { list.goToEnd() } } }
    }
}

@Observable final class LabListState {
    var isPinned = true
    @ObservationIgnored var goToEnd: () -> Void = {}
}

struct LabCollectionView: UIViewRepresentable {
    let blocks: [LabBlock]
    let insets: EdgeInsets
    let list: LabListState

    func makeUIView(context: Context) -> LabColumnView { LabColumnView(list: list) }
    func updateUIView(_ view: LabColumnView, context: Context) {
        view.cx = context.environment.cx
        view.show(blocks)
        guard view.insets != insets else { return }
        if context.transaction.animation != nil { context.animate { view.setInsets(insets) } } else { view.setInsets(insets) }
    }
}

final class LabColumnView: UICollectionView, UICollectionViewDelegate {
    private let layout = LabColumnLayout(), list: LabListState
    private var source: UICollectionViewDiffableDataSource<Int, String>!
    private var blocks: [String: LabBlock] = [:]
    /// Rows, insets or width changed since the last layout pass: the offset is not what the person chose.
    private var isDirty = true
    private var isLeaving = false
    private(set) var insets = EdgeInsets()
    var cx = Cx(palette: .resolve(dark: true))

    init(list: LabListState) {
        self.list = list
        super.init(frame: .zero, collectionViewLayout: layout)
        backgroundColor = .clear
        contentInsetAdjustmentBehavior = .never
        keyboardDismissMode = .interactive
        alwaysBounceVertical = true
        delegate = self
        let cell = UICollectionView.CellRegistration<LabCell, String> { [weak self] cell, _, id in
            guard let self, let block = blocks[id] else { return }
            cell.contentConfiguration = UIHostingConfiguration { LabBlockView(block: block).environment(\.cx, self.cx) }.margins(.all, 0)
        }
        source = .init(collectionView: self) { $0.dequeueConfiguredReusableCell(using: cell, for: $1, item: $2) }
        list.goToEnd = { [weak self] in self?.goToEnd() }
    }
    required init?(coder: NSCoder) { fatalError() }

    var view: LabColumn.View { .init(top: contentOffset.y + contentInset.top, bottom: contentOffset.y + bounds.height - contentInset.bottom) }

    func show(_ new: [LabBlock]) {
        let ids = new.map(\.id)
        guard ids != layout.column.ids else { return }
        blocks = Dictionary(uniqueKeysWithValues: new.map { ($0.id, $0) })
        if !isDirty { look() }
        isDirty = true
        layout.column.setRows(ids)
        var rows = NSDiffableDataSourceSnapshot<Int, String>()
        rows.appendSections([0]); rows.appendItems(ids)
        source.apply(rows, animatingDifferences: false)
        layoutIfNeeded()
    }

    func setInsets(_ new: EdgeInsets) {
        if !isDirty { look() }
        insets = new
        isDirty = true
        layout.sides = (new.leading, new.trailing)
        contentInset = UIEdgeInsets(top: new.top, left: 0, bottom: new.bottom, right: 0)
        verticalScrollIndicatorInsets = contentInset
        layout.invalidateLayout()
        layoutIfNeeded()
    }

    private func goToEnd() {
        stopScrollingAndZooming()
        layout.column.isTouched = false; layout.column.isPinned = true
        isDirty = true
        setNeedsLayout()
    }

    private func look() {
        layout.column.isTouched = isTracking || isDecelerating
        layout.column.look(view)
        if isLeaving { layout.column.isPinned = false }
    }

    /// The one rule, after every layout pass. Most corrections already came with the layout's invalidation context.
    override func layoutSubviews() {
        if layout.takeWidth(bounds.width) { isDirty = true }
        if !isDirty { look() }
        let before = layout.changes
        // A cell that grows with its text would slide to its new height. The keyboard and a turn keep their animation.
        if isDirty { super.layoutSubviews() } else { UIView.performWithoutAnimation { super.layoutSubviews() } }
        if isDirty || layout.changes != before {
            let y = layout.column.target(view) - contentInset.top
            if abs(y - contentOffset.y) > 0.2 { contentOffset.y = y; LabProbe.shared.notes["offset_set", default: 0] += 1 }
        }
        isDirty = false
        let isPinned = layout.column.isPinned
        if list.isPinned != isPinned { Task { list.isPinned = self.layout.column.isPinned } }
    }

    func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool { isLeaving = true; return true }
    func scrollViewDidScrollToTop(_ scrollView: UIScrollView) { isLeaving = false }
    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) { isLeaving = false }
}

final class LabCell: UICollectionViewCell {
    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        let size = CGSize(width: attributes.size.width, height: 0)
        attributes.size.height = contentView.systemLayoutSizeFitting(size, withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel).height
        return attributes
    }
}

/// One column. Says how far the offset has to move with every new height, so the collection view moves both together.
final class LabColumnLayout: UICollectionViewLayout {
    var column = LabColumn()
    var sides = (left: 0.0, right: 0.0)
    private(set) var changes = 0
    private var list: LabColumnView? { collectionView as? LabColumnView }

    func takeWidth(_ width: Double) -> Bool {
        let new = max(width - sides.left - sides.right - 2 * Space.page, 0)
        guard new != column.width else { return false }
        column.setWidth(new)
        return true
    }

    override var collectionViewContentSize: CGSize { CGSize(width: collectionView?.bounds.width ?? 0, height: column.total) }

    override func layoutAttributesForItem(at path: IndexPath) -> UICollectionViewLayoutAttributes? {
        guard path.item < column.ids.count else { return nil }
        let attributes = UICollectionViewLayoutAttributes(forCellWith: path)
        attributes.frame = CGRect(x: sides.left + Space.page, y: column.top(path.item), width: column.width, height: column.height(path.item))
        return attributes
    }
    override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
        column.rows(from: rect.minY, to: rect.maxY).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func shouldInvalidateLayout(forBoundsChange new: CGRect) -> Bool { new.width != collectionView?.bounds.width }

    override func shouldInvalidateLayout(forPreferredLayoutAttributes new: UICollectionViewLayoutAttributes, withOriginalAttributes old: UICollectionViewLayoutAttributes) -> Bool {
        let i = new.indexPath.item
        guard i < column.ids.count else { return false }
        if abs(new.size.height - column.height(i)) > 0.1 { return true }
        column.measure(i, column.height(i))
        return false
    }
    override func invalidationContext(forPreferredLayoutAttributes new: UICollectionViewLayoutAttributes, withOriginalAttributes old: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutInvalidationContext {
        let context = super.invalidationContext(forPreferredLayoutAttributes: new, withOriginalAttributes: old)
        guard let list, new.indexPath.item < column.ids.count else { return context }
        let place = column.target(list.view), total = column.total
        column.measure(new.indexPath.item, new.size.height)
        context.contentOffsetAdjustment.y += column.target(list.view) - place
        context.contentSizeAdjustment.height += column.total - total
        changes += 1
        return context
    }
    override func targetContentOffset(forProposedContentOffset proposed: CGPoint) -> CGPoint {
        guard let list else { return proposed }
        return CGPoint(x: proposed.x, y: column.target(list.view) - list.contentInset.top)
    }
}
#endif
