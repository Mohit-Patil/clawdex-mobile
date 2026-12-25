import ClawdexText
import Testing

struct MarkdownTests {
    @Test func blocks() {
        let blocks = MarkdownParser.blocks(from: "# Title\n\nSome **bold** and `code`.\n\n- [x] done\n- [ ] open\n\n```swift\nlet a = 1\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n")
        #expect(blocks.count == 5)
        #expect(blocks[0] == .heading(level: 1, [InlineRun("Title")]))
        #expect(blocks[1] == .paragraph([InlineRun("Some "), InlineRun("bold", traits: .bold), InlineRun(" and "), InlineRun("code", traits: .code), InlineRun(".")]))
        guard case .list(let items) = blocks[2] else { Issue.record("no list"); return }
        #expect(items.map(\.marker) == [.task(done: true), .task(done: false)])
        #expect(blocks[3] == .code(language: "swift", text: "let a = 1", isOpen: false))
        guard case .table(let header, let rows) = blocks[4] else { Issue.record("no table"); return }
        #expect(header.count == 2 && rows.count == 1)
    }

    /// The guarantee of `StreamingMarkdown`: any way of cutting the text into deltas gives the blocks of a full parse.
    @Test(arguments: [1, 3, 7, 40]) func streamingEqualsFullParse(step: Int) {
        let source = "First paragraph with `code`.\n\n1. one\n2. two\n\n```ts\nconst a = 1\n\nconst b = 2\n```\n\nLast **words** here.\n\n> quote\n"
        var streaming = StreamingMarkdown()
        var index = source.startIndex
        while index < source.endIndex {
            let next = source.index(index, offsetBy: step, limitedBy: source.endIndex) ?? source.endIndex
            streaming.append(String(source[index..<next]))
            index = next
        }
        #expect(streaming.text == source)
        #expect(streaming.blocks == MarkdownParser.blocks(from: source))
        #expect(streaming.finalCount >= 3)
    }

    /// A corpus of the cases that break naive tail parsing: a number that becomes a list, a setext heading, a table whose
    /// rule arrives late, lazy quote lines, loose lists, a fence inside a list, indented code, HTML, a rule after a list.
    static let hostile = """
    Intro line
    that continues.

    1. first
    2. second
       continued in the item

       ```sh
       echo nested
       ```
    3. third

    Heading by underline
    ====================

    | a | b |
    |---|---|
    | 1 | 2 |

    > quote starts
    lazy continuation

    - loose

    - list

        indented code
        more code

    <div>html block</div>

    Last *line* with `code`
    ---
    Tail without newline
    """

    /// Deterministic pseudo-random chunk sizes from 1 to 9, so the cut points fall in the middle of every construct.
    @Test(arguments: [1, 2, 3, 4, 5, 6, 7, 8]) func streamingEqualsFullParseOnHostileText(seed: UInt64) {
        var state = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        var streaming = StreamingMarkdown()
        var consumed = ""
        var rest = Substring(MarkdownTests.hostile)
        while !rest.isEmpty {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            let size = Int(state >> 33) % 9 + 1
            let piece = rest.prefix(size)
            rest = rest.dropFirst(size)
            streaming.append(String(piece))
            consumed += piece
            let full = MarkdownParser.blocks(from: consumed)
            // An open fence at the very end is marked open while it streams; a full parse cannot know that.
            let closed = streaming.blocks.map { block -> MarkdownBlock in
                if case .code(let language, let text, true) = block { return .code(language: language, text: text, isOpen: false) }
                return block
            }
            #expect(closed == full, "differs after \(consumed.count) characters, seed \(seed)")
            if closed != full { return }
        }
    }

    @Test func openFenceIsACodeBlock() {
        var streaming = StreamingMarkdown("Intro\n\n```swift\nlet a = 1\n")
        #expect(streaming.blocks.last == .code(language: "swift", text: "let a = 1", isOpen: true))
        streaming.append("```\n")
        #expect(streaming.blocks.last == .code(language: "swift", text: "let a = 1", isOpen: false))
    }
}

struct DiffTests {
    static let sample = "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -10,4 +10,5 @@ function f() {\n context\n-old line\n+new line\n+added\n context\n\\ No newline at end of file\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n"

    @Test func parsesFilesHunksAndNumbers() {
        let files = UnifiedDiff.parse(DiffTests.sample)
        #expect(files.map(\.path) == ["src/a.ts", "new.txt"])
        #expect(files[0].additions == 2 && files[0].deletions == 1)
        #expect(files[0].hunks[0].header == "function f() {")
        #expect(files[0].hunks[0].lines.map(\.kind) == [.context, .removed, .added, .added, .context])
        #expect(files[0].hunks[0].lines[1].oldNumber == 11)
        #expect(files[0].hunks[0].lines[3].newNumber == 12)
        #expect(files[1].oldPath == nil)
    }

    @Test func changedRanges() {
        let ranges = UnifiedDiff.changedRanges(old: "  const a = readFile(req)", new: "  const a = readFile(req, opts)")
        #expect(ranges?.old.isEmpty == true)
        #expect(ranges?.new == 24..<30)
        #expect(UnifiedDiff.changedRanges(old: "abc", new: "xyz") == nil)
    }

    @Test func aHunkIsColouredAsAWhole() {
        let hunk = UnifiedDiff.parse("@@ -1,4 +1,4 @@\n /* a comment\n-   that ends */\n+   that goes on\n+   and ends */\n let a = 1\n")[0].hunks[0]
        let tokens = UnifiedDiff.tokens(hunk, path: "src/a.swift")
        #expect(tokens.map { $0.map(\.text).joined() } == hunk.lines.map(\.text)) // the tokens of a line are the line
        #expect(tokens[1].allSatisfy { $0.kind == .comment } && tokens[2].allSatisfy { $0.kind == .comment } && tokens[3].allSatisfy { $0.kind == .comment })
        #expect(tokens[4].first?.kind == .keyword)
        #expect(UnifiedDiff.tokens(DiffHunk(header: "", oldStart: 1, newStart: 1, lines: []), path: "Makefile").isEmpty)
    }

    @Test func theHeaderOfACodeBlock() {
        #expect(CodeLexer.headerWord("ts title=\"a.ts\"") == "ts")
        #expect(CodeLexer.headerWord("12:15:app/Todo.tsx") == "Todo.tsx")
        #expect(CodeLexer.headerWord("swift linenos") == "swift")
        #expect(CodeLexer.headerWord(nil) == "Code" && CodeLexer.headerWord("  ") == "Code")
    }
}

struct TextToolTests {
    @Test func lexerKeepsEveryCharacter() {
        let code = "let a = \"x\" // c\n"
        #expect(CodeLexer.tokens(code, language: "swift").map(\.text).joined() == code)
        #expect(CodeLexer.tokens("", language: nil).isEmpty)
    }

    @Test func ansiAndCommandLabels() {
        #expect(AnsiText.plain("\u{1B}[32mPASS\u{1B}[0m ok\nold\rnew") == "PASS ok\nnew")
        #expect(CommandLabel.display("bash -lc \"npm test\"") == "npm test")
        #expect(CommandLabel.display("/bin/zsh -c 'cargo build'") == "cargo build")
        #expect(CommandLabel.display("npm run build") == "npm run build")
    }
}
