import ClawdexKit
import SwiftUI

/// Changes: every changed file as a section with its diff. Pushed over the thread on a phone and in two panes, the
/// inspector in three panes.
/// UI spec: 5.12 Diff and 6.4 Changes. Rules: `ChangesRules` in the package.
struct ChangesScreen: View {
    let store: ChangesStore
    /// The file to scroll to when the screen opens.
    let focus: String?

    var body: some View {
        // The inspector stays when its route changes: what was chosen for one list does not go to the next.
        ChangesView(opened: store, focus: focus).id("\(store.ref) \(store.scope)")
    }
}

private struct ChangesView: View {
    let opened: ChangesStore
    let focus: String?
    /// The scope chosen in the chip. Nil: the one the screen was opened with.
    @State private var scope: ChangeScope?
    /// The focused file is on screen. Before that no patch is read: lines that arrive above it would push it away.
    @State private var isPlaced = false
    /// The files whose header has reached the top edge; the last one is in view.
    @State private var passed: Set<String> = []
    /// Where a tap on a file, or on previous and next, wants to go.
    @State private var jump: Jump?
    @State private var asks: Question?
    @State private var isAsking = false
    @Environment(AppModel.self) private var model
    @Environment(\.shellLayout) private var layout
    @Environment(\.isLargeText) private var isLargeText
    @Environment(\.cx) private var cx

    private struct Jump: Equatable {
        var path: String
        var count: Int
    }
    private enum Question: Equatable { case push, discard(ChangedFile) }

    var body: some View {
        ScrollViewReader { proxy in
            list
                .accessibilityIdentifier(AccessID.changesList)
                .overlay { placeholder }
                .safeAreaBar(edge: .top) { top }
                .safeAreaBar(edge: .bottom) { bottom }
                .task(id: Jump(path: focus ?? "", count: store.load == .loaded ? 1 : 0)) {
                    guard store.load == .loaded else { return }
                    if let focus, let path = ChangesRules.file(focus, in: store.files) {
                        if store.files.first(where: { $0.id == path })?.isFolded == true { store.toggleFold(path) }
                        proxy.scrollTo(Self.start(path), anchor: .top)
                        passed = [path]
                    }
                    isPlaced = true
                }
                .onChange(of: jump) { _, jump in
                    guard let jump else { return }
                    withAnimation { proxy.scrollTo(Self.start(jump.path), anchor: .top) }
                }
        }
        .background(surface)
        .modifier(ChangesHeader(title: "Changes", subtitle: subtitle, isPane: isPane, buttons: { headerButtons }, pane: { paneHeader }))
        .confirmationDialog(question.title, isPresented: $isAsking, titleVisibility: .visible) {
            switch asks {
            case .push?: Button("Push") { Task { await store.push() } }
            case .discard(let file)?: Button("Discard", role: .destructive) { Task { await store.discard(file.path) } }
            case nil: EmptyView()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            if let text = question.text { Text(verbatim: text) }
        }
        .task(id: store.scope) {
            store.clearResult()
            await store.reload()
        }
        .task(id: git) { await store.follow(git) }
        .onChange(of: isOnline) { _, isOnline in if isOnline { Task { await store.reload() } } }
        .task(id: store.lastResult) {
            guard store.lastResult != nil else { return }
            try? await Task.sleep(for: .seconds(3))
            if !Task.isCancelled { store.clearResult() }
        }
    }

    // MARK: What it shows

    /// Each scope has its own store: the commit sheet and the thread's button always mean the uncommitted one.
    private var store: ChangesStore { scope.map { model.changes(opened.ref, scope: $0) } ?? opened }
    private var feed: SessionFeed? { model.feed(opened.ref) }
    private var git: ChangeSet? { feed?.git }
    private var isOnline: Bool { feed?.isOnline ?? false }
    private var isPane: Bool { if case .threePane = layout { true } else { false } }
    private var surface: Color { isPane ? cx.bgSheet : cx.bgScreen }
    private var isUncommitted: Bool { store.scope == .uncommitted }
    /// The run "This run" stands for: the one the screen was opened with, else the newest that changed files.
    private var run: ChangeScope? {
        if case .run = opened.scope { return opened.scope }
        return feed.flatMap { ThreadRules.changes(git: nil, rows: $0.rows)?.scope }.flatMap { $0 == .uncommitted ? nil : $0 }
    }
    private var subtitle: String {
        let project = feed?.summary.projectName ?? ""
        return store.files.isEmpty ? project : ChangesRules.subtitle(store.files.map(\.file), project: project)
    }
    private var place: Int { store.files.lastIndex { passed.contains($0.id) } ?? 0 }

    // MARK: The list

    /// The row in front of a file's header: scrolled to the top edge, it leaves the header right under it.
    private static func start(_ path: String) -> String { "start:\(path)" }

    // A List, because it recycles rows: a diff can have thousands of lines. Headers stick while their file scrolls.
    private var list: some View {
        List {
            if let first = store.files.first { edge(first.id) }
            ForEach(Array(store.files.enumerated()), id: \.element.id) { index, file in
                Section {
                    if !file.isFolded {
                        DiffRows(content: file.body, path: file.file.path, tokens: file.tokens, showsLineNumbers: file.showsLineNumbers, isCut: file.isCut, surface: surface,
                                 ask: { line in feed?.ask(about: file.file.path, line: line) }, retry: { Task { await store.loadFile(file.id) } })
                    }
                    if index + 1 < store.files.count { edge(store.files[index + 1].id) }
                } header: {
                    header(file)
                }
            }
            if isUncommitted, let git, !store.files.isEmpty, let line = Wording.cutFiles(git) {
                Text(line).font(CxFont.label).foregroundStyle(cx.textMuted).padding(.vertical, Space.x12).padding(.horizontal, Space.page)
                    .modifier(PlainRow(background: surface))
            }
        }
        .listStyle(.plain)
        .listSectionSpacing(0)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 1)
        .refreshable { await store.reload() }
        .coordinateSpace(.named("changes"))
    }

