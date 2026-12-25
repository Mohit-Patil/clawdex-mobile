import ClawdexDomain
import ClawdexText
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ChangesWork {
    /// `viewed.json` as it will be written. Nil until it was read: nothing is written before that.
    var viewed: [String: [String: String]]?
    /// The folders of `viewed`, the one touched longest ago first. The file does not keep the order: a folder that was
    /// not touched since launch counts as older than one that was.
    var folders: [String] = []
    /// Counts the changes of `viewed`; the write that waits for the last one is the one that happens.
    var changes = 0
    /// Sessions whose list of uncommitted files was cut when it was last read.
    var cut: Set<SessionRef> = []
}

/// Git refused a step. The associated text is Git's own.
private struct GitRefusal: Error { var words: String }

/// What a Changes view does: reading the changed files and their patches, Git's actions, and the viewed marks.
extension AppModel {
    /// Carries out one action of a Changes view against the session's computer and writes the outcome into `store`.
    /// The table of what each action calls is in the design document (6.9 Changes). Rules that hold for all of them:
    /// - `.reload` and `.scope`: `.uncommitted` reads `LoadChanges(cwd)`; `.run(turn)` takes `Turn.files` from the feed and
    ///   needs no call. `store.files` keeps fold and viewed marks of files that are still there (`viewed.json`).
    /// - `.loadFile`: `.uncommitted` reads `LoadFileDiff`, `.run` reads `SessionFeed.patch`; the text goes through
    ///   `UnifiedDiff.parse`. A file above `ChangesRules.summaryAbove` is never read.
    /// - Git actions (`.commit`, `.push`, `.pull`, `.fetch`, `.switchBranch`, `.discard`): `RunGit`. A reply with `ok == false`
    ///   sets `lastFailure` to Git's words and stops; success sets `lastResult` and reloads.
    /// - Offline: `lastFailure` is the catalogue's sentence for `.offline`; nothing is queued.
    package func performChanges(_ action: ChangesAction, in store: ChangesStore) async {
        switch action {
        case .reload: await readList(of: store)
        case .scope(let scope):
            guard scope != store.scope else { return }
            store.scope = scope
            store.files = []
            store.load = .idle
            await readList(of: store)
        case .loadFile(let path): await readFile(path, in: store)
        case .commit, .push, .pull, .fetch, .switchBranch, .discard: await runGit(action, in: store)
        }
    }

    // MARK: The list

    private func readList(of store: ChangesStore) async {
        guard let computer = computer(store.ref.computer), let feed = feed(store.ref) else {
            store.load = .failed(Wording.failure(BridgeError(.sessionGone)).text)
            return
        }
        let scope = store.scope
        await readViewed()
        if store.load != .loaded { store.load = .loading }
        var files: [ChangedFile] = []
        switch scope {
        case .run(let id):
            files = runFiles(id, in: feed) ?? []
            store.branch = feed.git?.branch
        case .uncommitted:
            do {
                let changes = try await computer.call(LoadChanges(cwd: feed.summary.cwd))
                guard store.scope == scope else { return }
                if computer.git[feed.summary.cwd] != changes {
                    computer.git[feed.summary.cwd] = changes
                    for feed in computer.feeds.values where feed.summary.cwd == changes.cwd { feed.rederive() }
                }
                files = changes.files
                store.read = changes
                store.branch = changes.branch
                store.ahead = changes.ahead
                if changes.isTruncated { changesWork.cut.insert(store.ref) } else { changesWork.cut.remove(store.ref) }
            } catch {
                guard store.scope == scope else { return }
                if (error as? BridgeError)?.code == .notAGitRepo {
                    store.files = []
                    store.load = .failed(ChangesRules.notARepository)
                } else if store.load != .loaded {
                    // A list that was read stays: the connection's banner says why it does not change.
                    store.load = .failed(sentence(for: error, on: computer))
                }
                return
            }
        }
        let shown = put(files, into: store)
        store.load = .loaded
        // What is open is read again, and its old lines stay until the new ones are there: nothing jumps under the reader.
        for path in shown {
            guard let file = store.files.first(where: { $0.id == path })?.file, let read = try? await content(of: file, in: store) else { continue }
            show(read, of: path, in: store)
        }
    }

