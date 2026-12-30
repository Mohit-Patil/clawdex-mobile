/// What the lexer has to know about a language.
struct CodeLanguage {
    /// How a text is read: as code, as tags with text between them, by the first character of each line, or not at all.
    enum Style { case code, markup, diff, plain }

    struct Traits: OptionSet {
        let rawValue: Int
        /// `Text` is a type, because it starts with a capital letter.
        static let capitalTypes = Traits(rawValue: 1 << 0)
        /// A keyword before a colon is a name: `move(for: x)`, `{ type: 1 }`.
        static let labels = Traits(rawValue: 1 << 1)
        /// `/a+/` is a string where a value can start.
        static let regularExpressions = Traits(rawValue: 1 << 2)
        /// `<Text>Hi</Text>` is an element where a value can start.
        static let elements = Traits(rawValue: 1 << 3)
        /// `'a` is a lifetime, not a string, and `vec!` a macro.
        static let rust = Traits(rawValue: 1 << 4)
        /// Commands with arguments, `$HOME`, `<<EOF`.
        static let shell = Traits(rawValue: 1 << 5)
        /// `SELECT` is the same keyword as `select`.
        static let ignoresCase = Traits(rawValue: 1 << 6)
        /// Mostly words: punctuation stays plain, and `name(` is no call.
        static let prose = Traits(rawValue: 1 << 7)
    }

    /// How a string starts and ends.
    struct Quote {
        let open: [UInt8]
        let close: [UInt8]
        let isMultiline: Bool
        let hasEscapes: Bool
        /// The mark that opens code inside the string, such as `${`.
        let code: [UInt8]?

        init(_ open: String, _ close: String? = nil, multiline: Bool = false, escapes: Bool = true, code: String? = nil) {
            self.open = Array(open.utf8)
            self.close = Array((close ?? open).utf8)
            isMultiline = multiline
            hasEscapes = escapes
            self.code = code.map { Array($0.utf8) }
        }

        /// The strings in a tag.
        static let attributes = [Quote("\"", multiline: true, escapes: false), Quote("'", multiline: true, escapes: false)]
    }

    let style: Style
    let keywords: Set<String>
    /// Names of types that do not start with a capital letter, or that have only capitals.
    let types: Set<String>
    let lineComments: [[UInt8]]
    let blockComment: (open: [UInt8], close: [UInt8])?
    /// The first that fits counts, so `"""` stands before `"`.
    let quotes: [Quote]
    /// Marks that give the name after them a kind: `@State`.
    let marks: [Unicode.Scalar: TokenKind]
    /// The mark after the name of a value: `:` in `"name": 1`.
    let keyMark: Unicode.Scalar?
    /// What can be part of a word besides letters and digits.
    let wordMarks: String.UnicodeScalarView
    private let traits: Traits

    func has(_ trait: Traits) -> Bool { traits.contains(trait) }

    init(style: Style = .code, _ keywords: String = "", types: String = "", line: [String] = ["//"], block: (String, String)? = ("/*", "*/"),
         quotes: [Quote] = [], marks: [Unicode.Scalar: TokenKind] = [:], key: Unicode.Scalar? = nil, word: String = "", _ traits: Traits = []) {
        self.style = style
        self.keywords = Set(keywords.split(whereSeparator: \.isWhitespace).map(String.init))
        self.types = Set(types.split(whereSeparator: \.isWhitespace).map(String.init))
        lineComments = (line + ["#!/"]).map { Array($0.utf8) } // any script can start with `#!/bin/…`
        blockComment = block.map { (Array($0.0.utf8), Array($0.1.utf8)) }
        self.quotes = quotes
        self.marks = marks
        keyMark = key
        wordMarks = word.unicodeScalars
        self.traits = traits
    }
}

// MARK: - Names

extension CodeLanguage {
    /// `name` is what follows the marks of a code fence, or the extension of a file: `ts`, `ts title="a"`, `js{1,3}`, `12:15:app/Todo.tsx`.
    static func named(_ name: String) -> CodeLanguage {
        let word = name.split { " \t{,".contains($0) }.first ?? ""
        return switch word.split(separator: ".").last?.lowercased() ?? "" {
        case "swift": .swift
        case "typescript", "ts", "tsx", "mts", "cts": .typescript
        case "javascript", "js", "jsx", "mjs", "cjs": .javascript
        case "python", "py", "pyi": .python
        case "rust", "rs": .rust
        case "go", "golang": .go
        case "json", "jsonc", "json5", "jsonl": .json
        case "bash", "sh", "zsh", "shell": .bash
        case "yaml", "yml": .yaml
        case "toml": .toml
        case "html", "htm", "xml", "svg", "plist", "vue", "svelte": .html
        case "css", "scss", "less": .css
        case "sql": .sql
        case "kotlin", "kt", "kts": .kotlin
        case "java": .java
        case "c", "h": .c
        case "cpp", "c++", "cc", "cxx", "hpp", "hh", "objective-c", "objc", "m", "mm": .cpp
        case "ruby", "rb": .ruby
        case "diff", "patch": .diff
        case "markdown", "md", "text", "txt", "plaintext", "plain", "log": .plain
        default: .other
        }
    }

