import ClawdexKit
import SwiftUI

// The rows of a thread that stand for a run as a whole: what it changed, how it ended, what was asked and what the
// bridge said. `TimelineRowView` draws each through the view of that name. UI spec 5.8.

/// The files a run changed, as a card under its answer.
struct FilesCard: View {
    let files: FilesRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.x8) {
                Image(systemName: "plus.forwardslash.minus").font(CxFont.body).foregroundStyle(cx.textMuted).accessibilityHidden(true)
                Text("\(Wording.count(files.files.count, "file")) changed").font(CxFont.choiceStrong).foregroundStyle(cx.textPrimary)
                Spacer(minLength: Space.x8)
                CountPair(additions: files.files.reduce(0) { $0 + $1.additions }, deletions: files.files.reduce(0) { $0 + $1.deletions })
            }
            .frame(minHeight: 44)
            .padding(.horizontal, Space.x14)
            .accessibilityElement(children: .combine)
            ForEach(files.files.prefix(4)) { file in
                hairline
                Button { model.router.showChanges(feed.ref, scope: .run(files.turn), path: file.path) } label: { row(file) }.buttonStyle(.plain)
            }
            if files.files.count > 4 {
                hairline
                Button { review() } label: {
                    Text("and \(files.files.count - 4) more").font(CxFont.label).foregroundStyle(cx.textMuted)
                        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading).padding(.horizontal, Space.x14).contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
            hairline
            footer.padding(Space.x12)
        }
        .cxCard(radius: Radius.card)
    }

    private var hairline: some View { Rectangle().fill(cx.separator).frame(height: 0.5) }
    private func review() { model.router.showChanges(feed.ref, scope: .run(files.turn)) }

    private func row(_ file: FileChange) -> some View {
        let name = file.path.split(separator: "/").last.map(String.init) ?? file.path
        let folder = Text(String(file.path.dropLast(name.count))).foregroundStyle(cx.textMuted), last = Text(name).foregroundStyle(cx.textPrimary)
        let counts = Group { if file.noDiff { Tag(text: "No diff") } else { CountPair(additions: file.additions, deletions: file.deletions) } }
        return HStack(spacing: Space.x8) {
            LetterBadge(change: file.change)
            VStack(alignment: .leading, spacing: Space.x2) {
                Text("\(folder)\(last)").cxMonoSmall().lineLimit(isLargeText ? nil : 1).truncationMode(.head).accessibilityLabel(Text(verbatim: Wording.spokenPath(file.path)))
                if isLargeText { counts }
            }
            Spacer(minLength: Space.x8)
            if !isLargeText { counts.fixedSize() }
        }
        .padding(.vertical, isLargeText ? Space.x8 : 0)
        .frame(minHeight: 40)
        .padding(.horizontal, Space.x14)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var footer: some View {
        let layout = isLargeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x8))
        layout {
            Button("Review", action: review).buttonStyle(CxButtonStyle(small: true))
            if files.canCommit { Button("Commit…") { model.router.present(.commit(feed.ref)) }.buttonStyle(CxButtonStyle(kind: .secondary, small: true)) }
            if !isLargeText { Spacer(minLength: Space.x8) }
            if let branch = files.branch {
                HStack(spacing: Space.x4) {
                    Image(systemName: "arrow.triangle.branch").font(CxFont.caption).accessibilityLabel("Branch")
                    Text(branch).cxMonoSmall().lineLimit(1).truncationMode(.middle)
                }
                .foregroundStyle(cx.textMuted)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// The line under a finished run: Copy, when it ended and how long it took. `savedAt`: only the copy on this phone is shown.
struct RunFooter: View {
    let footer: FooterRow
    var savedAt: Date?
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x8) {
            // 44 to the finger, drawn at the edge of the text; the row stays 28 high.
            CopyButton(text: footer.copyText, label: "Copy the answer").padding(.leading, -14).padding(.vertical, -8)
            Spacer(minLength: 0)
            Text(words).font(CxFont.caption).foregroundStyle(cx.textMuted)
        }
        .frame(minHeight: 28)
    }

    private var words: String {
        func clock(_ date: Date) -> String { Wording.clock(date, now: model.env.now(), calendar: model.env.calendar, twelveHour: model.env.twelveHourClock) }
        if let savedAt { return "Saved on this phone at \(clock(savedAt))" }
        guard let end = footer.endedAt else { return "" }
        return [clock(end), footer.seconds.map(Wording.duration)].compactMap { $0 }.joined(separator: " · ")
    }
}

