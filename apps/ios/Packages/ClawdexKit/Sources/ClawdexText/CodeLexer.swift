/// The kinds of code tokens. Each has one colour token. `type` is also for the names in data, as in `"name": 1`, and for shell
/// variables, `function` also for shell commands and for the attributes of a tag.
public enum TokenKind: String, Sendable, Hashable { case plain, comment, keyword, string, number, type, function, punctuation }

/// A stretch of code with one kind. The texts of all tokens joined are the input.
public struct CodeToken: Sendable, Hashable {
    public var kind: TokenKind
    public var text: String
    public init(_ kind: TokenKind, _ text: String) {
        self.kind = kind
        self.text = text
    }
}

/// A small lexer for colouring code. Not a parser: it never fails and never drops a character.
public enum CodeLexer {
    /// Languages with their own keyword table. Any other name, or nil, gets comments, strings and numbers only, and a text such as
    /// `md` or `log` stays plain.
    public static let languages = ["swift", "typescript", "javascript", "tsx", "jsx", "python", "rust", "go", "json", "bash", "sh", "zsh",
                                   "yaml", "toml", "html", "css", "sql", "kotlin", "java", "c", "cpp", "ruby", "diff"]

    /// The word in the header of a code block. Rule: the first word of what follows the fence's marks, up to the first space;
    /// for a cited file (`12:15:app/Todo.tsx`) the file's name; "Code" without one.
    public static func headerWord(_ fence: String?) -> String {
        guard let word = (fence ?? "").split(whereSeparator: \.isWhitespace).first else { return "Code" }
        let parts = word.split(separator: ":")
        guard parts.count >= 3, parts[0].allSatisfy(\.isNumber), parts[1].allSatisfy(\.isNumber) else { return String(word) }
        return parts[2...].joined(separator: ":").split(separator: "/").last.map(String.init) ?? String(word)
    }

    /// Rule: the tokens' texts joined equal `code` exactly. At most the first 400 lines are coloured, and of generated code
    /// with very long lines at most the first 64 KB; the rest is one plain token.
    ///
    /// `language` is what follows the marks of a code fence, or the extension of a file. For few text runs in a view,
    /// neighbours never have the same kind, and white space belongs to the token before it. Code that grows at the end, as in
    /// an answer that streams in, keeps its tokens except for the last few.
    public static func tokens(_ code: String, language: String?) -> [CodeToken] {
        var scanner = Scanner(code, CodeLanguage.named(language ?? ""))
        return scanner.run()
    }
}

/// Reads code once, from left to right, and looks only a few characters ahead.
private struct Scanner {
    private let bytes: [UInt8]
    private var language: CodeLanguage
    /// Nothing after this place is coloured.
    private var end = 0
    private var at = 0

    private var tokens: [CodeToken] = []
    /// The token that still grows is `bytes[start..<taken]`.
    private var kind = TokenKind.plain
    private var start = 0
    private var taken = 0

    /// True where a value can start, in a shell a command. There `/` opens a regular expression and `<a` an element.
    private var isValueStart = true
    /// The word after a shell's `<<`, until its lines are read.
    private var heredoc: ArraySlice<UInt8>?
    /// How many brackets of `${…}` and the like stand open. The limit keeps hostile text from using up the stack.
    private var nesting = 0

    init(_ code: String, _ language: CodeLanguage) {
        bytes = Array(code.utf8)
        self.language = language
        var lines = 0
        while end < min(bytes.count, 64 * 1024), lines < 400 {
            if bytes[end] == UInt8(ascii: "\n") { lines += 1 }
            end += 1
        }
        while end < bytes.count, isInsideCharacter(end) { end -= 1 }
    }

    mutating func run() -> [CodeToken] {
        switch language.style {
        case .code: code()
        case .markup: markup()
        case .diff: diff()
        case .plain: break
        }
        at = bytes.count
        take(.plain)
        finishToken()
        return tokens
    }

    // MARK: Reading and taking