    /// The files a run has changed so far. Nil when the phone does not hold the run.
    private func runFiles(_ id: TurnID, in feed: SessionFeed) -> [ChangedFile]? {
        feed.state.turns.first { $0.id == id }?.files.map {
            ChangedFile(path: $0.path, oldPath: $0.oldPath, change: $0.change, additions: $0.additions, deletions: $0.deletions)
        }
    }

    /// A computer's sessions changed. Rule: a run's list of the session whose Changes are on screen is read again when the
    /// feed holds other files than it shows. The uncommitted list follows Git's news (`ChangesStore.follow`).
    func followRun(on computer: ComputerStore) {
        guard case .changes(let ref, _, _)? = router.changes, ref.computer == computer.id, let feed = computer.feeds[ref.session] else { return }
        for store in changesStores.values where store.ref == ref && store.load == .loaded {
            guard case .run(let id) = store.scope, let files = runFiles(id, in: feed), files != store.files.map(\.file) else { continue }
            Task { await readList(of: store) }
        }
    }

    /// Replaces the list. Returns the paths of files that are open with their lines.
    private func put(_ files: [ChangedFile], into store: ChangesStore) -> [String] {
        let held = Dictionary(store.files.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let marks = viewedKey(of: store).flatMap { changesWork.viewed?[$0] } ?? [:]
        var open: [String] = []
        store.files = files.map { file in
            let counts = ChangesRules.counts(file), isLarge = file.additions + file.deletions > ChangesRules.summaryAbove
            var state: ChangesFileState
            if let old = held[file.path] {
                state = old
                state.file = file
                state.tag = ChangesRules.tag(file)
                if old.isViewed, ChangesRules.counts(old.file) != counts {
                    state.isViewed = false
                    state.isFolded = ChangesRules.startsFolded(file)
                }
                if case .loaded = old.body, !state.isFolded, !isLarge { open.append(file.path) } else { state.body = .notLoaded }
            } else {
                let isViewed = marks[file.path] == counts
                state = ChangesFileState(file: file, isFolded: isViewed || ChangesRules.startsFolded(file), isViewed: isViewed, tag: ChangesRules.tag(file))
            }
            if isLarge { state.body = .summaryOnly("Too large to show here") }
            return state
        }
        return open
    }

    // MARK: One file

    private func readFile(_ path: String, in store: ChangesStore) async {
        guard let index = store.files.firstIndex(where: { $0.id == path }) else { return }
        switch store.files[index].body {
        case .notLoaded, .failed: break
        case .loading, .loaded, .summaryOnly: return
        }
        store.files[index].body = .loading
        do {
            show(try await content(of: store.files[index].file, in: store), of: path, in: store)
        } catch {
            guard let index = store.files.firstIndex(where: { $0.id == path }), store.files[index].body == .loading else { return }
            // Not a failure of this file: it is read when the computer is back.
            let isOffline = (error as? BridgeError)?.code == .offline
            store.files[index].body = isOffline ? .notLoaded : .failed(sentence(for: error, on: computer(store.ref.computer)))
        }
    }

    private func show(_ content: FileContent, of path: String, in store: ChangesStore) {
        guard let index = store.files.firstIndex(where: { $0.id == path }) else { return }
        var file = store.files[index]
        file.show(content)
        if file != store.files[index] { store.files[index] = file }
    }

    /// Reads a file's patch. A file with staged and unstaged changes has two; a run may have edited a file several times.
    private func content(of file: ChangedFile, in store: ChangesStore) async throws -> FileContent {
        guard let computer = computer(store.ref.computer), let feed = feed(store.ref) else { throw BridgeError(.sessionGone) }
        var patches: [FileDiff] = []
        switch store.scope {
        case .uncommitted:
            let cwd = feed.summary.cwd
            if file.isStaged { patches.append(try await computer.call(LoadFileDiff(cwd: cwd, path: file.path, staged: true))) }
            if !file.isStaged || file.isUnstaged { patches.append(try await computer.call(LoadFileDiff(cwd: cwd, path: file.path))) }
        case .run(let turn):
            for item in feed.state.items where item.turnID == turn && (item.status == .done || item.status == .running || item.status == .interrupted) {
                guard case .tool(let tool) = item.content, tool.files.contains(where: { $0.path == file.path && !$0.noDiff }) else { continue }
                guard let patch = await feed.patch(of: item.id, path: file.path) else { throw BridgeError(computer.isOnline ? .notFound : .offline) }
                patches.append(patch)
            }
        }
        return ChangesRules.content(of: patches)
    }

    // MARK: Git

    private func runGit(_ action: ChangesAction, in store: ChangesStore) async {
        guard !store.isCommitting else { return }
        store.lastResult = nil
        store.lastFailure = nil
        let computer = computer(store.ref.computer)
        do {
            guard let computer, let cwd = feed(store.ref)?.summary.cwd else { throw BridgeError(.offline) }
            func git(_ action: GitAction) async throws {
                let result = try await computer.call(RunGit(cwd: cwd, action: action))
                if !result.ok { throw GitRefusal(words: result.output.trimmingCharacters(in: .whitespacesAndNewlines)) }
            }
            switch action {
            case .commit(let message, let paths, let push):
                store.isCommitting = true
                defer { store.isCommitting = false }
                let count = try await stage(paths, of: store, now: try await computer.call(LoadChanges(cwd: cwd)), git)
                try await git(.commit(message: message))
                store.lastResult = "Committed \(Wording.count(count, "file"))"
                if push {
                    try await git(.push)
                    store.lastResult? += " · Pushed"
                }
            case .push:
                try await git(.push)
                store.lastResult = "Pushed"
            case .pull:
                try await git(.pull)
                store.lastResult = "Pulled"
            case .fetch:
                try await git(.fetch)
                store.lastResult = "Fetched"
            case .switchBranch(let name):
                try await git(.switchBranch(name))
                store.lastResult = "Switched to \(name)"
            case .discard(let path):
                try await git(.discard(path: path))
                store.lastResult = "Discarded changes to \(path.split(separator: "/").last ?? "")"
            case .reload, .scope, .loadFile: return
            }
        } catch let refusal as GitRefusal {
            store.lastFailure = refusal.words.isEmpty ? "Git did not say why." : refusal.words
        } catch {
            store.lastFailure = sentence(for: error, on: computer)
        }
        // Also after a failure: the steps before it changed something.
        await readList(of: store)
    }

    /// Makes Git's staging the checked files and nothing else, whatever was staged since the list was read. Returns their number.
    private func stage(_ paths: [String], of store: ChangesStore, now: ChangeSet, _ git: (GitAction) async throws -> Void) async throws -> Int {
        let wanted = Set(paths)
        if changesWork.cut.contains(store.ref), store.files.allSatisfy({ wanted.contains($0.id) }) {
            try await git(.stageAll)
            return now.total
        }
        if now.isTruncated {
            // A staged file may be among those the computer did not name.
            try await git(.unstageAll)
            for path in paths { try await git(.stage(path: path)) }
            return paths.count
        }
        let files = now.files.filter { wanted.contains($0.path) }
        for file in now.files where file.isStaged && !wanted.contains(file.path) { try await git(.unstage(path: file.path)) }
        for file in files where !file.isStaged || file.isUnstaged { try await git(.stage(path: file.path)) }
        return files.count
    }

    private func sentence(for error: any Error, on computer: ComputerStore?) -> String {
        Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: computer?.computer.name ?? "the computer").text
    }

