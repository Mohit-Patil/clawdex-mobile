import ClawdexDomain
import ClawdexText
import Foundation
import Observation

/// `settings.json`. Views bind to `value`; every change is saved 500 ms later and on going to the background.
@MainActor @Observable public final class SettingsStore {
    public var value = AppSettings() { didSet { if value != oldValue { changed() } } }
    package var changed: @MainActor () -> Void = {}
    public init() {}
}

/// `drafts.json`. One text per session, and one for New session.
@MainActor @Observable public final class DraftStore {
    public nonisolated static let newSessionKey = "new"
    public static let maxEntries = 200
    public static let maxBytes = 32 * 1024
    public package(set) var texts: [String: String] = [:]
    package var changed: @MainActor () -> Void = {}
    public init() {}

    /// The key of a session's draft and pin: "<computer>/<session>".
    public nonisolated static func key(_ ref: SessionRef) -> String { "\(ref.computer.rawValue)/\(ref.session.rawValue)" }

    /// The draft for a key, or an empty text.
    public func text(for key: String) -> String { texts[key] ?? "" }

    /// Rule: an empty or whitespace-only text removes the draft; a text over 32 KiB is cut at a character boundary.
    public func set(_ text: String, for key: String) {
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            guard texts.removeValue(forKey: key) != nil else { return }
        } else {
            var kept = text
            while kept.utf8.count > DraftStore.maxBytes { kept.removeLast() }
            guard texts[key] != kept else { return }
            texts[key] = kept
        }
        changed()
    }
}

/// `pins.json`. Sessions the person pinned on this phone. They form the Pinned section of home.
@MainActor @Observable public final class PinStore {
    public nonisolated static let maxPins = 100
    /// `DraftStore.key` of each pinned session, newest pin first.
    public package(set) var keys: [String] = []
    package var changed: @MainActor () -> Void = {}
    public init() {}

    /// Whether a session is pinned on this phone.
    public func isPinned(_ ref: SessionRef) -> Bool { keys.contains(DraftStore.key(ref)) }

    /// Pins or unpins. A new pin goes first; the oldest pin drops out above 100.
    public func toggle(_ ref: SessionRef) {
        let key = DraftStore.key(ref)
        if let index = keys.firstIndex(of: key) { keys.remove(at: index) } else { keys = Array(([key] + keys).prefix(PinStore.maxPins)) }
        changed()
    }

    /// The pinned sessions of one computer.
    public func sessions(of computer: ComputerID) -> Set<SessionID> {
        let prefix = computer.rawValue + "/"
        return Set(keys.filter { $0.hasPrefix(prefix) }.map { SessionID(String($0.dropFirst(prefix.count))) })
    }
}

/// `prompts.json`.
@MainActor @Observable public final class PromptStore {
    public static let maxPrompts = 200
    public package(set) var prompts: [SavedPrompt] = SavedPrompt.seeds
    package var changed: @MainActor () -> Void = {}
    public init() {}

    /// The first three, shown under "Start with".
    public var starters: [SavedPrompt] { Array(prompts.prefix(3)) }

    /// Adds a prompt at the top, or replaces the one with the same id in place. Ignored when both fields are empty.
    public func save(_ prompt: SavedPrompt) {
        guard !prompt.title.isEmpty || !prompt.text.isEmpty else { return }
        if let index = prompts.firstIndex(where: { $0.id == prompt.id }) { prompts[index] = prompt } else if prompts.count < PromptStore.maxPrompts { prompts.insert(prompt, at: 0) }
        changed()
    }

    /// Deletes a saved prompt.
    public func delete(_ id: String) {
        prompts.removeAll { $0.id == id }
        changed()
    }

    /// Moves a saved prompt to another place in the list. The first three are the starters.
    public func move(from source: Int, to destination: Int) {
        guard prompts.indices.contains(source), destination >= 0, destination < prompts.count else { return }
        prompts.insert(prompts.remove(at: source), at: destination)
        changed()
    }
}

