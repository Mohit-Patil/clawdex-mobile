import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Testing

@MainActor struct ChangesActionTests {
    let bench = Bench()
    let link = ScriptedLink()
    let feed: SessionFeed
    let store: ChangesStore

    init() throws {
        bench.store.sessions = [bench.summary]
        bench.store.liveLink = link
        bench.store.link = .online
        feed = try #require(bench.store.feed("codex:s1"))
        store = bench.model.changes(bench.ref, scope: .uncommitted)
        link.on(LoadFileDiff.self) { FileDiff(text: "--- a/\($0.path)\n+++ b/\($0.path)\n@@ -1 +1 @@\n-old\n+\($0.staged ? "staged" : "new")\n") }
        link.on(RunGit.self) { _ in GitResult(ok: true) }
    }

    func reload(_ files: [ChangedFile], total: Int? = nil) async {
        let set = ChangeSet(cwd: "/x", branch: "main", files: files, total: total)
        link.on(LoadChanges.self) { _ in set }
        await store.reload()
    }
    var git: [GitAction] { link.calls.compactMap { ($0 as? RunGit)?.action } }
    var read: [String] { link.calls.compactMap { ($0 as? LoadFileDiff)?.path } }

    @Test func reloadKeepsFoldAndViewed() async {
        await reload([ChangedFile(path: "a", additions: 1), ChangedFile(path: "b", additions: 2), ChangedFile(path: "c", additions: 3)])
        store.toggleFold("a")
        store.setViewed("b", true)
        store.setViewed("c", true)
        await reload([ChangedFile(path: "a", additions: 5), ChangedFile(path: "b", additions: 2), ChangedFile(path: "c", additions: 4), ChangedFile(path: "yarn.lock")])
        #expect(store.files.map(\.isFolded) == [true, true, false, true])
        #expect(store.files.map(\.isViewed) == [false, true, false, false]) // "c" changed since it was viewed
        #expect(bench.store.git["/x"]?.files.count == 4)
    }

    @Test func aFileIsReadWhenItsHeaderShows() async {
        await reload([ChangedFile(path: "a", additions: 1, isStaged: true, isUnstaged: true), ChangedFile(path: "big", additions: ChangesRules.summaryAbove + 1)])
        #expect(read.isEmpty)
        for path in ["a", "a", "big"] { await store.loadFile(path) }
        #expect(read == ["a", "a"]) // its staged part and the rest, once
        guard case .loaded(let hunks) = store.files[0].body else { Issue.record("not loaded"); return }
        #expect(hunks.flatMap(\.lines).filter { $0.kind == .added }.map(\.text) == ["staged", "new"])
        #expect(store.files[1].body == .summaryOnly("Too large to show here"))
        // An open file is read again with the list.
        await store.reload()
        #expect(read.count == 4 && store.files[0].body == .loaded(hunks))
    }

    @Test func oneRunsFilesNeedNoCall() async {
        func edit(_ id: ItemID, _ status: ItemStatus, _ paths: String...) -> Item {
            Item(id: id, turnID: "t1", status: status, content: .tool(ToolCall(kind: .edit, files: paths.map { FileChange(path: $0, additions: 1) })))
        }
        feed.state.turns = [Turn(id: "t1", state: .completed, files: [FileChange(path: "a", additions: 2), FileChange(path: "n", noDiff: true)])]
        feed.state.items = [edit("i1", .done, "a"), edit("i2", .declined, "a"), edit("i3", .done, "a", "b")]
        for id: ItemID in ["i1", "i3"] { feed.patches[SessionFeed.patchKey(id, "a")] = FileDiff(text: "@@ -1 +1 @@\n+\(id)\n", hasLineNumbers: false) }
        let run = bench.model.changes(bench.ref, scope: .run("t1"))
        await run.reload()
        for file in run.files { await run.loadFile(file.id) }
        guard case .loaded(let hunks)? = run.files.first?.body else { Issue.record("not loaded"); return }
        #expect(hunks.flatMap(\.lines).map(\.text) == ["i1", "i3"] && run.files[0].showsLineNumbers == false)
        #expect(run.files.last?.body == .summaryOnly("No diff") && link.calls.isEmpty)
    }

