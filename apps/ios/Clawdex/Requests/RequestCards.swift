import ClawdexKit
import SwiftUI

/// The approval card above the composer. The choices are the agent's own options in the agent's own words.
/// UI spec: 5.11 Request cards and 6.3 Requests in the thread. Rules: `RequestRules` in the package.
struct ApprovalCard: View {
    let request: Request
    /// "1 of 2": shown when `total` is more than 1.
    let position: Int
    let total: Int
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// The tap guard is over (`RequestRules.tapGuard`).
    @State private var isReady = false
    /// The choice that was tapped: it shows the ring.
    @State private var chosen: String?
    @State private var answers = 0
    @State private var allowed = false

    var body: some View {
        let store = model.computer(feed.ref.computer)
        let agent = store?.agent(request.agentID)?.name ?? "The agent", computer = store?.computer.name ?? "the computer"
        VStack(alignment: .leading, spacing: Space.x10) {
            CardEyebrow(symbol: "exclamationmark.shield.fill", text: RequestRules.eyebrow(request), position: position, total: total) {}
            Text(RequestRules.title(request, agentName: agent, computerName: computer)).font(CxFont.headline).foregroundStyle(cx.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            subject
            if feed.isOnline { answer(computer: computer) } else {
                Text(Wording.reconnectToAnswer(computer)).font(CxFont.label).foregroundStyle(cx.textSecondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.x14)
        .cxCard()
        .accessibilityElement(children: .contain) // or the card's identifier would replace those of its buttons
        .accessibilityIdentifier(AccessID.approvalCard)
        .sensoryFeedback(trigger: answers) { _, _ in allowed ? .success : .impact(flexibility: .rigid) }
        .task(id: feed.arrivedAt[request.id]) {
            let left = RequestRules.tapGuard - model.env.now().timeIntervalSince(feed.arrivedAt[request.id] ?? .distantPast)
            if left > 0 { await model.env.sleep(left) }
            if !Task.isCancelled { isReady = true }
        }
    }

    /// What the agent wants to do, whole.
    @ViewBuilder private var subject: some View {
        switch request.body {
        case .approval(let detail, _):
            if detail.toolKind == .edit, let files = editedFiles, !files.isEmpty {
                EditBox(request: request, files: files, feed: feed)
            } else {
                CommandBox(text: RequestRules.subject(request), isCommand: detail.command?.isEmpty == false, folder: detail.cwd)
            }
        case .planReview: PlanBox(request: request, feed: feed)
        case .signIn(_, _, let message): if let message, !message.isEmpty { Text(message).cxDetail().foregroundStyle(cx.textSecondary) }
        case .unknown where request.options.isEmpty: Text("Answer this on the computer.").cxDetail().foregroundStyle(cx.textSecondary)
        case .unknown, .question: EmptyView()
        }
    }

    /// The files of the step the request is about, when the phone holds it.
    private var editedFiles: [FileChange]? {
        guard let id = request.aboutItem, case .tool(let tool)? = feed.item(id)?.content else { return nil }
        return tool.files
    }

    @ViewBuilder private func answer(computer: String) -> some View {
        let push = model.pushAnswer.flatMap { $0.ref == feed.ref && $0.request == request.id ? $0 : nil }
        if let push {
            switch push.state {
            case .waiting:
                HStack(spacing: Space.x8) {
                    CxRing().frame(width: 16, height: 16)
                    Text(Wording.answerOnItsWay(allow: push.allow, computer: computer)).font(CxFont.label).foregroundStyle(cx.textSecondary)
                }
            case .failed(let sentence): Text(sentence).font(CxFont.label).foregroundStyle(cx.textSecondary)
            }
        }
        let isBusy = feed.answering != nil || push?.state == .waiting
        VStack(spacing: Space.x8) {
            if request.isSignIn {
                Button("Sign in") { model.router.present(.signIn(feed.ref.computer, request.agentID)) }.buttonStyle(CxButtonStyle())
                Button("Not now") { send(.cancel, allows: false) }.font(CxFont.row).foregroundStyle(cx.accent).frame(minHeight: 44).buttonStyle(.plain)
            }
            ForEach(RequestRules.ordered(request.options)) { option in
                let isSending = feed.answering == request.id && chosen == option.id
                Button {
                    chosen = option.id
                    send(.option(id: option.id), allows: option.kind == .allowOnce || option.kind == .allowAlways)
                } label: { ChoiceLabel(option: option, isSending: isSending) }
                    .buttonStyle(ChoiceButtonStyle(look: RequestRules.look(option.kind)))
                    .opacity(isBusy && !isSending ? 0.5 : 1)
                    .accessibilityIdentifier(AccessID.choice(option.id))
            }
        }
        .disabled(!isReady || isBusy)
        if let failure = feed.answerFailure { Text(failure).font(CxFont.label).foregroundStyle(cx.failed) }
    }

    private func send(_ choice: RequestChoice, allows: Bool) {
        // Asked again here: the card may stand for another request than the one that was on screen when the finger went down.
        guard RequestRules.acceptsTaps(arrivedAt: feed.arrivedAt[request.id] ?? .distantPast, now: model.env.now()) else { return }
        allowed = allows
        answers += 1
        Task { await feed.answer(request.id, choice) }
    }
}

/// The first line of a request card: the glyph and the upper-case words, "1 of 2", and what a card adds at the end.
struct CardEyebrow<Trailing: View>: View {
    let symbol: String
    let text: String
    let position: Int
    let total: Int
    @ViewBuilder var trailing: Trailing
    @Environment(\.cx) private var cx

    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        Group {
            if isLargeText {
                VStack(alignment: .leading, spacing: Space.x4) {
                    title
                    HStack(spacing: Space.x6) {
                        count
                        Spacer(minLength: Space.x8)
                        trailing
                    }
                }
            } else {
                HStack(spacing: Space.x6) {
                    title
                    Spacer(minLength: Space.x8)
                    count
                    trailing
                }
            }
        }
        .foregroundStyle(cx.attention)
    }

    private var title: some View {
        HStack(spacing: Space.x6) {
            Image(systemName: symbol).font(CxFont.choice).accessibilityHidden(true)
            Text(text).font(CxFont.micro).fontWeight(.bold)
        }
    }

    @ViewBuilder private var count: some View {
        if total > 1 { Text("\(position) of \(total)").font(CxFont.caption).fontWeight(.semibold).foregroundStyle(cx.textMuted).fixedSize() }
    }
}

/// The agent's words of a choice, with its symbol or the ring, and what it does to the run.
private struct ChoiceLabel: View {
    let option: RequestOption
    let isSending: Bool
    @ScaledMetric(relativeTo: .subheadline) private var side: CGFloat = 18

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x10) {
            if let symbol = symbol ?? (isSending ? "circle" : nil) {
                // The ring lies over the glyph, so the words do not move.
                Image(systemName: symbol).font(.system(size: side)).frame(width: side).opacity(isSending ? 0 : 1)
                    .overlay { if isSending { CxRing().frame(width: side, height: side) } }
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(words)
                if option.endsTurn { ChoiceCaption(text: "Ends the run") }
            }
        }
    }