    // MARK: Viewed marks

    /// Writes the viewed marks of `store` into `viewed.json`, 500 ms after the last change. Format (design 7): by
    /// "<computer>/<folder>", each path with "<additions>-<deletions>"; a mark holds while the file's counts are the same.
    /// At most 500 paths; the folder touched longest ago goes first.
    package func saveViewed(of store: ChangesStore) {
        guard let key = viewedKey(of: store) else { return }
        let files = store.files.map { (path: $0.id, counts: ChangesRules.counts($0.file), isViewed: $0.isViewed) }
        Task {
            await readViewed()
            var marks = changesWork.viewed?[key] ?? [:]
            // The folder's other view may hold a mark of the same file with other counts: only a mark for these goes.
            for file in files { if file.isViewed { marks[file.path] = file.counts } else if marks[file.path] == file.counts { marks[file.path] = nil } }
            changesWork.viewed?[key] = marks.isEmpty ? nil : marks
            changesWork.folders.removeAll { $0 == key }
            if !marks.isEmpty { changesWork.folders.append(key) }
            changesWork.changes += 1
            let change = changesWork.changes
            await env.sleep(0.5)
            if change == changesWork.changes { await saveViewedNow() }
        }
    }

    /// Writes marks that still wait for their 500 ms, for the moment the app leaves the front.
    package func saveViewedNow() async {
        guard changesWork.changes > 0, var marks = changesWork.viewed else { return }
        changesWork.changes = 0
        var count = marks.values.reduce(0) { $0 + $1.count }
        while count > ChangesRules.maxViewed, changesWork.folders.count > 1 { count -= marks.removeValue(forKey: changesWork.folders.removeFirst())?.count ?? 0 }
        if count > ChangesRules.maxViewed, let last = changesWork.folders.first, let paths = marks[last] {
            marks[last] = Dictionary(uniqueKeysWithValues: paths.sorted { $0.key < $1.key }.prefix(ChangesRules.maxViewed).map { ($0.key, $0.value) })
        }
        changesWork.viewed = marks
        if let data = try? Storage.encoder().encode(Stored(marks)) { try? await env.files.write(data, to: Storage.viewed) }
    }

