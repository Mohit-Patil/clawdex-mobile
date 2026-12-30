import Foundation

/// What a line of a patch is.
public enum DiffLineKind: String, Sendable, Hashable { case context, added, removed }

/// One line of a patch with its numbers in the old and the new file.
public struct DiffLine: Sendable, Hashable {
    public var kind: DiffLineKind
    public var text: String
    public var oldNumber: Int?
    public var newNumber: Int?
    public init(kind: DiffLineKind, text: String, oldNumber: Int?, newNumber: Int?) {
        self.kind = kind
        self.text = text
        self.oldNumber = oldNumber
        self.newNumber = newNumber
    }
}

/// One hunk of a patch.
public struct DiffHunk: Sendable, Hashable {
    /// The text after the second `@@`, often the enclosing function.
    public var header: String
    public var oldStart: Int
    public var newStart: Int
    public var lines: [DiffLine]
    public init(header: String, oldStart: Int, newStart: Int, lines: [DiffLine]) {
        self.header = header
        self.oldStart = oldStart
        self.newStart = newStart
        self.lines = lines
    }
}

/// One file of a patch with its hunks.
public struct DiffFile: Sendable, Hashable {
    public var oldPath: String?
    public var newPath: String?
    public var isBinary: Bool
    public var hunks: [DiffHunk]
    public init(oldPath: String?, newPath: String?, isBinary: Bool = false, hunks: [DiffHunk] = []) {
        self.oldPath = oldPath
        self.newPath = newPath
        self.isBinary = isBinary
        self.hunks = hunks
    }
    public var path: String { newPath ?? oldPath ?? "" }
    public var additions: Int { hunks.reduce(0) { $0 + $1.lines.count(where: { $0.kind == .added }) } }
    public var deletions: Int { hunks.reduce(0) { $0 + $1.lines.count(where: { $0.kind == .removed }) } }
}

/// Parses unified diff text. It never throws: what it cannot read is skipped.
public enum UnifiedDiff {
    /// Parses `git diff` output, or a bare patch that starts at `---` or `@@`. Unknown lines are skipped; it never throws.
    /// Rules: `/dev/null` is a nil path; the `a/` and `b/` prefixes are removed; "\ No newline at end of file" is dropped;
    /// line numbers count from the hunk header.
    public static func parse(_ text: String) -> [DiffFile] {
        var files: [DiffFile] = []
        var oldNumber = 0, newNumber = 0
        func path(_ raw: Substring) -> String? {
            let value = raw.split(separator: "\t").first.map(String.init) ?? String(raw)
            if value == "/dev/null" { return nil }
            return value.hasPrefix("a/") || value.hasPrefix("b/") ? String(value.dropFirst(2)) : value
        }
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.hasPrefix("diff --git ") {
                files.append(DiffFile(oldPath: nil, newPath: nil))
            } else if line.hasPrefix("--- ") {
                if files.isEmpty || !(files[files.count - 1].hunks.isEmpty) { files.append(DiffFile(oldPath: nil, newPath: nil)) }
                files[files.count - 1].oldPath = path(line.dropFirst(4))
            } else if line.hasPrefix("+++ "), !files.isEmpty, files[files.count - 1].hunks.isEmpty {
                files[files.count - 1].newPath = path(line.dropFirst(4))
            } else if line.hasPrefix("Binary files "), !files.isEmpty {
                files[files.count - 1].isBinary = true
            } else if line.hasPrefix("@@") {
                let parts = line.split(separator: " ", maxSplits: 4, omittingEmptySubsequences: true)
                guard parts.count >= 3 else { continue }
                func start(_ part: Substring) -> Int { Int(part.dropFirst().split(separator: ",").first ?? "") ?? 0 }
                oldNumber = start(parts[1])
                newNumber = start(parts[2])
                if files.isEmpty { files.append(DiffFile(oldPath: nil, newPath: nil)) }
                let header = parts.count > 4 ? String(parts[4]) : ""
                files[files.count - 1].hunks.append(DiffHunk(header: header, oldStart: oldNumber, newStart: newNumber, lines: []))
            } else if !files.isEmpty, !files[files.count - 1].hunks.isEmpty, let first = line.first, "+- ".contains(first) {
                let body = String(line.dropFirst())
                let hunk = files[files.count - 1].hunks.count - 1
                switch first {
                case "+":
                    files[files.count - 1].hunks[hunk].lines.append(DiffLine(kind: .added, text: body, oldNumber: nil, newNumber: newNumber))
                    newNumber += 1
                case "-":
                    files[files.count - 1].hunks[hunk].lines.append(DiffLine(kind: .removed, text: body, oldNumber: oldNumber, newNumber: nil))
                    oldNumber += 1
                default:
                    files[files.count - 1].hunks[hunk].lines.append(DiffLine(kind: .context, text: body, oldNumber: oldNumber, newNumber: newNumber))
                    oldNumber += 1
                    newNumber += 1
                }
            }
        }
        return files
    }

    /// The coloured tokens of every line of a hunk, in the order of `hunk.lines`. `path` names the language by its extension.
    /// Rule: the lines are read together, because comments and long strings span lines. Two texts are read: the unchanged
    /// lines with the removed ones, and the unchanged lines with the added ones; an unchanged line takes its tokens from the
    /// second. The tokens of a line joined are the line. Call it once when a file's patch arrives, never while drawing.
    public static func tokens(_ hunk: DiffHunk, path: String) -> [[CodeToken]] {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        let language = name.contains(".") ? name.split(separator: ".").last.map(String.init) : nil
        func side(_ other: DiffLineKind) -> [[CodeToken]] {
            lines(CodeLexer.tokens(hunk.lines.filter { $0.kind != other }.map(\.text).joined(separator: "\n"), language: language))
        }
        var old = side(.added).makeIterator(), new = side(.removed).makeIterator()
        return hunk.lines.map { line in
            switch line.kind {
            case .removed: return old.next() ?? []
            case .added: return new.next() ?? []
            case .context:
                _ = old.next()
                return new.next() ?? []
            }
        }
    }

    /// Cuts tokens at line ends.
    private static func lines(_ tokens: [CodeToken]) -> [[CodeToken]] {
        var lines: [[CodeToken]] = [[]]
        for token in tokens {
            for (index, part) in token.text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                if index > 0 { lines.append([]) }
                if !part.isEmpty { lines[lines.count - 1].append(CodeToken(token.kind, String(part))) }
            }
        }
        return lines
    }

    /// The part of a removed and an added line that differs, for the word tint. Rule: trim the common prefix and suffix
    /// (whole characters); mark what is left on each side; return nil when less than a third of the longer line is shared.
    public static func changedRanges(old: String, new: String) -> (old: Range<Int>, new: Range<Int>)? {
        let a = Array(old), b = Array(new)
        var prefix = 0
        while prefix < min(a.count, b.count), a[prefix] == b[prefix] { prefix += 1 }
        var suffix = 0
        while suffix < min(a.count, b.count) - prefix, a[a.count - 1 - suffix] == b[b.count - 1 - suffix] { suffix += 1 }
        guard (prefix + suffix) * 3 >= max(a.count, b.count) else { return nil }
        return (prefix..<(a.count - suffix), prefix..<(b.count - suffix))
    }
}
