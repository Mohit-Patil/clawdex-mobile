import ClawdexKit
import SwiftUI

/// New session: computer, project and agent, recent projects, saved prompts and the first message.
/// UI spec: 6.7 New session. The three arguments preselect a computer, a folder and a text; nil means "what was used last".
/// What it shows and what it sends are one value, `NewSessionForm`.
struct NewSessionSheet: View {
    let computer: ComputerID?
    let cwd: String?
    let text: String?
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    /// Nil until the person picked something.
    @State private var picked: NewSessionChoice?
    @State private var composer = ComposerModel()
    /// What the computer last answered instead of the agent's options, and for which agent and folder.
    @State private var refusal: Refusal?
    /// Counts up to ask for the options once more.
    @State private var attempt = 0
    @State private var step: Step?
    @State private var asksToDiscard = false
    @State private var isSending = false
    /// A sentence over the composer: the message or the trust was refused.
    @State private var sentence: String?
    @FocusState private var isWriting: Bool
    /// The keyboard comes by itself only once. Under a screen that goes away it would cover the composer: the bar does not follow it then.
    @State private var wasShown = false

    private enum Step: Hashable { case options, folders, elsewhere, prompts }
    private struct Place: Hashable { var computer: ComputerID, agent: AgentID?, cwd: String? }
    private struct Refusal { var place: Place, copy: FailureCopy }
    private struct Load: Hashable { var place: Place, isOnline: Bool, attempt: Int }

    var body: some View {
        NavigationStack {
            ZStack {
                if let form { content(form) } else {
                    EmptyState(title: "Pair a computer to start", message: "Clawdex runs agents on your own computer.") {
                        Button("Scan QR code") { model.router.show(.pairing(.scan)) }.buttonStyle(CxButtonStyle(small: true))
                    }
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(AccessID.newSessionSheet)
            .background(cx.bgSheet)
            .navigationTitle("New session")
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Close", systemImage: "xmark") { if composer.hasDraft { asksToDiscard = true } else { dismiss() } }
                        .confirmationDialog("Discard what you typed?", isPresented: $asksToDiscard, titleVisibility: .visible) {
                            Button("Discard", role: .destructive) {
                                composer.restore(text: "", attachments: [])
                                dismiss()
                            }
                            Button("Keep editing", role: .cancel) {}
                        }
                }
            }
            .navigationDestination(item: $step) { step in if let form { destination(step, form) } }
        }
        .presentationDetents([.large])
        .presentationBackground(cx.bgSheet)
        .interactiveDismissDisabled(composer.hasDraft || isSending)
        .onAppear { model.wireNewSession(composer, text: text) }
        .onDisappear { Task { await composer.left() } }
    }

    private var choice: NewSessionChoice {
        get { picked ?? NewSessionChoice(computer: computer, cwd: cwd) }
        nonmutating set { picked = newValue }
    }

    private var form: NewSessionForm? {
        guard let form = NewSessionForm(choice, in: model) else { return nil }
        guard let refusal, refusal.place == place(form) else { return form }
        return NewSessionForm(choice, in: model, failure: refusal.copy)
    }

    private func place(_ form: NewSessionForm) -> Place { Place(computer: form.store.id, agent: form.agent?.id, cwd: form.cwd) }

