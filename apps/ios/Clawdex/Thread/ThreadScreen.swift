import ClawdexKit
import SwiftUI

/// One session: header, timeline, and at the bottom the task chip, the banner, the request card and the composer.
/// UI spec: 6.2 Thread, 6.3 Requests in the thread, 5.8 Timeline rows, 5.10 Composer.
struct ThreadScreen: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.shellLayout) private var layout
    @Environment(\.isLargeText) private var isLargeText
    @Environment(\.openURL) private var openURL
    /// The thread's height between the top bar and the keyboard or the bottom edge; 0 until it was measured.
    @State private var room: CGFloat = 0
    /// The software keyboard is up. A hardware keyboard's bar is lower than this.
    @State private var keyboardUp = false
    @FocusState private var isWriting: Bool
    /// The question that was hidden with "Hide question".
    @State private var hidden: RequestID?
    /// The last reason the connection was lost, for the time a new try runs.
    @State private var lastFailure: LinkFailure?
    /// What a menu's action has to say. It takes the banner's place for some seconds.
    @State private var message: ThreadMessage?

    var body: some View {
        let banner = banner, request = feed.openRequests.first
        TimelineList(feed: feed)
            .overlay { ThreadPlaceholder(feed: feed, open: open, act: { act(on: $0) }) }
            .safeAreaBar(edge: .bottom) {
                VStack(spacing: Space.x8) {
                    if request == nil, let task = feed.plan?.current { TaskChip(task: task) { model.router.present(.plan(feed.ref)) } }
                    if let message {
                        BannerBar(message.isDone, title: message.title, text: message.text)
                    } else if let news = model.banner {
                        BannerBar(news.tone == .good, title: news.title, text: news.text)
                    } else if let banner, !showsFailure {
                        bannerBar(banner)
                    }
                    if let request {
                        if !request.isQuestion, keyboardUp {
                            CardBar(symbol: "exclamationmark.shield.fill", text: RequestRules.eyebrow(request).sentence, button: "Review") { isWriting = false }
                        } else {
                            CappedScroll(limit: room > 0 ? room * RequestRules.cardShare : nil) {
                                if request.isQuestion {
                                    QuestionCard(request: request, position: 1, total: feed.openRequests.count, feed: feed,
                                                 isHidden: Binding(get: { hidden == request.id }, set: { hidden = $0 ? request.id : nil }))
                                        .modifier(Arrives()).id(request.id)
                                } else {
                                    ApprovalCard(request: request, position: 1, total: feed.openRequests.count, feed: feed).modifier(Arrives()).id(request.id)
                                }
                            }
                        }
                    }
                    if feed.load == .gone {
                        GoneBar(computer: computerName) { model.router.popToRoot(.sessions) }
                    } else if request?.isQuestion != true || hidden == request?.id {
                        ComposerBar(feed: feed, focus: $isWriting)
                    }
                }
                .padding(.horizontal, layout == .phone ? Space.floating : Space.x20)
            }
            // Measured outside the bar, so the bar's own height does not count as an inset.
            .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.top - $0.safeAreaInsets.bottom } action: { room = $0 }
            .onGeometryChange(for: Bool.self) { $0.safeAreaInsets.bottom > 120 } action: { keyboardUp = $0 }
            .background(cx.bgScreen)
            .navigationTitle(feed.summary.displayTitle)
            .navigationSubtitle(subtitle(isOffline: isLink(banner)))
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                if layout != .phone, model.router.sidebarHidden {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Show the sidebar", systemImage: "sidebar.left") { model.router.sidebarHidden = false }
                    }
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    ChangesButton(feed: feed)
                    ThreadMenu(feed: feed, message: $message)
                }
            }
            .task { await open() }
            .onDisappear { Task { await feed.disappear() } }
            .onChange(of: store?.link, initial: true) { _, link in linkChanged(to: link) }
            .task(id: message) {
                guard let message else { return }
                try? await Task.sleep(for: .seconds(message.isDone ? 2 : 4))
                if !Task.isCancelled { self.message = nil }
            }
            .modifier(ThreadSignals(feed: feed, agentName: agentName))
    }

    private var store: ComputerStore? { model.computer(feed.ref.computer) }
    private var computerName: String { store?.computer.name ?? "the computer" }
    private var agent: Agent? { store?.agent(feed.summary.agentID) }
    private var agentName: String { agent?.name ?? "The agent" }

    private func open() async {
        await feed.appear()
        // A session without a message is there to be written to.
        if feed.load == .live, feed.rows.isEmpty, feed.head.history == .ready { isWriting = true }
    }

    // MARK: - The header

    private func subtitle(isOffline: Bool) -> Text {
        if isOffline { return Text("\(Image(systemName: "wifi.slash")) \(Wording.isOffline(computerName))").foregroundStyle(cx.attention) }
        let names = isLargeText ? [agentName] : [agentName, feed.summary.projectName] + (layout != .phone || model.computers.count > 1 ? [computerName] : [])
        let words = names.joined(separator: " · ")
        guard let mark = AgentBadge(iconKey: agent?.iconKey ?? "generic", name: agentName).mark else { return Text(verbatim: words) }
        #if canImport(UIKit)
        // The mark is drawn into a picture of 13 points: an image inside a text has its own size and no frame.
        let picture = Image(size: CGSize(width: 13, height: 13)) { $0.draw(Image("Agents/\(mark)"), in: CGRect(x: 0, y: 0, width: 13, height: 13)) }
        return Text("\(picture.renderingMode(.template)) \(words)").foregroundStyle(cx.textMuted)
        #else
        return Text("\(Image("Agents/\(mark)")) \(words)").foregroundStyle(cx.textMuted)
        #endif
    }

    // MARK: - The banner

    private var banner: ThreadBanner? {
        guard let store else { return nil }
        return ThreadBanner.resolve(link: store.link, rowsAreCurrent: store.rowsAreCurrent, lastFailure: lastFailure, load: feed.load, hasRows: !feed.rows.isEmpty,
                                    lock: feed.summary.lock, hold: feed.head.queueHold, history: feed.head.history, now: model.env.now())
    }

    /// The failure stands in the middle of an empty thread: a banner would say it twice.
    private var showsFailure: Bool { if case .failed = feed.load { feed.rows.isEmpty } else { false } }
    private func isLink(_ banner: ThreadBanner?) -> Bool { if case .link = banner { true } else { false } }

    @ViewBuilder private func bannerBar(_ banner: ThreadBanner) -> some View {
        switch banner {
        case .link(let failure, let retryAt):
            // The countdown runs in the banner alone.
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let copy = Wording.link(failure, computer: computerName, retryIn: retryAt.map { max(0, Int($0.timeIntervalSince(model.env.now()).rounded(.up))) })
                let isLost = failure == .unauthorized
                let command: String? = if case .copyCommand(let command) = copy.action { command } else { nil }
                BannerBar(symbol: failure.needsPerson ? "exclamationmark.triangle.fill" : "wifi.slash", tone: isLost ? .failed : .attention, title: copy.text,
                          text: copy.detail ?? command, textIsCode: command != nil, button: copy.action.label) {
                    if let command { Clipboard.copy(command) } else {
                        model.act(on: HomeNotice(id: feed.ref.computer, computerName: computerName, failure: failure, retryAt: retryAt))
                    }
                }
            }
        case .problem(let copy):
            BannerBar(symbol: "exclamationmark.triangle.fill", title: copy.text, text: copy.detail, button: ThreadRules.keepsAction(copy) ? copy.action.label : FailureAction.retry.label) { act(on: copy) }
        case .elsewhere:
            BannerBar(symbol: "lock", title: Wording.openElsewhere(computerName), text: "You can read along.", button: feed.head.can.fork ? "Continue in a copy" : nil) {
                Task { say(await feed.continueInCopy(model)) }
            }
        case .queue(let hold):
            BannerBar(symbol: "clock", title: "Queued messages are paused", text: hold.message, button: "Send them", action: { Task { say(await feed.editQueue(.resume)) } },
                      second: "Clear", secondAction: { Task { say(await model.deleteQueued(in: feed.ref)) } })
        case .history(let sentence):
            BannerBar(symbol: "exclamationmark.triangle.fill", title: "Showing the copy saved on this phone", text: sentence ?? Wording.stillReading(computerName))
        }
    }

    /// The button of a session that could not be opened.
    private func act(on copy: FailureCopy) {
        let computer = feed.ref.computer, agent = feed.summary.agentID
        switch copy.action {
        case .trustFolder: Task { say(await model.trustFolder(agent: agent, cwd: feed.summary.cwd, on: computer) { await open() }) }
        case .signIn: model.router.present(.signIn(computer, agent))
        case .restartAgent: model.router.present(.agentProblem(computer, agent))
        case .updateBridge: model.router.present(.bridgeUpdate(computer))
        case .openComputer: model.router.open(computer: computer)
        case .pairAgain: model.router.show(.pairing(.scan))
        case .copyCommand(let command): Clipboard.copy(command)
        case .updateApp: if let page = URL(string: Wording.appStorePage) { openURL(page) }
        default: if feed.isOnline { Task { await open() } } else { store?.retryNow() }
        }
    }

    private func say(_ refusal: String?) { if let refusal { message = ThreadMessage(title: refusal) } }

    private func linkChanged(to link: LinkState?) {
        switch link {
        case .waiting(_, let cause)?, .blocked(let cause)?:
            lastFailure = cause
        case .online?: lastFailure = nil
        default: break
        }
    }
}

