import Foundation

/// What a Changes view shows. `.uncommitted`: Git's status of the session's folder. `.run`: the edits the agent reported
/// in one turn; it needs no repository and no call (`Turn.files`).
public enum ChangeScope: Hashable, Sendable, Codable {
    case uncommitted
    case run(TurnID)
}

/// One changed file of a folder or of a run, with its line counts.
public struct ChangedFile: Hashable, Sendable, Codable, Identifiable {
    public var id: String { path }
    public var path: String
    public var oldPath: String?
    public var change: FileChangeKind
    public var additions: Int
    public var deletions: Int
    /// Git's index holds changes of this file: its check circle in the commit sheet is on.
    public var isStaged: Bool
    /// The working tree holds changes that are not staged.
    public var isUnstaged: Bool
    public var isUntracked: Bool
    public init(path: String, oldPath: String? = nil, change: FileChangeKind = .modify, additions: Int = 0, deletions: Int = 0,
                isStaged: Bool = false, isUnstaged: Bool = true, isUntracked: Bool = false) {
        self.path = path
        self.oldPath = oldPath
        self.change = change
        self.additions = additions
        self.deletions = deletions
        self.isStaged = isStaged
        self.isUnstaged = isUnstaged
        self.isUntracked = isUntracked
    }
    /// Lockfiles and build output start folded with the tag "Generated". Rule: the file name is one of the names below,
    /// or ends in `.lock`, `.min.js`, `.min.css`, `.snap`, `.pb.go`, `.g.dart`.
    public var isGenerated: Bool {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        let names: Set<String> = ["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "Cargo.lock", "Podfile.lock", "Package.resolved", "composer.lock", "Gemfile.lock", "poetry.lock", "uv.lock", "go.sum", "bun.lockb"]
        return names.contains(name) || [".lock", ".min.js", ".min.css", ".snap", ".pb.go", ".g.dart"].contains { name.hasSuffix($0) }
    }
}

/// The changes of one scope. For `.uncommitted` it is Git's status of `cwd`.
public struct ChangeSet: Sendable, Codable, Equatable {
    public var cwd: String
    public var branch: String?
    /// At most 500, the first ones by path. `path` starts at `topLevel`, also when `cwd` is a folder below it.
    public var files: [ChangedFile]
    /// All changed files, also those that `files` leaves out.
    public var total: Int
    /// The top folder of the repository.
    public var topLevel: String
    /// Commits not yet pushed, and commits not yet pulled. Both 0 without an upstream.
    public var ahead: Int
    public var behind: Int
    /// The branch this one follows, for example `origin/main`. Nil: none yet; Push then publishes the branch.
    public var upstream: String?
    /// The repository has at least one remote.
    public var hasRemote: Bool
    /// No branch is checked out: `branch` is then the commit's short hash.
    public var isDetached: Bool
    public init(cwd: String, branch: String? = nil, files: [ChangedFile] = [], ahead: Int = 0, behind: Int = 0, upstream: String? = nil,
                hasRemote: Bool = true, isDetached: Bool = false, total: Int? = nil, topLevel: String? = nil) {
        self.cwd = cwd
        self.branch = branch
        self.files = files
        self.ahead = ahead
        self.behind = behind
        self.upstream = upstream
        self.hasRemote = hasRemote
        self.isDetached = isDetached
        self.total = max(total ?? files.count, files.count)
        self.topLevel = topLevel ?? cwd
    }
    /// The computer has more changed files than it named. Changes then says "Showing 500 of 1,240 files." and the commit
    /// sheet names `total` as long as everything is checked.
    public var isTruncated: Bool { total > files.count }
    /// Push is offered. Rule: a branch is checked out, there is a remote, and there is something to push or no upstream yet.
    public var canPush: Bool { !isDetached && hasRemote && (ahead > 0 || upstream == nil) }
    /// Pull is offered. Rule: a branch is checked out, it follows an upstream, and that one has commits this one lacks.
    public var canPull: Bool { !isDetached && upstream != nil && behind > 0 }
    public var additions: Int { files.reduce(0) { $0 + $1.additions } }
    public var deletions: Int { files.reduce(0) { $0 + $1.deletions } }
}

/// The unified diff of one file.
public struct FileDiff: Sendable, Codable, Equatable {
    public var text: String
    /// The diff was above the bridge's limit: `text` holds the first part, cut at a line end.
    public var tooLarge: Bool
    /// False when the agent reported hunks without positions: the view then shows no line numbers.
    public var hasLineNumbers: Bool
    public init(text: String, tooLarge: Bool = false, hasLineNumbers: Bool = true) {
        self.text = text
        self.tooLarge = tooLarge
        self.hasLineNumbers = hasLineNumbers
    }
}

/// One entry of a folder on the computer, for the folder picker.
public struct FolderEntry: Hashable, Sendable, Codable, Identifiable {
    public var id: String { path }
    public var path: String
    public var name: String
    public var isRepository: Bool
    public init(path: String, name: String, isRepository: Bool = false) {
        self.path = path
        self.name = name
        self.isRepository = isRepository
    }
}

/// One folder of the computer, for the folder picker.
public struct FolderListing: Sendable, Codable, Equatable {
    public var path: String
    /// Nil at the top the phone may go.
    public var parent: String?
    public var entries: [FolderEntry]
    /// The folder holds more than the computer named (1,000 entries).
    public var isTruncated: Bool
    public init(path: String, parent: String? = nil, entries: [FolderEntry] = [], isTruncated: Bool = false) {
        self.path = path
        self.parent = parent
        self.entries = entries
        self.isTruncated = isTruncated
    }
}

/// A web server that runs on the computer and could be previewed.
public struct PreviewSuggestion: Hashable, Sendable, Codable, Identifiable {
    public var id: String { targetURL }
    /// A loopback address on the computer, for example `http://127.0.0.1:5173`.
    public var targetURL: String
    public var name: String
    public init(targetURL: String, name: String) {
        self.targetURL = targetURL
        self.name = name
    }
}

/// An open preview. `url` is reachable from the phone and is opened in Safari.
public struct WebPreview: Hashable, Sendable, Codable, Identifiable {
    public var id: String
    public var targetURL: String
    public var url: URL
    public init(id: String, targetURL: String, url: URL) {
        self.id = id
        self.targetURL = targetURL
        self.url = url
    }
}