    private func edge(_ path: String) -> some View {
        Rectangle().fill(cx.separator).frame(height: 0.5).accessibilityHidden(true).id(Self.start(path)).modifier(PlainRow(background: surface))
    }

    private func header(_ file: ChangesFileState) -> some View {
        let isWaiting = !file.isFolded && isPlaced && isOnline && (file.body == .notLoaded || file.body == .loading)
        return FileHeader(file: file, fold: { withAnimation(.easeOut(duration: Motion.fold)) { store.toggleFold(file.id) } },
                          view: { store.setViewed(file.id, !file.isViewed) })
            .background(surface)
            .contextMenu {
                Button("Copy path", systemImage: "doc.on.doc") { Clipboard.copy(file.file.path) }
                Button(file.isViewed ? "Mark as not viewed" : "Mark as viewed", systemImage: file.isViewed ? "circle" : "checkmark.circle") { store.setViewed(file.id, !file.isViewed) }
                if isUncommitted, isOnline { Button("Discard changes…", systemImage: "arrow.uturn.backward", role: .destructive) { ask(.discard(file.file)) } }
            }
            .listRowInsets(EdgeInsets())
            // Its own task: this one ends when the header leaves, and the patch should still arrive.
            .task(id: isWaiting) { if isWaiting { Task { await store.loadFile(file.id) } } }
            .onGeometryChange(for: Bool.self) { $0.frame(in: .named("changes")).minY < 24 } action: { hasPassed in
                if hasPassed { passed.insert(file.id) } else { passed.remove(file.id) }
            }
            .onDisappear { passed.remove(file.id) }
    }

