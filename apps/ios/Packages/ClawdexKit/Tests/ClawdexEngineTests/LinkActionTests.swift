import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Testing

@MainActor struct LinkActionTests {
    private func online(_ bench: Bench, nextPage: String? = nil) async -> ScriptedLink {
        bench.links.setHello(Hello(bridge: BridgeInfo(bridgeID: "b1", instanceID: "i", version: "6.0.0"), agents: [Agent(id: "codex", name: "Codex")],
                                   sessions: [bench.summary], nextPage: nextPage))
        bench.store.handle(.start)
        await settle()
        return bench.links.links[0]
    }

    private func row(_ id: SessionID) -> SessionSummary {
        SessionSummary(id: id, agentID: "codex", title: "", cwd: "/x", lastActivityAt: Date(timeIntervalSince1970: 5))
    }

    @Test func theNextPageOfTheIndex() async {
        let bench = Bench(), link = await online(bench, nextPage: "p2"), summary = bench.summary, old = row("codex:s2"), older = row("codex:s3")
        link.on(LoadSessions.self) { call in
            switch call.page {
            case "p2": throw BridgeError(.cursorExpired)
            case nil: SessionPage(sessions: [summary], nextPage: "n2")
            case "n2": SessionPage(sessions: [old], nextPage: "n3")
            default: SessionPage(sessions: [older])
            }
        }
        #expect(bench.store.hasMoreSessions)
        await bench.store.loadMoreSessions()
        #expect(link.calls.compactMap { ($0 as? LoadSessions).map { $0.page ?? "top" } } == ["p2", "top", "n2"])
        #expect(bench.store.sessions.map(\.id) == ["codex:s1", "codex:s2"] && bench.store.hasMoreSessions)
        await bench.store.loadMoreSessions()
        #expect(bench.store.sessions.count == 3 && !bench.store.hasMoreSessions)
    }

    @Test func searchFindsOlderSessions() async {
        let bench = Bench(), link = await online(bench), old = row("codex:s2")
        link.on(LoadSessions.self) { _ in SessionPage(sessions: [old]) }
        await bench.store.search(" cache ")
        #expect(link.calls.compactMap { ($0 as? LoadSessions)?.query } == ["cache"] && bench.store.sessions.map(\.id) == ["codex:s1", "codex:s2"])
    }

    @Test func renameArchiveAndOptions() async {
        let bench = Bench(), link = await online(bench)
        let changes: [SessionChange] = [.rename("Offsets"), .archive(true), .option(id: "mode", value: .text("auto"))]
        for change in changes { #expect(await bench.store.changeSession("codex:s1", change) == nil) }
        #expect(link.calls.compactMap { ($0 as? ChangeSession)?.change } == changes)
        link.fail("ChangeSession", with: BridgeError(.agentSignedOut))
        #expect(await bench.store.changeSession("codex:s1", .rename("x")) == Wording.failure(BridgeError(.agentSignedOut), agent: "Codex", computer: "studio-mac").text)
        #expect(bench.store.sessions == [bench.summary])
    }

    @Test func deleteRemovesTheRow() async {
        let bench = Bench(), link = await online(bench)
        link.fail("DeleteSession", with: BridgeError(.unsupported))
        #expect(await bench.store.deleteSession("codex:s1") != nil && bench.store.sessions.count == 1)
        link.fail("DeleteSession", with: nil)
        link.on(DeleteSession.self) { _ in NoReply() }
        #expect(await bench.store.deleteSession("codex:s1") == nil && bench.store.sessions.isEmpty)
    }

    @Test func agentActions() async {
        let bench = Bench(), link = await online(bench)
        let signIn = Request(id: "si", agentID: "codex", title: "Sign in", body: .signIn(url: nil, code: "QDKL", message: nil), createdAt: bench.clock.now)
        link.on(ChangeAgent.self) { call in if case .signIn = call.action { AgentReply(signIn: signIn) } else { AgentReply() } }
        for action in [AgentAction.refresh, .signIn(methodID: "chatgpt"), .signOut, .restart] { #expect(await bench.store.changeAgent("codex", action) == nil) }
        #expect(link.calls.compactMap { $0 as? ChangeAgent }.count == 4 && bench.store.signIn(for: "codex")?.id == "si")
        link.fail("ChangeAgent", with: BridgeError(.agentNotInstalled))
        #expect(await bench.store.changeAgent("codex", .restart) != nil)
    }

    @Test func aCurrentBridgeUpdatesThroughItsLink() async {
        let bench = Bench(), link = await online(bench)
        link.on(ChangeBridge.self) { _ in NoReply() }
        await bench.store.changeBridge(.update)
        link.emit(.bridge(BridgeStatus(version: "6.0.0", job: .running, jobMessage: "Installing")))
        await settle()
        #expect(link.calls.compactMap { ($0 as? ChangeBridge)?.action } == [.update] && bench.store.status?.jobMessage == "Installing")
        link.fail("ChangeBridge", with: BridgeError(.internalError))
        await bench.store.changeBridge(.restart)
        #expect(bench.store.status?.job == .failed && bench.store.status?.jobMessage == "The bridge ran into a problem.")
    }

    @Test func anOldBridgeUpdatesOverTheOldContract() async {
        struct Updater: LegacyBridgeUpdater {
            let links: TestLinks
            func update(_ endpoint: Endpoint, token: String) -> AsyncStream<BridgeUpdateStep> {
                #expect(endpoint.id == "e0" && token == "tok")
                links.refuse(nil)
                return AsyncStream { for step in [BridgeUpdateStep.installing, .restarting, .done(version: "6.0.3")] { $0.yield(step) }; $0.finish() }
            }
        }
        let bench = Bench()
        bench.store.env?.updater = Updater(links: bench.links)
        bench.links.refuse(BridgeError(.bridgeTooOld))
        bench.store.handle(.start)
        await settle()
        #expect(bench.store.link == .blocked(.bridgeTooOld))
        await bench.store.changeBridge(.update)
        await settle()
        #expect(bench.store.legacyUpdate == .done(version: "6.0.3") && bench.store.isOnline)
    }

    @Test func aComputerWithoutVoiceTypingHidesTheMicrophone() async throws {
        let bench = Bench(), link = ScriptedLink()
        link.on(UploadFile.self) { _ in throw BridgeError(.transcriptionUnavailable) }
        bench.store.env?.recorder = FakeRecorder(seconds: 3)
        bench.store.bridge = BridgeInfo(bridgeID: "b1", instanceID: "i1", version: "6.0.0", features: [.git, .voice])
        bench.store.liveLink = link
        bench.store.link = .online
        let composer = ComposerModel()
        bench.store.wire(composer, cwd: "/x")
        await composer.startVoice()
        await composer.finishVoice()
        #expect(composer.voice == .failed("Voice typing is not set up on the computer.") && !bench.store.has(.voice) && bench.store.has(.git))
    }
}