    private var symbol: String? {
        switch option.kind {
        case .allowOnce: "checkmark"
        case .allowAlways: "checkmark.circle"
        case .rejectOnce: "xmark"
        case .rejectAlways: "xmark.circle"
        case .other: nil
        }
    }

    /// The label unchanged but for its backticks: what stands between two of them is in mono.
    private var words: AttributedString {
        let parts = option.name.split(separator: "`", omittingEmptySubsequences: false)
        guard parts.count > 1, parts.count % 2 == 1 else { return AttributedString(option.name) }
        var label = AttributedString()
        for (index, part) in parts.enumerated() {
            var piece = AttributedString(String(part))
            if index % 2 == 1 { piece.font = CxFont.choice.monospaced() }
            label += piece
        }
        return label
    }
}

private struct ChoiceCaption: View {
    let text: String
    @Environment(\.cx) private var cx
    var body: some View { Text(text).font(CxFont.caption).foregroundStyle(cx.textMuted) }
}

/// The surface of a mono box (UI spec 5.5).
private struct BoxSurface: ViewModifier {
    @Environment(\.cx) private var cx
    func body(content: Content) -> some View {
        content.frame(maxWidth: .infinity, alignment: .leading).background(cx.bgSunken).clipShape(.rect(cornerRadius: Radius.box))
            .overlay(RoundedRectangle(cornerRadius: Radius.box, style: .continuous).stroke(cx.border, lineWidth: 0.5))
    }
}

/// The whole command, or the paths, and the folder it runs in.
private struct CommandBox: View {
    let text: String
    let isCommand: Bool
    let folder: String?
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                if isCommand { Text(verbatim: "$").cxCode().foregroundStyle(cx.textMuted).accessibilityHidden(true) }
                Text(verbatim: text).cxCode().lineSpacing(3).foregroundStyle(cx.textPrimary).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, Space.x10)
            .padding(.horizontal, Space.x12)
            if let folder, !folder.isEmpty {
                Rectangle().fill(cx.separator).frame(height: 0.5)
                HStack(alignment: .firstTextBaseline, spacing: Space.x6) {
                    Image(systemName: "folder").font(CxFont.caption).accessibilityHidden(true)
                    Text(verbatim: ThreadRules.shortPath(folder)).cxMonoSmall()
                }
                .foregroundStyle(cx.textMuted)
                .padding(.vertical, Space.x8)
                .padding(.horizontal, Space.x12)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: "Folder \(Wording.spokenPath(ThreadRules.shortPath(folder)))"))
            }
        }
        .modifier(BoxSurface())
    }
}

