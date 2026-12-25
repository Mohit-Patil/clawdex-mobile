import ClawdexKit
import SwiftUI

/// The scrolling list of a thread. The only view that knows how rows are laid out, kept at the newest row and windowed.
/// UI spec: 6.2 "Scrolling". Design: decision I5 and 2.2. If this container has to be replaced, nothing outside this
/// struct changes.
/// Seam body: SwiftUI's lazy stack, good enough to build every row and card. On iOS 26 it loses the reader's place when rows
/// above are made for the first time. The list package replaces it with the collection view of design 2.2.
struct TimelineList: View {
    let feed: SessionFeed
    @Environment(\.cx) private var cx
    /// No `.scrollTargetLayout()` in this list: with it, iOS 27.3 leaves the list standing past its end by the height of the
    /// bottom inset, when a thread opens and after every jump to the end.
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    /// True while the newest row is in view. While true the list follows growing text; a scroll away turns it off.
    @State private var isPinned = true
    /// No finger on the list, no coasting, no animated scroll.
    @State private var isIdle = true
    /// The geometry seen last, and when its size or insets last differed from the one before. Compared here and not
    /// with the old value the system passes: the system skips steps while a screen opens.
    @State private var seen: ScrollGeometry?
    @State private var areaChanged = ContinuousClock.now

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x12) {
                ForEach(feed.rows) { row in TimelineRowView(row: row, feed: feed) }
            }
            .padding(.horizontal, Space.page)
        }
        .scrollPosition($position)
        // A message that was sent brings the list back to its end, wherever the person had scrolled to.
        .onChange(of: feed.sends) { goToEnd() }
        // Opens at the newest row. While pinned, growth keeps the end in view in the same layout pass; when the person
        // has scrolled away, growth happens below and nothing on screen moves.
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(isPinned ? .bottom : .top, for: .sizeChanges)
        .onScrollPhaseChange { _, phase in isIdle = phase == .idle }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { _, new in follow(new) }
        .scrollDismissesKeyboard(.interactively)
        .accessibilityIdentifier(AccessID.threadList) // before the overlay, or the button would get it too
        .overlay(alignment: .bottom) {
            if !isPinned {
                Button { goToEnd() } label: {
                    Image(systemName: "chevron.down").font(.system(size: 17, weight: .semibold)).frame(width: 40, height: 40)
                }
                .buttonStyle(.plain)
                .foregroundStyle(cx.textPrimary)
                .cxGlass(in: Circle(), interactive: true)
                .padding(.bottom, Space.x8)
                .accessibilityLabel("Scroll to latest")
                .accessibilityIdentifier(AccessID.threadLatest)
            }
        }
    }

    private func follow(_ new: ScrollGeometry) {
        // The anchors cover growing content, but not the keyboard, a card that rises over the end of the list, or an
        // offset the system moves while the screen opens. The content's size is left out of the comparison: streaming
        // text changes it all the time.
        if seen?.containerSize != new.containerSize || seen?.contentInsets != new.contentInsets { areaChanged = .now }
        seen = new
        let since = areaChanged.duration(to: .now)
        // `visibleRect` reaches behind the bars, so the inset below the last row belongs to the end.
        let distance = new.contentSize.height + new.contentInsets.bottom - new.visibleRect.maxY
        switch TimelineRules.follow(isPinned: isPinned, distance: distance, isIdle: isIdle,
                                    sinceAreaChanged: Double(since.components.seconds) + Double(since.components.attoseconds) / 1e18) {
        case .stay: break
        case .scrollToEnd: position.scrollTo(edge: .bottom)
        case .setPinned(let pinned): isPinned = pinned
        }
    }

    /// The one way to the end: the button, a sent message. Pinned first, so the size-change anchor is `.bottom` before
    /// the scroll: with the anchor at `.top`, text that grows in the same update puts the offset back and the request
    /// is lost. Counted as a change of the visible area, so a list left short of its end is sent there again.
    private func goToEnd() {
        isPinned = true
        areaChanged = .now
        position.scrollTo(edge: .bottom)
    }
}
