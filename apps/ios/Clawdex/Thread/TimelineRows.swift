import ClawdexKit
import SwiftUI

/// Draws one row (UI spec 5.8). The rows piece replaces what this file draws itself with one view per row kind: a
/// person's message, the agent's text, folds, steps, sub-agents, and the rows that load or wait. The rows about a run
/// as a whole are the views of `TimelineCards.swift`. No `@State` here or below: a cell is given to another row when its own is
/// out of view, so what a person opened inside a row is in the feed (`SessionFeed.openRows`).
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
            MarkdownView(blocks: [feed.block(of: prose)], wrapsCode: feed.openRows.contains(row.id), toggleWrap: { feed.toggleOpen(row.id) })
        case .fold(let fold):
            // A run without times has no duration to show; `Wording.fold` then leaves the number out.
            let seconds = fold.startedAt.map { start in (fold.endedAt ?? start).timeIntervalSince(start) }
            Button { feed.toggleFold(row.id) } label: {
                Text(Wording.fold(fold.state, seconds: seconds, steps: fold.steps).lead).cxDetail(.medium).foregroundStyle(cx.textSecondary)
            }
            .buttonStyle(.plain)
        case .step(let step):
            Text([step.verb, step.target].compactMap { $0 }.joined(separator: " ")).cxDetail().foregroundStyle(cx.textSecondary)
        case .files(let files):
            FilesCard(files: files, feed: feed)
        case .footer(let footer):
            RunFooter(footer: footer)
        case .error(let error):
            ErrorCard(error: error, feed: feed)
        case .request(let text, let allowed):
            ClosedRequestLine(text: text, allowed: allowed)
        case .notice(let text, let level, let retryAt):
            NoticeLine(text: text, level: level, retryAt: retryAt)
        case .unknown(let title, _):
            Text(title).cxDetail().foregroundStyle(cx.textMuted)
        case .working(let label):
            Text(label).cxDetail().foregroundStyle(cx.textMuted)
        case .hiddenSteps(let turn, let count):
            Button(Wording.hiddenSteps(count)) { feed.showAllSteps(turn) }.buttonStyle(.plain).cxDetail().foregroundStyle(cx.textMuted)
        case .earlier(let isLoading, let failed):
            Button(failed ? "Could not load. Try again" : "Show earlier messages") { Task { await feed.loadEarlier() } }
                .buttonStyle(.plain).cxDetail().foregroundStyle(cx.textMuted).disabled(isLoading)
        case .subagent:
            EmptyView()
        }
    }
}