/// A failed run: what happened, what it means, and its actions.
struct ErrorCard: View {
    let error: ErrorRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Image(systemName: "exclamationmark.triangle.fill").font(CxFont.headline).foregroundStyle(cx.failed).accessibilityHidden(true)
                Text(error.title).font(CxFont.rowStrong).foregroundStyle(cx.textPrimary)
            }
            if !error.explanation.isEmpty { Text(error.explanation).cxDetail().foregroundStyle(cx.textSecondary) }
            if let detail = error.detail, !detail.isEmpty { MonoBox(text: detail, maxLines: 4) }
            let layout = isLargeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x8))
            layout {
                ForEach(Array(error.actions.enumerated()), id: \.offset) { index, action in
                    if action == .copyDetails {
                        Button { perform(action) } label: {
                            Label(action.label, systemImage: "doc.on.doc").font(CxFont.label).foregroundStyle(cx.accent).lineLimit(1).frame(minHeight: 44).contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    } else {
                        Button(action.label) { perform(action) }.buttonStyle(CxButtonStyle(kind: index == 0 ? .primary : .secondary, small: true)).lineLimit(1)
                    }
                }
            }
        }
        .padding(Space.x14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cxCard(radius: Radius.errorCard)
    }

    private func perform(_ action: ErrorAction) {
        let computer = feed.ref.computer
        switch action {
        case .signIn(let agent): model.router.present(.signIn(computer, agent))
        // The sheet names what a restart stops before it does it.
        case .restartAgent(let agent): model.router.present(.agentProblem(computer, agent))
        case .tryAgain: Task { if let refusal = await feed.tryAgain(error.turn) { model.showRefusal(refusal) } }
        case .copyDetails: Clipboard.copy([error.title, error.explanation, error.detail ?? ""].filter { !$0.isEmpty }.joined(separator: "\n"))
        case .openComputer: model.router.select(.computers, onlyComputer: computer)
        case .updateBridge: model.router.present(.bridgeUpdate(computer))
        }
    }
}

/// A closed request in one line. `allowed`: true approved, false rejected, nil neither.
struct ClosedRequestLine: View {
    let text: String
    let allowed: Bool?
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x6) {
            Image(systemName: allowed == true ? "checkmark" : allowed == false ? "xmark" : "checkmark.circle")
                .foregroundStyle(allowed == true ? cx.done : allowed == false ? cx.failed : cx.textMuted).accessibilityHidden(true)
            Text(text).foregroundStyle(cx.textMuted).lineLimit(1).truncationMode(.middle)
        }
        .cxDetail()
    }
}

/// A line from the bridge or the agent. `retryAt` drives a countdown.
struct NoticeLine: View {
    let text: String
    let level: Notice.Level
    let retryAt: Date?
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x6) {
            switch level {
            case .info: Image(systemName: "info.circle").foregroundStyle(cx.textMuted).accessibilityHidden(true)
            case .warning: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(cx.attention).accessibilityLabel("Warning")
            case .error: Image(systemName: "exclamationmark.circle.fill").foregroundStyle(cx.failed).accessibilityLabel("Error")
            }
            Text(text).foregroundStyle(cx.textSecondary)
            if let retryAt {
                TimelineView(.periodic(from: .now, by: 1)) { _ in
                    let seconds = max(0, Int(retryAt.timeIntervalSince(model.env.now()).rounded(.up)))
                    if seconds > 0 { Text("· in \(seconds) s").cxMonoSmall().monospacedDigit().foregroundStyle(cx.textMuted).fixedSize() }
                }
            }
        }
        .cxDetail()
        .accessibilityElement(children: .combine)
    }
}
