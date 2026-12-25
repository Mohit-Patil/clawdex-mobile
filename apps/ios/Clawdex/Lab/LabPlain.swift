#if DEBUG
import ClawdexKit
import SwiftUI

/// C: a plain `VStack` with the newest 60 rows. All heights are known, so while rows come in above, the size-change
/// anchor `.bottom` keeps the place exactly. 60 more come in when the first one is less than a screen away.
struct LabPlain: View {
    let data: LabData
    @State private var limit = 60
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var isPinned = true
    @State private var growsAbove = false
    @State private var isIdle = true
    @State private var seen: ScrollGeometry?
    @State private var areaChanged = ContinuousClock.now
    @State private var visible = LabVisible()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x12) {
                ForEach(data.rows.suffix(limit)) { row in LabRowView(row: row).modifier(LabReport(id: row.id, visible: visible)) }
            }
            .padding(.horizontal, Space.page)
        }
        .scrollPosition($position)
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(isPinned || growsAbove ? .bottom : .top, for: .sizeChanges)
        .onScrollPhaseChange { _, phase in isIdle = phase == .idle }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { _, new in follow(new) }
        .onChange(of: data.rows.count) { old, new in more(new - old) } // test 6 only: the window grows by what came in
        .scrollDismissesKeyboard(.interactively)
        .overlay(alignment: .bottom) { if !isPinned { LabLatest(action: goToEnd) } }
    }

    private func more(_ count: Int) {
        guard !growsAbove, count > 0 else { return }
        growsAbove = true
        limit = min(limit + count, data.rows.count)
        Task { growsAbove = false }
    }

    private func follow(_ new: ScrollGeometry) {
        if let seen, seen.containerSize.width != new.containerSize.width { hold() }
        if seen?.containerSize != new.containerSize || seen?.contentInsets != new.contentInsets { areaChanged = .now }
        seen = new
        if !isPinned, limit < data.rows.count, new.visibleRect.minY < new.containerSize.height { more(60) }
        let since = areaChanged.duration(to: .now)
        let distance = new.contentSize.height + new.contentInsets.bottom - new.visibleRect.maxY
        switch LabRule.follow(isPinned: isPinned, distance: distance, isIdle: isIdle,
                              sinceAreaChanged: Double(since.components.seconds) + Double(since.components.attoseconds) / 1e18) {
        case .stay: break
        case .scrollToEnd: position.scrollTo(edge: .bottom)
        case .setPinned(let pinned): isPinned = pinned
        }
    }

    private func hold() {
        guard !isPinned, let id = data.rows.first(where: { visible.ids.contains($0.id) })?.id else { return }
        Task {
            position.scrollTo(id: id, anchor: .top)
            try? await Task.sleep(for: .milliseconds(300))
            position.scrollTo(id: id, anchor: .top)
        }
    }

    private func goToEnd() {
        isPinned = true
        areaChanged = .now
        position.scrollTo(edge: .bottom)
    }
}
#endif