/// A sentence that stands above the composer for a moment.
private struct ThreadMessage: Equatable {
    var title: String
    var text: String?
    var isDone = false
}

private extension String {
    /// "APPROVE A COMMAND" as "Approve a command".
    var sentence: String { prefix(1) + dropFirst().lowercased() }
}

private extension SessionFeed {
    /// "Continue in a copy": opens the copy, or returns the sentence to show.
    func continueInCopy(_ model: AppModel) async -> String? {
        let (copy, failure) = await fork()
        if let copy { model.router.open(copy) }
        return failure
    }
}

/// A view that comes up from below with a fade. Only its picture moves: its place is taken at once, so the list above it moves once.
private struct Arrives: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isHere = false

    func body(content: Content) -> some View {
        content
            .opacity(isHere ? 1 : 0)
            .offset(y: isHere || reduceMotion ? 0 : Space.x32)
            .onAppear { withAnimation(.easeOut(duration: Motion.cardIn)) { isHere = true } }
    }
}

/// What a thread tells without being looked at: haptics and VoiceOver, when a request arrives and when a run ends.
private struct ThreadSignals: ViewModifier {
    let feed: SessionFeed
    let agentName: String

    func body(content: Content) -> some View {
        let request = feed.openRequests.first
        content
            .sensoryFeedback(trigger: request?.id) { _, new in new == nil ? nil : .warning }
            .sensoryFeedback(trigger: feed.turnRunning) { _, isRunning in
                switch isRunning ? nil : feed.summary.lastTurn?.state {
                case .completed?: .success
                case .failed?: .error
                default: nil
                }
            }
            .onChange(of: request?.id) { if let request { Announce.say(request.isQuestion ? "\(agentName) has a question" : "\(agentName) needs approval") } }
            .onChange(of: feed.turnRunning) { _, isRunning in
                switch isRunning ? nil : feed.summary.lastTurn?.state {
                case .completed?: Announce.say("Finished")
                case .failed?: Announce.say("Failed")
                case .interrupted?: Announce.say("Stopped")
                default: break
                }
            }
    }
}

