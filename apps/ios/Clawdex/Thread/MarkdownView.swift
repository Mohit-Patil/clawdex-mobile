import ClawdexKit
import SwiftUI

/// Draws Markdown blocks, 10 apart: one `Text` per paragraph, heading and list item, a `CodeBlockView` per code block,
/// a table in a sideways scroller (UI spec 5.8). The thread draws one block per row (`SessionFeed.block(of:)`); the
/// plan box of a plan review card and the plan sheet draw all of `MarkdownParser.blocks(from:)`.
struct MarkdownView: View {
    let blocks: [MarkdownBlock]
    /// Code lines wrap. The thread keeps this in `SessionFeed.openRows`. Nil `toggleWrap`: the wrap button is not drawn.
    var wrapsCode = false
    var toggleWrap: (() -> Void)?
    /// Where the images of the text are. Without it their descriptions are drawn.
    var computer: ComputerStore?
    /// The text still grows: its last block ends with the caret.
    var hasCaret = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                self.block(block, hasCaret: hasCaret && index == blocks.count - 1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private func block(_ block: MarkdownBlock, hasCaret: Bool) -> some View {
        switch block {
        case .paragraph(let runs): InlineText(runs: runs, hasCaret: hasCaret)
        case .heading(let level, let runs):
            InlineText(runs: runs, font: level == 1 ? CxFont.headline : level == 2 ? CxFont.rowStrong : CxFont.choiceStrong, hasCaret: hasCaret)
                .padding(.top, 6).accessibilityAddTraits(.isHeader)
        case .code(let language, let text, let isOpen):
            if !isOpen, let drawing = MadeRules.drawing(language: language, code: text) {
                PageCard(source: drawing, title: drawing.word, store: computer, code: text)
            } else {
                CodeBlockView(code: text, language: language, wraps: wrapsCode, toggleWrap: toggleWrap)
            }
        case .list(let items): ListBlock(items: items, wrapsCode: wrapsCode, computer: computer, hasCaret: hasCaret)
        case .quote(let inner): QuoteBlock(blocks: inner, wrapsCode: wrapsCode, computer: computer, hasCaret: hasCaret)
        case .table(let header, let rows): TableBlock(header: header, rows: rows)
        case .rule: Hairline().padding(.vertical, 6)
        case .image(let alt, let source): ImageBlock(alt: alt, source: source, computer: computer)
        }
    }
}

extension PageSource {
    /// What a drawing in an answer is called.
    fileprivate var word: String {
        switch self {
        case .diagram: "Diagram"
        case .svg: "Drawing"
        case .html, .file: "Page"
        }
    }
}

private struct Hairline: View {
    @Environment(\.cx) private var cx
    var body: some View { Rectangle().fill(cx.separator).frame(height: 0.5) }
}

/// The colour of the text of a block: a quote is quieter than what is around it.
private struct ProseColorKey: EnvironmentKey { static let defaultValue: Color? = nil }
extension EnvironmentValues {
    fileprivate var proseColor: Color? {
        get { self[ProseColorKey.self] }
        set { self[ProseColorKey.self] = newValue }
    }
}

/// Inline text as one `Text`, so it wraps and is read as one piece.
private struct InlineText: View {
    let runs: [InlineRun]
    var font = CxFont.body
    var hasCaret = false
    @Environment(\.cx) private var cx
    @Environment(\.proseColor) private var color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// 0.85 of the text around it.
    @ScaledMetric(relativeTo: .callout) private var codeSize: CGFloat = 13.6

    var body: some View {
        Group {
            if hasCaret, !reduceMotion {
                // Once a second, on the clock: a delta that arrives does not start the blink again.
                TimelineView(.periodic(from: Date(timeIntervalSinceReferenceDate: 0), by: 0.5)) { time in
                    Text(text(caret: Int(time.date.timeIntervalSinceReferenceDate * 2) % 2 == 0 ? cx.accent : .clear))
                }
            } else {
                Text(text(caret: hasCaret ? cx.accent : nil))
            }
        }
        .font(font)
        .lineSpacing(2)
        .foregroundStyle(color ?? cx.textPrimary)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityLabel(Text(verbatim: runs.map(\.text).joined()))
    }