/// How one file of a change set is shown.
public struct ChangesFileState: Sendable, Equatable, Identifiable {
    /// What is known of the file's patch.
    public enum Body: Sendable, Equatable {
        case notLoaded
        case loading
        case loaded([DiffHunk])
        /// "Binary file" (the diff says so), or a file with counts only because it is too large.
        case summaryOnly(String)
        case failed(String)
    }
    public var id: String { file.path }
    public var file: ChangedFile
    public var body: Body { didSet { if body != oldValue { colour() } } }
    /// The coloured parts of every line, by hunk and line of a loaded body (`UnifiedDiff.tokens`). Made once when the patch
    /// arrives. Empty for a file with more than `ChangesRules.foldAbove` changed lines: it is drawn plain.
    public private(set) var tokens: [[[CodeToken]]] = []
    public var isFolded: Bool
    public var isViewed: Bool
    /// "Generated", "Binary", "Renamed", "Large".
    public var tag: String?
    /// False when the hunks carry no real positions (an agent's edit without them): no line numbers are drawn.
    public var showsLineNumbers = true
    /// The computer sent only the first part of the diff: a row after the last line says so.
    public var isCut = false
    public init(file: ChangedFile, body: Body = .notLoaded, isFolded: Bool = false, isViewed: Bool = false, tag: String? = nil) {
        self.file = file
        self.body = body
        self.isFolded = isFolded
        self.isViewed = isViewed
        self.tag = tag
        colour()
    }
    private mutating func colour() {
        guard case .loaded(let hunks) = body, file.additions + file.deletions <= ChangesRules.foldAbove else { tokens = []; return }
        tokens = hunks.map { UnifiedDiff.tokens($0, path: file.path) }
    }
}

/// The pure rules of the Changes view.
public enum ChangesRules {
    /// A file starts folded when it is generated or has more than this many changed lines. A binary file is known only
    /// after its diff was read: it then shows "Binary file" in place of lines.
    public static let foldAbove = 400
    /// A file over this many changed lines is never drawn: it shows counts and "Too large to show here".
    public static let summaryAbove = 5_000

    /// Rule: generated files and files with more than `foldAbove` changed lines start folded.
    public static func startsFolded(_ file: ChangedFile) -> Bool {
        file.isGenerated || file.additions + file.deletions > foldAbove
    }

    /// The tag on a file's header: Generated, Renamed, Large, or none.
    public static func tag(_ file: ChangedFile) -> String? {
        if file.isGenerated { return "Generated" }
        if file.change == .rename { return "Renamed" }
        return file.additions + file.deletions > foldAbove ? "Large" : nil
    }

    /// What "Ask about this line" puts into the session's draft: a mention of the place and the line as a quote.
    /// `"@src/lib/dates.ts:42\n> const OFFSET = /(Z|[+-]\\d{2}:?\\d{2})$/\n"`. Without a line number the mention names the file.
    public static func quote(path: String, line: Int?, text: String) -> String {
        "@\(path)\(line.map { ":\($0)" } ?? "")\n> \(text.trimmingCharacters(in: .whitespaces))\n"
    }

    /// "12 files · +486 −173 · atlas-api"
    public static func subtitle(_ files: [ChangedFile], project: String) -> String {
        let additions = files.reduce(0) { $0 + $1.additions }, deletions = files.reduce(0) { $0 + $1.deletions }
        return "\(Wording.count(files.count, "file")) · +\(additions) \u{2212}\(deletions) · \(project)"
    }
}

