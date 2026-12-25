import Foundation

/// The kinds of code tokens. Each has one colour token.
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
    /// Languages with their own keyword table. Any other name, or nil, gets comments, strings and numbers only.
    public static let languages = ["swift", "typescript", "javascript", "tsx", "jsx", "python", "rust", "go", "json", "bash", "sh", "zsh",
                                   "yaml", "toml", "html", "css", "sql", "kotlin", "java", "c", "cpp", "ruby", "diff"]

    /// Rule: the tokens' texts joined equal `code` exactly. At most the first 400 lines are coloured; the rest is one plain token.
    public static func tokens(_ code: String, language: String?) -> [CodeToken] {
        // Seam body. The text piece replaces it; the rule above is the contract and is already tested.
        code.isEmpty ? [] : [CodeToken(.plain, code)]
    }
}
