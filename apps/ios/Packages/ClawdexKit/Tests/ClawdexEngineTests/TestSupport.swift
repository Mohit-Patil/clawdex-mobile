import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Synchronization
import Testing

// Shared by the engine's tests: a clock a test moves, a link factory that keeps its links, and a bench with one
// computer wired to both. No test waits for real time.

/// A clock for `AppEnvironment.now` and `AppEnvironment.sleep`. `advance` moves the time and wakes the sleepers that are due.
final class FakeClock: Sendable {
    private struct Sleeper { var due: Date; var wake: CheckedContinuation<Void, Never> }
    private struct State { var now: Date; var sleepers: [Sleeper] = []; var asked: [Double] = [] }
    private let state: Mutex<State>
    init(_ now: Date = Date(timeIntervalSince1970: 1_000_000)) { state = Mutex(State(now: now)) }
    var now: Date { state.withLock { $0.now } }
    /// Every duration `sleep` was asked for, in order.
    var asked: [Double] { state.withLock { $0.asked } }
    /// On the main actor by name: Swift 6.3 takes the continuation of a function without an actor through another
    /// thread, and `settle()`, which counts turns of the main actor, was then sometimes faster than the sleeper.
    @MainActor func sleep(_ seconds: Double) async {
        await withCheckedContinuation { wake in
            state.withLock {
                $0.asked.append(seconds)
                $0.sleepers.append(Sleeper(due: $0.now.addingTimeInterval(seconds), wake: wake))
            }
        }
    }
    @MainActor func advance(_ seconds: Double) async {
        let due = state.withLock { state -> [Sleeper] in
            state.now = state.now.addingTimeInterval(seconds)
            let due = state.sleepers.filter { $0.due <= state.now }
            state.sleepers.removeAll { $0.due <= state.now }
            return due.sorted { $0.due < $1.due }
        }
        for sleeper in due { sleeper.wake.resume() }
        await settle()
    }
}

/// Lets every task that is ready on the main actor run.
@MainActor func settle() async { for _ in 0..<50 { await Task.yield() } }

/// A link factory for tests: it keeps every link it made and every open it was asked for, and it can refuse.
final class TestLinks: BridgeLinkFactory {
    struct Open: Sendable, Equatable { var endpoint: String; var token: String; var resume: Cursor? }
    private struct State { var links: [ScriptedLink] = []; var opens: [Open] = []; var failure: BridgeError?; var hello: Hello; var prepare: (@Sendable (ScriptedLink) -> Void)? }
    private let state: Mutex<State>
    init(hello: Hello) { state = Mutex(State(hello: hello)) }
    var links: [ScriptedLink] { state.withLock { $0.links } }
    var opens: [Open] { state.withLock { $0.opens } }
    /// Makes every open fail with this error; nil lets them pass again.
    func refuse(_ error: BridgeError?) { state.withLock { $0.failure = error } }
    func setHello(_ hello: Hello) { state.withLock { $0.hello = hello } }
    /// Runs on every new link before it is handed out, to script its answers.
    func prepare(_ body: @escaping @Sendable (ScriptedLink) -> Void) { state.withLock { $0.prepare = body } }
    func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        try state.withLock { state in
            state.opens.append(Open(endpoint: endpoint.id, token: token, resume: resume))
            if let failure = state.failure { throw failure }
            let link = ScriptedLink()
            state.prepare?(link)
            state.links.append(link)
            return (link, state.hello)
        }
    }
}

/// One computer "c1" with one session, an app model around it, a fake clock and scripted links.
@MainActor struct Bench {
    let clock = FakeClock()
    let links: TestLinks
    let files: MemoryFileStore
    let secrets = MemorySecretStore()
    let model: AppModel
    let store: ComputerStore
    let summary = SessionSummary(id: "codex:s1", agentID: "codex", title: "Dates", cwd: "/x", lastActivityAt: Date(timeIntervalSince1970: 999_000))
    var ref: SessionRef { SessionRef(computer: "c1", session: "codex:s1") }

