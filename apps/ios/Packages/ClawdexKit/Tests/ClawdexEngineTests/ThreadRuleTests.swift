import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

struct ThreadRuleTests {
    let t0 = Date(timeIntervalSince1970: 1000)

    func banner(_ link: LinkState = .online, current: Bool = false, last: LinkFailure? = nil, load: SessionFeed.Load = .live, rows: Bool = true, lock: SessionLock = .none,
                hold: QueueHold? = nil, history: HistoryState = .ready) -> ThreadBanner? {
        ThreadBanner.resolve(link: link, rowsAreCurrent: current, lastFailure: last, load: load, hasRows: rows, lock: lock, hold: hold, history: history, now: t0)
    }

    @Test func oneBannerAtATime() {
        let hold = QueueHold(reason: .failed, message: "x"), copy = FailureCopy(text: "No.")
        let problem = SessionFeed.Load.saved(at: t0, problem: copy)
        #expect(banner(.waiting(retryAt: t0, cause: .timedOut), load: problem, lock: .elsewhere) == .link(.timedOut, retryAt: t0))
        #expect(banner(.waiting(retryAt: .distantFuture, cause: .phoneOffline)) == .link(.phoneOffline, retryAt: nil))
        #expect(banner(load: problem, lock: .elsewhere, hold: hold) == .problem(copy))
        #expect(banner(load: .failed(copy)) == .problem(copy) && banner(load: .failed(copy), rows: false) == nil)
        #expect(banner(lock: .elsewhere, hold: hold, history: .loading) == .elsewhere)
        #expect(banner(hold: hold, history: .loading) == .queue(hold))
        #expect(banner(history: .loading) == .history(message: nil))
        #expect(banner(history: .unavailable(message: "Gone.")) == .history(message: "Gone."))
        #expect(banner(rows: false, history: .unavailable(message: "Gone.")) == nil && banner() == nil)
    }

    @Test func aRetryKeepsItsCauseAndAFirstAttemptIsQuiet() {
        #expect(banner(.connecting(attempt: 3), last: .closedByBridge) == .link(.closedByBridge, retryAt: t0))
        #expect(banner(.connecting(attempt: 1), current: true) == nil)
    }

    @Test func theChangesButton() {
        let files = TimelineRow(id: "files:t1", .files(FilesRow(turn: "t1", files: [FileChange(path: "a")], branch: nil, canCommit: false)))
        let dirty = ChangeSet(cwd: "/x", files: [ChangedFile(path: "a"), ChangedFile(path: "b")]), clean = ChangeSet(cwd: "/x", files: [])
        func check(_ git: ChangeSet?, _ rows: [TimelineRow], _ scope: ChangeScope, _ count: Int) -> Bool { ThreadRules.changes(git: git, rows: rows).map { $0 == (scope, count) } ?? false }
        #expect(check(dirty, [files], .uncommitted, 2) && check(clean, [files], .run("t1"), 1) && check(clean, [], .uncommitted, 0))
        #expect(ThreadRules.changes(git: nil, rows: []) == nil)
    }

    @Test func words() {
        #expect(ThreadRules.shortPath("/Users/sam/code/api") == "~/code/api" && ThreadRules.shortPath("/home/sam") == "~" && ThreadRules.shortPath("/srv/api") == "/srv/api")
        #expect(Wording.agentLine(Agent(id: "a", name: "A", version: "2.18.0", auth: .unknown), computer: "studio-mac") == "studio-mac · 2.18.0")
        #expect(Wording.recording(67) == "1:07")
        let options = [SessionOption(id: "x", name: "X", value: .flag(true)), SessionOption(id: "m", name: "M", category: .model, value: .text("")), SessionOption(id: "o", name: "O", category: .mode, value: .text(""))]
        #expect(ThreadRules.ordered(options).map(\.id) == ["o", "m", "x"])
    }
}
