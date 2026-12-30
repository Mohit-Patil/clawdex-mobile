import ClawdexKit
import SwiftUI

/// The agent's task list as a sheet, from the task chip; a plan that waits for review as the agent wrote it.
/// UI spec: 6.22 Plan sheet.
struct PlanSheet: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        SheetFrame(title: "Plan") {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x16) {
                    if let text = feed.proposedPlan {
                        MarkdownView(blocks: MarkdownParser.blocks(from: text), computer: model.computer(feed.ref.computer))
                    } else {
                        let entries = feed.plan?.entries ?? []
                        ForEach(entries) { entry in row(entry) }
                        Text("\(entries.count { $0.state == .done }) of \(entries.count) done").font(CxFont.label).monospacedDigit().foregroundStyle(cx.textMuted)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.page)
            }
            .accessibilityIdentifier(AccessID.planSheet)
        }
    }

    private func row(_ entry: PlanEntry) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x12) {
            // The glyph lies over a sign of the text's size, so it stands on the first line.
            Image(systemName: "circle").font(CxFont.headline).foregroundStyle(entry.state == .pending ? cx.textFaint : .clear).overlay {
                switch entry.state {
                case .pending: EmptyView()
                case .inProgress: CxRing().frame(width: 15, height: 15)
                case .done: Image(systemName: "checkmark.circle.fill").font(CxFont.headline).foregroundStyle(cx.done)
                }
            }
            Text(verbatim: entry.text).font(entry.state == .inProgress ? CxFont.rowStrong : CxFont.row).foregroundStyle(entry.state == .done ? cx.textMuted : cx.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: entry.text))
        .accessibilityValue(entry.state == .done ? "Done" : entry.state == .inProgress ? "In progress" : "To do")
    }
}

/// The frame of a sheet over a thread: its title, a close button, what a kind of sheet adds at the end.
private struct SheetFrame<Content: View, Actions: View>: View {
    let title: String
    @ViewBuilder var content: Content
    @ViewBuilder var actions: Actions
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx

    init(title: String, @ViewBuilder content: () -> Content, @ViewBuilder actions: () -> Actions = { EmptyView() }) {
        self.title = title
        self.content = content()
        self.actions = actions()
    }

    var body: some View {
        NavigationStack {
            content
                .background(cx.bgSheet)
                .navigationTitle(title)
                .toolbarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } }
                    ToolbarItemGroup(placement: .topBarTrailing) { actions }
                }
        }
        .presentationDetents([.medium, .large])
    }
}