    /// `endpoints`: how many addresses the computer has. `token`: whether the Keychain holds its pairing key.
    init(endpoints: Int = 1, token: Bool = true, files: MemoryFileStore = MemoryFileStore()) {
        self.files = files
        let bridge = BridgeInfo(bridgeID: "b1", instanceID: "inst1", version: "6.0.0", name: "studio-mac")
        let hello = Hello(bridge: bridge, agents: [Agent(id: "codex", name: "Codex")], sessions: [summary], cursor: Cursor(["index": "7"]), isNewInstance: true)
        links = TestLinks(hello: hello)
        let clock = clock
        let ids = Mutex(0)
        let env = AppEnvironment(links: links, secrets: secrets, files: files, now: { clock.now }, sleep: { await clock.sleep($0) },
                                 newID: { ids.withLock { $0 += 1; return "id\($0)" } })
        model = AppModel(env: env)
        let all = (0..<endpoints).map { Endpoint(id: "e\($0)", url: URL(string: "http://10.0.0.\($0 + 1):8787")!) }
        if token { for endpoint in all { try? secrets.write("tok", for: .token("c1", endpoint: endpoint.id)) } }
        store = model.makeStore(Computer(id: "c1", name: "studio-mac", endpoints: all, pairedAt: clock.now))
        store.jitter = { 0 }
        model.computers = [store]
    }

    /// An outbox entry for the bench's computer.
    func entry(_ id: String, _ text: String = "hello", session: SessionID = "codex:s1", create: NewSessionPlan? = nil, at seconds: Double = 0) -> OutboxEntry {
        OutboxEntry(id: id, computer: "c1", session: session, create: create, text: text, createdAt: clock.now.addingTimeInterval(seconds))
    }
}

@MainActor struct TestSupportTests {
    @Test func theFakeClockWakesSleepersInOrder() async {
        let clock = FakeClock()
        let woke = Mutex<[String]>([])
        let late = Task { await clock.sleep(5); woke.withLock { $0.append("late") } }
        let early = Task { await clock.sleep(2); woke.withLock { $0.append("early") } }
        await settle()
        #expect(clock.asked.sorted() == [2, 5] && woke.withLock { $0 }.isEmpty)
        await clock.advance(2)
        #expect(woke.withLock { $0 } == ["early"])
        await clock.advance(3)
        #expect(woke.withLock { $0 } == ["early", "late"] && clock.now == Date(timeIntervalSince1970: 1_000_005))
        await late.value
        await early.value
    }

    @Test func theLinkFactoryKeepsItsLinksAndTheirCalls() async throws {
        let bench = Bench(endpoints: 2)
        #expect(bench.store.computer.endpoints.map(\.id) == ["e0", "e1"])
        bench.links.prepare { $0.on(SendMessage.self) { _ in SendReceipt(outcome: .queued, turn: "t1") } }
        let opened = try await bench.links.open(bench.store.computer.endpoints[0], token: "tok", resume: nil)
        #expect(opened.hello.bridge.bridgeID == "b1" && bench.links.opens == [TestLinks.Open(endpoint: "e0", token: "tok", resume: nil)])
        let receipt = try await opened.link.call(SendMessage(session: "codex:s1", message: OutgoingMessage(clientMessageID: "m1", text: "hello")))
        #expect(receipt.outcome == .queued)
        // What was sent can be read back with its values.
        #expect(bench.links.links[0].calls.compactMap { $0 as? SendMessage }.map(\.message.text) == ["hello"])
        #expect(bench.links.links[0].received == ["SendMessage"])
        bench.links.refuse(BridgeError(.unauthorized))
        await #expect(throws: BridgeError.self) { _ = try await bench.links.open(bench.store.computer.endpoints[1], token: "tok", resume: nil) }
        #expect(bench.links.opens.count == 2 && bench.links.links.count == 1)
    }
}