    /// The byte at a distance from `at`, or zero outside the coloured part. Every mark of every language is ASCII, so one byte
    /// is enough to know it, and no token ends inside a character.
    private func peek(_ offset: Int = 0) -> Unicode.Scalar {
        let index = at + offset
        return index >= 0 && index < end ? Unicode.Scalar(bytes[index]) : "\0"
    }

    private func sees(_ mark: [UInt8]) -> Bool { bytes[at..<end].starts(with: mark) }

    /// True for every byte of a UTF-8 character except the first.
    private func isInsideCharacter(_ index: Int) -> Bool { bytes[index] & 0b1100_0000 == 0b1000_0000 }

    private func isWord(_ byte: Unicode.Scalar) -> Bool { byte.isLetter || byte.isDigit || language.wordMarks.contains(byte) }

    /// Moves over one character.
    private mutating func skip() {
        at = min(at + 1, end)
        while at < end, isInsideCharacter(at) { at += 1 }
    }

    /// Moves over a word and returns it.
    private mutating func skipWord() -> String {
        let start = at
        while isWord(peek()) { at += 1 }
        return text(from: start)
    }

    private func text(from start: Int) -> String { String(decoding: bytes[start..<at], as: UTF8.self) }

    /// Gives a kind to everything that was read since the last call. White space in front belongs to the token before.
    private mutating func take(_ kind: TokenKind) {
        while taken < at, Unicode.Scalar(bytes[taken]).isSpace { taken += 1 }
        guard taken < at else { return }
        if kind != self.kind {
            finishToken()
            self.kind = kind
        }
        taken = at
    }

    private mutating func finishToken() {
        if taken > start { tokens.append(CodeToken(kind, String(decoding: bytes[start..<taken], as: UTF8.self))) }
        start = taken
    }

    // MARK: Code

    /// Colours code up to `end`, or up to the bracket that closes the one in front of it.
    private mutating func code(until close: Unicode.Scalar? = nil) {
        let open: Unicode.Scalar = close == ")" ? "(" : "{"
        var depth = 0
        while at < end {
            if peek() == open { depth += 1 }
            if peek() == close {
                if depth == 0 { return }
                depth -= 1
            }
            token()
        }
    }

    /// Code inside a string or an element, with its brackets: `${…}`, `\(…)`, `#{…}`, `{…}`. `open` is the length of the first.
    private mutating func embeddedCode(open: Int) {
        let close: Unicode.Scalar = peek(open - 1) == "(" ? ")" : "}"
        at += open
        guard nesting < 16 else { return }
        nesting += 1
        take(.punctuation)
        isValueStart = true
        code(until: close)
        at = min(at + 1, end)
        take(.punctuation)
        nesting -= 1
    }

    /// Code in another language, up to a closing mark: `<script>…</script>`, `((…))`.
    private mutating func code(in embedded: CodeLanguage, until close: String) {
        let outer = (language, end)
        let close = Array(close.utf8)
        language = embedded
        end = at
        while end < outer.1, !bytes[end..<outer.1].starts(with: close) { end += 1 }
        isValueStart = true
        code()
        (language, end) = outer
    }

    private mutating func token() {
        if language.has(.shell), shellToken() { return }
        if peek().isSpace {
            at += 1
            return take(.plain)
        }
        if comment() || string(language.quotes) || number() || regularExpression() || element() || markedName() || word() { return }
        let mark = peek()
        at += 1
        take(language.has(.prose) ? .plain : .punctuation)
        if mark != "!" { isValueStart = mark != ")" && mark != "]" }
    }

    private mutating func comment() -> Bool {
        if language.has(.shell) || language.has(.prose), at > 0, !peek(-1).isSpace { return false } // `issue#12`, `dist/*`
        if let block = language.blockComment, sees(block.open) {
            at += block.open.count
            while at < end, !sees(block.close) { at += 1 }
            at = min(at + block.close.count, end)
        } else if language.lineComments.contains(where: sees) {
            while at < end, peek() != "\n" { at += 1 }
        } else {
            return false
        }
        take(.comment)
        return true
    }