    private func text(caret: Color?) -> AttributedString {
        var whole = AttributedString()
        for run in runs {
            var part = AttributedString(run.text)
            if run.traits.contains(.bold) || run.traits.contains(.italic) {
                let weighted = run.traits.contains(.bold) ? font.bold() : font
                part.font = run.traits.contains(.italic) ? weighted.italic() : weighted
            }
            if run.traits.contains(.strikethrough) { part.strikethroughStyle = .single }
            if run.traits.contains(.code) {
                // A short name stands in a box and never breaks: thin spaces are the box's padding, word joiners hold the parts
                // of a path. A box that breaks over two lines looks torn, so a longer one has none.
                let isShort = run.text.count <= 24 && !run.text.contains(where: \.isWhitespace)
                if isShort { part = AttributedString("\u{2009}\(run.text.map(String.init).joined(separator: "\u{2060}"))\u{2009}") }
                part.font = .system(size: codeSize, weight: run.traits.contains(.bold) ? .semibold : isShort ? .regular : .medium, design: .monospaced)
                if isShort { part.fill(cx.bgRaised, part.startIndex..<part.endIndex) }
            }
            if let link = run.link, let url = URL(string: link), ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") {
                part.link = url
                part.foregroundColor = cx.accent
            }
            whole += part
        }
        if let caret {
            // A no-break space keeps the caret with the last word.
            var mark = AttributedString("\u{00A0}\u{258C}")
            mark.foregroundColor = caret
            whole += mark
        }
        return whole
    }
}

private struct ListBlock: View {
    let items: [ListItem]
    let wrapsCode: Bool
    let computer: ComputerStore?
    let hasCaret: Bool
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .callout) private var column: CGFloat = 18
    @ScaledMetric(relativeTo: .callout) private var dot: CGFloat = 5

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                HStack(alignment: .firstTextBaseline, spacing: 0) {
                    marker(item.marker).frame(minWidth: column, alignment: .leading)
                    MarkdownView(blocks: item.blocks, wrapsCode: wrapsCode, computer: computer, hasCaret: hasCaret && index == items.count - 1)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    @ViewBuilder private func marker(_ marker: ListMarker) -> some View {
        switch marker {
        case .bullet:
            // The dot stands in the middle of small letters, whatever the text size.
            Text(verbatim: " ").font(CxFont.body).overlay(alignment: .leading) { Circle().fill(cx.textMuted).frame(width: dot, height: dot).fixedSize() }.accessibilityHidden(true)
        case .number(let number): Text("\(number).").font(CxFont.body).monospacedDigit().foregroundStyle(cx.textMuted).fixedSize().padding(.trailing, Space.x4)
        case .task(let done):
            Image(systemName: done ? "checkmark.square.fill" : "square").font(CxFont.choice).foregroundStyle(done ? cx.done : cx.textMuted)
                .padding(.trailing, Space.x6).accessibilityLabel(done ? "Done" : "Not done")
        }
    }
}

private struct QuoteBlock: View {
    let blocks: [MarkdownBlock]
    let wrapsCode: Bool
    let computer: ComputerStore?
    let hasCaret: Bool
    @Environment(\.cx) private var cx

    var body: some View {
        MarkdownView(blocks: blocks, wrapsCode: wrapsCode, computer: computer, hasCaret: hasCaret)
            .environment(\.proseColor, cx.textSecondary)
            .padding(.leading, 15)
            .overlay(alignment: .leading) { Capsule().fill(cx.separator).frame(width: 3) }
    }
}

/// Not private: `TableTests` draws it.
struct TableBlock: View {
    let header: [[InlineRun]]
    let rows: [[[InlineRun]]]
    @Environment(\.cx) private var cx

    var body: some View {
        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        let lines = [header] + rows
        ScrollView(.horizontal, showsIndicators: false) {
            TableLayout(columns: columns, widest: 260) {
                ForEach(0..<lines.count * columns, id: \.self) { place in
                    let line = lines[place / columns], column = place % columns
                    cell(column < line.count ? line[column] : [], isHeader: place < columns)
                }
            }
            .overlay(Rectangle().inset(by: 0.25).stroke(cx.border, lineWidth: 0.5))
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        // A list that measures a row offers it no height. The table is never lower than its lines.
        .fixedSize(horizontal: false, vertical: true)
    }

    private func cell(_ runs: [InlineRun], isHeader: Bool) -> some View {
        InlineText(runs: runs, font: isHeader ? CxFont.labelStrong : CxFont.label)
            .padding(.vertical, 6)
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(isHeader ? cx.bgRaised : Color.clear)
            .overlay(Rectangle().inset(by: 0.125).stroke(cx.border, lineWidth: 0.25))
    }
}

/// Every column is as wide as its widest cell needs, at most `widest`, and every line as high as its highest cell. The
/// size that is offered does not count: a list that measures its rows offers no height.
private struct TableLayout: Layout {
    let columns: Int
    let widest: Double