/// A step's whole command and output, the files of an edit, or a tool's input. UI spec: 6.23 Step detail.
struct StepDetailSheet: View {
    let feed: SessionFeed
    let item: ItemID
    /// The steps that shared the row when the sheet opened: the row may fold away while somebody reads.
    @State private var together: [ItemID] = []
    /// What was read whole, by part.
    @State private var output: BodyChunk?
    @State private var input: String?
    @State private var load = Load.idle
    /// The patches of an edit, by path.
    @State private var files: [String: ChangesFileState] = [:]
    @State private var folded: Set<String> = []
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isLargeText) private var isLargeText
    @Environment(\.cx) private var cx

    private enum Load { case idle, loading, failed }

    var body: some View {
        let detail = feed.detail(of: together.isEmpty ? [item] : together)
        SheetFrame(title: detail?.title ?? "Step") {
            VStack(spacing: 0) {
                if let detail { content(detail) } else { EmptyState(title: "This step is gone", message: "It is no longer on this phone.") {} }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(AccessID.stepDetailSheet)
        } actions: {
            if let text = detail.map(copyText), !text.isEmpty {
                CopyButton(text: text, label: "Copy")
                Button("Select text", systemImage: "text.cursor") { model.router.present(.selectText(text)) }
            }
        }
        .onAppear { if together.isEmpty { together = feed.stepsTogether(with: item) } }
    }

    @ViewBuilder private func content(_ detail: StepDetail) -> some View {
        switch detail.item.content {
        case .tool(let tool):
            if let made = tool.made, !made.isEmpty {
                ScrollView(.vertical) {
                    MadeCards(made: MadeRow(things: made.map { MadeRow.Thing($0, version: detail.item.id) }), store: model.computer(feed.ref.computer)).padding(Space.page)
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(maxHeight: 300)
            }
            switch tool.kind {
            case .execute: command(detail, tool)
            case .edit where !tool.files.isEmpty: edit(detail, tool)
            case .read, .search, .fetch: places(detail)
            case .agent: subagent(detail, tool)
            case .edit, .think, .mcp, .other: other(detail, tool)
            }
        case .thought: thought(detail.item)
        default: ScrollView { MarkdownView(blocks: MarkdownParser.blocks(from: detail.item.text), computer: model.computer(feed.ref.computer)).padding(Space.page) }
        }
    }

    // MARK: Command

    private func command(_ detail: StepDetail, _ tool: ToolCall) -> some View {
        let isRunning = detail.item.status == .running, text = outputText(detail.item, tool), facts = StepDetail.facts(tool)
        return VStack(alignment: .leading, spacing: Space.x10) {
            CappedScroll(limit: 150) { MonoBox(text: tool.command ?? detail.item.title, copyable: true) }
            if !facts.isEmpty { Text(verbatim: facts).font(CxFont.label).monospacedDigit().foregroundStyle(cx.textMuted) }
            if (output?.droppedBytes ?? 0) > 0 { Text("Earlier output was not kept.").font(CxFont.label).foregroundStyle(cx.textMuted) }
            if tool.outputTruncated, output == nil, !isRunning { loadButton("Load the whole output", part: .output) }
            if text.isEmpty {
                Text(isRunning ? "No output yet." : "No output.").font(CxFont.label).foregroundStyle(cx.textMuted)
            } else {
                OutputBox(text: text).frame(maxHeight: .infinity)
            }
        }
        .padding(Space.page)
    }

    /// While a command runs its tail grows; what was read whole stays from then on.
    private func outputText(_ item: Item, _ tool: ToolCall) -> String { AnsiText.plain(output?.text ?? feed.liveText(for: item.id)?.text ?? tool.outputTail) }

    @ViewBuilder private func loadButton(_ words: String, part: BodyPart) -> some View {
        if load == .loading {
            CxRing().frame(width: 16, height: 16).frame(minHeight: 44)
        } else {
            Button { Task { await read(part) } } label: {
                Text(load == .failed ? "Could not load. Try again" : words).font(CxFont.label).foregroundStyle(load == .failed ? cx.failed : cx.accent).frame(minHeight: 44).contentShape(.rect)
            }
            .buttonStyle(.plain)
        }
    }

    private func read(_ part: BodyPart) async {
        load = .loading
        let whole = await feed.fullText(of: item, part: part)
        load = whole == nil ? .failed : .idle
        if part == .output { output = whole } else { input = whole?.text }
    }

    // MARK: Edit

    private func edit(_ detail: StepDetail, _ tool: ToolCall) -> some View {
        List {
            ForEach(tool.files) { file in
                // An edit that waits is seen here alone, so every file has its lines; else Changes has the others.
                let isOpen = detail.isWaiting ? !folded.contains(file.path) : file.id == tool.files.first?.id
                Button { open(file, isWaiting: detail.isWaiting) } label: {
                    HStack(spacing: Space.x8) {
                        LetterBadge(change: file.change)
                        PathText(path: file.path)
                        Spacer(minLength: Space.x4)
                        if file.noDiff { Tag(text: "No diff") } else { CountPair(additions: file.additions, deletions: file.deletions).fixedSize() }
                        Image(systemName: detail.isWaiting && isOpen ? "chevron.down" : "chevron.right").font(CxFont.caption.weight(.semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true)
                    }
                    .padding(.horizontal, Space.page)
                    .frame(minHeight: 46)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityElement(children: .combine)
                .accessibilityHint(detail.isWaiting ? "Shows or hides the diff" : "Opens the changes")
                .modifier(PlainRow(background: cx.bgSheet))
                if isOpen, !file.noDiff {
                    let state = files[file.path]
                    DiffRows(content: state?.body ?? .loading, path: file.path, tokens: state?.tokens ?? [], showsLineNumbers: state?.showsLineNumbers ?? true, isCut: state?.isCut ?? false,
                             surface: cx.bgSheet, retry: { Task { await read(file) } })
                }
                Rectangle().fill(cx.separator).frame(height: 0.5).accessibilityHidden(true).modifier(PlainRow(background: cx.bgSheet))
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 1)
        .task(id: detail.isWaiting) { for file in detail.isWaiting ? tool.files : Array(tool.files.prefix(1)) where files[file.path] == nil { await read(file) } }
    }

    private func read(_ file: FileChange) async {
        files[file.path] = nil
        files[file.path] = await feed.patchedFile(file, of: item)
    }

    private func open(_ file: FileChange, isWaiting: Bool) {
        if isWaiting {
            if folded.remove(file.path) == nil { folded.insert(file.path) }
        } else {
            let turn = feed.item(item)?.turnID
            dismiss()
            model.router.showChanges(feed.ref, scope: turn.map(ChangeScope.run) ?? .uncommitted, path: file.path)
        }
    }

    // MARK: The other kinds

    private func places(_ detail: StepDetail) -> some View {
        ScrollView {
            GroupedCard {
                ForEach(Array(detail.places.enumerated()), id: \.offset) { index, place in
                    if index > 0 { Rectangle().fill(cx.separator).frame(height: 0.5) }
                    HStack(spacing: 0) {
                        Text(verbatim: place).cxMonoSmall().foregroundStyle(cx.textPrimary).frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, Space.x10)
                        CopyButton(text: place, label: "Copy")
                    }
                    .padding(.leading, Space.x14)
                    .frame(minHeight: 44)
                    .contentShape(.rect)
                    .onTapGesture { Clipboard.copy(place) }
                }
            }
            .padding(.vertical, Space.x16)
        }
    }

    private func thought(_ item: Item) -> some View {
        var quiet = cx.palette
        quiet.textPrimary = quiet.textSecondary
        return ScrollView {
            MarkdownView(blocks: MarkdownParser.blocks(from: feed.liveText(for: item.id)?.text ?? item.text), computer: model.computer(feed.ref.computer))
                .environment(\.cx, Cx(palette: quiet))
                .padding(Space.page)
        }
        .defaultScrollAnchor(item.status == .running ? .bottom : .top, for: .initialOffset)
    }

    private func subagent(_ detail: StepDetail, _ tool: ToolCall) -> some View {
        let said = detail.rows.contains { if case .prose = $0.content { true } else { false } }
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(detail.rows) { row in TimelineRowView(row: row, feed: feed) }
                if !said, !tool.outputTail.isEmpty { MarkdownView(blocks: MarkdownParser.blocks(from: tool.outputTail), computer: model.computer(feed.ref.computer)).padding(.top, Space.x12) }
                if detail.rows.isEmpty, tool.outputTail.isEmpty { Text("No steps yet.").font(CxFont.label).foregroundStyle(cx.textMuted) }
            }
            .padding(Space.page)
        }
    }

    private func other(_ detail: StepDetail, _ tool: ToolCall) -> some View {
        let text = StepDetail.pretty(outputText(detail.item, tool))
        // The bridge sends the first 8 KiB of an input.
        let isInputCut = input == nil && (tool.input?.utf8.count ?? 0) >= 8_000
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x8) {
                if let given = input ?? tool.input, !given.isEmpty {
                    Text("Input").font(CxFont.labelStrong).foregroundStyle(cx.textMuted).accessibilityAddTraits(.isHeader)
                    MonoBox(text: StepDetail.pretty(given))
                    if isInputCut { loadButton("Load the whole input", part: .input) }
                }
                if !text.isEmpty {
                    Text("Output").font(CxFont.labelStrong).foregroundStyle(cx.textMuted).padding(.top, Space.x8).accessibilityAddTraits(.isHeader)
                    if tool.outputTruncated, output == nil, detail.item.status != .running { loadButton("Load the whole output", part: .output) }
                    ForEach(Array(StepDetail.pieces(text).enumerated()), id: \.offset) { _, piece in MonoBox(text: piece) }
                }
                if tool.input?.isEmpty ?? true, text.isEmpty { Text("Nothing more is known of this step.").font(CxFont.label).foregroundStyle(cx.textMuted) }
            }
            .padding(Space.page)
        }
    }

    /// What Copy and Select text take: the output, the lines of the patch, or the text.
    private func copyText(_ detail: StepDetail) -> String {
        guard let tool = detail.tool else { return detail.item.text }
        switch tool.kind {
        case .edit where !tool.files.isEmpty:
            return tool.files.compactMap { file -> String? in
                guard case .loaded(let hunks)? = files[file.path]?.body else { return nil }
                return hunks.flatMap(\.lines).map { ($0.kind == .added ? "+" : $0.kind == .removed ? "-" : " ") + $0.text }.joined(separator: "\n")
            }.joined(separator: "\n")
        case .read, .search, .fetch: return detail.places.joined(separator: "\n")
        default: return outputText(detail.item, tool)
        }
    }
}

