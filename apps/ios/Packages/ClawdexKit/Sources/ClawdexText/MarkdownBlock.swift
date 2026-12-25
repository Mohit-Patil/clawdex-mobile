import Foundation

// The app's own Markdown model. swift-markdown is imported only in MarkdownParser.swift, because its `Text`, `Link`,
// `Table` and `Image` collide with SwiftUI's names. Views draw these values and never see the parser.

/// The styles a stretch of inline text can carry.
public struct InlineTraits: OptionSet, Sendable, Hashable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let bold = InlineTraits(rawValue: 1)
    public static let italic = InlineTraits(rawValue: 2)
    public static let code = InlineTraits(rawValue: 4)
    public static let strikethrough = InlineTraits(rawValue: 8)
}

/// A stretch of inline text with one style. A soft line break is a run with text " "; a hard break is "\n".
public struct InlineRun: Sendable, Hashable {
    public var text: String
    public var traits: InlineTraits
    public var link: String?
    public init(_ text: String, traits: InlineTraits = [], link: String? = nil) {
        self.text = text
        self.traits = traits
        self.link = link
    }
}

/// What stands in front of a list item.
public enum ListMarker: Sendable, Hashable { case bullet, number(Int), task(done: Bool) }

/// One item of a list with the blocks inside it.
public struct ListItem: Sendable, Hashable {
    public var marker: ListMarker
    public var blocks: [MarkdownBlock]
    public init(marker: ListMarker, blocks: [MarkdownBlock]) {
        self.marker = marker
        self.blocks = blocks
    }
}

/// One block of Markdown as the views draw it.
public indirect enum MarkdownBlock: Sendable, Hashable {
    case paragraph([InlineRun])
    case heading(level: Int, [InlineRun])
    /// `isOpen`: the closing fence has not arrived yet. Drawn as a code block all the same.
    case code(language: String?, text: String, isOpen: Bool)
    case list([ListItem])
    case quote([MarkdownBlock])
    case table(header: [[InlineRun]], rows: [[[InlineRun]]])
    case rule
    case image(alt: String, source: String)

    /// The text a person would copy: no Markdown marks, blocks separated by one empty line.
    public var plainText: String {
        func join(_ runs: [InlineRun]) -> String { runs.map(\.text).joined() }
        switch self {
        case .paragraph(let runs), .heading(_, let runs): return join(runs)
        case .code(_, let text, _): return text
        case .list(let items): return items.map { $0.blocks.map(\.plainText).joined(separator: "\n") }.joined(separator: "\n")
        case .quote(let blocks): return blocks.map(\.plainText).joined(separator: "\n\n")
        case .table(let header, let rows): return ([header] + rows).map { $0.map(join).joined(separator: "\t") }.joined(separator: "\n")
        case .rule: return ""
        case .image(let alt, _): return alt
        }
    }
}
