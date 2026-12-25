import ClawdexKit
import SwiftUI

/// One session: header, timeline, and at the bottom the request card, the banner and the composer.
/// UI spec: 6.2 Thread, 6.3 Requests in the thread, 5.8 Timeline rows, 5.10 Composer.
struct ThreadScreen: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// The thread's height between the top bar and the keyboard or the bottom edge; 0 until it was measured.
    @State private var room: CGFloat = 0

    var body: some View {
        TimelineList(feed: feed)
            .safeAreaBar(edge: .bottom) {
                VStack(spacing: Space.x8) {
                    if let request = feed.openRequests.first {
                        CappedScroll(limit: room > 0 ? room * RequestRules.cardShare : nil) {
                            if request.isQuestion {
                                QuestionCard(request: request, position: 1, total: feed.openRequests.count, feed: feed)
                            } else {
                                ApprovalCard(request: request, position: 1, total: feed.openRequests.count, feed: feed)
                            }
                        }
                    }
                    if feed.openRequests.first?.isQuestion != true { ComposerBar(feed: feed) }
                }
                .padding(.horizontal, Space.floating)
            }
            // Measured outside the bar, so the bar's own height does not count as an inset.
            .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.top - $0.safeAreaInsets.bottom } action: { room = $0 }
            .background(cx.bgScreen)
            .navigationTitle(feed.summary.displayTitle)
            .navigationSubtitle(feed.summary.projectName)
            .toolbarTitleDisplayMode(.inline)
            .task { await feed.appear() }
    }
}