    private mutating func string(_ quotes: [CodeLanguage.Quote]) -> Bool {
        if language.has(.rust), peek() == "'", !isCharacterLiteral { return false }
        guard let quote = quotes.first(where: { sees($0.open) }) else { return false }
        at += quote.open.count
        while at < end, !sees(quote.close), quote.isMultiline || peek() != "\n" {
            if let code = quote.code, sees(code) {
                take(.string)
                embeddedCode(open: code.count)
            } else {
                if quote.hasEscapes, peek() == "\\" { at += 1 }
                skip()
            }
        }
        if sees(quote.close) { at += quote.close.count }
        take(isKey(quoted: true) ? .type : .string)
        isValueStart = false
        return true
    }

    /// Rust: `'a'` is a character, `'a` a lifetime.
    private var isCharacterLiteral: Bool {
        var next = at + 2
        while next < end, isInsideCharacter(next) { next += 1 }
        return peek(1) == "\\" || next < end && bytes[next] == UInt8(ascii: "'")
    }

    /// `12`, `0x1F`, `1_000`, `2.5e-3`, `16px`, `.5`. The dots in `0..5` and `pair.5` do not belong to the number.
    private mutating func number() -> Bool {
        guard peek().isDigit || peek() == "." && peek(1).isDigit && peek(-1) != "." && !isWord(peek(-1)) else { return false }
        while isWord(peek()) || (peek() == "." || peek() == "-" && peek(-1) == "e") && peek(1).isDigit { at += 1 }
        take(.number)
        isValueStart = false
        return true
    }

    /// `/[/"]+/g`: a `/` between `[` and `]` does not end it.
    private mutating func regularExpression() -> Bool {
        guard language.has(.regularExpressions), isValueStart, peek() == "/" else { return false }
        var isInClass = false
        repeat {
            if peek() == "[" { isInClass = true }
            if peek() == "]" { isInClass = false }
            if peek() == "\\" { at += 1 }
            skip()
        } while at < end && peek() != "\n" && (peek() != "/" || isInClass)
        if peek() == "/" { at += 1 }
        _ = skipWord()
        take(.string)
        isValueStart = false
        return true
    }

    /// A name after a mark that gives it a kind: `@State`, `#include`, `.button`.
    private mutating func markedName() -> Bool {
        guard let kind = language.marks[peek()] else { return false }
        at += 1
        _ = skipWord()
        take(kind)
        isValueStart = false
        return true
    }

    private mutating func word() -> Bool {
        guard peek().isLetter || isWord(peek()) && isWord(peek(1)) && !peek(1).isDigit else { return false }
        let isMember = peek(-1) == "." && peek(-2) != "."
        let word = skipWord()
        if word.utf8.count <= 2, string(language.quotes) { return true } // the letters belong to the string: `f"…"`, `r#"…"#`
        let kind = kind(of: language.has(.ignoresCase) ? word.lowercased() : word, isMember: isMember)
        take(kind)
        isValueStart = kind == .keyword
        if kind == .keyword, ["func", "function", "fn", "def", "fun"].contains(word) { functionName() }
        return true
    }

    /// The name in `func name`. In `fun String.name()` and `def self.name()` the first word is not the name.
    private mutating func functionName() {
        while peek() == " " { at += 1 }
        take(.plain)
        let start = at
        _ = skipWord()
        guard peek() != "." else {
            at = start
            return
        }
        take(.function)
        isValueStart = false
    }

    /// The kind of the word before `at`.
    private func kind(of word: String, isMember: Bool) -> TokenKind {
        if isKey(quoted: false) { return .type }
        let isLabel = language.has(.labels) && peek() == ":" && word != "default"
        if !isMember, !isLabel, language.keywords.contains(word) { return .keyword }
        if language.types.contains(word) { return .type }
        let isCall = peek() == "(" || language.has(.rust) && peek() == "!" && peek(1) != "="
        let isType = language.has(.capitalTypes) && isCapitalized(word)
        if isCall, !isType, !language.has(.prose) { return .function }
        return isType ? .type : .plain
    }

