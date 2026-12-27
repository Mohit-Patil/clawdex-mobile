import ClawdexKit
import SwiftUI
#if canImport(QuickLook)
import QuickLook
#endif

/// The session's folder: paths in an answer are relative to it.
private struct SessionFolderKey: EnvironmentKey { static let defaultValue: String? = nil }
extension EnvironmentValues {
    var sessionFolder: String? {
        get { self[SessionFolderKey.self] }
        set { self[SessionFolderKey.self] = newValue }
    }
}

/// What an agent made: pictures large or side by side, pages with a look at them, other files as a line.
struct MadeCards: View {
    let made: MadeRow
    let store: ComputerStore?

    var body: some View {
        let pictures = made.things.filter { $0.made.kind == .image && $0.made.path != nil && !MadeRules.isSVG($0.made.path ?? "") }
        VStack(alignment: .leading, spacing: Space.x10) {
            if pictures.count == 1, let picture = pictures.first {
                ComputerImage(path: picture.made.path, alt: picture.made.name, store: store, version: picture.version.rawValue, isGuess: picture.isGuess)
            } else if pictures.count > 1 {
                ScrollView(.horizontal) {
                    HStack(spacing: Space.x8) {
                        ForEach(pictures) { ComputerImage(path: $0.made.path, alt: $0.made.name, store: store, size: .strip, version: $0.version.rawValue, isGuess: $0.isGuess) }
                    }
                }
                .scrollIndicators(.hidden)
            }
            ForEach(made.things.filter { thing in !pictures.contains { $0.id == thing.id } }) { thing in
                if let source = source(thing) {
                    PageCard(source: source, title: thing.made.name, url: thing.made.url, store: store, isGuess: thing.isGuess)
                } else {
                    FileLine(made: thing.made, store: store)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func source(_ thing: MadeRow.Thing) -> PageSource? {
        guard let path = thing.made.path, let store, thing.made.kind == .page || MadeRules.isSVG(path) else { return nil }
        return .file(store.id, path: path, version: thing.version.rawValue)
    }
}

/// A page or a drawing: its picture, its name, and a tap that opens it alive.
struct PageCard: View {
    let source: PageSource
    let title: String
    var url: URL?
    let store: ComputerStore?
    /// Nothing is drawn until the page is there.
    var isGuess = false
    /// The source, for a drawing that stands in the answer as code.
    var code: String?
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    @Environment(\.cx) private var cx

    var body: some View {
        let key = PageShots.Key(source: source, isDark: scheme == .dark)
        let entry = PageShots.shared.entries[key]
        Group {
            switch entry {
            case .image(let image, let aspect)?: card { image.resizable().aspectRatio(aspect, contentMode: .fit) }
            case .failed?:
                if let code {
                    CodeBlockView(code: code, language: language)
                } else if isGuess {
                    Color.clear.frame(height: 0)
                } else {
                    card { Text("No preview").font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity, minHeight: 72) }
                }
            case .loading?, nil:
                if isGuess { Color.clear.frame(height: 0) } else { card { CxRing().frame(width: 20, height: 20).frame(maxWidth: .infinity, minHeight: 200) } }
            }
        }
        .task(id: key) { await PageShots.shared.show(key) { [store] in await store?.file($0) } }
    }

    private var language: String? {
        switch source {
        case .diagram: "mermaid"
        case .svg: "svg"
        case .html, .file: "html"
        }
    }

    private var isDrawing: Bool { if case .diagram = source { true } else if case .svg = source { true } else { false } }

    private func card(@ViewBuilder _ picture: () -> some View) -> some View {
        VStack(spacing: 0) {
            Button { model.router.present(.page(source, title: title, url: url)) } label: {
                picture().frame(maxWidth: .infinity).frame(maxHeight: 420, alignment: .top).clipped().contentShape(.rect)
            }
            .accessibilityLabel(Text(verbatim: "Open \(title)"))
            Rectangle().fill(cx.separator).frame(height: 0.5)
            HStack(spacing: Space.x8) {
                Button { model.router.present(.page(source, title: title, url: url)) } label: {
                    HStack(spacing: Space.x8) {
                        Image(systemName: isDrawing ? "chart.xyaxis.line" : "macwindow").font(CxFont.label).foregroundStyle(cx.textMuted)
                        Text(verbatim: title).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 0)
                    }
                    .frame(minHeight: 44).contentShape(.rect)
                }
                .accessibilityHidden(true)
                if let code {
                    Button { model.router.present(.selectText(code)) } label: {
                        Image(systemName: "chevron.left.forwardslash.chevron.right").font(CxFont.label).foregroundStyle(cx.textMuted).frame(width: 44, height: 44).contentShape(.rect)
                    }
                    .accessibilityLabel("Show the code")
                }
                Image(systemName: "arrow.up.left.and.arrow.down.right").font(CxFont.label).foregroundStyle(cx.textMuted).accessibilityHidden(true)
            }
            .padding(.horizontal, Space.x12)
        }
        .buttonStyle(.plain)
        .background(cx.bgCard)
        .clipShape(.rect(cornerRadius: Radius.card))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).stroke(cx.border, lineWidth: 0.5))
    }
}