    /// The language between `<script>` or `<style>` and its end.
    static func embedded(in tag: String) -> CodeLanguage? {
        switch tag {
        case "script": .javascript
        case "style": .css
        default: nil
        }
    }
}

// MARK: - Tables

extension CodeLanguage {
    static let plain = CodeLanguage(style: .plain)
    static let diff = CodeLanguage(style: .diff)
    /// Any language without a table, and text without a language.
    static let other = CodeLanguage(line: ["//", "# "], quotes: [Quote("\""), Quote("'")], word: "-./@#'", .prose)

    static let swift = CodeLanguage("""
        actor any as associatedtype async await break case catch class continue convenience default defer deinit didSet do dynamic else enum
        extension fallthrough false fileprivate final for func get guard if import in indirect init inout internal is lazy let macro mutating
        nil nonisolated open operator override private protocol public repeat required rethrows return self Self set some static struct
        subscript super switch throw throws true try typealias unowned var weak where while willSet
        """, types: "URL UUID", quotes: [
            Quote("\"\"\"", multiline: true, code: "\\("), Quote("\"", code: "\\("),
            Quote("#\"\"\"", "\"\"\"#", multiline: true, escapes: false), Quote("#\"", "\"#", escapes: false),
        ], marks: ["@": .keyword, "#": .keyword], [.capitalTypes, .labels])

    private static let scriptKeywords = """
        as async await break case catch class const continue debugger default delete do else export extends false finally for from function if
        import in instanceof let new null of return static super switch this throw true try typeof undefined var void while yield
        """
    private static let scriptQuotes = [Quote("\""), Quote("'"), Quote("`", multiline: true, code: "${")]
    private static let scriptTraits: Traits = [.capitalTypes, .labels, .regularExpressions, .elements]
    static let javascript = CodeLanguage(scriptKeywords, types: "URL JSON", quotes: scriptQuotes, marks: ["@": .keyword], scriptTraits)
    static let typescript = CodeLanguage(scriptKeywords + """
         abstract declare enum implements infer interface is keyof namespace override private protected public readonly satisfies type
        """, types: "any bigint boolean never number object string symbol unknown URL JSON", quotes: scriptQuotes,
        marks: ["@": .keyword], scriptTraits)

    static let python = CodeLanguage("""
        and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda
        None nonlocal not or pass raise return self True try while with yield
        """, types: "bool bytes dict float frozenset int list object set str tuple type", line: ["#"], block: nil, quotes: [
            Quote("\"\"\"", multiline: true), Quote("'''", multiline: true), Quote("\""), Quote("'"),
        ], marks: ["@": .keyword], .capitalTypes)

    static let rust = CodeLanguage("""
        as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return
        self Self static struct super trait true type unsafe use where while
        """, types: "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize", quotes: [
            Quote("##\"", "\"##", multiline: true, escapes: false), Quote("#\"", "\"#", multiline: true, escapes: false),
            Quote("\"", multiline: true), Quote("'"),
        ], marks: ["'": .type], [.capitalTypes, .rust])

    /// A capital letter makes a name public in Go, not a type.
    static let go = CodeLanguage("""
        break case chan const continue default defer else fallthrough false for func go goto if import interface iota map nil package range
        return select struct switch true type var
        """, types: """
        any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32
        uint64 uintptr
        """, quotes: [Quote("\""), Quote("'"), Quote("`", multiline: true, escapes: false)])

    static let json = CodeLanguage("true false null", quotes: [Quote("\""), Quote("'")], key: ":")

    static let bash = CodeLanguage("if then elif else fi for while until do done case esac in select function time sudo",
                                   line: ["#"], block: nil, quotes: [
            Quote("\"", multiline: true, code: "$("), Quote("'", multiline: true, escapes: false),
        ], word: "-./~:@%+,*?", .shell)