// MARK: - The header's buttons

/// Opens and closes the changes of the folder or of the newest run, with the number of files.
private struct ChangesButton: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model

    var body: some View {
        if let changes = ThreadRules.changes(git: feed.git, rows: feed.rows) {
            Button {
                if model.router.changes != nil { model.router.closeChanges() } else { model.router.showChanges(feed.ref, scope: changes.scope) }
            } label: {
                HStack(spacing: Space.x4) {
                    Image(systemName: "plus.forwardslash.minus")
                    if changes.count > 0 { Text(verbatim: "\(changes.count)").font(CxFont.labelStrong).monospacedDigit() }
                }
            }
            .keyboardShortcut("d", modifiers: [.command, .shift])
            .accessibilityLabel(changes.count > 0 ? "Changes, \(Wording.count(changes.count, "file"))" : "Changes")
        }
    }
}

/// What a person can do to the whole session.
private struct ThreadMenu: View {
    let feed: SessionFeed
    /// Where the sentence of an action that was refused goes.
    @Binding var message: ThreadMessage?
    @Environment(AppModel.self) private var model
    @State private var isRenaming = false
    @State private var title = ""
    @State private var asksToDelete = false

    var body: some View {
        let can = feed.head.can, store = model.computer(feed.ref.computer), isPinned = model.pins.isPinned(feed.ref)
        Menu("More", systemImage: "ellipsis") {
            if can.rename {
                Button("Rename", systemImage: "pencil") {
                    title = feed.summary.title
                    isRenaming = true
                }
            }
            Button("Options", systemImage: "slider.horizontal.3") { model.router.present(.options(feed.ref)) }
            Button(isPinned ? "Unpin" : "Pin", systemImage: isPinned ? "pin.slash" : "pin") { model.pins.toggle(feed.ref) }
            if store?.has(.preview) == true { Button("Web preview…", systemImage: "safari") { model.router.present(.preview(feed.ref.computer)) } }
            if can.fork { Button("Continue in a copy", systemImage: "doc.on.doc") { Task { say(await feed.continueInCopy(model)) } } }
            if can.release { Button("Hand back to the terminal", systemImage: "terminal") { Task { await release() } } }
            Divider()
            Button(feed.summary.archived ? "Unarchive" : "Archive", systemImage: "archivebox") { Task { await archive() } }
            if can.delete, store?.agent(feed.summary.agentID)?.canDelete != false {
                Button("Delete", systemImage: "trash", role: .destructive) { asksToDelete = true }
            }
        }
        .alert("Rename session", isPresented: $isRenaming) {
            TextField("Title", text: $title)
            Button("Rename") {
                let name = title.trimmingCharacters(in: .whitespacesAndNewlines)
                if !name.isEmpty, name != feed.summary.title { Task { say(await feed.change(.rename(name))) } }
            }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog("Delete this session?", isPresented: $asksToDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { Task { await delete() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(HomeRules.deletes(on: store?.computer.name ?? "the computer", unsent: model.outbox.waiting(for: feed.ref).count))
        }
    }

    private func archive() async {
        let archives = !feed.summary.archived, refusal = await feed.change(.archive(archives))
        if refusal == nil, archives { leave() }
        say(refusal)
    }

    private func delete() async {
        let refusal = await feed.delete()
        if refusal == nil { leave() }
        say(refusal)
    }

    /// Back to the list, unless another session was opened in the meantime.
    private func leave() { if model.router.selectedSession == feed.ref { model.router.popToRoot(.sessions) } }

    private func release() async {
        if let refusal = await feed.release() { say(refusal) } else { message = ThreadMessage(title: "Handed back", text: "Continue in the terminal.", isDone: true) }
    }

    private func say(_ refusal: String?) { if let refusal { message = ThreadMessage(title: refusal) } }
}

// MARK: - The bottom stack

/// "Task 4 of 5" and the task. Opens the plan.
private struct TaskChip: View {
    let task: (number: Int, total: Int, text: String)
    let action: () -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x6) {
                Image(systemName: "checklist").font(CxFont.body).accessibilityHidden(true)
                Text("Task \(task.number) of \(task.total)").font(CxFont.label).fontWeight(.medium).monospacedDigit().layoutPriority(1)
                Text(verbatim: "·").font(CxFont.label).foregroundStyle(cx.textMuted).accessibilityHidden(true)
                Text(verbatim: task.text).font(CxFont.label).foregroundStyle(cx.textMuted)
            }
            .lineLimit(1)
            .foregroundStyle(cx.textPrimary)
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 34)
            .cxGlass(in: Capsule(), interactive: true)
            // 44 to the finger without taking more room in the stack.
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .padding(.vertical, -5)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the plan")
    }
}

