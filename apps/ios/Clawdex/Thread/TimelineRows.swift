import ClawdexKit
import SwiftUI

/// Draws one row (UI spec 5.8) with the space above it. The rows about a run as a whole are the views of `TimelineCards.swift`.
/// What a person opened inside a row is in the feed (`SessionFeed.openRows`), never in `@State`: a cell is given to another row
/// when its own is out of view. The id lets nothing else of a view, a running animation or a check mark after Copy, go along.
struct TimelineRowView: View {
    let row: TimelineRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model

    var body: some View {
        content.padding(.top, row.spaceAbove).id(row.id)
    }

    @ViewBuilder private var content: some View {
        switch row.content {
        case .user(let user): UserBubble(id: row.id, user: user, feed: feed)
        case .prose(let prose): ProseBlock(id: row.id, prose: prose, feed: feed)
        case .fold(let fold): FoldHeader(id: row.id, fold: fold, feed: feed)
        case .step(let step): StepLine(step: step, feed: feed)
        case .hiddenSteps(let turn, let count): HiddenSteps(turn: turn, count: count, feed: feed)
        case .subagent(let agent): SubagentLine(agent: agent, feed: feed)
        case .made(let made): MadeCards(made: made, store: model.computer(feed.ref.computer))
        case .files(let files): FilesCard(files: files, feed: feed)
        case .footer(let footer): RunFooter(footer: footer, savedAt: savedAt)
        case .error(let error): ErrorCard(error: error, feed: feed)
        case .request(let text, let allowed): ClosedRequestLine(text: text, allowed: allowed)
        case .notice(let text, let level, let retryAt): NoticeLine(text: text, level: level, retryAt: retryAt)
        case .working(let label): WorkingLine(label: label)
        case .earlier(let isLoading, let failed): EarlierButton(isLoading: isLoading, failed: failed, feed: feed)
        case .unknown(let title, let text): UnknownLine(title: title, text: text)
        }
    }

    private var savedAt: Date? { if case .saved(let at, _) = feed.load { at } else { nil } }
}

// MARK: A person's message

