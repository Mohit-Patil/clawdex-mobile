import ClawdexKit
import SwiftUI

// The rows of a thread that stand for a run as a whole: what it changed, how it ended, what was asked and what the
// bridge said. `TimelineRowView` draws each through the view of that name. UI spec 5.8.
// Seam bodies. The cards piece draws them.

/// The files a run changed, as a card under its answer.
struct FilesCard: View {
    let files: FilesRow
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        Text("\(Wording.count(files.files.count, "file")) changed").font(CxFont.choiceStrong).foregroundStyle(cx.textPrimary)
    }
}

/// The line under a finished run: Copy, when it ended and how long it took.
struct RunFooter: View {
    let footer: FooterRow
    @Environment(\.cx) private var cx

    var body: some View { EmptyView() }
}

/// A failed run: what happened, what it means, and its actions.
struct ErrorCard: View {
    let error: ErrorRow
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        Text(error.title).font(CxFont.rowStrong).foregroundStyle(cx.failed)
    }
}

/// A closed request in one line. `allowed`: true approved, false rejected, nil neither.
struct ClosedRequestLine: View {
    let text: String
    let allowed: Bool?
    @Environment(\.cx) private var cx

    var body: some View {
        Text(text).cxDetail().foregroundStyle(cx.textMuted)
    }
}

/// A line from the bridge or the agent. `retryAt` drives a countdown.
struct NoticeLine: View {
    let text: String
    let level: Notice.Level
    let retryAt: Date?
    @Environment(\.cx) private var cx

    var body: some View {
        Text(text).cxDetail().foregroundStyle(cx.textMuted)
    }
}
