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
    @Environment(\.isLargeText) private var isLargeText
    @ScaledMetric(relativeTo: .caption) private var scale: CGFloat = 1

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            // At the accessibility sizes the numbers go and the sign stays (UI spec 4.1).
            if let number, !isLargeText {
                Text(verbatim: "\(number)").cxMonoMicro().monospacedDigit().foregroundStyle(cx.textMuted).lineLimit(1).minimumScaleFactor(0.7)
                    .frame(width: 32 * scale, alignment: .trailing)
            }
            Text(kind == .added ? "+" : kind == .removed ? "\u{2212}" : " ").cxMonoSmall().foregroundStyle(bar ?? cx.textMuted).frame(width: 10 * scale)
                .padding(.leading, number == nil || isLargeText ? Space.x6 : 0)
            Text(code).cxMonoSmall().lineSpacing(5).foregroundStyle(cx.synPlain).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 3)
                .padding(.trailing, Space.x8)
        }
        .padding(.vertical, 2.5)
        .frame(minHeight: 20)
        .background(kind == .added ? cx.diffAddBg : kind == .removed ? cx.diffDelBg : Color.clear)
        .overlay(alignment: .leading) { if let bar { Rectangle().fill(bar).frame(width: 3) } }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: spoken))
    }

    private var bar: Color? { kind == .added ? cx.diffAddBar : kind == .removed ? cx.diffDelBar : nil }

    private var code: AttributedString {
        // A line without text keeps the height of a line.
        guard !text.isEmpty else { return AttributedString(" ") }
        var line = AttributedString()
        if let tokens {
            for token in tokens {
                var part = AttributedString(token.text)
                part.foregroundColor = cx.colour(token.kind)
                line += part
            }
        } else {
            line = AttributedString(text)
        }
        if let changed, kind != .context, !changed.isEmpty, changed.upperBound <= line.characters.count {
            let start = line.index(line.startIndex, offsetByCharacters: changed.lowerBound)
            line.fill(kind == .added ? cx.diffAddWord : cx.diffDelWord, start..<line.index(start, offsetByCharacters: changed.count))
        }
        return line
    }

    private var spoken: String {
        let line = number.map { "line \($0)" } ?? "line"
        return switch kind {
        case .added: "Added, \(line): \(text)"
        case .removed: "Removed, \(line): \(text)"
        case .context: "\(line.prefix(1).uppercased())\(line.dropFirst()): \(text)"
        }
    }
}

extension AttributedString {
    /// Puts a colour behind a stretch of the text.
    mutating func fill(_ color: Color, _ range: Range<AttributedString.Index>) {
        #if canImport(UIKit)
        self[range].backgroundColor = color
        #endif
    }
}

extension Cx {
    /// The colour of a kind of code token (UI spec 2.1).
    func colour(_ kind: TokenKind) -> Color {
        switch kind {
        case .plain: self.synPlain
        case .comment: self.synComment
        case .keyword: self.synKeyword
        case .string: self.synString
        case .number: self.synNumber
        case .type: self.synType
        case .function: self.synFunction
        case .punctuation: self.synPunct
        }
    }
}