/// Output of a command: scrolls both ways and stays at its end while it grows. A long one is drawn in pieces.
private struct OutputBox: View {
    let text: String
    @Environment(\.cx) private var cx

    var body: some View {
        ScrollView([.horizontal, .vertical]) {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(Array(StepDetail.pieces(text).enumerated()), id: \.offset) { _, piece in
                    Text(verbatim: piece).cxCode().foregroundStyle(cx.textPrimary).fixedSize()
                }
            }
            .padding(.vertical, Space.x10)
            .padding(.horizontal, Space.x12)
        }
        .defaultScrollAnchor(.topLeading)
        .defaultScrollAnchor(.bottomLeading, for: .initialOffset)
        .defaultScrollAnchor(.bottomLeading, for: .sizeChanges)
        .scrollBounceBehavior(.basedOnSize, axes: [.horizontal, .vertical])
        .background(cx.bgSunken, in: .rect(cornerRadius: Radius.box))
        .clipShape(.rect(cornerRadius: Radius.box))
        .overlay(RoundedRectangle(cornerRadius: Radius.box, style: .continuous).stroke(cx.border, lineWidth: 0.5))
        .accessibilityLabel("Output")
    }
}

/// Read-only text with range selection, from "Select text". UI spec: 6.24 Select text.
struct SelectTextSheet: View {
    let text: String