private struct UserBubble: View {
    let id: String
    let user: UserRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.x4) {
            AtMost(share: 0.86) { bubble }
            line
            if let note = BubbleNotes.shared.texts[id] {
                Text(note).font(CxFont.caption).foregroundStyle(cx.textMuted).multilineTextAlignment(.trailing)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private var isLong: Bool { user.text.count > 600 || user.text.count(where: \.isNewline) > 12 }
    private var isOpen: Bool { feed.openRows.contains(id) }
    private var waitsOffline: Bool { user.delivery == .waitingOnPhone && !feed.isOnline }

    private var bubble: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            if !user.attachments.isEmpty { attachments }
            if !user.text.isEmpty {
                Text(user.text).font(CxFont.body).foregroundStyle(cx.textPrimary).lineLimit(isLong && !isOpen ? 12 : nil)
                    .accessibilityLabel(Text(["You: \(user.text)", user.at.map(clock)].compactMap { $0 }.joined(separator: ". ")))
                    .accessibilityAddTraits(.isHeader)
            }
            if isLong {
                Button(isOpen ? "Show less" : "Show more") { feed.toggleOpen(id) }.font(CxFont.label).foregroundStyle(cx.accent).buttonStyle(.plain)
            }
        }
        .padding(.vertical, 9)
        .padding(.horizontal, 13)
        .background(fill, in: .rect(cornerRadius: Radius.bubble))
        .overlay(RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous).inset(by: 0.5).stroke(outline, lineWidth: 1))
        .contentShape(.contextMenuPreview, .rect(cornerRadius: Radius.bubble))
        .contextMenu {
            Button("Copy", systemImage: "doc.on.doc") { Clipboard.copy(user.text) }
            Button("Select text", systemImage: "text.cursor") { model.router.present(.selectText(user.text)) }
        }
    }

    private var fill: Color {
        switch user.delivery {
        case .sent: cx.bgRaised
        case .waitingOnPhone: waitsOffline ? .clear : cx.bgRaised.opacity(0.6)
        case .queuedOnBridge, .failed: .clear
        }
    }

    private var outline: Color {
        switch user.delivery {
        case .sent: .clear
        case .waitingOnPhone: waitsOffline ? cx.border : .clear
        case .queuedOnBridge: cx.border
        case .failed: cx.failed
        }
    }

    private var attachments: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            let images = user.attachments.filter { $0.kind == .image }
            if !images.isEmpty {
                Flow(spacing: Space.x6) {
                    ForEach(images) { file in
                        ComputerImage(path: file.path, alt: file.name, store: model.computer(feed.ref.computer), size: .thumbnail)
                    }
                }
            }
            ForEach(user.attachments.filter { $0.kind != .image }) { file in
                HStack(spacing: Space.x4) {
                    Image(systemName: "doc.text").font(CxFont.caption).foregroundStyle(cx.textMuted).accessibilityHidden(true)
                    Tag(text: file.name).lineLimit(1).truncationMode(.middle)
                }
            }
        }
    }

    private func clock(_ date: Date) -> String { Wording.clock(date, now: model.env.now(), calendar: model.env.calendar, twelveHour: model.env.twelveHourClock) }

    @ViewBuilder private var line: some View {
        switch user.delivery {
        case .sent:
            let words = [user.isSteer ? "Sent into the run" : nil, user.at.map(clock)].compactMap { $0 }.joined(separator: " · ")
            // The bubble's own words hold the time for VoiceOver.
            if !words.isEmpty { Text(words).font(CxFont.caption).foregroundStyle(cx.textMuted).accessibilityHidden(!user.isSteer) }
        case .waitingOnPhone:
            if waitsOffline {
                queued("Sends when \(model.computer(feed.ref.computer)?.computer.name ?? "the computer") is back and Clawdex is open") { waitingButtons }
            } else {
                Text("Sending…").font(CxFont.caption).foregroundStyle(cx.textMuted)
            }
        case .queuedOnBridge:
            queued("Sends when this run ends") {
                if let queueID = user.queueID {
                    if feed.head.can.steer { textButton("Send now") { BubbleNotes.shared.texts[id] = await feed.editQueue(.steer(queueID)) } }
                    if user.canEdit { textButton("Edit") { BubbleNotes.shared.texts[id] = await model.editQueued(queueID, in: feed.ref) } }
                    textButton("Delete", cx.failed) { BubbleNotes.shared.texts[id] = await model.deleteQueued(queueID, in: feed.ref) }
                } else {
                    waitingButtons
                }
            }
        case .failed:
            VStack(alignment: .trailing, spacing: 0) {
                if let failure = user.failure {
                    Text(failure.text).font(CxFont.label).foregroundStyle(cx.failed).multilineTextAlignment(.trailing)
                }
                Flow(spacing: Space.x16) {
                    if let id = user.outboxID, let failure = user.failure { FailureButtons(row: self.id, id: id, failure: failure, feed: feed) }
                    waitingButtons
                }
            }
        }
    }

    private func queued(_ sentence: String, @ViewBuilder buttons: () -> some View) -> some View {
        VStack(alignment: .trailing, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Space.x4) {
                Image(systemName: "clock").accessibilityHidden(true)
                Text("Queued")
            }
            .foregroundStyle(cx.attention)
            Text(sentence).foregroundStyle(cx.textMuted).multilineTextAlignment(.trailing)
            Flow(spacing: Space.x16) { buttons() }
        }
        .font(CxFont.caption)
    }

    @ViewBuilder private var waitingButtons: some View {
        if let id = user.outboxID {
            textButton("Edit") { await model.editWaiting(id) }
            textButton("Delete", cx.failed) { await model.deleteWaiting(id) }
        }
    }

    private func textButton(_ title: String, _ color: Color? = nil, action: @escaping () async -> Void) -> some View {
        Button { Task { await action() } } label: { BubbleButtonLabel(title: title) }.buttonStyle(.plain).foregroundStyle(color ?? cx.accent)
    }
}

/// Why a button under a bubble did nothing, by row: "This message has already started." Not in the row, whose cell goes to others.
@Observable private final class BubbleNotes {
    static let shared = BubbleNotes()
    var texts: [String: String] = [:]
}

/// The words of a button under a bubble, 44 high to the finger.
private struct BubbleButtonLabel: View {
    let title: String
    var body: some View { Text(title).font(CxFont.label).frame(minWidth: 44, minHeight: 44).contentShape(.rect) }
}

