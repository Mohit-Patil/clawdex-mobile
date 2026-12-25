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
    @Environment(\.cx) private var cx

    var body: some View {
        // Seam body. The Markdown piece draws each block kind; this shows every block's plain text.
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                if case .code(let language, let text, _) = block {
                    CodeBlockView(code: text, language: language, wraps: wrapsCode, toggleWrap: toggleWrap)
                } else {
                    Text(block.plainText).font(CxFont.body).foregroundStyle(cx.textPrimary).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

/// A code block: a header with the word of `CodeLexer.headerWord` and a copy button, the code in mono coloured by `CodeLexer`,
/// also while it streams, sideways scrolling unless Settings says wrap (UI spec 5.8). At most 400 lines are coloured.
struct CodeBlockView: View {
    let code: String
    var language: String?
    var wraps = false
    var toggleWrap: (() -> Void)?

    var body: some View {
        // Seam body. The Markdown piece adds the header, the colours and the scroller.
        MonoBox(text: code, copyable: true)
    }
}
