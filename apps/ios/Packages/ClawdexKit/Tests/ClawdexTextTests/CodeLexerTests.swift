import ClawdexText
import Testing

/// What holds for every text in every language. The colours are in `CodeLexerGoldenTests`.
struct CodeLexerTests {
    /// Marks that open or close something, words, and characters of several bytes. In any order, most of them stay open.
    private static let pieces = [
        "\"", "'", "`", "\"\"\"", "'''", "#\"", "\"#", "\\", "/*", "*/", "//", "#", "--", "<!--", "-->", "${", "$(", "\\(", "#{", "{", "}",
        "(", ")", "((", "))", "[", "]", "<", ">", "</", "/>", "<>", "<div", "<T", "<script>", "</script>", "<style>", "<<EOF", "EOF", "<<",
        "=", ":", ",", ";", ".", "/", "|", "&", "!", "@", "$", "+", "-", " ", "\t", "\n", "\r\n", "\0", "0x1F", "2.5e-3", "7", "a", "T",
        "name", "func", "return", "const", "SELECT", "é", "漢字", "👩‍👩‍👧", "🇩🇪", "\u{301}",
    ]

    private static let generated: [String] = {
        var random = SeededRandom()
        return (0..<200).map { _ in
            (0..<Int.random(in: 0...60, using: &random)).map { _ in pieces[Int.random(in: pieces.indices, using: &random)] }.joined()
        }
    }()

    @Test(arguments: CodeLexer.languages + ["unknown"]) func everyCharacterSurvives(language: String) {
        for text in Self.generated {
            let tokens = CodeLexer.tokens(text, language: language)
            #expect(tokens.map(\.text).joined().utf8.elementsEqual(text.utf8), "\(text.debugDescription)")
            // Few tokens: none is empty, no two of a kind are neighbours, and white space belongs to the token before it.
            #expect(tokens.first?.text != "" && zip(tokens, tokens.dropFirst()).allSatisfy { before, token in
                token.kind != before.kind && token.text.first?.isWhitespace == false
            }, "\(text.debugDescription)")
        }
    }

    /// An answer streams in, so its start is coloured again and again. Only the last three tokens may still change.
    @Test(arguments: CodeLexerGoldenTests.goldens) func growingTextKeepsItsTokens(golden: CodeLexerGoldenTests.Golden) {
        for (text, step) in [(golden.code, 10)] + Self.generated.map({ ($0, 100) }) {
            let whole = CodeLexer.tokens(text, language: golden.language)
            let places = Array(text.unicodeScalars.indices)
            for cut in stride(from: step / 2, to: places.count, by: step).map({ places[$0] }) {
                let start = CodeLexer.tokens(String(text[..<cut]), language: golden.language).dropLast(3)
                #expect(whole.starts(with: start), "\(text[..<cut].debugDescription)")
            }
        }
    }

    @Test func atMost400LinesAreColoured() {
        let line = "let a = 1\n"
        let tokens = CodeLexer.tokens(String(repeating: line, count: 500), language: "swift")
        #expect(Array(tokens.dropLast()) == CodeLexer.tokens(String(repeating: line, count: 400), language: "swift"))
        #expect(tokens.last == CodeToken(.plain, String(repeating: line, count: 100)))
    }

    @Test(arguments: [("ts", "`${"), ("tsx", "<a>{"), ("sh", "\"$("), ("html", "<script>"), ("c", "((((")])
    func deepNestingIsHarmless(language: String, open: String) {
        let text = String(repeating: open, count: 5_000)
        #expect(CodeLexer.tokens(text, language: language).map(\.text).joined() == text)
    }

    /// The limit falls into the middle of an `é`, which has two bytes.
    @Test func longLinesAreColouredUpTo64Kilobytes() {
        let tokens = CodeLexer.tokens("\"" + String(repeating: "é", count: 50_000), language: "json")
        #expect(tokens.map(\.kind) == [.string, .plain])
        #expect(tokens.map(\.text.utf8.count) == [64 * 1024 - 1, 50_000 * 2 + 1 - (64 * 1024 - 1)])
    }

    /// A little of every language, so that each table gives other tokens.
    private static let mixture = """
        <a>true</a> guard val { interface package pub SELECT unless sudo virtual typedef implements } "a": 1
        b = 2
        +c
        @media x
        """

    @Test func everyLanguageHasItsOwnTable() {
        let names = Dictionary(grouping: CodeLexer.languages + ["unknown", "text"]) { CodeLexer.tokens(Self.mixture, language: $0) }
        #expect(Set(names.values.filter { $0.count > 1 }) == [["typescript", "tsx"], ["javascript", "jsx"], ["bash", "sh", "zsh"]])
    }

    /// Short names, extensions, and what else can follow the marks of a code fence.
    @Test(arguments: [
        ("ts", "typescript"), ("mjs", "javascript"), ("py", "python"), ("rs", "rust"), ("golang", "go"), ("jsonc", "json"), ("shell", "bash"),
        ("yml", "yaml"), ("htm", "html"), ("scss", "css"), ("kt", "kotlin"), ("h", "c"), ("mm", "cpp"), ("c++", "cpp"), ("rb", "ruby"),
        ("patch", "diff"), ("md", "text"), ("log", "text"), ("Swift", "swift"), ("ts title=\"a.swift\"", "ts"), ("js{1,3}", "js"),
        ("12:15:app/Todo.py", "python"), ("", nil), ("dockerfile", nil),
    ]) func otherNames(name: String, language: String?) {
        #expect(CodeLexer.tokens(Self.mixture, language: name) == CodeLexer.tokens(Self.mixture, language: language))
    }

    @Test(arguments: [(400, Duration.milliseconds(3)), (4_000, .milliseconds(30))]) func speed(lines: Int, limit: Duration) throws {
        let code = try #require(CodeLexerGoldenTests.goldens.first { $0.language == "tsx" }).lines.map { $0.code + "\n" }
        let text = (0..<lines).map { code[$0 % code.count] }.joined()
        let best = try #require((0..<5).map { _ in ContinuousClock().measure { _ = CodeLexer.tokens(text, language: "tsx") } }.min())
        #if DEBUG
        #expect(best < .seconds(1)) // not optimised, and other tests run at the same time
        #else
        #expect(best < limit)
        #endif
    }
}

/// The same numbers on every run, so that a failure can be repeated.
private struct SeededRandom: RandomNumberGenerator {
    private var state: UInt64 = 0

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        let mixed = (state ^ (state >> 30)) &* 0xBF58_476D_1CE4_E5B9
        let again = (mixed ^ (mixed >> 27)) &* 0x94D0_49BB_1331_11EB
        return again ^ (again >> 31)
    }
}