/// What helps a message that was not sent: the failure's action with its own words.
private struct FailureButtons: View {
    let row: String
    let id: String
    let failure: FailureCopy
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        Group {
            switch failure.action {
            case .none, .closeSession, .chooseFolder, .updateApp, .openSettings: EmptyView()
            case .sendAnyway:
                // The menu is the question before it: another program may have the session open.
                Menu { Button(label, role: .destructive) { model.outbox.retry(id, force: true) } } label: { BubbleButtonLabel(title: label) }
            case .tryAgainOrCopy:
                button { model.outbox.retry(id) }
                if feed.head.can.fork {
                    Button { Task {
                            let (copy, failure) = await feed.fork()
                            BubbleNotes.shared.texts[row] = failure
                            if let copy { model.router.open(copy) }
                        } } label: { BubbleButtonLabel(title: "Continue in a copy") }
                }
            case .start: button { model.startHeld(id) }
            case .trustFolder:
                button {
                    Task { BubbleNotes.shared.texts[row] = await model.trustFolder(agent: feed.summary.agentID, cwd: feed.summary.cwd, on: feed.ref.computer) { model.outbox.retry(id) } }
                }
            // What they open repairs the computer; the message is then sent from here.
            case .signIn: button { model.router.present(.signIn(feed.ref.computer, feed.summary.agentID)) }; retry
            case .restartAgent: button { model.router.present(.agentProblem(feed.ref.computer, feed.summary.agentID)) }; retry
            case .updateBridge: button { model.router.present(.bridgeUpdate(feed.ref.computer)) }; retry
            case .openComputer, .pairAgain: button { model.router.open(computer: feed.ref.computer) }
            case .copyDetails: button { Clipboard.copy(failure.detail ?? failure.text) }
            case .copyCommand(let command): button { Clipboard.copy(command) }
            case .retry, .tryAgain: button { model.outbox.retry(id) }
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(cx.accent)
    }

    private var retry: some View { Button { model.outbox.retry(id) } label: { BubbleButtonLabel(title: "Retry") } }
    private var label: String { failure.action.label ?? "Retry" }
    private func button(_ action: @escaping () -> Void) -> some View { Button(action: action) { BubbleButtonLabel(title: label) } }
}

/// Gives its one view at most a share of the width, and no more than it needs.
private struct AtMost: Layout {
    let share: Double
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews.first?.sizeThatFits(inside(proposal)) ?? .zero
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
    private func inside(_ proposal: ProposedViewSize) -> ProposedViewSize { ProposedViewSize(width: proposal.width.map { $0 * share }, height: nil) }
}

/// Views side by side that go on in another line, from the leading edge.
private struct Flow: Layout {
    let spacing: Double
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { arrange(subviews, proposal.width ?? .infinity).size }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        // Half a point more, or rounding could break a line that fitted when it was measured.
        for (view, place) in zip(subviews, arrange(subviews, bounds.width + 0.5).places) {
            view.place(at: CGPoint(x: bounds.minX + place.x, y: bounds.minY + place.y), proposal: .unspecified)
        }
    }
    private func arrange(_ subviews: Subviews, _ width: CGFloat) -> (size: CGSize, places: [CGPoint]) {
        var places: [CGPoint] = [], x: CGFloat = 0, y: CGFloat = 0, height: CGFloat = 0, widest: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0
                y += height
                height = 0
            }
            places.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            height = max(height, size.height)
            widest = max(widest, x - spacing)
        }
        return (CGSize(width: widest, height: y + height), places)
    }
}

// MARK: Agent text

private struct ProseBlock: View {
    let id: String
    let prose: ProseRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let store = model.computer(feed.ref.computer)
        VStack(alignment: .leading, spacing: 0) {
            MarkdownView(blocks: [feed.block(of: prose)], wrapsCode: feed.openRows.contains(id) != model.settings.value.wrapCode,
                         toggleWrap: { feed.toggleOpen(id) }, computer: store, hasCaret: prose.isStreaming && prose.isLast)
            if prose.isTruncated {
                Button { Task { _ = await feed.fullText(of: prose.item, part: .text) } } label: {
                    Text("Show the whole answer").font(CxFont.label).foregroundStyle(cx.accent).frame(minHeight: 44).contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
        }
        .contextMenu {
            // Read when the menu opens: every block's menu is about the whole message.
            Button("Copy", systemImage: "doc.on.doc") { Clipboard.copy(plainText) }
            Button("Copy as Markdown", systemImage: "doc.on.doc") { Clipboard.copy(feed.messageText(prose.item)) }
            Button("Select text", systemImage: "text.cursor") { model.router.present(.selectText(plainText)) }
            ShareLink(item: feed.messageText(prose.item))
        }
        .environment(\.sessionFolder, feed.summary.cwd)
        .environment(\.openURL, OpenURLAction { url in
            // An address of the computer itself means nothing on the phone.
            guard ["localhost", "127.0.0.1", "[::1]", "::1"].contains(url.host() ?? "") else { return .systemAction }
            if store?.has(.preview) == true { model.router.present(.preview(feed.ref.computer)) } else { Clipboard.copy(url.absoluteString) }
            return .handled
        })
    }

    private var plainText: String { MarkdownParser.blocks(from: feed.messageText(prose.item)).map(\.plainText).joined(separator: "\n\n") }
}

// MARK: Folds and steps

private struct FoldHeader: View {
    let id: String
    let fold: FoldRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText
    @ScaledMetric(relativeTo: .subheadline) private var side: CGFloat = 15

