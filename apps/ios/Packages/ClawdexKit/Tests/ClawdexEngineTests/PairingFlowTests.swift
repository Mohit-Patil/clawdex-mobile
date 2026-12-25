import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Testing

@MainActor struct PairingFlowTests {
    private func offer(_ url: String = "http://100.101.1.2:8787", name: String? = "Old name") -> PairingOffer {
        PairingOffer(url: URL(string: url)!, token: "new-key", name: name, source: .qr)
    }

    private func hello(_ bench: Bench, bridge: String) -> Hello {
        Hello(bridge: BridgeInfo(bridgeID: bridge, instanceID: "i", version: "6.0.0", name: "dev-laptop"),
              agents: [Agent(id: "codex", name: "Codex"), Agent(id: "claude", name: "Claude Code", state: .signedOut)], sessions: [bench.summary])
    }

    private func pair(_ bench: Bench, _ offer: PairingOffer) async -> PairingState {
        let flow = bench.model.pairing()
        flow.received(offer)
        await flow.confirm()
        await settle()
        return flow.state
    }

    @Test func aPairingThatPassesStoresTheComputer() async {
        let bench = Bench()
        bench.links.setHello(hello(bench, bridge: "b2"))
        bench.model.computers = []
        bench.model.launch = .firstRun
        bench.model.lostPairing = true
        guard case .paired(let id, name: "dev-laptop", agents: ["Codex"]) = await pair(bench, offer()) else { Issue.record("not paired"); return }
        let store = bench.model.computer(id)
        #expect(store?.isOnline == true && store?.computer.name == "dev-laptop" && store?.computer.bridgeID == "b2" && store?.computer.endpoints.first?.network == .tailscale)
        #expect(bench.links.opens.map(\.token) == ["new-key", "new-key"] && bench.links.links.count == 2) // the check, then its own connection
        #expect(!bench.model.lostPairing && bench.model.launch == .ready)
    }

    @Test func theSameBridgeTwiceIsOneComputer() async {
        let bench = Bench()
        bench.store.handle(.start)
        await settle()
        #expect(await pair(bench, offer()) == .paired("c1", name: "studio-mac", agents: ["Codex"]))
        #expect(bench.model.computers.count == 1 && bench.store.isOnline)
        #expect(bench.store.computer.endpoints.map { $0.url.host } == ["100.101.1.2", "10.0.0.1"] && bench.store.machine.endpointCount == 2)
        // The address it already has, with a new key: no second entry, the key is replaced.
        _ = await pair(bench, offer("http://10.0.0.1:8787"))
        #expect(bench.store.computer.endpoints.map(\.url.host) == ["10.0.0.1", "100.101.1.2"])
        #expect(try! bench.secrets.read(.token("c1", endpoint: "e0")) == "new-key")
    }

    @Test func pairingRefusesANinthComputer() async {
        let bench = Bench()
        bench.links.setHello(hello(bench, bridge: "b9"))
        bench.model.computers = (0..<8).map { bench.model.makeStore(Computer(id: ComputerID("p\($0)"), name: "", endpoints: [], bridgeID: "x\($0)", pairedAt: bench.clock.now)) }
        #expect(await pair(bench, offer()) == .failed(offer(), []))
        #expect(bench.model.computers.count == 8)
    }

    @Test func aLocalAddressIsTriedAgainForTwentySeconds() async {
        let bench = Bench(), flow = bench.model.pairing(), local = offer("http://192.168.1.7:8787")
        bench.links.refuse(BridgeError(.offline))
        flow.received(local)
        let confirm = Task { await flow.confirm() }
        for tries in 1...10 {
            #expect(await until { bench.clock.asked.count == tries })
            #expect(bench.links.opens.count == tries && flow.state == .checking(local))
            await bench.clock.advance(2)
        }
        await confirm.value
        #expect(bench.links.opens.count == 11 && flow.state == .failed(local, PairingRules.lines(for: .unreachable, address: local.url, computerName: "Old name")))
    }

    @Test func aFailureListsTheChecks() async {
        let bench = Bench()
        bench.links.refuse(BridgeError(.unauthorized))
        #expect(await pair(bench, offer()) == .failed(offer(), PairingRules.lines(for: .unauthorized, address: offer().url, computerName: "Old name")))
        #expect(bench.links.opens.count == 1 && bench.model.computers.count == 1)
    }

    @Test func twoPairingsOfOneBridgeAreMerged() async throws {
        let bench = Bench()
        let other = bench.model.makeStore(Computer(id: "c2", name: "again", endpoints: [Endpoint(id: "e0", url: URL(string: "http://100.64.0.9:8787")!)], pairedAt: bench.clock.now))
        try bench.secrets.write("tok2", for: .token("c2", endpoint: "e0"))
        bench.model.computers.append(other)
        let old = SessionRef(computer: "c2", session: "codex:s1")
        bench.model.drafts.set("draft", for: DraftStore.key(old))
        bench.model.pins.toggle(old)
        bench.links.prepare { $0.on(SendMessage.self) { _ in SendReceipt(outcome: .queued, turn: "t1") } }
        bench.store.handle(.start)
        await settle()
        bench.model.outbox.entries = [OutboxEntry(id: "m1", computer: "c2", session: "codex:s1", text: "hi", createdAt: bench.clock.now)]
        bench.model.router.open(old)
        other.handle(.start) // its handshake shows the same bridge
        await settle()
        #expect(bench.model.computers.map(\.id) == ["c1"] && bench.store.isOnline)
        #expect(bench.store.computer.endpoints.map { $0.url.host } == ["100.64.0.9", "10.0.0.1"]) // the newest pairing first
        let moved = try #require(bench.store.computer.endpoints.first)
        #expect(try bench.secrets.read(.token("c1", endpoint: moved.id)) == "tok2" && bench.secrets.read(.token("c2", endpoint: "e0")) == nil)
        #expect(bench.model.drafts.texts == [DraftStore.key(bench.ref): "draft"] && bench.model.pins.keys == [DraftStore.key(bench.ref)])
        #expect(bench.model.outbox.entries.map(\.computer) == ["c1"] && bench.model.router.selectedSession == bench.ref)
        #expect(try await bench.files.read(Storage.index("c2")) == nil)
        #expect(try await bench.files.read(Storage.index("c1")) != nil)
    }

    @Test func samplesGoWhenARealComputerIsPaired() async throws {
        let bench = Bench()
        bench.model.computers = []
        bench.model.launch = .firstRun
        bench.model.useSamples()
        await settle()
        let sample = try #require(bench.model.computers.first)
        #expect(bench.model.isSample && sample.computer.isSample && sample.isOnline && bench.model.launch == .ready)
        #expect(sample.computer.endpoints.first?.url.scheme == ScriptedLink.scheme)
        bench.model.drafts.set("x", for: DraftStore.key(SessionRef(computer: sample.id, session: "s")))
        bench.links.setHello(hello(bench, bridge: "b2"))
        _ = await pair(bench, offer())
        #expect(!bench.model.isSample && bench.model.computers.map(\.computer.isSample) == [false] && bench.model.drafts.texts.isEmpty)
        #expect(try await bench.files.read(Storage.index(sample.id)) == nil)
    }
}
