import Foundation

/// Terminal output without its colour and cursor codes.
public enum AnsiText {
    /// Removes terminal escape sequences (colours, cursor moves) and carriage-return overwrites, so command output reads as text.
    /// Rule: drop `ESC [ ... final byte` and `ESC ] ... BEL`; for a line with `\r` keep what follows the last `\r`.
    public static func plain(_ text: String) -> String {
        var out = ""
        var iterator = text.unicodeScalars.makeIterator()
        while let scalar = iterator.next() {
            guard scalar == "\u{1B}" else {
                out.unicodeScalars.append(scalar)
                continue
            }
            guard let kind = iterator.next() else { break }
            if kind == "[" {
                while let next = iterator.next(), !(0x40...0x7E).contains(next.value) {}
            } else if kind == "]" {
                while let next = iterator.next(), next != "\u{07}" {}
            }
        }
        return out.split(separator: "\n", omittingEmptySubsequences: false)
            .map { line in line.split(separator: "\r", omittingEmptySubsequences: true).last.map(String.init) ?? "" }
            .joined(separator: "\n")
    }
}

/// A command as a step shows it.
public enum CommandLabel {
    /// The command a person should read. Rule: unwrap one `bash|zsh|sh -lc "..."` or `-c '...'` wrapper; otherwise unchanged.
    public static func display(_ command: String) -> String {
        let trimmed = command.trimmingCharacters(in: .whitespacesAndNewlines)
        for shell in ["bash", "zsh", "sh", "/bin/bash", "/bin/zsh", "/bin/sh"] {
            for flag in ["-lc", "-c"] {
                let prefix = "\(shell) \(flag) "
                guard trimmed.hasPrefix(prefix) else { continue }
                let rest = trimmed.dropFirst(prefix.count)
                guard let quote = rest.first, quote == "\"" || quote == "'", rest.last == quote, rest.count >= 2 else { continue }
                let inner = rest.dropFirst().dropLast()
                if !inner.contains(quote) { return String(inner) }
            }
        }
        return trimmed
    }
}
