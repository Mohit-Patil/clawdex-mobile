import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

@MainActor struct LinkTests {
    private func hello(_ bench: Bench, instance: String = "inst1", bridge: String = "b1", agents: [Agent]? = nil, replaces: Bool = true, sessions: [SessionSummary]? = nil,
                       removed: [SessionID] = [], requests: [Request] = [], isNew: Bool = false) -> Hello {
        Hello(bridge: BridgeInfo(bridgeID: bridge, instanceID: instance, version: "6.0.0", name: "studio-mac"), agents: agents ?? [Agent(id: "codex", name: "Codex")],
              replacesIndex: replaces, sessions: sessions ?? [bench.summary], removed: removed, openRequests: requests, cursor: Cursor(["index": "8"]), isNewInstance: isNew)
    }

    private func row(_ id: SessionID, agent: AgentID = "codex", at seconds: Double = 999_000) -> SessionSummary {
        SessionSummary(id: id, agentID: agent, title: "\(id)", cwd: "/x", lastActivityAt: Date(timeIntervalSince1970: seconds))
    }

    private func request(_ id: RequestID, _ state: RequestState = .open) -> Request {
        Request(id: id, sessionID: "codex:s1", agentID: "codex", title: "ls", body: .approval(ApprovalDetail(), options: []), state: state, createdAt: Date(timeIntervalSince1970: 1))
    }

    private func connect(_ bench: Bench) async {
        bench.store.handle(.start)
        await settle()
    }

    /// The link dies and the next open passes.
    private func reconnect(_ bench: Bench, with hello: Hello) async {
        bench.links.setHello(hello)
        bench.links.links.last?.emit(.closed(.closedByBridge))
        await settle()
        await bench.clock.advance(1)
    }

    private func savedIndex(_ bench: Bench) async throws -> IndexSnapshot? {
        guard let data = try await bench.files.read(Storage.index("c1")) else { return nil }
        return try Storage.decoder().decode(Stored<IndexSnapshot>.self, from: data).data
    }

    @Test func connectsAndAppliesTheHello() async throws {
        let bench = Bench(endpoints: 2)
        bench.links.setHello(hello(bench, requests: [request("r1")]))
        var hellos: [Hello] = [], linkAtHello: LinkState?
        bench.store.onHello = { hellos.append($0); linkAtHello = bench.store.link }
        await connect(bench)
        let store = bench.store
        #expect(store.link == .online && linkAtHello == .online && hellos.count == 1)
        #expect(store.bridge?.bridgeID == "b1" && store.agents.map(\.id) == ["codex"] && store.sessions == [bench.summary] && store.openRequests.map(\.id) == ["r1"])
        #expect(store.indexCursor == Cursor(["index": "8"]) && store.savedAt == bench.clock.now && store.computer.bridgeID == "b1")
        #expect(store.computer.endpoints.map(\.lastConnectedAt) == [bench.clock.now, nil])
        #expect(bench.links.opens == [TestLinks.Open(endpoint: "e0", token: "tok", resume: nil)])
        let link = try #require(bench.links.links.first)
        #expect(link.received.prefix(3) == ["SetPresence", "LoadBridgeStatus", "ListProjects"])
        #expect((link.calls.first as? SetPresence)?.active == true && store.status != nil && !store.projects.isEmpty)
    }

    /// Folders and status are saved, and a phone that comes back every few seconds does not read them each time.
    @Test func theListsAreReadAgainWhenTheyAreOld() async throws {
        let bench = Bench()
        await connect(bench)
        await bench.clock.advance(2)
        let saved = try #require(try await savedIndex(bench))
        #expect(saved.projects == bench.store.projects && saved.status == bench.store.status && saved.status != nil)
        await reconnect(bench, with: hello(bench))
        #expect(bench.store.link == .online && bench.links.links[1].received == ["SetPresence"])
        await bench.clock.advance(600)
        await reconnect(bench, with: hello(bench))
        #expect(bench.links.links[2].received.contains("ListProjects"))
        await reconnect(bench, with: hello(bench, isNew: true)) // the bridge was started again, maybe another version
        #expect(bench.links.links[3].received.contains("LoadBridgeStatus"))
    }

