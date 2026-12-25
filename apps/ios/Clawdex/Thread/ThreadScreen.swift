import ClawdexKit
import SwiftUI

/// One session: header, timeline, and at the bottom the request card, the banner and the composer.
/// UI spec: 6.2 Thread, 6.3 Requests in the thread, 5.8 Timeline rows, 5.10 Composer.
struct ThreadScreen: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        TimelineList(feed: feed)
            .safeAreaBar(edge: .bottom) {
                VStack(spacing: Space.x8) {
                    if let request = feed.openRequests.first {
                        if request.isQuestion {
                            QuestionCard(request: request, position: 1, total: feed.openRequests.count, feed: feed)
                        } else {
                            ApprovalCard(request: request, position: 1, total: feed.openRequests.count, feed: feed)
                        }
                    }
                    if feed.openRequests.first?.isQuestion != true { ComposerBar(feed: feed) }
                }
                .padding(.horizontal, Space.floating)
            }
            .background(cx.bgScreen)
            .navigationTitle(feed.summary.displayTitle)
            .navigationSubtitle(feed.summary.projectName)
            .toolbarTitleDisplayMode(.inline)
            .task { await feed.appear() }
    }
}

/// The scrolling list of a thread. The only view that knows how rows are laid out, kept at the newest row and windowed.
/// UI spec: 6.2 "Scrolling". Design: decision I5. If this container has to be replaced, nothing outside this struct changes.
struct TimelineList: View {
    let feed: SessionFeed
    @Environment(\.cx) private var cx
    @State private var position = ScrollPosition(edge: .bottom)
    /// True while the newest row is in view. While true the list follows growing text; a scroll away turns it off.
    @State private var isPinned = true
    /// A finger is on the list, or the list still coasts after one.
    @State private var isTouching = false

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x12) {
                ForEach(feed.rows) { row in TimelineRowView(row: row, feed: feed) }
            }
            .padding(.horizontal, Space.page)
        }
        .scrollPosition($position)
        // Opens at the newest row. While pinned, growth keeps the end in view in the same layout pass; when the person
        // has scrolled away, growth happens below and nothing on screen moves.
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(isPinned ? .bottom : .top, for: .sizeChanges)
        .onScrollPhaseChange { _, phase in
            isTouching = phase == .tracking || phase == .interacting || phase == .decelerating
        }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in follow(old, new) }
        .scrollDismissesKeyboard(.interactively)
        .accessibilityIdentifier(AccessID.threadList) // before the overlay, or the button would get it too
        .overlay(alignment: .bottom) {
            if !isPinned {
                Button { position.scrollTo(edge: .bottom) } label: {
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

    private func follow(_ old: ScrollGeometry, _ new: ScrollGeometry) {
        // The anchors cover growing content, but not the keyboard or a card that rises over the end of the list.
        let resized = old.contentSize != new.contentSize || old.containerSize != new.containerSize
            || old.contentInsets != new.contentInsets
        // `visibleRect` reaches behind the bars, so the inset below the last row belongs to the end.
        let distance = new.contentSize.height + new.contentInsets.bottom - new.visibleRect.maxY
        switch TimelineRules.follow(isPinned: isPinned, distance: distance, resized: resized, isTouching: isTouching) {
        case .stay: break
        case .scrollToEnd: position.scrollTo(edge: .bottom)
        case .setPinned(let pinned): isPinned = pinned
        }
    }
}

/// Draws one row. The thread piece replaces the body with one view per row kind (UI spec 5.8).
struct TimelineRowView: View {
    let row: TimelineRow
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        switch row.content {
        case .user(let user):
            Text(user.text).font(CxFont.body).foregroundStyle(cx.textPrimary).padding(.vertical, 9).padding(.horizontal, 13)
                .background(cx.bgRaised, in: .rect(cornerRadius: Radius.bubble)).frame(maxWidth: .infinity, alignment: .trailing)
        case .prose(let prose):
            Text(feed.liveText(for: prose.item)?.text ?? prose.text).font(CxFont.body).foregroundStyle(cx.textPrimary)
        case .fold(let fold):
            let seconds = fold.startedAt.map { (fold.endedAt ?? $0).timeIntervalSince($0) } ?? 0
            Text(Wording.fold(fold.state, seconds: seconds, steps: fold.steps).lead).cxDetail(.medium).foregroundStyle(cx.textSecondary)
        case .step(let step):
            Text([step.verb, step.target].compactMap { $0 }.joined(separator: " ")).cxDetail().foregroundStyle(cx.textSecondary)
        case .files(let files):
            Text("\(Wording.count(files.files.count, "file")) changed").font(CxFont.choiceStrong).foregroundStyle(cx.textPrimary)
        case .error(let error):
            Text(error.title).font(CxFont.rowStrong).foregroundStyle(cx.failed)
        case .request(let text, _), .notice(let text, _, _):
            Text(text).cxDetail().foregroundStyle(cx.textMuted)
        case .unknown(let title, _):
            Text(title).cxDetail().foregroundStyle(cx.textMuted)
        case .working(let label):
            Text(label).cxDetail().foregroundStyle(cx.textMuted)
        case .footer, .subagent, .earlier:
            EmptyView()
        }
    }
}

/// The agent's task list as a sheet, from the task chip. UI spec: 6.22 Plan sheet.
struct PlanSheet: View {
    let feed: SessionFeed
    var body: some View {
        List(feed.plan?.entries ?? []) { entry in Text(entry.text) }
            .accessibilityIdentifier(AccessID.planSheet)
    }
}

/// A step's whole command and output, or a tool's input. UI spec: 6.23 Step detail.
struct StepDetailSheet: View {
    let feed: SessionFeed
    let item: ItemID
    var body: some View { Text(feed.item(item)?.title ?? "Step").accessibilityIdentifier(AccessID.stepDetailSheet) }
}

/// Read-only text with range selection, from "Select text". UI spec: 6.24 Select text.
struct SelectTextSheet: View {
    let text: String
    var body: some View {
        ScrollView { Text(text).textSelection(.enabled).padding() }
    }
}

/// A full-screen image with pinch to zoom. `path` is the image's path on the computer. UI spec: 6.25 Image viewer.
struct ImageViewer: View {
    let store: ComputerStore
    let path: String
    var body: some View { Color.black }
}
