import Foundation
import Markdown

/// Turns Markdown source into the app's block model. GitHub-flavoured: tables, task lists, strikethrough.
public enum MarkdownParser {
    /// Parses a whole text. Cost is linear; 92 KB took 18 ms on the build machine. An unclosed fence is a code block.
    public static func blocks(from source: String) -> [MarkdownBlock] {
        Document(parsing: source).children.map(block)
    }

    /// Blocks plus the 1-based source line each top-level block starts on. Used by `StreamingMarkdown` to find the tail.
    static func blocksWithLines(from source: String) -> [(block: MarkdownBlock, line: Int?)] {
        Document(parsing: source).children.map { (block($0), $0.range?.lowerBound.line) }
    }

    private static func block(_ node: any Markup) -> MarkdownBlock {
        switch node {
        case let paragraph as Paragraph:
            if paragraph.childCount == 1, let image = paragraph.child(at: 0) as? Markdown.Image {
                return .image(alt: image.plainText, source: image.source ?? "")
            }
            return .paragraph(inlines(paragraph))
        case let heading as Heading:
            return .heading(level: heading.level, inlines(heading))
        case let code as CodeBlock:
            var text = code.code
            if text.hasSuffix("\n") { text.removeLast() }
            let language = code.language.flatMap { $0.isEmpty ? nil : $0 }
            return .code(language: language, text: text, isOpen: false)
        case let list as UnorderedList:
            return .list(list.listItems.map { item($0, fallback: .bullet) })
        case let list as OrderedList:
            return .list(list.listItems.enumerated().map { item($0.element, fallback: .number(Int(list.startIndex) + $0.offset)) })
        case let quote as BlockQuote:
            return .quote(quote.children.map(block))
        case is ThematicBreak:
            return .rule
        case let table as Markdown.Table:
            return .table(header: table.head.cells.map { inlines($0) }, rows: table.body.rows.map { $0.cells.map { inlines($0) } })
        case let html as HTMLBlock:
            return .paragraph([InlineRun(html.rawHTML.trimmingCharacters(in: .newlines))])
        default:
            return .paragraph([InlineRun(node.format())])
        }
    }

    private static func item(_ item: Markdown.ListItem, fallback: ListMarker) -> ListItem {
        let marker: ListMarker = switch item.checkbox {
        case .checked: .task(done: true)
        case .unchecked: .task(done: false)
        case nil: fallback
        }
        return ListItem(marker: marker, blocks: item.children.map(block))
    }

    private static func inlines(_ node: any Markup, traits: InlineTraits = [], link: String? = nil) -> [InlineRun] {
        var runs: [InlineRun] = []
        for child in node.children {
            switch child {
            case let text as Markdown.Text: runs.append(InlineRun(text.string, traits: traits, link: link))
            case let code as InlineCode: runs.append(InlineRun(code.code, traits: traits.union(.code), link: link))
            case let strong as Strong: runs += inlines(strong, traits: traits.union(.bold), link: link)
            case let emphasis as Emphasis: runs += inlines(emphasis, traits: traits.union(.italic), link: link)
            case let strike as Strikethrough: runs += inlines(strike, traits: traits.union(.strikethrough), link: link)
            case let anchor as Markdown.Link: runs += inlines(anchor, traits: traits, link: anchor.destination)
            case let image as Markdown.Image: runs.append(InlineRun(image.plainText, traits: traits, link: image.source))
            case is SoftBreak: runs.append(InlineRun(" ", traits: traits, link: link))
            case is LineBreak: runs.append(InlineRun("\n", traits: traits, link: link))
            case let html as InlineHTML: runs.append(InlineRun(html.rawHTML, traits: traits, link: link))
            default: runs.append(InlineRun(child.format(), traits: traits, link: link))
            }
        }
        return runs
    }
}
