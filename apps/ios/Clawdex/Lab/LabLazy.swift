#if DEBUG
import ClawdexKit
import SwiftUI

/// The scroll rule as it is on the branch (`TimelineRules.follow`), copied so that this file builds on any commit.
nonisolated enum LabRule {
    enum Follow { case stay, scrollToEnd, setPinned(Bool) }
    static func follow(isPinned: Bool, distance: Double, isIdle: Bool, sinceAreaChanged: Double) -> Follow {
        if isPinned, isIdle, sinceAreaChanged < 0.3 { return distance > 1 ? .scrollToEnd : .stay }
        let atEnd = distance <= 24
        return atEnd == isPinned ? .stay : .setPinned(atEnd)
    }
}

/// Which rows are in view. No view observes it.
final class LabVisible { var ids: Set<String> = [] }

/// A: `LazyVStack`, an answer is one lazy row. B: every block is a lazy row of its own.
/// With what round J decided: `scrollTo(id:anchor: .top)` when rows come in above and when the width changes.
struct LabLazy: View {
    let data: LabData
    let isByBlock: Bool
    var awayAnchor: UnitPoint? = .top
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var isPinned = true
    @State private var isIdle = true
    @State private var seen: ScrollGeometry?
    @State private var areaChanged = ContinuousClock.now
    @State private var visible = LabVisible()

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x12) {
                if isByBlock {
                    ForEach(data.rows) { row in
                        ForEach(row.blocks) { block in LabBlockView(block: block).modifier(LabReport(id: block.id, visible: visible)) }
                    }
                } else {
                    ForEach(data.rows) { row in LabRowView(row: row).modifier(LabReport(id: row.id, visible: visible)) }
                }
            }
            .padding(.horizontal, Space.page)
        }
        .scrollPosition($position)
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(isPinned ? .bottom : awayAnchor, for: .sizeChanges)
        .onScrollPhaseChange { _, phase in isIdle = phase == .idle }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { _, new in follow(new) }
        .onChange(of: data.rows.first?.id) { hold(again: false) }
        .scrollDismissesKeyboard(.interactively)
        .overlay(alignment: .bottom) { if !isPinned { LabLatest(action: goToEnd) } }
    }

    private func follow(_ new: ScrollGeometry) {
        if let seen, seen.containerSize.width != new.containerSize.width { hold(again: true) }
        if seen?.containerSize != new.containerSize || seen?.contentInsets != new.contentInsets { areaChanged = .now }
        seen = new
        let since = areaChanged.duration(to: .now)
        let distance = new.contentSize.height + new.contentInsets.bottom - new.visibleRect.maxY
        switch LabRule.follow(isPinned: isPinned, distance: distance, isIdle: isIdle,
                              sinceAreaChanged: Double(since.components.seconds) + Double(since.components.attoseconds) / 1e18) {
        case .stay: break
        case .scrollToEnd: position.scrollTo(edge: .bottom)
        case .setPinned(let pinned): isPinned = pinned
        }
    }

    private func hold(again: Bool) {
        guard !isPinned, let id = firstVisible else { return }
        Task {
            position.scrollTo(id: id, anchor: .top)
            if again { try? await Task.sleep(for: .milliseconds(300)); position.scrollTo(id: id, anchor: .top) }
        }
    }

    private var firstVisible: String? {
        if isByBlock { return data.rows.lazy.flatMap(\.blocks).first { visible.ids.contains($0.id) }?.id }
        return data.rows.first { visible.ids.contains($0.id) }?.id
    }

    private func goToEnd() {
        isPinned = true
        areaChanged = .now
        position.scrollTo(edge: .bottom)
    }
}

struct LabReport: ViewModifier {
    let id: String
    let visible: LabVisible
    func body(content: Content) -> some View {
        content.onScrollVisibilityChange(threshold: 0.01) { if $0 { visible.ids.insert(id) } else { visible.ids.remove(id) } }
    }
}
#endif