    @Test func reconnectsWithBackoff() async {
        let bench = Bench()
        await connect(bench)
        bench.links.refuse(BridgeError(.offline))
        bench.links.links[0].emit(.closed(.closedByBridge))
        await settle()
        #expect(bench.store.link == .online && bench.store.machine.state != .online) // a short break is not shown
        await bench.clock.advance(0.8)
        #expect(bench.store.link == .waiting(retryAt: bench.clock.now.addingTimeInterval(0.2), cause: .closedByBridge))
        for (index, wait) in [0.2, 2, 5, 10, 10].enumerated() {
            #expect(await until { bench.clock.asked.count(where: { [1, 5, 10].contains($0) || $0 == 2 }) > index })
            #expect(bench.links.opens.count == 1 + index)
            await bench.clock.advance(wait)
            #expect(await until { bench.links.opens.count == 2 + index })
        }
        #expect(await until { bench.clock.asked.filter { [1, 5, 10].contains($0) } == [1, 5, 10, 10, 10] })
        bench.links.refuse(nil)
        bench.store.retryNow()
        await settle()
        #expect(bench.store.link == .online && bench.links.opens.last?.resume == Cursor(["index": "7"])) // recovery shows at once
    }

    /// What a page shows while the bridge stays away: the failure all the time, and for 0.8 s of every try that it runs.
    @Test func aTryThatIsRefusedAtOnceTakesNothingOffTheScreen() async {
        let bench = Bench()
        bench.links.refuse(BridgeError(.offline))
        await connect(bench)
        #expect(ComputerRules.failure(bench.store.link) == .unreachable && !bench.store.isRetrying)
        for wait in [1.0, 2, 5] {
            let opens = bench.links.opens.count
            #expect(await until { bench.clock.asked.contains(wait) })
            await bench.clock.advance(wait - (wait == 1 ? 0 : 0.8))
            #expect(await until { bench.links.opens.count == opens + 1 && bench.store.machine.state != .connecting(attempt: opens + 1) })
            #expect(ComputerRules.failure(bench.store.link) == .unreachable && bench.store.isRetrying)
            await bench.clock.advance(0.8)
            #expect(await until { !bench.store.isRetrying })
            #expect(bench.store.link == bench.store.machine.state)
        }
    }

    @Test func aMissingTokenBlocks() async {
        let bench = Bench(token: false)
        await connect(bench)
        #expect(bench.store.link == .blocked(.unauthorized) && bench.links.opens.isEmpty)
    }

    @Test func aKeychainThatCannotBeReadIsTriedAgain() async {
        struct Locked: SecretStore {
            func read(_ key: SecretKey) throws -> String? { throw BridgeError(.other) }
            func write(_ value: String?, for key: SecretKey) throws {}
        }
        let bench = Bench()
        bench.store.env?.secrets = Locked()
        await connect(bench)
        #expect(bench.store.link == .waiting(retryAt: bench.clock.now.addingTimeInterval(1), cause: .unreachable))
        bench.store.env?.secrets = bench.secrets
        await bench.clock.advance(1)
        #expect(bench.store.link == .online)
    }

    @Test func aSecondAddressIsTriedAtOnce() async {
        let bench = Bench(endpoints: 2)
        bench.links.refuse(BridgeError(.offline))
        await connect(bench)
        #expect(bench.links.opens.map(\.endpoint) == ["e0", "e1"])
        bench.links.refuse(nil)
        await bench.clock.advance(1)
        #expect(bench.store.isOnline && bench.store.computer.endpoints.first?.id == "e0")
    }

    @Test func aDeltaHelloMergesAndRemoves() async {
        let bench = Bench()
        bench.links.setHello(hello(bench, sessions: [bench.summary, row("codex:s2", at: 998_000)]))
        await connect(bench)
        await reconnect(bench, with: hello(bench, replaces: false, sessions: [row("codex:s3", at: 999_900)], removed: ["codex:s2"]))
        #expect(bench.store.sessions.map(\.id) == ["codex:s3", "codex:s1"] && bench.store.unconfirmed.isEmpty)
        #expect(bench.links.opens.last?.resume == Cursor(["index": "8"]))
    }

    @Test func aRestartedBridgeKeepsUnconfirmedRows() async {
        let bench = Bench()
        bench.links.setHello(hello(bench, sessions: [bench.summary, row("codex:s2", at: 998_000)]))
        await connect(bench)
        await reconnect(bench, with: hello(bench, instance: "inst2", agents: [Agent(id: "codex", name: "Codex", isListed: false)], sessions: [], isNew: true))
        #expect(bench.store.sessions.count == 2 && bench.store.unconfirmed == ["codex:s1", "codex:s2"])
        bench.links.links[1].emit(.sessions(changed: [bench.summary], removed: [], cursor: Cursor(["index": "9"])))
        bench.links.links[1].emit(.agents([Agent(id: "codex", name: "Codex")]))
        await settle()
        #expect(bench.store.sessions.map(\.id) == ["codex:s1"] && bench.store.unconfirmed.isEmpty && bench.store.indexCursor == Cursor(["index": "9"]))
    }

