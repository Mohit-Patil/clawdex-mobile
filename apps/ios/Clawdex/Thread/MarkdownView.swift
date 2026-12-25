import ClawdexKit
import SwiftUI

/// Draws Markdown blocks, 10 apart: one `Text` per paragraph, heading and list item, a `CodeBlockView` per code block,
/// a table in a sideways scroller (UI spec 5.8). Callers pass `MarkdownParser.blocks(from:)` for finished text and
/// `LiveText.blocks` for text that streams. Also used by the plan box of a plan review card and by the plan sheet.
struct MarkdownView: View {
    let blocks: [MarkdownBlock]
    @Environment(\.cx) private var cx

    var body: some View {
        // Seam body. The thread piece draws each block kind; this shows every block's plain text.
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                if case .code(let language, let text, _) = block {
                    CodeBlockView(code: text, language: language)
                } else {
                    Text(block.plainText).font(CxFont.body).foregroundStyle(cx.textPrimary).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

/// A code block: a header with the language and a copy button, the code in mono coloured by `CodeLexer`, sideways
/// scrolling unless Settings says wrap (UI spec 5.8). At most 400 lines are coloured.
struct CodeBlockView: View {
    let code: String
    var language: String?

    var body: some View {
        // Seam body. The thread piece adds the header, the colours and the scroller.
        MonoBox(text: code, copyable: true)
    }
}