    var body: some View {
        SheetFrame(title: "Select text") { SelectableText(text: text) } actions: { Button("Copy all") { Clipboard.copy(text) } }
            .presentationDetents([.large])
    }
}

/// A full-screen image with pinch to zoom. `path` is the image's path on the computer. UI spec: 6.25 Image viewer.
struct ImageViewer: View {
    let store: ComputerStore
    let path: String
    @State private var image: Image?
    /// The image's file on this phone, for Share.
    @State private var file: URL?
    @State private var aspect = 1.0
    @State private var hasFailed = false
    /// Where the zoom and the place were when the fingers last left, and where they are now.
    @State private var restScale = 1.0
    @State private var scale = 1.0
    @State private var restOffset = CGSize.zero
    @State private var offset = CGSize.zero
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.cx) private var cx

    var body: some View {
        ZStack {
            Color.black
            if let image {
                GeometryReader { room in
                    image.resizable().scaledToFit().frame(width: room.size.width, height: room.size.height)
                        .scaleEffect(scale).offset(offset).contentShape(.rect)
                        .gesture(pinch(room.size).simultaneously(with: drag(room.size)))
                        .onTapGesture(count: 2) { withAnimation(reduceMotion ? nil : .easeOut(duration: Motion.swap)) { zoom(to: scale > 1 ? 1 : ImageZoom.doubleTap, in: room.size) } }
                        .accessibilityLabel(Text(verbatim: "Image, \(Wording.spokenPath(path))"))
                        .accessibilityAction(named: "Zoom in") { zoom(to: scale + 1, in: room.size) }
                        .accessibilityAction(named: "Zoom out") { zoom(to: scale - 1, in: room.size) }
                }
            } else if hasFailed {
                VStack(spacing: Space.x12) {
                    Image(systemName: "photo").font(CxFont.screenTitle).foregroundStyle(cx.textFaint)
                    Text("Image not available").font(CxFont.label).foregroundStyle(Color.white)
                    Button("Try again") { Task { await load() } }.buttonStyle(CxButtonStyle(kind: .secondary, small: true))
                }
            } else {
                CxRing().frame(width: 28, height: 28)
            }
        }
        .ignoresSafeArea()
        .overlay(alignment: .top) {
            HStack {
                Button { dismiss() } label: { glyph("xmark") }.accessibilityLabel("Close")
                Spacer()
                if let file { ShareLink(item: file) { glyph("square.and.arrow.up") }.accessibilityLabel("Share") }
            }
            .buttonStyle(.plain)
            .padding(Space.page)
        }
        .presentationDetents([.large])
        .presentationBackground(Color.black)
        // A zoomed image is moved with the finger that would close the sheet.
        .interactiveDismissDisabled(scale > 1)
        .environment(\.colorScheme, .dark)
        .task { await load() }
        .onDisappear { if let file { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) } }
    }

    private func glyph(_ name: String) -> some View {
        Image(systemName: name).font(CxFont.rowStrong).foregroundStyle(Color.white).frame(width: 44, height: 44).contentShape(.circle).cxGlass(in: Circle(), interactive: true)
    }

    private func load() async {
        hasFailed = false
        guard let data = await store.file(path), let decoded = await PlatformImage.decode(data, maxPixel: 4096) else { return hasFailed = true }
        if let size = PlatformImage.pixelSize(of: data) { aspect = Double(size.width) / Double(max(size.height, 1)) }
        // Under its own name in a folder of its own: that name is what the share sheet shows and saves.
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString), name = path.split(separator: "/").last.map(String.init) ?? "image"
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        if (try? data.write(to: folder.appendingPathComponent(name))) != nil { file = folder.appendingPathComponent(name) }
        image = decoded
    }

    private func pinch(_ room: CGSize) -> some Gesture {
        MagnifyGesture()
            .onChanged { value in move(restOffset, scale: ImageZoom.scale(restScale * value.magnification), in: room) }
            .onEnded { _ in rest() }
    }

    private func drag(_ room: CGSize) -> some Gesture {
        DragGesture()
            .onChanged { value in move(CGSize(width: restOffset.width + value.translation.width, height: restOffset.height + value.translation.height), scale: scale, in: room) }
            .onEnded { _ in rest() }
    }

    private func zoom(to scale: Double, in room: CGSize) {
        move(restOffset, scale: ImageZoom.scale(scale), in: room)
        rest()
    }

    private func move(_ wanted: CGSize, scale: Double, in room: CGSize) {
        let width = min(room.width, room.height * aspect), height = min(room.height, room.width / aspect)
        self.scale = scale
        offset = CGSize(width: ImageZoom.offset(wanted.width, scale: scale, image: width, screen: room.width),
                        height: ImageZoom.offset(wanted.height, scale: scale, image: height, screen: room.height))
    }

    private func rest() {
        restScale = scale
        restOffset = offset
    }
}
