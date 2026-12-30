import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Testing

@MainActor struct AppSessionTests {
    private let plan = NewSessionPlan(agent: "codex", cwd: "/x", options: ["mode": .text("auto")], modeShown: true)

    @Test func aNewSessionHasARowAndAThreadAtOnce() async throws {
        let bench = Bench()
        bench.store.handle(.start)
        await settle()
        let ref = try #require(await bench.model.startSession(on: "c1", plan: plan, text: "Fix the dates\nplease"))
        #expect(bench.model.outbox.entries.map(\.create) == [plan] && bench.model.outbox.entries.map(\.session) == [ref.session])
        #expect(bench.store.pending.map(\.title) == ["Fix the dates"] && bench.model.router.selectedSession == ref)
        await bench.model.feed(ref)?.appear()
        #expect(bench.model.feed(ref)?.rows.count == 1)
        // The computer creates it: the thread that is open is the real session's.
        let made = SessionSummary(id: "codex:new", agentID: "codex", title: "", cwd: "/x", lastActivityAt: bench.clock.now)
        bench.links.links[0].on(CreateSession.self) { _ in SessionCreated(opening: FeedOpening(summary: made)) }
        bench.model.outbox.retry(bench.model.outbox.entries[0].id)
        await settle()
        #expect(bench.model.router.selectedSession?.session == "codex:new" && bench.model.outbox.entries.isEmpty)
    }

    @Test func itWorksOffline() async throws {
        let bench = Bench()
        let ref = try #require(await bench.model.startSession(on: "c1", plan: plan, text: "Later"))
        #expect(bench.model.home.sections.flatMap(\.rows).first { $0.ref == ref }?.slot == .queued)
    }

    @Test func aMessageThatCannotBeQueuedSaysWhy() async {
        let bench = Bench()
        bench.model.outbox.entries = (0..<50).map { bench.entry("m\($0)", at: Double($0)) }
        #expect(await bench.model.startSession(on: "c1", plan: plan, text: "One more") == nil)
        #expect(bench.model.banner == AppBanner(title: "50 messages are waiting. Send or delete some first.", text: ""))
        #expect(await until { bench.clock.asked.contains(6) })
        await bench.clock.advance(6)
        #expect(await until { bench.model.banner == nil })
        #expect(bench.model.router.selectedSession == nil && bench.store.pending.isEmpty)
    }

    @Test func theArchiveOfEveryOnlineComputer() async {
        let bench = Bench()
        let offline = bench.model.makeStore(Computer(id: "c2", name: "other", endpoints: [], pairedAt: bench.clock.now))
        bench.model.computers.append(offline)
        bench.links.prepare { link in
            link.on(LoadSessions.self) { call in
                let first = call.page == nil
                return SessionPage(sessions: [SessionSummary(id: first ? "codex:a1" : "codex:a2", agentID: "codex", title: "", cwd: "/x",
                                                             lastActivityAt: Date(timeIntervalSince1970: first ? 100 : 200), archived: call.archived)], nextPage: first ? "p2" : nil)
            }
        }
        bench.store.handle(.start)
        await settle()
        #expect(bench.model.archived == nil)
        await bench.model.loadArchived()
        #expect(bench.model.archived?.map(\.ref.session) == ["codex:a2", "codex:a1"] && bench.model.archived?.first?.computerName == "studio-mac")
        #expect(bench.model.feed(SessionRef(computer: "c1", session: "codex:a1")) != nil) // a tap can open it
    }
}