/// The files of an edit, and the first lines of the first one.
private struct EditBox: View {
    let request: Request
    let files: [FileChange]
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// The lines with their colours, made once when the patch is there. Nil until then.
    @State private var lines: [(line: DiffLine, tokens: [CodeToken])]?

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(files.enumerated()), id: \.element.id) { index, file in
                if index > 0 { Rectangle().fill(cx.separator).frame(height: 0.5) }
                header(file)
                if index == 0, !file.noDiff { diff }
            }
        }
        .modifier(BoxSurface())
        .task(id: files.first?.path) {
            guard let item = request.aboutItem, let file = files.first, !file.noDiff else { return }
            let text = await feed.patch(of: item, path: file.path)?.text ?? ""
            guard let hunk = UnifiedDiff.parse(text).first?.hunks.first else { return lines = [] }
            lines = Array(zip(hunk.lines, UnifiedDiff.tokens(hunk, path: file.path)).prefix(8)).map { (line: $0.0, tokens: $0.1) }
        }
    }

    @ViewBuilder private var diff: some View {
        if let lines {
            VStack(spacing: 0) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                    DiffLineView(kind: line.line.kind, text: line.line.text, number: line.line.newNumber ?? line.line.oldNumber, tokens: line.tokens)
                }
            }
            .padding(.bottom, lines.isEmpty ? 0 : Space.x6)
        } else {
            CxRing().frame(width: 16, height: 16).frame(maxWidth: .infinity, minHeight: 44)
        }
    }

    private func header(_ file: FileChange) -> some View {
        // The edit is not on the disk yet: Changes knows nothing of it, the step does.
        Button { if let item = request.aboutItem { model.router.present(.stepDetail(feed.ref, item)) } } label: {
            HStack(spacing: Space.x8) {
                LetterBadge(change: file.change)
                Text(verbatim: file.path).cxMonoSmall().foregroundStyle(cx.textPrimary).lineLimit(1).truncationMode(.head).accessibilityLabel(Text(verbatim: Wording.spokenPath(file.path)))
                Spacer(minLength: Space.x4)
                if !file.noDiff { CountPair(additions: file.additions, deletions: file.deletions).fixedSize() }
                Image(systemName: "arrow.up.left.and.arrow.down.right").font(CxFont.label).foregroundStyle(cx.textMuted).accessibilityHidden(true)
            }
            .padding(.horizontal, Space.x12)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Shows the whole diff")
    }
}

/// The plan as the agent wrote it. Left out when its item is not on the phone.
private struct PlanBox: View {
    let request: Request
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @State private var blocks: [MarkdownBlock] = []

    var body: some View {
        // A container that is always there: the task has to run while there is nothing to draw.
        VStack(spacing: 0) {
            if !blocks.isEmpty {
                VStack(alignment: .trailing, spacing: 0) {
                    MarkdownView(blocks: blocks, computer: model.computer(feed.ref.computer))
                    Button { model.router.present(.plan(feed.ref)) } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right").font(CxFont.choice).foregroundStyle(cx.textMuted).frame(width: 44, height: 44).contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Open the plan")
                }
                .padding(.leading, Space.x12)
                .padding(.top, Space.x10)
                .modifier(BoxSurface())
            }
        }
        .task(id: request.aboutItem) {
            guard let id = request.aboutItem, let item = feed.item(id) else { return }
            var text = item.text
            if case .plan(let plan) = item.content, let markdown = plan.markdown { text = markdown }
            blocks = MarkdownParser.blocks(from: text)
        }
    }
}

/// Content at its own height up to `limit`; what is taller scrolls inside. A request card uses it so that the
/// thread never disappears behind the card (UI spec 5.11, "Height").
struct CappedScroll<Content: View>: View {
    /// Nil until the thread has measured its room: the content then keeps its own height.
    let limit: CGFloat?
    @ViewBuilder var content: Content
    @State private var natural: CGFloat = 0

    var body: some View {
        ScrollView {
            content.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { natural = $0 }
        }
        .frame(height: limit.map { min(natural, $0) } ?? natural)
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// A choice of an approval card: at least 46 high, radius 15, label left aligned, up to 4 lines.
struct ChoiceButtonStyle: ButtonStyle {
    let look: ChoiceLook
    @Environment(\.cx) private var cx

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(look == .prominent ? CxFont.choiceStrong : CxFont.choice)
            .multilineTextAlignment(.leading)
            .lineLimit(4)
            .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
            .padding(.vertical, 11)
            .padding(.horizontal, Space.x14)
            .foregroundStyle(look == .prominent ? cx.onProminent : look == .destructive ? cx.failed : cx.textPrimary)
            .background(look == .prominent ? cx.prominent : look == .destructive ? cx.failedFill : cx.bgRaised, in: .rect(cornerRadius: Radius.choice))
            .contentShape(.rect)
            .opacity(configuration.isPressed ? 0.7 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: Motion.press), value: configuration.isPressed)
    }
}
