import ClawdexKit
import SwiftUI

/// One line of a diff: the number and the sign as a hanging indent, the code wrapping at the code column, the tinted
/// background with its bar, the changed part of the line, and the code's colours. UI spec: 5.12 Diff ("Line",
/// "Columns", "Added / removed", "Colours"). Changes, the diff box of an approval, Step detail and the short diff
/// under an edit step all draw their lines with it.
struct DiffLineView: View {
    let kind: DiffLineKind
    let text: String
    /// The line's number in the new file, for a removed line in the old one. Nil leaves the number column out.
    var number: Int?
    /// The part of `text` that differs from the line it replaces, in characters (`UnifiedDiff.changedRanges`).
    var changed: Range<Int>?
    /// The line's coloured parts (`UnifiedDiff.tokens`, made once for a whole hunk). Nil draws `text` plain. A line is never
    /// lexed here: a comment that began lines above would lose its colour, and every drawing would pay for it.
    var tokens: [CodeToken]?
    @Environment(\.cx) private var cx

    var body: some View {
        // Seam body. The diff line piece draws the columns, the bar, the word tint and the colours.
        Text(text).cxMonoSmall().foregroundStyle(cx.synPlain)
            .padding(.leading, Space.page)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(kind == .added ? cx.diffAddBg : kind == .removed ? cx.diffDelBg : Color.clear)
    }
}