    @Test func aBridgeWithAnotherIdDropsTheCaches() async throws {
        let bench = Bench()
        await connect(bench)
        let feed = Storage.feed(bench.ref)
        try await bench.files.write(Data("{}".utf8), to: feed)
        await reconnect(bench, with: hello(bench, instance: "x", bridge: "b2", agents: [Agent(id: "codex", name: "Codex", isListed: false)], sessions: [row("codex:other")], isNew: true))
        #expect(bench.store.sessions.map(\.id) == ["codex:other"] && bench.store.computer.bridgeID == "b2")
        #expect(try await bench.files.read(feed) == nil)
        #expect(try await savedIndex(bench)?.bridgeID == "b2")
    }

    @Test func aClosedRequestStaysClosedAndIsReported() async {
        let bench = Bench()
        bench.links.setHello(hello(bench, requests: [request("r0"), request("r1")]))
        var closed: [RequestID] = []
        bench.store.onClosed = { requests, _ in closed += requests }
        await connect(bench)
        let link = bench.links.links[0]
        link.emit(.request(request("r1", .answered)))
        link.emit(.request(request("r1")))
        link.emit(.request(request("r1", .answered)))
        await settle()
        #expect(bench.store.openRequests.first { $0.id == "r1" }?.state == .answered && closed == ["r1"])
        // What was answered elsewhere while the phone was away is reported too.
        await reconnect(bench, with: hello(bench))
        #expect(closed == ["r1", "r0"])
    }

    @Test func aLateOpenDoesNothing() async {
        final class SlowLinks: BridgeLinkFactory {
            let link = ScriptedLink(), gate: AsyncStream<Void>, hello: Hello
            let open: AsyncStream<Void>.Continuation
            init(_ hello: Hello) { self.hello = hello; (gate, open) = AsyncStream.makeStream() }
            func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
                for await _ in gate { break }
                return (link, hello)
            }
        }
        let bench = Bench()
        let slow = SlowLinks(hello(bench))
        bench.store.env?.links = slow
        await connect(bench)
        bench.store.handle(.stop)
        slow.open.yield()
        await settle()
        #expect(bench.store.link == .idle && bench.store.liveLink == nil && bench.store.sessions.isEmpty && slow.link.calls.isEmpty)
    }

    @Test func theIndexIsWritten() async throws {
        let bench = Bench()
        await connect(bench)
        var saved = try #require(try await savedIndex(bench))
        #expect(saved.sessions == [bench.summary] && saved.cursor == Cursor(["index": "7"]) && saved.savedAt == bench.clock.now)
        bench.links.links[0].emit(.sessions(changed: [row("codex:s2")], removed: [], cursor: Cursor(["index": "8"])))
        await settle()
        #expect(try await savedIndex(bench)?.sessions.count == 1)
        await bench.clock.advance(2)
        saved = try #require(try await savedIndex(bench))
        #expect(saved.sessions.count == 2 && saved.cursor == Cursor(["index": "8"]))
        bench.links.links[0].emit(.sessions(changed: [], removed: ["codex:s2"], cursor: Cursor(["index": "9"])))
        await settle()
        await bench.store.saveNow()
        #expect(try await savedIndex(bench)?.cursor == Cursor(["index": "9"]))
    }

    /// A thread on screen follows the link: saved while it is gone, subscribed again after it is back.
    @Test func aThreadOnScreenOpensAgain() async {
        let bench = Bench()
        let summary = bench.summary
        bench.links.prepare { $0.on(OpenSession.self) { _ in FeedOpening(summary: summary) } }
        await connect(bench)
        let feed = bench.store.feed("codex:s1")
        await feed?.appear()
        #expect(feed?.load == .live)
        bench.links.links[0].emit(.closed(.timedOut))
        #expect(await until { feed?.load == .saved(at: bench.clock.now) && Set(bench.clock.asked).isSuperset(of: [1, Motion.troubleDelay]) })
        await bench.clock.advance(1)
        #expect(await until { feed?.load == .live })
        #expect(bench.links.links[1].received.contains("OpenSession"))
    }
}