    /// `Text` and `T`, but not `MAX_SIZE`: a name of capitals only is a constant.
    private func isCapitalized(_ word: String) -> Bool {
        let letters = word.unicodeScalars
        return letters.first?.isCapital == true && (letters.count == 1 || letters.contains(where: \.isSmall))
    }

    /// True if the word or string before `at` names a value: `"name": 1`, `name: x`, `name = 1`.
    private func isKey(quoted: Bool) -> Bool {
        guard let mark = language.keyMark else { return false }
        var offset = 0
        while peek(offset) == " " { offset += 1 }
        let next = peek(offset + 1)
        return peek(offset) == mark && (quoted || mark == "=" || next.isSpace || next == "\0")
    }

    // MARK: Shell

    private mutating func shellToken() -> Bool {
        let first = peek()
        switch first {
        case "\n":
            at += 1
            take(.plain)
            isValueStart = true
            heredocLines()
        case "\\":
            at += 1
            skip()
            take(.punctuation)
        case "$":
            variable()
        case "<" where peek(1) == "<":
            heredocMark()
        case "(" where peek(1) == "(": // a calculation, written as in C
            at += 2
            take(.punctuation)
            code(in: .c, until: "))")
        case "|", "&", ";", "`", "!", "(", ")", "{", "}", "[", "]", "<", ">", "=":
            at += 1
            take(.punctuation)
            isValueStart = switch first {
            case "|", "&", ";", "`", "!", "(": true
            case "{": peek().isSpace // `{a,b}` is a list of words
            default: false
            }
        case _ where isWord(first) && !first.isDigit:
            shellWord()
        default:
            return false
        }
        return true
    }

    /// `$HOME`, `$1`, `${name:-x}`. A `$` alone is a prompt, or belongs to the string or bracket after it.
    private mutating func variable() {
        at += 1
        if peek() == "{" {
            while at < end, peek(-1) != "}" { at += 1 }
        } else {
            while peek().isLetter || peek().isDigit { at += 1 }
        }
        guard peek(-1) != "$" else { return take(.punctuation) }
        take(.type)
        isValueStart = false
    }

    /// `NAME=`, a keyword, a command or one of its arguments.
    private mutating func shellWord() {
        let first = peek()
        let word = skipWord()
        if first.isLetter, peek() == "=" {
            take(.type)
            isValueStart = false
        } else if language.keywords.contains(word), isValueStart || word == "in" {
            take(.keyword)
            isValueStart = !["for", "in", "case", "select", "function"].contains(word)
        } else {
            take(isValueStart && first != "-" ? .function : .plain)
            isValueStart = false
        }
    }

    /// `<<EOF` or `<<-'EOF'`: the lines up to `EOF` are a string.
    private mutating func heredocMark() {
        at += 2
        while "-'\" ".unicodeScalars.contains(peek()) { at += 1 }
        let start = at
        while peek().isLetter || at > start && peek().isDigit { at += 1 }
        guard at > start else { return take(.punctuation) }
        heredoc = bytes[start..<at]
        if peek() == "'" || peek() == "\"" { at += 1 }
        take(.string)
        isValueStart = false
    }

    private mutating func heredocLines() {
        guard let word = heredoc else { return }
        heredoc = nil
        var isLast = false
        while at < end, !isLast {
            let line = at
            while at < end, peek() != "\n" { at += 1 }
            isLast = bytes[line..<at].lazy.filter { !Unicode.Scalar($0).isSpace }.elementsEqual(word)
            if !isLast { at = min(at + 1, end) }
        }
        take(.string)
    }

    // MARK: Markup

