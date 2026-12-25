import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct DemoSceneTests {
    @Test(arguments: DemoScene.allCases) func everySceneBuilds(scene: DemoScene) {
        let model = scene.model()
        switch scene {
        case .firstRun, .pairingFailed, .pairingManual: #expect(model.computers.isEmpty)
        default: #expect(!model.computers.isEmpty)
        }
        // Row ids are unique in every thread: the list depends on it.
        for store in model.computers {
            for summary in store.sessions {
                guard let feed = store.feed(summary.id) else { continue }
                #expect(Set(feed.rows.map(\.id)).count == feed.rows.count)
            }
        }
    }

    @Test func homeScene() {
        let model = DemoScene.home.model()
        #expect(model.home.sections.map(\.title) == ["Needs you", "Running", "Recent", "Earlier"])
        #expect(model.home.somethingNeedsYou)
        #expect(model.home.computerTrouble) // an agent is signed out
        let needsYou = model.home.sections[0].rows
        #expect(needsYou.first { $0.ref == DemoFixtures.rateLimit }?.context == "npm run db:migrate -- --env staging") // the open request's own line
        #expect(model.home.sections.flatMap(\.rows).first { $0.ref == DemoFixtures.packages }?.context == "Stopped with an error")
        #expect(model.router.dockVisible)
    }

    @Test func offlineSceneShowsSavedRowsAndTheQueuedMessage() {
        let model = DemoScene.homeOffline.model()
        let rows = model.home.sections.flatMap(\.rows)
        #expect(rows.contains { $0.slot == .queued && $0.context == "1 message waits" })
        #expect(rows.contains { $0.isStale && $0.context == "Was running" })
        #expect(model.home.notices.map(\.computerName) == ["build-box"])
        #expect(rows.allSatisfy { $0.computerName != nil }) // two computers: the name is on every row
    }

    @Test func threadScenesOpenTheirSession() {
        let model = DemoScene.approvalCommand.model()
        #expect(model.router.selectedSession == DemoFixtures.rateLimit)
        let feed = model.feed(DemoFixtures.rateLimit)
        #expect(feed?.openRequests.count == 1)
        #expect(feed?.rows.contains { if case .fold(let fold) = $0.content { fold.state == .waiting } else { false } } == true)
        // A feed reads its requests and its Git status from its computer, so the model has to stay alive.
        let question = DemoScene.question.model(), edit = DemoScene.approvalEdit.model(), running = DemoScene.threadRunning.model()
        let done = DemoScene.threadDone.model(), queued = DemoScene.threadQueued.model(), signIn = DemoScene.signIn.model()
        #expect(question.feed(DemoFixtures.schema)?.openRequests.map(\.id) == ["q-storage", "q-migrate"])
        #expect(edit.feed(DemoFixtures.schema)?.openRequests.map(\.id) == ["r-edit-1", "r-edit-2"])
        #expect(edit.feed(DemoFixtures.schema)?.item("i6") != nil)
        #expect(running.feed(DemoFixtures.checkout)?.plan?.entries.count == 5)
        #expect(running.feed(DemoFixtures.checkout)?.turnRunning == true)
        #expect(done.feed(DemoFixtures.dates)?.git?.branch == "fix/date-offsets")
        #expect(done.feed(DemoFixtures.dates)?.turnRunning == false)
        #expect(queued.feed(DemoFixtures.checkout)?.head.queue.count == 2)
        #expect(signIn.computer(DemoFixtures.studio)?.signIn(for: DemoFixtures.codex) != nil)
        #expect(DemoScene.archived.model().archived?.count == 2)
        #expect(DemoScene.changes.model().router.changes != nil)
        #expect(DemoScene.changes.model().changes(DemoFixtures.rateLimit, scope: .uncommitted).files.count == 12)
    }

    @Test func aFoldOpensAndClosesInScriptedRows() {
        let model = DemoScene.threadDone.model()
        guard let feed = model.feed(DemoFixtures.dates) else { Issue.record("no feed"); return }
        let rows = feed.rows.count
        feed.toggleFold("fold:t1")
        #expect(feed.rows.count == rows) // scripted rows are kept, not derived away
        #expect(feed.rows.contains { if case .fold(let fold) = $0.content { fold.isExpanded } else { false } })
    }

    @Test func launchArguments() {
        #expect(DemoLaunch.scene(arguments: ["app"]) == nil)
        #expect(DemoLaunch.scene(arguments: ["app", "-ClawdexDemo", "YES"]) == .home)
        #expect(DemoLaunch.scene(arguments: ["app", "-ClawdexDemo", "YES", "-ClawdexScene", "threadDone"]) == .threadDone)
        #expect(DemoLaunch.scene(arguments: ["app", "-ClawdexDemo", "NO", "-ClawdexScene", "threadDone"]) == nil)
    }
}

struct ScriptedLinkTests {
    @Test func answersWhatItKnowsAndRefusesTheRest() async throws {
        let opened = try await ScriptedLinkFactory().open(Endpoint(id: "e1", url: URL(string: "sample://studio")!), token: "", resume: nil)
        #expect(opened.hello.sessions.count == 9)
        let opening = try await opened.link.call(OpenSession(session: DemoFixtures.checkout.session))
        #expect(opening.summary.title == "Fix flaky checkout test")
        #expect(opening.head.mode?.access == .auto)
        _ = try await opened.link.call(SetPresence(active: true))
        await #expect(throws: BridgeError.self) { _ = try await opened.link.call(DeleteSession(session: "nope")) }
        guard let link = opened.link as? ScriptedLink else { Issue.record("not a scripted link"); return }
        link.fail("SetPresence", with: BridgeError(.shuttingDown))
        await #expect(throws: BridgeError(.shuttingDown)) { _ = try await link.call(SetPresence(active: false)) }
        #expect(link.received == ["OpenSession", "SetPresence", "DeleteSession", "SetPresence"])
        await opened.link.close()
    }

    @Test func aTestCanScriptAnyCall() async throws {
        let link = ScriptedLink()
        link.on(SendMessage.self) { call in SendReceipt(outcome: call.intent == .steer ? .steered : .started, turn: "t9") }
        let message = OutgoingMessage(clientMessageID: "m1", text: "go on")
        let receipt = try await link.call(SendMessage(session: "codex:s1", message: message, intent: .steer))
        #expect(receipt == SendReceipt(outcome: .steered, turn: "t9"))
        link.fail("SendMessage", with: BridgeError(.sessionOpenElsewhere))
        await #expect(throws: BridgeError(.sessionOpenElsewhere)) { _ = try await link.call(SendMessage(session: "codex:s1", message: message)) }
    }

    @Test func launchLook() {
        #expect(DemoLaunch.look(arguments: ["app"]) == DemoLook())
        #expect(DemoLaunch.look(arguments: ["app", "-ClawdexAppearance", "light", "-ClawdexTextSize", "accessibility3"])
            == DemoLook(appearance: .light, textSize: "accessibility3"))
        #expect(DemoLaunch.look(arguments: ["app", "-ClawdexAppearance", "system"]) == DemoLook())
    }
}