    private func readViewed() async {
        guard changesWork.viewed == nil else { return }
        let data = try? await env.files.read(Storage.viewed)
        guard changesWork.viewed == nil else { return }
        let stored = data.flatMap { try? Storage.decoder().decode(Stored<[String: [String: String]]>.self, from: $0) }
        changesWork.viewed = stored?.v == 1 ? stored?.data ?? [:] : [:]
        changesWork.folders = changesWork.viewed?.keys.sorted() ?? []
    }

    private func viewedKey(of store: ChangesStore) -> String? { feed(store.ref).map { "\(store.ref.computer.rawValue)/\($0.summary.cwd)" } }
}

/// What was read of a file's patch.
struct FileContent {
    var body: ChangesFileState.Body
    var hasLineNumbers = true
    var isCut = false
}

extension ChangesFileState {
    mutating func show(_ content: FileContent) {
        showsLineNumbers = content.hasLineNumbers
        isCut = content.isCut
        if content.body == .summaryOnly(ChangesRules.binary) { tag = "Binary" }
        if body != content.body { body = content.body }
    }
}

extension ChangesStore {
    /// The line about what worked was read.
    public func clearResult() { lastResult = nil }
    /// The person closed Git's words.
    public func clearFailure() { lastFailure = nil }
}

extension ChangesRules {
    /// `load` is `.failed` with this for a folder without Git.
    public static let notARepository = "Not a Git repository"
    static let binary = "Binary file", noDiff = "No diff"

    static func content(of patches: [FileDiff]) -> FileContent {
        let parsed = patches.flatMap { UnifiedDiff.parse($0.text) }, hunks = parsed.flatMap(\.hunks)
        if hunks.isEmpty { return FileContent(body: .summaryOnly(parsed.contains(where: \.isBinary) ? binary : noDiff)) }
        return FileContent(body: .loaded(hunks), hasLineNumbers: patches.allSatisfy(\.hasLineNumbers), isCut: patches.contains(where: \.tooLarge))
    }

    static let maxViewed = 500

    static func counts(_ file: ChangedFile) -> String { "\(file.additions)-\(file.deletions)" }

    /// The file a path means. Git names files from the repository's top folder, an agent from the session's folder or in full.
    public static func file(_ path: String, in files: [ChangesFileState]) -> String? {
        files.first { $0.id == path }?.id ?? files.first { $0.id.hasSuffix("/" + path) || path.hasSuffix("/" + $0.id) }?.id
    }

    /// "Push 2 commits", or "Publish branch" for a branch without an upstream.
    public static func pushLabel(_ git: ChangeSet) -> String { git.upstream == nil ? "Publish branch" : "Push \(Wording.count(git.ahead, "commit"))" }