/// The Changes view of one session. Loads the file list first, then each file's diff when it scrolls into view.
@MainActor @Observable public final class ChangesStore {
    public enum Load: Sendable, Equatable { case idle, loading, loaded, failed(String) }
    public let ref: SessionRef
    public package(set) var scope: ChangeScope
    public package(set) var load = Load.idle
    public package(set) var branch: String?
    /// Commits not yet pushed.
    public package(set) var ahead = 0
    public package(set) var files: [ChangesFileState] = []
    /// One line after a commit, push or switch that worked: "Committed 3 files", "Pushed", "Switched to main".
    public package(set) var lastResult: String?
    /// Git's own words after one that failed. Shown in a mono box until the next action.
    public package(set) var lastFailure: String?
    public package(set) var isCommitting = false
    /// What Git said when the list was last read.
    package var read: ChangeSet?
    package var perform: @MainActor (ChangesAction) async -> Void = { _ in }
    /// Called after a viewed mark changed, so the marks are saved (`AppModel.saveViewed`).
    package var viewedChanged: @MainActor () -> Void = {}

    public init(ref: SessionRef, scope: ChangeScope) {
        self.ref = ref
        self.scope = scope
    }

    public var viewedCount: Int { files.count(where: \.isViewed) }
    public var canCommit: Bool { scope == .uncommitted && !files.isEmpty && !isCommitting }

    /// Reads the file list again. Folds and viewed marks of files that are still there stay.
    public func reload() async { await perform(.reload) }
    /// The computer sent Git news of the folder while the list is on screen. Rule: the uncommitted list is read again when
    /// the news differs from what it shows; not while a commit is on its way, which reads it at its end.
    public func follow(_ git: ChangeSet?) async {
        guard scope == .uncommitted, load == .loaded, !isCommitting, let git, git != read else { return }
        await reload()
    }
    /// Switches between uncommitted changes and one run's changes.
    public func setScope(_ scope: ChangeScope) async { await perform(.scope(scope)) }
    /// Called when a file header comes into view.
    public func loadFile(_ path: String) async { await perform(.loadFile(path)) }
    /// Commits the checked files. Steps: make Git's staging match `paths` (stage every path in it that is not staged,
    /// unstage every staged path that is not in it), commit with `message`, then push when `push` is true. Stops at the
    /// first step Git refuses. A list that was cut (`ChangeSet.isTruncated`) with every named file checked: stage all, so
    /// the files it does not name are in the commit too.
    public func commit(message: String, paths: [String], push: Bool) async { await perform(.commit(message: message, paths: paths, push: push)) }
    /// Pushes the commits that wait.
    public func push() async { await perform(.push) }
    /// Fast-forward only. Git's words are in `lastFailure` when the branch has diverged.
    public func pull() async { await perform(.pull) }
    /// Fetches from the remote.
    public func fetch() async { await perform(.fetch) }
    /// Switches to another branch. Git's words are in `lastFailure` when it refuses.
    public func switchBranch(_ name: String) async { await perform(.switchBranch(name)) }
    /// Discards the changes of one file, after the view asked. The list reloads when Git has done it.
    public func discard(_ path: String) async { await perform(.discard(path)) }

    /// Opens or closes one file.
    public func toggleFold(_ path: String) {
        guard let index = files.firstIndex(where: { $0.id == path }) else { return }
        files[index].isFolded.toggle()
    }

    /// Marking a file viewed folds it; unmarking leaves it folded.
    public func setViewed(_ path: String, _ viewed: Bool) {
        guard let index = files.firstIndex(where: { $0.id == path }) else { return }
        files[index].isViewed = viewed
        if viewed { files[index].isFolded = true }
        viewedChanged()
    }

    /// Marks every file viewed and folds it.
    public func markAllViewed() {
        for index in files.indices {
            files[index].isViewed = true
            files[index].isFolded = true
        }
        viewedChanged()
    }
}

/// What a Changes view asks `AppModel.performChanges` to do.
package enum ChangesAction: Sendable, Equatable {
    case reload, scope(ChangeScope), loadFile(String), commit(message: String, paths: [String], push: Bool), push, pull, fetch, switchBranch(String), discard(String)
}