    var body: some View {
        Button { feed.toggleFold(id) } label: {
            HStack(spacing: Space.x8) {
                glyph.frame(width: side, height: side).accessibilityHidden(true)
                if fold.startedAt != nil, fold.endedAt == nil {
                    TimelineView(.periodic(from: fold.startedAt ?? .now, by: 1)) { _ in words(until: model.env.now()) }
                } else {
                    words(until: fold.endedAt)
                }
                Spacer(minLength: Space.x8)
                Image(systemName: fold.isExpanded ? "chevron.down" : "chevron.right").font(CxFont.caption.weight(.semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true)
            }
            .frame(minHeight: 36)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .overlay(alignment: .bottom) { Rectangle().fill(cx.separator).frame(height: 0.5) }
        .accessibilityValue(fold.isExpanded ? "Expanded" : "Collapsed")
    }

    @ViewBuilder private var glyph: some View {
        switch fold.state {
        case .running: CxRing()
        case .waiting: CxRing(turning: false)
        case .finished: Image(systemName: "checkmark").resizable().scaledToFit().padding(1).foregroundStyle(cx.textMuted)
        case .failed: Image(systemName: "exclamationmark.circle.fill").resizable().scaledToFit().foregroundStyle(cx.failed)
        case .stopped: Image(systemName: "stop.fill").resizable().scaledToFit().padding(2).foregroundStyle(cx.textMuted)
        }
    }

    private func words(until end: Date?) -> some View {
        let words = Wording.fold(fold.state, seconds: fold.startedAt.flatMap { start in end.map { $0.timeIntervalSince(start) } }, steps: fold.steps)
        let layout = isLargeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: Space.x6))
        return layout {
            Text(words.lead).cxDetail(.medium).foregroundStyle(cx.textPrimary)
            if !words.rest.isEmpty { Text(words.rest).cxMonoSmall().monospacedDigit().foregroundStyle(cx.textMuted) }
        }
        .lineLimit(isLargeText ? nil : 1)
    }
}

private struct HiddenSteps: View {
    let turn: TurnID
    let count: Int
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        Button { feed.showAllSteps(turn) } label: {
            HStack(spacing: Space.x6) {
                Text(Wording.hiddenSteps(count)).cxDetail()
                StepChevron()
                Spacer(minLength: 0)
            }
            .foregroundStyle(cx.textMuted)
            .frame(minHeight: 31)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

private struct StepChevron: View {
    @Environment(\.cx) private var cx
    var body: some View { Image(systemName: "chevron.right").font(CxFont.micro).foregroundStyle(cx.textFaint).accessibilityHidden(true) }
}

/// The symbol of a step in its slot of 20, or the ring while it runs.
private struct StepSymbol: View {
    let name: String
    let isRunning: Bool
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .subheadline) private var scale: CGFloat = 1

    var body: some View {
        ZStack {
            if isRunning { CxRing().frame(width: 15 * scale, height: 15 * scale) } else { Image(systemName: name).font(CxFont.body).foregroundStyle(cx.textMuted) }
        }
        .frame(width: 20 * scale)
        .accessibilityHidden(true)
    }
}

private struct StepLine: View {
    let step: StepRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            Button {
                if let item = step.items.first { model.router.present(.stepDetail(feed.ref, item)) }
            } label: {
                HStack(spacing: Space.x8) {
                    StepSymbol(name: symbol, isRunning: step.isRunning)
                    if isLargeText {
                        VStack(alignment: .leading, spacing: 0) {
                            verb
                            target(lines: nil)
                            result
                        }
                        Spacer(minLength: 0)
                    } else {
                        // The verb and the result are whole; the target gives way.
                        verb.lineLimit(step.target == nil ? 2 : 1).layoutPriority(1)
                        target(lines: 1)
                        Spacer(minLength: 0)
                        result.fixedSize()
                    }
                    if step.opensDetail { StepChevron() }
                }
                .frame(minHeight: 31)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(!step.opensDetail)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: spoken))
            .accessibilityHint(step.opensDetail ? "Shows details" : "")
            .accessibilityAddTraits(step.opensDetail ? .isButton : [])
            if !step.diffPreview.isEmpty { preview }
        }
        .padding(.bottom, step.diffPreview.isEmpty ? 0 : Space.x6)
    }

    private var symbol: String {
        switch step.kind {
        case .read: "doc.text"
        case .execute: "terminal"
        case .think: "sparkle"
        case .edit: "pencil"
        case .search: "magnifyingglass"
        case .fetch: "globe"
        case .agent: "person.2"
        case .mcp, .other: "wrench.and.screwdriver"
        }
    }

    private var verb: some View {
        Text(step.verb).cxDetail().foregroundStyle(step.isRunning ? cx.textPrimary : cx.textSecondary).cxShimmer(step.isRunning)
    }

    @ViewBuilder private func target(lines: Int?) -> some View {
        if let target = step.target { Text(target).cxMonoSmall().foregroundStyle(cx.textMuted).lineLimit(lines).truncationMode(.middle) }
    }

    @ViewBuilder private var result: some View {
        switch step.result {
        case .passed?: Text("passed").cxMonoSmall().foregroundStyle(cx.done)
        case .failed(let text)?: Text(text).cxMonoSmall().foregroundStyle(cx.failed)
        case .cutOff?: Text("cut off").cxMonoSmall().foregroundStyle(cx.textMuted)
        case .counts(let additions, let deletions)?: CountPair(additions: additions, deletions: deletions)
        case nil: EmptyView()
        }
    }

    private var spoken: String {
        let target = step.path == nil ? step.target : step.target.map(Wording.spokenPath)
        let result: String? = switch step.result {
        case .passed?: "passed"
        case .failed(let text)?: text
        case .cutOff?: "cut off"
        case .counts(let additions, let deletions)?: "\(additions) added, \(deletions) removed"
        case nil: step.isRunning ? "Running" : nil
        }
        return [[step.verb, target].compactMap { $0 }.joined(separator: " "), result].compactMap { $0 }.joined(separator: ". ")
    }

    /// The first lines of the newest edit of a run in progress.
    private var preview: some View {
        Button { model.router.showChanges(feed.ref, scope: .uncommitted, path: step.path) } label: {
            VStack(spacing: 0) {
                ForEach(Array(step.diffPreview.prefix(5).enumerated()), id: \.offset) { _, line in DiffLineView(kind: line.kind, text: line.text) }
            }
            .background(cx.bgSunken)
            .clipShape(.rect(cornerRadius: Radius.box))
            .overlay(RoundedRectangle(cornerRadius: Radius.box, style: .continuous).inset(by: 0.25).stroke(cx.border, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .accessibilityHint("Opens the changes")
        .padding(.leading, 29)
    }
}

private struct SubagentLine: View {
    let agent: SubagentRow
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        Button { model.router.present(.stepDetail(feed.ref, agent.item)) } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                StepSymbol(name: "person.2", isRunning: agent.status == .running)
                VStack(alignment: .leading, spacing: 0) {
                    Text(agent.title).cxDetail().foregroundStyle(cx.textSecondary)
                    HStack(spacing: 0) {
                        if !agent.lastLine.isEmpty { Text(agent.lastLine).truncationMode(.middle) }
                        if agent.steps > 0 { Text((agent.lastLine.isEmpty ? "" : " · ") + Wording.count(agent.steps, "step")).layoutPriority(1) }
                    }
                    .font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(1)
                }
                Spacer(minLength: Space.x8)
                StepChevron()
            }
            .frame(minHeight: 31)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Shows details")
    }
}

// MARK: Rows that load or wait

private struct WorkingLine: View {
    let label: String
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .subheadline) private var side: CGFloat = 15

    var body: some View {
        HStack(spacing: Space.x8) {
            CxRing().frame(width: side, height: side)
            Text(label).cxDetail().foregroundStyle(cx.textMuted).cxShimmer()
        }
    }
}

private struct EarlierButton: View {
    let isLoading: Bool
    let failed: Bool
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        ZStack {
            if isLoading {
                CxRing().frame(width: 15, height: 15).accessibilityHidden(false).accessibilityLabel("Loading earlier messages")
            } else {
                Button { Task { await feed.loadEarlier() } } label: {
                    Text(failed ? "Could not load. Try again" : "Show earlier messages").font(CxFont.label).foregroundStyle(failed ? cx.failed : cx.accent)
                        .frame(minHeight: 44).padding(.horizontal, Space.x16).contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 44)
    }
}

private struct UnknownLine: View {
    let title: String
    let text: String
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x2) {
            Text(title).cxDetail().foregroundStyle(cx.textSecondary)
            if !text.isEmpty { Text(text).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(3) }
        }
        .accessibilityElement(children: .combine)
    }
}