    @Test func commitStagesExactlyTheCheckedFiles() async {
        let files = [ChangedFile(path: "a", isStaged: true, isUnstaged: false), ChangedFile(path: "b"), ChangedFile(path: "c", isStaged: true, isUnstaged: false),
                     ChangedFile(path: "d", isUnstaged: false, isUntracked: true)]
        await reload(files)
        await store.commit(message: "m", paths: ["a", "b", "d"], push: true)
        #expect(git == [.unstage(path: "c"), .stage(path: "b"), .stage(path: "d"), .commit(message: "m"), .push])
        #expect(store.lastResult == "Committed 3 files · Pushed" && !store.isCommitting)

        link.on(RunGit.self) { GitResult(ok: $0.action != .stage(path: "b"), output: "index.lock exists\n") }
        await store.commit(message: "m", paths: ["b"], push: true)
        #expect(git.last == .stage(path: "b") && store.lastFailure == "index.lock exists" && store.lastResult == nil)
    }

    @Test func aCutListCommitsEverythingWhenAllIsChecked() async {
        await reload([ChangedFile(path: "a"), ChangedFile(path: "b")], total: 700)
        await store.commit(message: "m", paths: ["a", "b"], push: false)
        #expect(git == [.stageAll, .commit(message: "m")] && store.lastResult == "Committed 700 files")
        // One is unchecked: what is staged beyond the list must not slip in.
        await store.commit(message: "m", paths: ["b"], push: false)
        #expect(git.suffix(3) == [.unstageAll, .stage(path: "b"), .commit(message: "m")] && store.lastResult == "Committed 1 file")
    }

    @Test func gitsWordsAreAnAnswer() async {
        await reload([])
        link.on(RunGit.self) { _ in GitResult(ok: false, output: "Not possible to fast-forward, aborting.") }
        await store.pull()
        #expect(store.lastFailure == "Not possible to fast-forward, aborting." && store.lastResult == nil)
        link.on(RunGit.self) { _ in GitResult(ok: true) }
        await store.switchBranch("main")
        #expect(store.lastFailure == nil && store.lastResult == "Switched to main")
        #expect(link.received == ["LoadChanges", "RunGit", "LoadChanges", "RunGit", "LoadChanges"])
        link.fail("LoadChanges", with: BridgeError(.notAGitRepo))
        await store.reload()
        #expect(store.load == .failed(ChangesRules.notARepository))
    }

    @Test func offlineNothingIsQueued() async {
        await reload([ChangedFile(path: "a")])
        bench.store.liveLink = nil
        await store.push()
        #expect(store.lastFailure == "Studio-mac cannot be reached." && store.files.count == 1 && store.load == .loaded)
        await store.loadFile("a")
        #expect(store.files[0].body == .notLoaded) // read when the computer is back
        bench.store.liveLink = link
        await settle()
        #expect(git.isEmpty)
    }

