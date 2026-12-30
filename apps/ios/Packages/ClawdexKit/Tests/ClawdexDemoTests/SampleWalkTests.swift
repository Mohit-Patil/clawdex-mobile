import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Testing

/// The sample computer behind the real engine, as on a phone without a computer. Pauses take no time.
@MainActor struct SampleWalkTests {
    private func model() -> AppModel {
        let pause: @Sendable (Double) async -> Void = { _ in await Task.yield() }
        let model = AppModel(env: AppEnvironment(links: ScriptedLinkFactory(sleep: pause), sleep: pause))
        model.launch = .firstRun
        return model
    }

    /// Lets everything run until `isTrue`; false when that does not happen.
    private func until(_ isTrue: () -> Bool) async -> Bool {
        for _ in 0..<20_000 {
            if isTrue() { return true }
            await Task.yield()
        }
        return false
    }

    private func slot(_ model: AppModel, _ ref: SessionRef) -> StatusSlot? { model.home.sections.flatMap(\.rows).first { $0.ref == ref }?.slot }

    @Test func fromFirstRunToAnAnswer() async throws {
        let model = model()
        model.useSamples()
        #expect(model.launch == .ready && model.isSample)
        #expect(await until { model.computers[0].isOnline })
        #expect(model.home.sections.map(\.title) == ["Needs you", "Running", "Recent", "Earlier"])

        let ref = SessionRef(computer: model.computers[0].id, session: DemoFixtures.readme.session)
        let feed = try #require(model.feed(ref))
        await feed.appear()
        #expect(feed.load == .live && feed.rows.contains { if case .prose = $0.content { true } else { false } })

        let before = Set(feed.rows.map(\.id))
        feed.composer.text = "Where is the checksum verified?"
        #expect(await feed.send() == nil)
        #expect(await until { if case .running? = slot(model, ref) { feed.turnRunning } else { false } })
        await feed.disappear() // back to home: the row says how it ended
        #expect(await until { slot(model, ref) == .done })
        #expect(model.outbox.entries.isEmpty)
        await feed.appear() // what came while nobody looked
        let new = feed.rows.filter { !before.contains($0.id) }.map(\.content)
        #expect(new.contains { if case .user(let row) = $0 { row.text == "Where is the checksum verified?" && row.delivery == .sent } else { false } })
        #expect(new.contains { if case .fold(let fold) = $0 { fold.state == .finished && fold.steps == 2 } else { false } })
        #expect(new.contains { if case .prose(let prose) = $0 { prose.content.plainText.contains("sample session") } else { false } })
    }

    @Test func aNewSessionRunsAndKeepsItsThread() async throws {
        let model = model()
        model.useSamples()
        #expect(await until { model.computers[0].isOnline })
        let plan = NewSessionPlan(agent: DemoFixtures.codex, cwd: DemoFixtures.atlas, options: ["mode": .text("auto")], modeShown: true)
        let first = try #require(await model.startSession(on: model.computers[0].id, plan: plan, text: "Explain the limiter"))
        #expect(await until { model.router.selectedSession != first && model.outbox.entries.isEmpty })
        let feed = try #require(model.router.selectedSession.flatMap(model.feed))
        await feed.appear()
        #expect(await until { !feed.turnRunning && feed.state.turns.last?.state == .completed })
        #expect(feed.summary.title == "Explain the limiter" && !feed.rows.isEmpty)
    }

    @Test func aSampleSessionSurvivesALostLink() async throws {
        let model = model()
        model.useSamples()
        let store = model.computers[0]
        #expect(await until { store.isOnline })
        let feed = try #require(store.feed(DemoFixtures.dates.session))
        await feed.appear()
        let rows = feed.rows
        #expect(!rows.isEmpty)
        store.handle(.lost(.timedOut))
        guard case .saved = feed.load else { Issue.record("not saved"); return }
        #expect(feed.rows == rows)
        #expect(await until { store.liveLink != nil && feed.load == .live })
        #expect(feed.rows == rows && store.link == .online)
    }
}