    static let yaml = CodeLanguage("true false null", line: ["#"], block: nil, quotes: [Quote("\""), Quote("'", escapes: false)],
                                   key: ":", word: "-./@#'", .prose)

    static let toml = CodeLanguage("true false", line: ["#"], block: nil, quotes: [
            Quote("\"\"\"", multiline: true), Quote("'''", multiline: true, escapes: false), Quote("\""), Quote("'", escapes: false),
        ], key: "=", word: "-.")

    static let html = CodeLanguage(style: .markup, line: [], block: ("<!--", "-->"))

    /// The keywords are the names of elements. `//` starts a comment only before a space, because of `url(https://…)`.
    static let css = CodeLanguage("""
        a abbr article aside audio blockquote body button canvas code dd div dl dt em footer form h1 h2 h3 h4 h5 h6 header html iframe img
        important input label li link main nav ol option p pre section select span strong svg table tbody td textarea th thead tr ul video
        """, line: ["// "], quotes: [Quote("\""), Quote("'")], marks: ["@": .keyword, ".": .function, "#": .number], key: ":", word: "-%")

    static let sql = CodeLanguage("""
        add all alter and any as asc begin between by cascade case check column commit conflict constraint create cross database declare
        default delete desc distinct do drop else end enum except exists explain filter foreign from full function grant group having if
        ilike in index inner insert intersect into is join key left like limit materialized not nothing null offset on or order outer over
        partition primary procedure references returning returns revoke right rollback schema select set table temporary then to transaction
        trigger true false truncate union unique update using values view when where window with
        """, types: """
        bigint bigserial blob boolean bytea char date datetime decimal double float int integer interval json jsonb numeric real serial
        smallint text time timestamp timestamptz tinyint uuid varchar
        """, line: ["--"], quotes: [Quote("'", multiline: true, escapes: false), Quote("\"", escapes: false), Quote("`", escapes: false)],
        .ignoresCase)

    static let kotlin = CodeLanguage("""
        abstract as break by catch class companion const constructor continue data do else enum false finally for fun if import in init inner
        interface internal is lateinit null object open operator out override package private protected public return sealed super suspend
        this throw true try typealias val var vararg when where while
        """, quotes: [Quote("\"\"\"", multiline: true, escapes: false, code: "${"), Quote("\"", code: "${"), Quote("'")],
        marks: ["@": .keyword], .capitalTypes)

    static let java = CodeLanguage("""
        abstract assert break case catch class const continue default do else enum extends false final finally for if implements import
        instanceof interface native new null package permits private protected public record return sealed static strictfp super switch
        synchronized this throw throws transient true try var volatile while yield
        """, types: "boolean byte char double float int long short void", quotes: [Quote("\"\"\"", multiline: true), Quote("\""), Quote("'")],
        marks: ["@": .keyword], .capitalTypes)

    private static let cKeywords = """
        break case const continue default do else enum extern false for goto if inline register return sizeof static struct switch true
        typedef union volatile while NULL
        """
    private static let cTypes = """
        bool char double float int int8_t int16_t int32_t int64_t long short signed size_t ssize_t uint8_t uint16_t uint32_t uint64_t
        uintptr_t unsigned void
        """
    /// `'` can be part of a number: `1'000`.
    static let c = CodeLanguage(cKeywords, types: cTypes, quotes: [Quote("\""), Quote("'")], marks: ["#": .keyword], word: "'", .capitalTypes)
    static let cpp = CodeLanguage(cKeywords + """
         auto catch class concept consteval constexpr constinit co_await co_return co_yield decltype delete explicit export final friend
         mutable namespace new noexcept nullptr operator override private protected public requires static_assert static_cast template this
         throw try typename using virtual
        """, types: cTypes + """
         array map optional pair set shared_ptr string string_view unique_ptr unordered_map unordered_set vector
        """, quotes: [
            Quote("R\"(", ")\"", multiline: true, escapes: false), Quote("@\"", "\""), Quote("\""), Quote("'"),
        ], marks: ["#": .keyword, "@": .keyword], word: "'", .capitalTypes)

    static let ruby = CodeLanguage("""
        alias and begin break case class def do else elsif end ensure extend false for if in include loop module next nil not or private
        protected public raise redo require require_relative rescue retry return self super then true undef unless until when while yield
        """, line: ["#"], block: ("=begin", "=end"), quotes: [
            Quote("\"", code: "#{"), Quote("'"), Quote("%w[", "]", multiline: true), Quote("%w(", ")", multiline: true),
        ], [.capitalTypes, .labels, .regularExpressions])
}