    @Test func viewedMarksHoldWhileTheCountsAreTheSame() async throws {
        await reload([ChangedFile(path: "a", additions: 1, deletions: 2), ChangedFile(path: "b", additions: 1)])
        store.setViewed("a", true)
        await settle()
        await bench.clock.advance(0.4)
        store.setViewed("b", true)
        await settle()
        await bench.clock.advance(0.4)
        #expect(try await bench.files.read(Storage.viewed) == nil)
        await bench.clock.advance(0.1)
        let data = try #require(try await bench.files.read(Storage.viewed))
        #expect(String(decoding: data, as: UTF8.self) == #"{"data":{"c1\/\/x":{"a":"1-2","b":"1-0"}},"v":1}"#)

        // The next launch.
        let next = Bench()
        try await next.files.write(data, to: Storage.viewed)
        next.store.sessions = [next.summary]
        next.store.liveLink = link
        let again = next.model.changes(next.ref, scope: .uncommitted)
        link.on(LoadChanges.self) { _ in ChangeSet(cwd: "/x", files: [ChangedFile(path: "a", additions: 1, deletions: 2), ChangedFile(path: "b", additions: 9)]) }
        await again.reload()
        #expect(again.files.map(\.isViewed) == [true, false] && again.files.map(\.isFolded) == [true, false])

        // At most 500 paths: the folder touched longest ago goes.
        link.on(LoadChanges.self) { _ in ChangeSet(cwd: "/x", files: (0..<499).map { ChangedFile(path: "f\($0)") }) }
        next.store.sessions.append(SessionSummary(id: "codex:s2", agentID: "codex", title: "", cwd: "/y", lastActivityAt: next.clock.now))
        let other = next.model.changes(SessionRef(computer: "c1", session: "codex:s2"), scope: .uncommitted)
        await other.reload()
        other.markAllViewed()
        await settle()
        await next.model.saveViewedNow()
        let kept = try Storage.decoder().decode(Stored<[String: [String: String]]>.self, from: try #require(try await next.files.read(Storage.viewed)))
        #expect(kept.data.mapValues(\.count) == ["c1//y": 499])
    }

    @Test func aPathIsFoundWhoeverNamedIt() {
        let files = ["app/src/a.ts", "a.ts"].map { ChangesFileState(file: ChangedFile(path: $0)) }
        #expect(ChangesRules.file("src/a.ts", in: files) == "app/src/a.ts")
        #expect(ChangesRules.file("a.ts", in: files) == "a.ts" && ChangesRules.file("/home/x/app/src/a.ts", in: files) == "app/src/a.ts")
        #expect(ChangesRules.file("b.ts", in: files) == nil)
    }

    @Test func theWordTintNeedsOneLineForOneLine() {
        let hunks = UnifiedDiff.parse("@@ -1,4 +1,4 @@\n x\n-let a = 1\n+let a = 2\n y\n@@ -10,2 +10,2 @@\n-let a = 1\n-let b = 1\n+let a = 2\n+let b = 2\n")[0].hunks
        #expect((0..<4).map { ChangesRules.changedPart(of: $0, in: hunks[0]) } == [nil, 8..<9, 8..<9, nil])
        #expect((0..<4).allSatisfy { ChangesRules.changedPart(of: $0, in: hunks[1]) == nil })
        #expect(ChangesRules.gap(between: hunks[0], and: hunks[1]) == 6 && ChangesRules.gap(between: hunks[1], and: hunks[0]) == nil)
    }

    @Test func askingAboutAFileMentionsItInTheDraft() {
        bench.store.git["/x"] = ChangeSet(cwd: "/x", files: [ChangedFile(path: "x/src/a.ts")], topLevel: "")
        feed.composer.text = "Why?"
        feed.ask(about: "x/src/a.ts")
        #expect(feed.composer.text == "Why? @src/a.ts ") // Git named it from the repository's top folder
        feed.ask(about: "src/a.ts", line: DiffLine(kind: .added, text: "  let a = 1", oldNumber: nil, newNumber: 7))
        #expect(feed.composer.text == "Why? @src/a.ts @src/a.ts:7\n> let a = 1\n" && feed.composer.attachments.map(\.path) == ["src/a.ts"])
    }

    @Test func theListFollowsGitNews() async {
        let news = ChangeSet(cwd: "/x", branch: "main", files: [ChangedFile(path: "a", additions: 9)])
        func reads() -> Int { link.received.filter { $0 == "LoadChanges" }.count }
        await store.follow(news)
        #expect(reads() == 0) // the screen reads the list itself first
        await reload([ChangedFile(path: "a", additions: 1)])
        await store.follow(bench.store.git["/x"])
        #expect(reads() == 1)
        link.on(LoadChanges.self) { _ in news }
        await store.follow(news)
        await store.follow(news)
        #expect(reads() == 2 && store.files.map(\.file.additions) == [9])
    }

    @Test func aRunsListFollowsItsFeed() async {
        func edit(_ id: ItemID) -> Item { Item(id: id, turnID: "t1", status: .done, content: .tool(ToolCall(kind: .edit, files: [FileChange(path: "a", additions: 1)]))) }
        feed.load = .live
        feed.state.turns = [Turn(id: "t1", state: .running, files: [FileChange(path: "a", additions: 1)])]
        feed.state.items = [edit("i1")]
        for id: ItemID in ["i1", "i2"] { feed.patches[SessionFeed.patchKey(id, "a")] = FileDiff(text: "@@ -1 +1 @@\n+\(id)\n") }
        let run = bench.model.changes(bench.ref, scope: .run("t1"))
        bench.model.router.showChanges(bench.ref, scope: .run("t1"))
        await run.reload()
        await run.loadFile("a")
        bench.store.apply(.feed("codex:s1", [.item(edit("i2")), .turn(Turn(id: "t1", state: .running, files: [FileChange(path: "a", additions: 2), FileChange(path: "b", additions: 1)]))]))
        await settle()
        #expect(run.files.map(\.id) == ["a", "b"] && run.files.map(\.file.additions) == [2, 1])
        guard case .loaded(let hunks)? = run.files.first?.body else { Issue.record("not loaded"); return }
        #expect(hunks.flatMap(\.lines).map(\.text) == ["i1", "i2"]) // what is open grows too
    }
}