    /// The question before a push.
    public static func pushQuestion(_ git: ChangeSet) -> String {
        git.upstream == nil ? "Publish this branch to the remote?" : "Push \(Wording.count(git.ahead, "commit")) to the remote?"
    }

    /// The question before the changes of a file are thrown away.
    public static func discardQuestion(_ file: ChangedFile) -> (title: String, text: String) {
        ("Discard changes to \(file.path.split(separator: "/").last ?? "")?",
         "\(file.isUntracked || file.change == .add ? "The file is deleted." : "The file goes back to the last commit.") This cannot be undone.")
    }

    /// Whether a branch of the list exists only on a remote: such a name starts with the remote's.
    public static func isRemote(_ branch: String, upstream: String?) -> Bool {
        let remote = upstream?.split(separator: "/").first.map(String.init) ?? "origin"
        return branch.hasPrefix(remote + "/") || branch.hasPrefix("origin/")
    }
}

extension ChangesRules {
    /// The unchanged lines between two hunks. Nil when there are none, or when the hunks come from different patches.
    public static func gap(between first: DiffHunk, and next: DiffHunk) -> Int? {
        let lines = next.newStart - first.newStart - first.lines.count { $0.kind != .removed }
        return lines > 0 ? lines : nil
    }

    /// The part of a line that differs from the one it replaces or that replaces it. Rule: only where one removed line is
    /// followed by one added line; in a longer stretch nobody knows which line became which.
    public static func changedPart(of index: Int, in hunk: DiffHunk) -> Range<Int>? {
        func kind(_ index: Int) -> DiffLineKind? { hunk.lines.indices.contains(index) ? hunk.lines[index].kind : nil }
        let removed = kind(index) == .added ? index - 1 : index
        guard kind(removed) == .removed, kind(removed + 1) == .added, kind(removed - 1) != .removed, kind(removed + 2) != .added else { return nil }
        let ranges = UnifiedDiff.changedRanges(old: hunk.lines[removed].text, new: hunk.lines[removed + 1].text)
        return index == removed ? ranges?.old : ranges?.new
    }

    public static let cutDiff = "This diff is cut at 192 KB."

    /// How VoiceOver reads a file's header: "upload.ts, in src/routes, modified, 11 added, 2 removed, not viewed".
    public static func spoken(_ file: ChangesFileState) -> String {
        let change = switch file.file.change {
        case .add: "added"
        case .modify: "modified"
        case .delete: "deleted"
        case .rename: "renamed"
        }
        let words = [Wording.spokenPath(file.file.path), change, file.tag?.lowercased(), "\(file.file.additions) added", "\(file.file.deletions) removed", file.isViewed ? "viewed" : "not viewed"]
        return words.compactMap { $0 }.reduce(into: [String]()) { if $0.last != $1 { $0.append($1) } }.joined(separator: ", ")
    }
}

extension SessionFeed {
    /// "Ask" in Changes: a mention of the file goes to the end of the draft; with a line, a quote of it.
    public func ask(about path: String, line: DiffLine? = nil) {
        let path = pathFromFolder(path), text = composer.text
        let gap = text.isEmpty || text.last?.isWhitespace == true ? "" : line == nil ? " " : "\n"
        composer.text = text + gap + (line.map { ChangesRules.quote(path: path, line: $0.newNumber ?? $0.oldNumber, text: $0.text) } ?? "@\(path) ")
        guard !composer.attachments.contains(where: { $0.kind == .mention && $0.path == path }) else { return }
        composer.attach(DraftAttachment(id: "mention:\(path)", kind: .mention, name: path.split(separator: "/").last.map(String.init) ?? path, path: path))
    }

    /// Git names files from the repository's top folder, a mention from the session's folder.
    private func pathFromFolder(_ path: String) -> String {
        guard let git, git.topLevel != summary.cwd, git.files.contains(where: { $0.path == path }) else { return path }
        let whole = "\(git.topLevel)/\(path)"
        return whole.hasPrefix(summary.cwd + "/") ? String(whole.dropFirst(summary.cwd.count + 1)) : whole
    }
}