    struct Sizes {
        var widths: [Double] = []
        var heights: [Double] = []
    }

    func makeCache(subviews: Subviews) -> Sizes {
        guard columns > 0 else { return Sizes() }
        var sizes = Sizes(widths: Array(repeating: 0, count: columns), heights: Array(repeating: 0, count: (subviews.count + columns - 1) / columns))
        for (place, cell) in subviews.enumerated() {
            sizes.widths[place % columns] = max(sizes.widths[place % columns], min(widest, cell.sizeThatFits(.unspecified).width.rounded(.up)))
        }
        for (place, cell) in subviews.enumerated() {
            let height = cell.sizeThatFits(ProposedViewSize(width: sizes.widths[place % columns], height: nil)).height
            sizes.heights[place / columns] = max(sizes.heights[place / columns], height.rounded(.up))
        }
        return sizes
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes) -> CGSize {
        CGSize(width: cache.widths.reduce(0, +), height: cache.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes) {
        var corner = bounds.origin
        for (place, cell) in subviews.enumerated() {
            let column = place % columns, size = ProposedViewSize(width: cache.widths[column], height: cache.heights[place / columns])
            cell.place(at: corner, proposal: size)
            corner.x += cache.widths[column]
            if column == columns - 1 { corner = CGPoint(x: bounds.minX, y: corner.y + cache.heights[place / columns]) }
        }
    }
}

// MARK: Images

private struct ImageBlock: View {
    let alt: String
    let source: String
    let computer: ComputerStore?
    @Environment(\.sessionFolder) private var folder

    var body: some View {
        if let url = URL(string: source), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
            WebImage(url: url, alt: alt)
        } else {
            let path = MadeRules.path(source, in: folder)
            if let path, let computer, MadeRules.isSVG(path) {
                PageCard(source: .file(computer.id, path: path, version: ""), title: alt.isEmpty ? source : alt, store: computer)
            } else {
                ComputerImage(path: path, alt: alt, store: computer)
            }
        }
    }
}

/// An image of the web. Not loaded by itself: what an agent wrote must not make the phone call an address nobody chose.
/// A tap shows it, the next one opens its address.
private struct WebImage: View {
    let url: URL
    let alt: String
    @Environment(\.cx) private var cx
    @Environment(\.openURL) private var openURL

    var body: some View {
        let entry = RowImages.shared.entries[url.absoluteString]
        if case .image(let image, let aspect)? = entry {
            Button { openURL(url) } label: {
                image.resizable().aspectRatio(aspect, contentMode: .fit).frame(maxHeight: 320).clipShape(.rect(cornerRadius: Radius.box))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text(verbatim: alt.isEmpty ? "Image" : alt))
            .task { await RowImages.shared.hold(url.absoluteString) }
        } else {
            Button { Task { await RowImages.shared.load(web: url) } } label: {
                HStack(spacing: Space.x10) {
                    if case .loading? = entry { CxRing().frame(width: 18, height: 18) } else { Image(systemName: "photo").font(CxFont.body).foregroundStyle(cx.textMuted) }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: alt.isEmpty ? "Image" : alt).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary).lineLimit(1)
                        Text(verbatim: isFailed(entry) ? "Could not be loaded" : "Show from \(url.host() ?? "the web")").font(CxFont.caption).foregroundStyle(cx.textMuted).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Space.x14)
                .frame(minHeight: 56)
                .background(cx.bgRaised, in: .rect(cornerRadius: Radius.box))
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
        }
    }

    private func isFailed(_ entry: RowImages.Entry?) -> Bool { if case .failed? = entry { true } else { false } }
}

/// The images rows have drawn, by computer and path. The computer sends them no larger than a row needs, and the phone keeps them. Not in the rows: a cell that comes back into view draws its image at once.
@Observable final class RowImages {
    static let shared = RowImages()
    enum Entry { case loading, image(Image, aspect: Double), failed }
    private(set) var entries: [String: Entry] = [:]
    @ObservationIgnored private var shelf = PictureShelf<String>(limit: 24)
    private static let maxPixel = 1200