/// A banner of a thread: glass above the composer (UI spec 5.9).
struct BannerBar: View {
    let symbol: String
    var tone = Pill.Tone.attention
    let title: String
    var text: String?
    var textIsCode = false
    var button: String?
    var action: () -> Void = {}
    /// A text button beside the button.
    var second: String?
    var secondAction: () -> Void = {}
    /// A card in a list, not glass over it.
    var isCard = false
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        let layout = largeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x10))
        layout {
            HStack(alignment: .top, spacing: Space.x10) {
                Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(tone == .done ? cx.done : tone == .failed ? cx.failed : cx.attention).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text(verbatim: title).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary)
                    if let text, !text.isEmpty {
                        if textIsCode { Text(verbatim: text).cxMonoSmall().foregroundStyle(cx.textSecondary) } else { Text(verbatim: text).font(CxFont.label).foregroundStyle(cx.textSecondary).monospacedDigit() }
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .accessibilityElement(children: .combine)
            if button != nil || second != nil {
                HStack(spacing: Space.x10) {
                    if let second { Button(second, action: secondAction).buttonStyle(.plain).font(CxFont.label).foregroundStyle(cx.accent).frame(minHeight: 44) }
                    if let button { Button(button, action: action).buttonStyle(CxButtonStyle(kind: .secondary, small: true)).lineLimit(1) }
                }
                .fixedSize()
            }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.x14)
        .modifier(BannerSurface(isCard: isCard))
    }
}

