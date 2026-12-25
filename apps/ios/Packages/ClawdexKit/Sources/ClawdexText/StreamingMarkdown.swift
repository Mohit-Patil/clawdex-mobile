import Foundation

/// Markdown that grows. Appending re-parses only the tail, so cost follows the size of the last block, not of the message.
///
/// Rule: a top-level block is final once a later top-level block has started on a complete line. Final blocks are kept
/// and never parsed again; the rest of the text (the tail) is parsed on every append.
/// Guarantee (tested): after every append `blocks` equals `MarkdownParser.blocks(from: text)`, except that a link
/// reference definition which arrives later does not reach back into final blocks.
public struct StreamingMarkdown: Sendable, Equatable {
    public private(set) var text = ""
    public private(set) var blocks: [MarkdownBlock] = []
    /// How many leading `blocks` are final. A view may cache what it built for them.
    public private(set) var finalCount = 0
    private var tailStart = 0 // UTF-8 offset of the tail, always at a line start
    /// UTF-8 bytes of the tail: the part that is parsed again on every append.
    public var tailBytes: Int { text.utf8.count - tailStart }

    public init() {}

    public init(_ text: String) {
        append(text)
    }

    /// Adds text. Rule: only the tail after the last block boundary that can no longer change is parsed again.
    public mutating func append(_ delta: String) {
        guard !delta.isEmpty else { return }
        text += delta
        let tail = String(decoding: text.utf8.dropFirst(tailStart), as: UTF8.self)
        let parsed = MarkdownParser.blocksWithLines(from: tail)
        var tailBlocks = parsed.map(\.block)
        if case .code(let language, let code, _)? = tailBlocks.last, !StreamingMarkdown.endsWithFence(tail) {
            tailBlocks[tailBlocks.count - 1] = .code(language: language, text: code, isOpen: true)
        }
        blocks = blocks.prefix(finalCount) + tailBlocks
        // Freeze everything before the last block, once the last block's first line is complete.
        guard parsed.count >= 2, let line = parsed[parsed.count - 1].line, line >= 2 else { return }
        var offset = 0, newlines = 0, lineStart: Int?
        for byte in tail.utf8 {
            offset += 1
            guard byte == UInt8(ascii: "\n") else { continue }
            newlines += 1
            if newlines == line - 1 { lineStart = offset }
            if newlines == line { break }
        }
        guard let lineStart, newlines >= line else { return }
        finalCount += parsed.count - 1
        tailStart += lineStart
    }

    /// Replaces everything, for the case where the agent's final text differs from what was streamed.
    public mutating func replace(with full: String) {
        self = StreamingMarkdown(full)
    }

    private static func endsWithFence(_ tail: String) -> Bool {
        guard let last = tail.split(separator: "\n", omittingEmptySubsequences: true).last else { return false }
        let line = last.trimmingCharacters(in: .whitespaces)
        return (line.hasPrefix("```") || line.hasPrefix("~~~")) && Set(line).count == 1 && tail.components(separatedBy: "\n").filter {
            let t = $0.trimmingCharacters(in: .whitespaces)
            return t.hasPrefix("```") || t.hasPrefix("~~~")
        }.count % 2 == 0
    }
}