    /// For as long as a row shows the image: it is loaded, and it stays.
    func show(_ path: String, version: String, from store: ComputerStore) async {
        let key = Self.key(path, version, store)
        await hold(key) { await load(key) { await store.file(path, maxPixel: Self.maxPixel, version: version.isEmpty ? nil : version) } }
    }

    /// Keeps an image for as long as the row's task runs.
    func hold(_ key: String, _ first: () async -> Void = {}) async {
        shelf.take(key)
        defer { shelf.release(key) }
        await first()
        while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
    }

    /// Without cookies, and nothing of it is kept.
    func load(web url: URL) async {
        await load(url.absoluteString) { await PlatformImage.bytes(from: url) }
    }

    private func load(_ key: String, bytes: () async -> Data?) async {
        switch entries[key] {
        case .loading?, .image?: return
        case .failed?, nil: break
        }
        entries[key] = .loading
        guard let data = await bytes(), let image = await PlatformImage.decode(data, maxPixel: Self.maxPixel) else {
            entries[key] = .failed
            return
        }
        let size = PlatformImage.pixelSize(of: data)
        entries[key] = .image(image, aspect: size.map { Double($0.width) / Double(max($0.height, 1)) } ?? 4 / 3)
        for old in shelf.add(key) { entries[old] = nil }
    }
    static func key(_ path: String, _ version: String, _ store: ComputerStore) -> String { "\(store.id) \(version) \(path)" }
}

/// An image that is on the computer. A tap opens the viewer.
struct ComputerImage: View {
    /// `full`: at most 420 high in an answer. `strip`: 200 high next to others. `thumbnail`: 72 square in a person's message.
    enum Size { case full, strip, thumbnail }
    let path: String?
    let alt: String
    let store: ComputerStore?
    var size = Size.full
    /// Tells two states of the same file apart.
    var version = ""
    /// Nothing is drawn until the image is there.
    var isGuess = false
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size == .thumbnail ? 10 : Radius.card, style: .continuous)
        let entry = path.flatMap { path in store.flatMap { RowImages.shared.entries[RowImages.key(path, version, $0)] } }
        Group {
            if case .image(let image, let aspect)? = entry, let path, let store {
                Button { model.router.present(.image(store.id, path: path)) } label: {
                    switch size {
                    case .thumbnail: image.resizable().scaledToFill().frame(width: 72, height: 72).clipShape(shape)
                    case .strip: image.resizable().scaledToFill().frame(width: 200 * min(max(aspect, 0.6), 1.6), height: 200).clipShape(shape)
                    case .full: image.resizable().aspectRatio(aspect, contentMode: .fit).frame(maxHeight: 420).clipShape(shape)
                    }
                }
                .buttonStyle(.plain)
            } else if isGuess {
                Color.clear.frame(width: 0, height: 0)
            } else {
                shape.fill(cx.bgRaised)
                    .frame(width: size == .full ? nil : side, height: side)
                    .overlay { if isMissing(entry) { missing } }
            }
        }
        .accessibilityLabel(Text(verbatim: alt.isEmpty ? "Image" : alt))
        .task(id: [path, version]) { if let path, let store { await RowImages.shared.show(path, version: version, from: store) } }
    }

    private var side: CGFloat {
        switch size {
        case .thumbnail: 72
        case .strip: 200
        case .full: 240
        }
    }

    private func isMissing(_ entry: RowImages.Entry?) -> Bool {
        if case .failed? = entry { return true }
        return path == nil || store == nil
    }

    private var missing: some View {
        VStack(spacing: Space.x4) {
            Image(systemName: "photo").font(CxFont.cardTitle).foregroundStyle(cx.textFaint)
            if size != .thumbnail { Text("Image not available").font(CxFont.label).foregroundStyle(cx.textMuted) }
        }
    }
}

// MARK: Code