private struct BannerSurface: ViewModifier {
    let isCard: Bool

    func body(content: Content) -> some View {
        if isCard { content.cxCard(radius: Radius.card) } else { content.cxGlass(in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous)) }
    }
}

extension BannerBar {
    /// What an action came to: done, or refused.
    init(_ isDone: Bool, title: String, text: String?, isCard: Bool = false) {
        self.init(symbol: isDone ? "checkmark.circle.fill" : "exclamationmark.triangle.fill", tone: isDone ? .done : .failed, title: title, text: text, isCard: isCard)
    }
}

/// In the composer's place when the computer has no such session any more.
private struct GoneBar: View {
    let computer: String
    let close: () -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        let copy = Wording.failure(BridgeError(.sessionGone), computer: computer)
        HStack(spacing: Space.x10) {
            Text(copy.text).font(CxFont.label).foregroundStyle(cx.textSecondary).frame(maxWidth: .infinity, alignment: .leading)
            Button(copy.action.label ?? "Close", action: close).buttonStyle(CxButtonStyle(kind: .secondary, small: true))
        }
        .padding(Space.x12)
        .cxCard(radius: Radius.card)
    }
}

// MARK: - A thread without rows

/// What stands in an empty thread: the shapes of a conversation while it loads, or why there is none.
private struct ThreadPlaceholder: View {
    let feed: SessionFeed
    let open: () async -> Void
    let act: (FailureCopy) -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        ZStack {
            if feed.rows.isEmpty {
                switch feed.load {
                case .loading: ThreadSkeleton()
                case .failed(let copy):
                    EmptyState(title: copy.text, message: copy.detail ?? "") {
                        Button(ThreadRules.keepsAction(copy) ? copy.action.label ?? "Try again" : "Try again") { act(copy) }.buttonStyle(CxButtonStyle(small: true))
                    }
                    .multilineTextAlignment(.center)
                case .live:
                    if case .unavailable(let message) = feed.head.history {
                        NoticeLine(text: message, level: .warning, retryAt: nil).padding(Space.page).frame(maxHeight: .infinity, alignment: .top)
                    }
                case .idle, .saved, .gone: EmptyView()
                }
            }
        }
    }
}

/// One bubble, a fold bar and three lines, after 0.3 s: a thread that opens at once never shows them.
private struct ThreadSkeleton: View {
    @Environment(\.cx) private var cx
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isShown = false
    @State private var isDim = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x20) {
            RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous).fill(cx.bgRaised).frame(width: 220, height: 56).frame(maxWidth: .infinity, alignment: .trailing)
            Skeleton(fraction: 0.5, height: 14)
            VStack(spacing: Space.x12) {
                Skeleton(fraction: 0.95, height: 10)
                Skeleton(fraction: 0.85, height: 10)
                Skeleton(fraction: 0.6, height: 10)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.page)
        .padding(.top, Space.x20)
        .frame(maxWidth: 720)
        .opacity(isShown ? (isDim ? 0.5 : 1) : 0)
        .animation(reduceMotion ? nil : .easeInOut(duration: Motion.shimmer).repeatForever(autoreverses: true), value: isDim)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading")
        .task {
            try? await Task.sleep(for: .seconds(0.3))
            guard !Task.isCancelled else { return }
            isShown = true
            isDim = !reduceMotion
        }
    }
}