    @ViewBuilder private var placeholder: some View {
        switch store.load {
        case .loaded where store.files.isEmpty:
            EmptyState(title: "No changes", message: isUncommitted ? "The working tree is clean." : "This run changed no files.") {
                if isUncommitted, let git, git.canPush, git.ahead > 0 {
                    Button(ChangesRules.pushLabel(git)) { ask(.push) }.buttonStyle(CxButtonStyle(small: true)).disabled(!isOnline)
                }
            }
        case .failed(ChangesRules.notARepository):
            EmptyState(title: ChangesRules.notARepository, message: run == nil ? "Git keeps no changes of this folder." : "Changes of a run still show under This run.") {}
        case .failed(let sentence):
            EmptyState(title: "Changes could not be read", message: sentence) {
                Button("Try again") { Task { await store.reload() } }.buttonStyle(CxButtonStyle(kind: .secondary, small: true))
            }
        case .loading where store.files.isEmpty, .idle where store.files.isEmpty:
            VStack(spacing: 0) {
                ForEach(0..<4, id: \.self) { index in
                    Skeleton(fraction: [0.7, 0.5, 0.62, 0.44][index]).padding(.horizontal, Space.page).frame(height: 46)
                }
                Spacer(minLength: 0)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Reading the changes")
        case .loaded, .loading, .idle: EmptyView()
        }
    }

    // MARK: The bars

    @ViewBuilder private var top: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            HStack(spacing: Space.x10) {
                scopeChip
                Spacer(minLength: Space.x8)
                if !store.files.isEmpty {
                    Text("\(store.viewedCount) of \(store.files.count) viewed").font(CxFont.label).monospacedDigit().foregroundStyle(cx.textMuted)
                    if !isLargeText {
                        Capsule().fill(cx.bgRaised).frame(width: 56, height: 4)
                            .overlay(alignment: .leading) { Capsule().fill(cx.done).frame(width: 56 * CGFloat(store.viewedCount) / CGFloat(store.files.count), height: 4) }
                            .accessibilityHidden(true)
                    }
                }
            }
            .frame(minHeight: 44)
            if let result = store.lastResult {
                HStack(spacing: Space.x6) {
                    Image(systemName: "checkmark").foregroundStyle(cx.done).accessibilityHidden(true)
                    Text(verbatim: result).foregroundStyle(cx.textSecondary)
                }
                .font(CxFont.label)
                .padding(.bottom, Space.x8)
                .onAppear { Announce.say(result) }
            }
            if let words = store.lastFailure { GitWords(words: words, close: { store.clearFailure() }).padding(.bottom, Space.x8) }
        }
        .padding(.horizontal, Space.page)
    }

    private var scopeChip: some View {
        Menu {
            Button("Uncommitted") { choose(.uncommitted) }
            if let run { Button("This run") { choose(run) } }
        } label: {
            HStack(spacing: Space.x6) {
                Image(systemName: "arrow.triangle.branch").font(CxFont.label)
                Text(isUncommitted ? "Uncommitted" : "This run").font(CxFont.label.weight(.medium)).lineLimit(1)
                Image(systemName: "chevron.down").font(CxFont.micro)
            }
            .foregroundStyle(cx.textSecondary)
            .padding(.horizontal, Space.x12)
            .frame(minHeight: 32)
            .background(cx.bgRaised, in: .capsule)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .accessibilityLabel("Shown changes")
        .accessibilityValue(isUncommitted ? "Uncommitted" : "This run")
    }

    private func choose(_ scope: ChangeScope) {
        guard scope != store.scope else { return }
        passed = []
        self.scope = scope
    }

    @ViewBuilder private var bottom: some View {
        VStack(spacing: Space.x8) {
            if let store = model.computer(opened.ref.computer), let failure = failure(of: store.link) {
                let copy = Wording.link(failure, computer: store.computer.name)
                BannerBar(symbol: failure.needsPerson ? "exclamationmark.triangle.fill" : "wifi.slash", title: copy.text, text: copy.detail ?? "Showing what was read before.", button: copy.action.label) {
                    model.act(on: HomeNotice(id: store.id, computerName: store.computer.name, failure: failure))
                }
            }
            if !store.files.isEmpty { dock }
        }
        .padding(.horizontal, Space.floating)
        .padding(.bottom, Space.x4)
    }

    private func failure(of link: LinkState) -> LinkFailure? {
        switch link {
        case .waiting(_, let cause), .blocked(let cause): cause
        case .idle, .connecting, .online: nil
        }
    }

    private var dock: some View {
        let layout = isLargeText ? AnyLayout(VStackLayout(spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x8))
        return layout {
            HStack(spacing: Space.x8) {
                HStack(spacing: 0) {
                    step("chevron.up", "Previous file", to: place - 1)
                    step("chevron.down", "Next file", to: place + 1)
                    Text("\(place + 1) of \(store.files.count)").font(CxFont.label).monospacedDigit().foregroundStyle(cx.textSecondary).lineLimit(1)
                        .padding(.leading, Space.x4).padding(.trailing, Space.x14)
                }
                .frame(minHeight: 50)
                .cxGlass(in: Capsule(), interactive: true)
                Button {
                    if store.files.indices.contains(place) { feed?.ask(about: store.files[place].file.path) }
                    if !isPane { model.router.closeChanges() }
                } label: {
                    // The pane beside a thread is narrow: "Commit…" needs the room of the word.
                    Group { if isPane { Image(systemName: "text.bubble") } else { Label("Ask", systemImage: "text.bubble") } }
                        .font(CxFont.choice).foregroundStyle(cx.textPrimary).lineLimit(1)
                        .padding(.horizontal, Space.x14).frame(minHeight: 50).contentShape(.capsule)
                }
                .buttonStyle(.plain)
                .cxGlass(in: Capsule(), interactive: true)
                .accessibilityLabel("Ask")
                .accessibilityHint("Mentions the file in view in your message")
            }
            .fixedSize()
            if isUncommitted {
                Button { model.router.present(.commit(opened.ref)) } label: { Text("Commit…").lineLimit(1) }.buttonStyle(CxButtonStyle()).disabled(!store.canCommit || !isOnline)
            } else if !isLargeText {
                Spacer(minLength: 0)
            }
        }
    }

    private func step(_ symbol: String, _ label: String, to index: Int) -> some View {
        Button { if store.files.indices.contains(index) { go(to: store.files[index].id) } } label: {
            Image(systemName: symbol).font(CxFont.rowStrong).foregroundStyle(store.files.indices.contains(index) ? cx.textPrimary : cx.textFaint).frame(width: 44, height: 44).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(!store.files.indices.contains(index))
        .accessibilityLabel(Text(verbatim: label))
    }

    private func go(to path: String) { jump = Jump(path: path, count: (jump?.count ?? 0) + 1) }

    // MARK: The header

    private var paneHeader: some View {
        HStack(spacing: Space.x4) {
            Text("Changes").font(CxFont.cardTitle).foregroundStyle(cx.textPrimary).accessibilityAddTraits(.isHeader)
            CountPair(additions: store.files.reduce(0) { $0 + $1.file.additions }, deletions: store.files.reduce(0) { $0 + $1.file.deletions }).padding(.leading, Space.x6)
            Spacer(minLength: Space.x4)
            Group {
                headerButtons
                Button("Close", systemImage: "xmark") { model.router.closeChanges() }
            }
            .labelStyle(.iconOnly).font(CxFont.row).foregroundStyle(cx.textSecondary).frame(width: 44, height: 44)
        }
        .padding(.leading, Space.page)
        .padding(.trailing, Space.x4)
        .frame(minHeight: 52)
    }

    @ViewBuilder private var headerButtons: some View {
        Menu("Files", systemImage: "list.bullet") {
            ForEach(store.files) { file in Button(file.file.path) { go(to: file.id) } }
        }
        .disabled(store.files.isEmpty)
        Menu("More", systemImage: "ellipsis") {
            Button("Mark all as viewed", systemImage: "checkmark.circle") { store.markAllViewed() }.disabled(store.files.isEmpty)
            if isUncommitted, let git {
                Section {
                    if git.canPull { Button("Pull", systemImage: "arrow.down") { Task { await store.pull() } } }
                    Button("Fetch", systemImage: "arrow.trianglehead.2.clockwise") { Task { await store.fetch() } }
                    if git.canPush { Button(ChangesRules.pushLabel(git), systemImage: "arrow.up") { ask(.push) } }
                    Button("Switch branch…", systemImage: "arrow.triangle.branch") { model.router.present(.branches(opened.ref)) }
                }
                .disabled(!isOnline)
            }
            Button("Refresh", systemImage: "arrow.clockwise") { Task { await store.reload() } }.disabled(!isOnline)
        }
    }

    private func ask(_ question: Question) {
        asks = question
        isAsking = true
    }

    private var question: (title: String, text: String?) {
        switch asks {
        case .push?: (git.map(ChangesRules.pushQuestion) ?? "", nil)
        case .discard(let file)?: ChangesRules.discardQuestion(file)
        case nil: ("", nil)
        }
    }
}

/// The system's bar over a pushed screen; the inspector's own row, without a bar, in three panes.
private struct ChangesHeader<Buttons: View, Pane: View>: ViewModifier {
    let title: String
    let subtitle: String
    let isPane: Bool
    @ViewBuilder var buttons: Buttons
    @ViewBuilder var pane: Pane

    func body(content: Content) -> some View {
        if isPane {
            VStack(spacing: 0) {
                pane
                content
            }
            .toolbarVisibility(.hidden, for: .navigationBar)
        } else {
            content
                .navigationTitle(title)
                .navigationSubtitle(subtitle)
                .toolbarTitleDisplayMode(.inline)
                .toolbar { ToolbarItemGroup(placement: .topBarTrailing) { buttons } }
        }
    }
}

/// The header of a file: a tap folds it, the circle at its end marks it viewed.
private struct FileHeader: View {
    let file: ChangesFileState
    let fold: () -> Void
    let view: () -> Void
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        HStack(spacing: 0) {
            Button(action: fold) {
                HStack(spacing: Space.x8) {
                    Image(systemName: file.isFolded ? "chevron.right" : "chevron.down").font(CxFont.caption.weight(.semibold)).foregroundStyle(cx.textMuted).frame(width: 14)
                    LetterBadge(change: file.file.change)
                    VStack(alignment: .leading, spacing: Space.x2) {
                        PathText(path: file.file.path)
                        if isLargeText { marks }
                    }
                    Spacer(minLength: Space.x4)
                    if !isLargeText { marks.fixedSize() }
                }
                .padding(.leading, Space.page)
                .frame(minHeight: 46)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: ChangesRules.spoken(file)))
            .accessibilityValue(file.isFolded ? "Collapsed" : "Expanded")
            .accessibilityAddTraits([.isButton, .isHeader])
            Button(action: view) { CheckCircle(isOn: file.isViewed, done: true).frame(width: 44, height: 44).contentShape(.rect) }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(verbatim: "Viewed, \(Wording.spokenPath(file.file.path))"))
                .accessibilityAddTraits(file.isViewed ? .isSelected : [])
                .padding(.trailing, Space.x4)
        }
        .textCase(nil)
        .accessibilityElement(children: .contain)
    }

    private var marks: some View {
        HStack(spacing: Space.x8) {
            if let tag = file.tag { Tag(text: tag) }
            CountPair(additions: file.file.additions, deletions: file.file.deletions)
        }
    }
}