/// A code block: a header with the word of `CodeLexer.headerWord` and a copy button, the code in mono coloured by `CodeLexer`,
/// also while it streams, sideways scrolling unless Settings says wrap (UI spec 5.8). At most 400 lines are coloured.
struct CodeBlockView: View {
    let code: String
    var language: String?
    var wraps = false
    var toggleWrap: (() -> Void)?
    /// Lines shown here; the rest is behind "Show all".
    private static let maxLines = 30
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let lines = code.split(separator: "\n", omittingEmptySubsequences: false)
        let isLong = lines.count > Self.maxLines, shown = isLong ? lines.prefix(Self.maxLines).joined(separator: "\n") : code
        VStack(alignment: .leading, spacing: 0) {
            header
            if wraps { text(shown) } else { ScrollView(.horizontal, showsIndicators: false) { text(shown).fixedSize() }.scrollBounceBehavior(.basedOnSize, axes: .horizontal) }
            if isLong {
                Hairline()
                Button { model.router.present(.selectText(code)) } label: {
                    Text("Show all \(lines.count) lines").font(CxFont.label).foregroundStyle(cx.accent)
                        .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading).padding(.horizontal, Space.x12).contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
        }
        .background(cx.bgSunken)
        .clipShape(.rect(cornerRadius: Radius.box))
        .overlay(RoundedRectangle(cornerRadius: Radius.box, style: .continuous).inset(by: 0.25).stroke(cx.border, lineWidth: 0.5))
    }

    private var header: some View {
        HStack(spacing: 0) {
            Text(CodeLexer.headerWord(language)).font(CxFont.caption.weight(.medium)).foregroundStyle(cx.textMuted).lineLimit(1).truncationMode(.middle)
                .accessibilityHidden(true)
            Spacer(minLength: Space.x8)
            if let toggleWrap {
                Button(action: toggleWrap) {
                    Image(systemName: "text.alignleft").font(CxFont.label).foregroundStyle(wraps ? cx.onProminent : cx.textMuted)
                        .frame(width: 26, height: 22).background(wraps ? cx.prominent : .clear, in: .rect(cornerRadius: Radius.inline))
                        .frame(width: 44, height: 44).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Wrap lines")
                .accessibilityAddTraits(wraps ? .isSelected : [])
            }
            CopyButton(text: code, label: "Copy code")
        }
        .padding(.leading, Space.x12)
        // The buttons are 44 to the finger and reach over the header's edges.
        .frame(height: 34)
    }

    private var lineCount: Int { code.count { $0 == "\n" } + 1 }

    private func text(_ shown: String) -> some View {
        Text(coloured(shown)).cxCode().lineSpacing(4).foregroundStyle(cx.synPlain)
            .padding(.top, 9).padding(.horizontal, Space.x12).padding(.bottom, Space.x10)
            .frame(maxWidth: wraps ? .infinity : nil, alignment: .leading)
            .accessibilityLabel(Text(verbatim: "Code, \(CodeLexer.headerWord(language)), \(Wording.count(lineCount, "line"))"))
            .accessibilityAction(named: "Copy") { Clipboard.copy(code) }
            .accessibilityAction(named: "Select text") { model.router.present(.selectText(code)) }
    }

    private func coloured(_ shown: String) -> AttributedString {
        CodeLexer.tokens(shown, language: language).reduce(into: AttributedString()) { whole, token in
            var part = AttributedString(token.text)
            part.foregroundColor = cx.colour(token.kind)
            whole += part
        }
    }
}

/// `doc.on.doc` that turns into a check for a moment. 44 square to the finger.
struct CopyButton: View {
    let text: String
    let label: String
    @Environment(\.cx) private var cx

    var body: some View {
        let copied = CopyMark.shared.text == text
        Button {
            Clipboard.copy(text)
            CopyMark.shared.show(text)
        } label: {
            Image(systemName: copied ? "checkmark" : "doc.on.doc").font(CxFont.choice).foregroundStyle(cx.textMuted).frame(width: 44, height: 44).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: copied ? "Copied" : label))
        .sensoryFeedback(.impact(weight: .light), trigger: copied) { _, isCopied in isCopied }
    }
}

/// What was copied a moment ago. Not in the button: a cell goes to another row, and the check mark must not go with it.
@Observable private final class CopyMark {
    static let shared = CopyMark()
    private(set) var text: String?
    @ObservationIgnored private var end: Task<Void, Never>?

    func show(_ text: String) {
        self.text = text
        end?.cancel()
        end = Task {
            try? await Task.sleep(for: .seconds(Motion.copiedMark))
            if !Task.isCancelled { self.text = nil }
        }
    }
}