/// A document: a tap reads it from the computer and opens it, or opens the address where it was published.
private struct FileLine: View {
    let made: Made
    let store: ComputerStore?
    @Environment(\.cx) private var cx
    @Environment(\.openURL) private var openURL
    @State private var file: URL?
    @State private var isLoading = false
    @State private var hasFailed = false

    var body: some View {
        Button(action: open) {
            HStack(spacing: Space.x10) {
                Image(systemName: made.path == nil ? "safari" : "doc.text").font(CxFont.rowStrong).foregroundStyle(cx.textMuted).frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: made.name).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary).lineLimit(1).truncationMode(.middle)
                    if let detail { Text(verbatim: detail).font(CxFont.caption).foregroundStyle(hasFailed ? cx.failed : cx.textMuted).lineLimit(1).truncationMode(.middle) }
                }
                Spacer(minLength: 0)
                if isLoading { CxRing().frame(width: 16, height: 16) } else { Image(systemName: "chevron.right").font(CxFont.caption.weight(.semibold)).foregroundStyle(cx.textFaint) }
            }
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 56)
            .background(cx.bgCard, in: .rect(cornerRadius: Radius.card))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).stroke(cx.border, lineWidth: 0.5))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(isLoading)
        #if canImport(QuickLook)
        .quickLookPreview($file)
        #endif
        .onChange(of: file) { old, new in if let old, new == nil { try? FileManager.default.removeItem(at: old.deletingLastPathComponent()) } }
    }

    private var detail: String? { hasFailed ? "Could not be read" : made.path == nil ? made.url?.host() : nil }

    private func open() {
        guard let path = made.path, let store else {
            if let url = made.url { openURL(url) }
            return
        }
        isLoading = true
        hasFailed = false
        Task {
            defer { isLoading = false }
            guard let data = await store.file(path) else { hasFailed = true; return }
            let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            // The name can be a title. The system needs the ending to know what the file is.
            let copy = folder.appending(path: URL(filePath: path).lastPathComponent)
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try data.write(to: copy)
                file = copy
            } catch { hasFailed = true }
        }
    }
}

/// A page of an agent over the whole screen, alive.
struct PageSheet: View {
    let source: PageSource
    let title: String
    let url: URL?
    let store: ComputerStore?
    @State private var hasFailed = false
    /// The address of a link in the page, until the person decided.
    @State private var leaving: URL?
    /// Counts the reloads: a new number is a new page.
    @State private var round = 0
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @Environment(\.cx) private var cx

    var body: some View {
        NavigationStack {
            Group {
                if hasFailed {
                    EmptyState(title: "This page could not be opened", message: "The computer may be offline, or the file is gone.") {
                        Button("Try again") { reload() }.buttonStyle(CxButtonStyle(kind: .secondary, small: true))
                    }
                } else {
                    PageView(source: source, file: { [store] in await store?.file($0) }, onLink: { leaving = $0 }, onFailure: { hasFailed = true }).id(round).ignoresSafeArea(edges: .bottom)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(cx.bgSheet)
            .navigationTitle(Text(verbatim: title))
            .toolbarTitleDisplayMode(.inline)
            .alert("Open this link?", isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }), presenting: leaving) { url in
                Button("Open") { openURL(url) }
                Button("Cancel", role: .cancel) {}
            } message: { Text(verbatim: String($0.absoluteString.prefix(300))) }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button("Reload", systemImage: "arrow.clockwise") { reload() }
                    if let url { Button("Open in browser", systemImage: "safari") { openURL(url) } }
                }
            }
        }
        .presentationDetents([.large])
        // A chart is moved with the finger that would close the sheet.
        .interactiveDismissDisabled()
        .accessibilityIdentifier(AccessID.pageSheet)
    }

    private func reload() {
        hasFailed = false
        round += 1
    }
}