    private func content(_ form: NewSessionForm) -> some View {
        let place = place(form)
        return ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                NewSessionCard(form: form, choice: Binding(get: { choice }, set: { choice = $0 }), openFolders: { step = .folders }, openOptions: { step = .options })
                    .padding(.top, Space.x8)
                if let note = form.modeNote { line(note.text, note.isWarning ? cx.attention : cx.textSecondary) }
                footer(form)
                recentProjects(form)
                startWith(form)
            }
            .padding(.bottom, Space.x24)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaBar(edge: .bottom) {
            VStack(alignment: .leading, spacing: Space.x8) {
                if let sentence { line(sentence, cx.failed) }
                NewSessionComposer(form: form, composer: composer, isSending: isSending, focus: $isWriting, openPrompts: { step = .prompts }) { send(form) }
                if let note = form.offlineNote { Text(note).font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity) }
            }
            .padding(.horizontal, Space.floating)
            .padding(.bottom, Space.x8)
        }
        .onAppear {
            if !wasShown { isWriting = true }
            wasShown = true
        }
        .onChange(of: step) { if step != nil { isWriting = false } }
        .onChange(of: composer.text) { sentence = nil }
        .task(id: place) {
            let store = form.store, agent = form.agent?.id, cwd = form.cwd ?? ""
            store.wire(composer, cwd: cwd) { [weak store] in agent.flatMap { store?.controls(agent: $0, cwd: cwd) }?.commands ?? [] }
        }
        .task(id: Load(place: place, isOnline: form.store.isOnline, attempt: attempt)) {
            guard form.store.isOnline, let agent = form.agent, agent.isUsable, let cwd = form.cwd else { return }
            let copy = await form.store.loadControls(agent: agent.id, cwd: cwd)
            if !Task.isCancelled { refusal = copy.map { Refusal(place: place, copy: $0) } }
        }
    }

    private func line(_ text: String, _ colour: Color) -> some View {
        Text(verbatim: text).font(CxFont.label).foregroundStyle(colour).padding(.top, Space.x8).padding(.horizontal, 30)
    }

    // MARK: - Under the card

    @ViewBuilder private func footer(_ form: NewSessionForm) -> some View {
        switch form.footer {
        case .account(let text): line(text, cx.textMuted)
        case .noAgent(let text):
            line(text, cx.textMuted)
            Button("Open computer") {
                model.router.closeSheets()
                model.router.tab = .computers
                model.router.computersPath = [.computer(form.store.id)]
            }
            .buttonStyle(.plain).font(CxFont.row).foregroundStyle(cx.accent).frame(minHeight: 44).padding(.horizontal, 30)
        case .agent(let button?):
            Button(button) {
                guard let agent = form.agent else { return }
                model.router.present(agent.state == .signedOut ? .signIn(form.store.id, agent.id) : .agentProblem(form.store.id, agent.id))
            }
            .buttonStyle(CxButtonStyle(small: true)).frame(minHeight: 44).padding(.top, Space.x8).padding(.horizontal, Space.page)
        case .agent(nil): EmptyView()
        case .failure(let copy) where copy.action == .trustFolder: TrustCard(copy: copy) { await trust(form) }
        case .failure(let copy):
            line(copy.text, cx.failed)
            Button(copy.action == .chooseFolder ? "Choose folder" : "Retry") { if copy.action == .chooseFolder { step = .folders } else { attempt += 1 } }
                .buttonStyle(.plain).font(CxFont.row).foregroundStyle(cx.accent).frame(minHeight: 44).padding(.horizontal, 30)
        }
    }

    private func trust(_ form: NewSessionForm) async {
        guard let agent = form.agent, let cwd = form.cwd else { return }
        sentence = await model.trustFolder(agent: agent.id, cwd: cwd, on: form.store.id) { attempt += 1 }
    }

    // MARK: - Recent projects, Start with

    private func title(_ text: String) -> some View {
        Text(text).font(CxFont.labelStrong).foregroundStyle(cx.textMuted).padding(.top, 22).padding(.bottom, Space.x4).padding(.horizontal, 30).accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private func recentProjects(_ form: NewSessionForm) -> some View {
        let pinned = model.settings.value.pinnedFolders
        title("Recent projects")
        FlowLayout(spacing: Space.x8) {
            ForEach(HomeRules.projects(NewSessionRules.recent(on: form.store, pinned: pinned, chosen: form.cwd)), id: \.path) { folder in
                let isChosen = folder.path == form.cwd, isPinned = pinned.contains(folder.path)
                Button { choice.cwd = folder.path } label: {
                    Chip(text: folder.name, isOn: isChosen, isCode: true) {
                        if isChosen { Image(systemName: "folder.fill").font(CxFont.label) } else if isPinned { Image(systemName: "pin").font(CxFont.label) }
                    }
                }
                .buttonStyle(.plain)
                .contextMenu { PinFolderButton(path: folder.path) }
                .accessibilityLabel(Text(verbatim: Wording.spokenPath(folder.path)))
                .accessibilityAddTraits(isChosen ? .isSelected : [])
            }
            Button { step = .folders } label: { Chip(text: "Other folder…", isOutlined: true) { Image(systemName: "plus").font(CxFont.label) } }.buttonStyle(.plain)
        }
        .padding(.horizontal, Space.page)
    }

    @ViewBuilder private func startWith(_ form: NewSessionForm) -> some View {
        let prompts = model.prompts.starters, elsewhere = HomeSections.startedElsewhere(form.store.sessions, now: model.env.now())
        if !prompts.isEmpty || !elsewhere.isEmpty {
            title("Start with")
            GroupedCard {
                ForEach(prompts) { prompt in
                    if prompt.id != prompts.first?.id { hairline }
                    Button {
                        insert(prompt)
                        isWriting = true
                    } label: { StartRow(symbol: "bookmark", title: prompt.title, trailing: "arrow.up.right") }
                        .buttonStyle(.plain)
                }
                if !elsewhere.isEmpty {
                    if !prompts.isEmpty { hairline }
                    Button { step = .elsewhere } label: {
                        StartRow(symbol: "clock.arrow.circlepath", title: "Pick up a session from the terminal",
                                 subtitle: NewSessionRules.elsewhere(elsewhere.count, computer: form.store.computer.name), trailing: "chevron.right")
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func insert(_ prompt: SavedPrompt) {
        composer.text = composer.hasDraft ? composer.text + "\n" + prompt.text : prompt.text
    }

    private var hairline: some View { cx.separator.frame(height: 0.5).padding(.leading, 56) }

    // MARK: - Pushed screens

    @ViewBuilder private func destination(_ step: Step, _ form: NewSessionForm) -> some View {
        switch step {
        case .folders:
            FolderPickerScreen(store: form.store, start: form.cwd) { path in
                choice.cwd = path
                self.step = nil
            }
        case .options:
            ScrollView {
                if let controls = form.controls {
                    OptionGroups(controls: controls, agentName: form.agent?.name ?? "The agent", computerName: form.store.computer.name, values: form.values) { id, value in
                        choice.options[id] = value
                        form.remember(id, value, in: &model.settings.value)
                    }
                    .padding(.vertical, Space.x16)
                }
            }
            .background(cx.bgSheet)
            .navigationTitle("Options")
            .toolbarTitleDisplayMode(.inline)
        case .elsewhere: ElsewhereList(store: form.store)
        case .prompts:
            PromptsScreen(insertInto: nil) { prompt in
                self.step = nil
                insert(prompt)
            }
        }
    }

    private func send(_ form: NewSessionForm) {
        guard let plan = form.plan, composer.hasDraft, !isSending else { return }
        isSending = true
        model.settings.value.lastComputer = form.store.id
        model.settings.value.lastAgent = plan.agent
        let message = composer.take()
        Task {
            // A session that started closes this sheet and is on screen.
            if await model.startSession(on: form.store.id, plan: plan, text: message.text, attachments: message.attachments) == nil {
                composer.restore(text: message.text, attachments: message.attachments)
                sentence = model.banner?.title
            }
            isSending = false
        }
    }
}

/// "Pin" or "Unpin" for a folder.
struct PinFolderButton: View {
    let path: String
    @Environment(AppModel.self) private var model

    var body: some View {
        let isPinned = model.settings.value.pinnedFolders.contains(path)
        Button(isPinned ? "Unpin" : "Pin", systemImage: isPinned ? "pin.slash" : "pin") {
            model.settings.value.pinnedFolders = NewSessionRules.togglingPin(path, in: model.settings.value.pinnedFolders)
        }
    }
}

// MARK: - The card

/// Computer, project and agent, each a menu.
private struct NewSessionCard: View {
    let form: NewSessionForm
    @Binding var choice: NewSessionChoice
    let openFolders: () -> Void
    let openOptions: () -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let store = form.store
        GroupedCard {
            Menu {
                ForEach(model.computers) { other in
                    Button { choice.pick(other.id) } label: {
                        Text(verbatim: other.computer.name)
                        Text(HomeRules.state(other.link, savedAt: other.savedAt.map(model.clock)))
                        if other.id == store.id { Image(systemName: "checkmark") }
                    }
                }
            } label: {
                let network = store.computer.endpoints.max { ($0.lastConnectedAt ?? .distantPast) < ($1.lastConnectedAt ?? .distantPast) }?.network
                FormRow(title: "Computer", value: store.computer.name, dot: store.isOnline ? cx.done : cx.textFaint) { SymbolTile(symbol: "desktopcomputer") } detail: {
                    Text(NewSessionRules.connection(store.link, network: network)).foregroundStyle(cx.textMuted)
                }
            }
            hairline
            Menu {
                ForEach(HomeRules.projects(NewSessionRules.recent(on: store, pinned: model.settings.value.pinnedFolders, chosen: form.cwd)), id: \.path) { folder in
                    Button { choice.cwd = folder.path } label: {
                        Text(verbatim: folder.name)
                        Text(verbatim: ThreadRules.shortPath(folder.path))
                        if folder.path == form.cwd { Image(systemName: "checkmark") }
                    }
                }
                Divider()
                Button("Other folder…", systemImage: "plus", action: openFolders)
            } label: {
                FormRow(title: "Project", value: form.cwd.map(Project.name(ofPath:)) ?? "", valueIsCode: true) { SymbolTile(symbol: "folder") } detail: {
                    Text(verbatim: form.cwd.map(ThreadRules.shortPath) ?? "Choose a folder").cxMonoSmall().foregroundStyle(cx.textMuted).lineLimit(1).truncationMode(.middle)
                }
            }
            hairline
            Menu {
                ForEach(store.agents) { agent in
                    Button { choice.pick(agent.id) } label: {
                        Text(verbatim: agent.name)
                        if let state = NewSessionRules.state(agent) { Text(state) }
                        if agent.id == form.agent?.id { Image(systemName: "checkmark") }
                    }
                    .disabled(!NewSessionRules.canPick(agent))
                }
                Divider()
                Button("Options…", systemImage: "slider.horizontal.3", action: openOptions).disabled(form.controls?.options.isEmpty != false)
            } label: {
                FormRow(title: "Agent", value: form.agent?.name ?? "None") {
                    if let agent = form.agent { AgentTile(badge: agent.badge, side: 30) } else { SymbolTile(symbol: "sparkle") }
                } detail: { agentLine }
            }
        }
        .buttonStyle(.plain)
    }

    private var hairline: some View { cx.separator.frame(height: 0.5).padding(.leading, 56) }

    @ViewBuilder private var agentLine: some View {
        if let agent = form.agent, let state = NewSessionRules.state(agent) {
            Text(state).foregroundStyle(cx.attention)
        } else if let note = form.laterNote {
            Text(note).foregroundStyle(cx.textMuted)
        } else if form.isLoading {
            Skeleton(fraction: 1, height: 10).frame(width: 120).padding(.vertical, Space.x4).cxShimmer()
        } else if let mode = form.mode, mode.access == .full {
            let mark = Text("\(Image(systemName: "exclamationmark.triangle.fill")) \(mode.name)").foregroundStyle(cx.attention)
            Text("\(form.details.map { $0 + " · " }.joined())\(mark)").foregroundStyle(cx.textMuted)
        } else {
            Text(verbatim: (form.details + [form.mode?.name].compactMap { $0 }).joined(separator: " · ")).foregroundStyle(cx.textMuted)
        }
    }
}

/// A row of the card: what it sets, what is set, and a second line about it.
private struct FormRow<Tile: View, Detail: View>: View {
    let title: String
    let value: String
    var valueIsCode = false
    var dot: Color?
    @ViewBuilder var tile: Tile
    @ViewBuilder var detail: Detail
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        HStack(spacing: Space.x12) {
            tile
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(title).font(CxFont.row).foregroundStyle(cx.textPrimary)
                if largeText { shownValue }
                detail.font(CxFont.label).multilineTextAlignment(.leading)
            }
            Spacer(minLength: Space.x8)
            if !largeText { shownValue }
            Image(systemName: "chevron.up.chevron.down").font(.system(size: 12, weight: .semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true)
        }
        .padding(.vertical, Space.x8)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    private var shownValue: some View {
        HStack(spacing: Space.x6) {
            if let dot { Circle().fill(dot).frame(width: 8, height: 8).accessibilityHidden(true) }
            if valueIsCode { Text(verbatim: value).cxMonoSmall() } else { Text(verbatim: value).font(CxFont.row) }
        }
        .foregroundStyle(cx.textSecondary)
        .lineLimit(1)
    }
}

private struct StartRow: View {
    let symbol: String
    let title: String
    var subtitle: String?
    let trailing: String
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: 0) {
            GroupedRow(symbol: symbol, title: title, subtitle: subtitle)
            Image(systemName: trailing).font(.system(size: 13, weight: .semibold)).foregroundStyle(cx.textFaint).padding(.trailing, Space.x14).accessibilityHidden(true)
        }
        .multilineTextAlignment(.leading)
        .contentShape(.rect)
    }
}

/// The folder has settings of its own that the agent does not trust yet.
private struct TrustCard: View {
    let copy: FailureCopy
    let trust: () async -> Void
    @Environment(\.cx) private var cx
    @State private var isBusy = false

    var body: some View {
        HStack(alignment: .top, spacing: Space.x10) {
            Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 20)).foregroundStyle(cx.attention).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.x8) {
                Text(verbatim: copy.text).font(CxFont.label).foregroundStyle(cx.textPrimary)
                if let detail = copy.detail { Text(verbatim: detail).font(CxFont.label).foregroundStyle(cx.textMuted) }
                Button(copy.action.label ?? "") {
                    isBusy = true
                    Task {
                        await trust()
                        isBusy = false
                    }
                }
                .buttonStyle(CxButtonStyle(small: true))
                .disabled(isBusy)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.x14)
        .cxCard(radius: Radius.group)
        .padding(.top, Space.x12)
        .padding(.horizontal, Space.page)
    }
}