    /// HTML and XML: tags with text between them.
    private mutating func markup() {
        while at < end {
            guard peek() == "<", peek(1).isLetter || "/!?".unicodeScalars.contains(peek(1)) else {
                at += 1
                take(.plain)
                continue
            }
            if comment() { continue }
            let tag = tag()
            if tag.depth == 1, let embedded = CodeLanguage.embedded(in: tag.name) { code(in: embedded, until: "</\(tag.name)") }
        }
    }

    /// A tag from `<` to `>`. `depth` is 1 for `<a>`, -1 for `</a>` and 0 for `<a/>`.
    private mutating func tag() -> (name: String, depth: Int) {
        let isElement = language.has(.elements)
        let isClosing = peek(1) == "/"
        at += "/!?".unicodeScalars.contains(peek(1)) ? 2 : 1
        take(.punctuation)
        let start = at
        skipName()
        let name = text(from: start)
        take(isElement && isCapitalized(name) ? .type : .keyword)
        while at < end, peek() != "<", peek() != ">" {
            if string(CodeLanguage.Quote.attributes) || isElement && comment() { continue }
            let before = at
            if isElement, peek() == "{" {
                embeddedCode(open: 1)
            } else if peek(-1) == "=" { // a value without quotes
                while at < end, !peek().isSpace, peek() != ">" { at += 1 }
                take(.string)
            } else {
                skipName()
                take(.function)
            }
            if at == before { // white space or a mark
                at += 1
                take(.punctuation)
            }
        }
        let isEmpty = peek(-1) == "/"
        if peek() == ">" { at += 1 }
        take(.punctuation)
        return (name, isClosing ? -1 : isEmpty ? 0 : 1)
    }

    private mutating func skipName() {
        while at < end, !peek().isSpace, !"/=?<>".unicodeScalars.contains(peek()) { at += 1 }
    }

    /// An element with everything in it: `<Text size={2}>Hi {name}</Text>`.
    private mutating func element() -> Bool {
        guard language.has(.elements), peek() == "<" else { return false }
        guard peek(1) == "/" || isValueStart && (peek(1) == ">" || peek(1).isLetter && !isGeneric) else { return false }
        var depth = 0
        repeat {
            depth += tag().depth
            if depth > 0 { elementText() }
        } while depth > 0 && peek() == "<"
        isValueStart = true
        return true
    }

    /// `<T>(x: T)`, `<T, U>(x: T)`, `<T = A>(x: T)` and `<T extends A>(x: T)` begin a generic function, not an element.
    private var isGeneric: Bool {
        var next = at + 1
        while next < end, isWord(Unicode.Scalar(bytes[next])) { next += 1 }
        let rest = bytes[next..<end]
        return peek(1).isCapital && next == at + 2 || [",", " =", " extends "].contains { rest.starts(with: $0.utf8) }
    }

    /// The text between two tags. At a `}` it ends: then the element was cut off, as in a part of a diff.
    private mutating func elementText() {
        while at < end, peek() != "<", peek() != "}" {
            if peek() == "{" {
                embeddedCode(open: 1)
            } else {
                at += 1
                take(.plain)
            }
        }
    }

    // MARK: Diff

    private mutating func diff() {
        while at < end {
            let first = peek()
            while at < end, peek() != "\n" { at += 1 }
            at = min(at + 1, end)
            switch first { // strings are green, functions red
            case "+": take(.string)
            case "-": take(.function)
            case "@": take(.type)
            default: take(.plain)
            }
        }
    }
}

private extension Unicode.Scalar {
    var isSpace: Bool { self == " " || self == "\n" || self == "\t" || self == "\r" }
    var isDigit: Bool { self >= "0" && self <= "9" }
    var isSmall: Bool { self >= "a" && self <= "z" }
    var isCapital: Bool { self >= "A" && self <= "Z" }
    /// Every byte of a character outside ASCII counts as a letter.
    var isLetter: Bool { isSmall || isCapital || self == "_" || self == "$" || value >= 0x80 }
}