/// A path with its folder part muted, cut at its head. VoiceOver reads the name first.
struct PathText: View {
    let path: String
    var weight = Font.Weight.medium
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        let folder = Text(verbatim: String(path.dropLast(name.count))).foregroundStyle(cx.textMuted), last = Text(verbatim: name).foregroundStyle(cx.textPrimary)
        Text("\(folder)\(last)").cxMonoSmall(weight).lineLimit(isLargeText ? nil : 1).truncationMode(.head)
            .accessibilityLabel(Text(verbatim: Wording.spokenPath(path)))
    }
}

/// The rows of one file's diff, for a `List` in plain style. Changes and Step detail draw their lines with it.
struct DiffRows: View {
    let content: ChangesFileState.Body
    let path: String
    let tokens: [[[CodeToken]]]
    let showsLineNumbers: Bool
    let isCut: Bool
    let surface: Color
    var ask: ((_ line: DiffLine) -> Void)?
    let retry: () -> Void
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var isLargeText

    var body: some View {
        switch content {
        case .notLoaded, .loading:
            CxRing().frame(width: 16, height: 16).frame(maxWidth: .infinity, minHeight: 44).accessibilityHidden(false).accessibilityLabel("Reading the diff").modifier(PlainRow(background: surface))
        case .summaryOnly(let words): note(words)
        case .failed(let sentence):
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: sentence).font(CxFont.label).foregroundStyle(cx.failed)
                Button("Try again", action: retry).buttonStyle(.plain).font(CxFont.label).foregroundStyle(cx.accent).frame(minHeight: 44)
            }
            .padding(.top, Space.x12)
            .padding(.horizontal, Space.page)
            .modifier(PlainRow(background: surface))
        case .loaded(let hunks):
            ForEach(Array(hunks.enumerated()), id: \.offset) { index, hunk in
                if showsLineNumbers, index > 0, let gap = ChangesRules.gap(between: hunks[index - 1], and: hunk) { unchanged(gap) }
                if !hunk.header.isEmpty {
                    Text(verbatim: hunk.header).cxMonoMicro().foregroundStyle(cx.textMuted).lineLimit(1)
                        .padding(.leading, showsLineNumbers && !isLargeText ? 45 : 19).frame(minHeight: 26).modifier(PlainRow(background: surface))
                }
                ForEach(Array(hunk.lines.enumerated()), id: \.offset) { place, line in
                    DiffLineView(kind: line.kind, text: line.text, number: showsLineNumbers ? line.newNumber ?? line.oldNumber : nil, changed: ChangesRules.changedPart(of: place, in: hunk),
                                 tokens: tokens.indices.contains(index) && tokens[index].indices.contains(place) ? tokens[index][place] : nil)
                        .contextMenu {
                            Button("Copy line", systemImage: "doc.on.doc") { Clipboard.copy(line.text) }
                            if let ask { Button("Ask about this line", systemImage: "text.bubble") { ask(line) } }
                        }
                        .modifier(PlainRow(background: line.kind == .added ? cx.diffAddBg : line.kind == .removed ? cx.diffDelBg : surface))
                }
            }
            if isCut { note(ChangesRules.cutDiff) }
        }
    }

    private func note(_ words: String) -> some View {
        Text(verbatim: words).font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).padding(.horizontal, Space.page)
            .modifier(PlainRow(background: surface))
    }

    private func unchanged(_ lines: Int) -> some View {
        HStack(spacing: Space.x6) {
            Image(systemName: "arrow.up.arrow.down").font(CxFont.caption).accessibilityHidden(true)
            Text(Wording.count(lines, "unchanged line")).font(CxFont.label)
        }
        .foregroundStyle(cx.textMuted)
        .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
        .padding(.leading, showsLineNumbers && !isLargeText ? 45 : 19)
        .overlay(alignment: .top) { Rectangle().fill(cx.separator).frame(height: 0.5) }
        .overlay(alignment: .bottom) { Rectangle().fill(cx.separator).frame(height: 0.5) }
        .modifier(PlainRow(background: cx.bgSunken))
    }
}

/// A row of a plain list that brings its own margins.
struct PlainRow: ViewModifier {
    let background: Color
    func body(content: Content) -> some View { content.listRowInsets(EdgeInsets()).listRowSeparator(.hidden).listRowBackground(background) }
}

/// Git refused: its own words, at most six lines high.
struct GitWords: View {
    let words: String
    var close: (() -> Void)?
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            HStack {
                Text("Git could not do that.").font(CxFont.label).foregroundStyle(cx.failed)
                Spacer(minLength: Space.x8)
                if let close {
                    Button("Close", systemImage: "xmark", action: close).labelStyle(.iconOnly).font(CxFont.label).foregroundStyle(cx.textMuted).frame(width: 44, height: 44).contentShape(.rect).buttonStyle(.plain)
                }
            }
            CappedScroll(limit: 130) { MonoBox(text: words) }
        }
        .onAppear { Announce.say("Git could not do that. \(words)") }
    }
}