// MARK: - The composer

private struct NewSessionComposer: View {
    let form: NewSessionForm
    let composer: ComposerModel
    let isSending: Bool
    let focus: FocusState<Bool>.Binding
    let openPrompts: () -> Void
    let send: () -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @State private var note: String?

    var body: some View {
        @Bindable var composer = composer
        VStack(alignment: .leading, spacing: Space.x8) {
            SuggestionList(composer: composer, commands: form.controls?.commands ?? [])
            VStack(alignment: .leading, spacing: Space.x8) {
                AttachmentStrip(composer: composer)
                TextField(text: $composer.text, axis: .vertical) { Text(verbatim: form.placeholder).foregroundStyle(cx.textMuted) }
                    .lineLimit(1...(largeText ? ComposerRules.maxLinesLargeText : ComposerRules.maxLines))
                    .font(CxFont.body)
                    .foregroundStyle(cx.textPrimary)
                    .textInputAutocapitalization(.sentences)
                    .focused(focus)
                    .accessibilityIdentifier(AccessID.composerField)
                    .frame(minHeight: 52, alignment: .topLeading)
                controls
            }
            .padding(.top, Space.x16)
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x6)
            .padding(.bottom, Space.x2)
            .contentShape(.rect)
            .onTapGesture { focus.wrappedValue = true }
            .cxGlass(in: RoundedRectangle(cornerRadius: Radius.pane, style: .continuous))
            if let sentence = composer.notice ?? note { Text(verbatim: sentence).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, Space.x16) }
        }
        .onChange(of: composer.voice) { _, voice in if case .failed(let sentence) = voice { note = sentence } }
        .onChange(of: composer.text) { note = nil }
        .sensoryFeedback(.impact(weight: .light), trigger: isSending) { _, sending in sending }
    }

    @ViewBuilder private var controls: some View {
        HStack(spacing: 0) {
            switch composer.voice {
            case .recording(let since):
                TimelineView(.periodic(from: since, by: 1)) { _ in
                    HStack(spacing: Space.x8) {
                        Image(systemName: "waveform").foregroundStyle(cx.accent).accessibilityHidden(true)
                        Text(Wording.recording(model.env.now().timeIntervalSince(since))).cxMonoSmall().monospacedDigit().foregroundStyle(cx.textPrimary)
                    }
                }
                Spacer(minLength: Space.x8)
                Button { Task { await composer.cancelVoice() } } label: { glyph("xmark") }.accessibilityLabel("Cancel")
                Button { Task { await composer.finishVoice() } } label: { glyph("checkmark", isFilled: true) }.accessibilityLabel("Done")
            case .transcribing:
                CxRing().frame(width: 16, height: 16)
                Text("Transcribing…").font(CxFont.body).foregroundStyle(cx.textMuted).padding(.leading, Space.x8)
                Spacer(minLength: 0)
            case .idle, .failed: buttons
            }
        }
        .buttonStyle(.plain)
        .frame(minHeight: 44)
    }

    @ViewBuilder private var buttons: some View {
        let offersVoice = form.store.has(.voice) && form.store.isOnline
        AttachMenu(composer: composer, takesImages: form.agent?.canAttachImages ?? true,
                   record: offersVoice && largeText ? { Task { await composer.startVoice() } } : nil, openPrompts: openPrompts, onRefusal: { note = $0 }) { glyph("plus") }
            .accessibilityLabel("Add")
            .padding(.leading, -Space.x10)
        Button {
            composer.text += (composer.text.isEmpty || composer.text.last?.isWhitespace == true ? "" : " ") + "@"
            focus.wrappedValue = true
        } label: { glyph("at") }
            .accessibilityLabel("Mention a file")
        Spacer(minLength: Space.x8)
        if offersVoice, !largeText { Button { Task { await composer.startVoice() } } label: { glyph("mic") }.accessibilityLabel("Record a voice message") }
        let canSend = composer.hasDraft && composer.notice == nil && form.plan != nil && !isSending
        Button(action: send) {
            Image(systemName: form.store.isOnline ? "arrow.up" : "clock").font(.system(size: 17, weight: .semibold))
                .foregroundStyle(!canSend ? cx.textFaint : form.store.isOnline ? cx.onProminent : cx.textPrimary)
                .frame(width: 34, height: 34)
                .background(canSend && form.store.isOnline ? cx.prominent : cx.bgRaised, in: .circle)
                .frame(width: 44, height: 44)
                .contentShape(.rect)
        }
        .disabled(!canSend)
        .keyboardShortcut(.return, modifiers: .command)
        .accessibilityLabel(form.store.isOnline ? "Start session" : "Queue session")
        .accessibilityIdentifier(AccessID.composerSend)
    }

    private func glyph(_ symbol: String, isFilled: Bool = false) -> some View {
        Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(isFilled ? cx.onProminent : cx.textSecondary)
            .frame(width: 34, height: 34).background(isFilled ? cx.prominent : .clear, in: .circle)
            .frame(width: 44, height: 44).contentShape(.rect)
    }
}

// MARK: - Sessions from the terminal

private struct ElsewhereList: View {
    let store: ComputerStore
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let sessions = HomeSections.startedElsewhere(store.sessions, now: model.env.now())
        ScrollView {
            GroupedCard {
                ForEach(sessions) { session in
                    if session.id != sessions.first?.id { cx.separator.frame(height: 0.5).padding(.leading, Space.x14) }
                    Button { model.router.open(SessionRef(computer: store.id, session: session.id)) } label: {
                        GroupedRow(title: session.displayTitle, subtitle: session.projectName, value: Wording.age(of: session.lastActivityAt, now: model.env.now(), calendar: model.env.calendar))
                            .multilineTextAlignment(.leading)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.vertical, Space.x16)
        }
        .background(cx.bgSheet)
        .navigationTitle("From the terminal")
        .toolbarTitleDisplayMode(.inline)
    }
}
