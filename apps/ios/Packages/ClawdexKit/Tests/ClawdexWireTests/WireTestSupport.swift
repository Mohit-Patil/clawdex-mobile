import ClawdexDomain
import ClawdexWire
import Foundation
import Synchronization
import Testing

// Shared by the wire module's tests: a socket and an HTTP side that a test scripts, and a clock that a test moves.
// No test waits for real time. A test waits for a frame (`ScriptedSocket.sent(at:)`) or for a timer
// (`TestClock.waitForSleep`), then acts.

/// A socket on which a test plays the bridge.
final class ScriptedSocket: BridgeSocket {
    private struct Reader { var index: Int; var wake: CheckedContinuation<String, Never> }
    private struct State {
        var sent: [String] = []
        var readers: [Reader] = []
        var answer: (@Sendable (String) -> [String])?
        var pongs = true
        var pings = 0
        var waitingPings: [CheckedContinuation<Void, any Error>] = []
        var isClosed = false
    }
    private let state = Mutex(State())
    private let stream: AsyncThrowingStream<String, any Error>
    private let input: AsyncThrowingStream<String, any Error>.Continuation

    init() {
        let made = AsyncThrowingStream<String, any Error>.makeStream()
        stream = made.stream
        input = made.continuation
    }

    /// Every frame that was sent, in order.
    var sent: [String] { state.withLock { $0.sent } }
    /// How many pings were sent.
    var pings: Int { state.withLock { $0.pings } }
    var isClosed: Bool { state.withLock { $0.isClosed } }

    /// The frame that was sent as number `index` (0 is the first), waiting until it has been sent.
    func sent(at index: Int) async -> String {
        await withCheckedContinuation { wake in
            let held = state.withLock { state -> String? in
                if index < state.sent.count { return state.sent[index] }
                state.readers.append(Reader(index: index, wake: wake))
                return nil
            }
            if let held { wake.resume(returning: held) }
        }
    }

    /// Called with every frame that is sent. The frames it returns arrive in that order.
    func onSend(_ answer: @escaping @Sendable (String) -> [String]) { state.withLock { $0.answer = answer } }
    /// False: a ping gets no pong until the socket closes.
    func setPongs(_ pongs: Bool) { state.withLock { $0.pongs = pongs } }
    /// A frame arrives from the bridge.
    func receive(_ text: String) { input.yield(text) }
    /// The bridge closes the socket, or the socket breaks with `error`.
    func end(_ error: BridgeError? = nil) { input.finish(throwing: error) }

    func frames() -> AsyncThrowingStream<String, any Error> { stream }

    func send(_ text: String) async throws {
        let (answers, readers) = try state.withLock { state -> ([String], [Reader]) in
            if state.isClosed { throw BridgeError(.offline) }
            state.sent.append(text)
            let index = state.sent.count - 1
            let ready = state.readers.filter { $0.index == index }
            state.readers.removeAll { $0.index == index }
            return (state.answer?(text) ?? [], ready)
        }
        for reader in readers { reader.wake.resume(returning: text) }
        for frame in answers { input.yield(frame) }
    }

    func ping() async throws {
        try await withCheckedThrowingContinuation { (pong: CheckedContinuation<Void, any Error>) in
            let answered = state.withLock { state -> Bool? in
                state.pings += 1
                if state.isClosed { return false }
                if state.pongs { return true }
                state.waitingPings.append(pong)
                return nil
            }
            switch answered {
            case true?: pong.resume()
            case false?: pong.resume(throwing: BridgeError(.offline))
            case nil: break
            }
        }
    }

    func close() async {
        let waiting = state.withLock { state -> [CheckedContinuation<Void, any Error>] in
            state.isClosed = true
            let waiting = state.waitingPings
            state.waitingPings = []
            return waiting
        }
        for pong in waiting { pong.resume(throwing: BridgeError(.offline)) }
        input.finish()
    }
}

/// A socket factory for tests: it keeps every socket it made and every connect it was asked for, and it can refuse.
final class ScriptedSockets: BridgeSocketFactory {
    struct Connect: Sendable, Equatable { var url: URL; var token: String }
    private struct State {
        var connects: [Connect] = []
        var sockets: [ScriptedSocket] = []
        var failure: BridgeError?
        var prepare: (@Sendable (ScriptedSocket) -> Void)?
    }
    private let state = Mutex(State())

    var connects: [Connect] { state.withLock { $0.connects } }
    var sockets: [ScriptedSocket] { state.withLock { $0.sockets } }
    /// Makes every connect fail with this error; nil lets them pass again.
    func refuse(_ error: BridgeError?) { state.withLock { $0.failure = error } }
    /// Runs on every new socket before it is handed out, to script its answers.
    func prepare(_ body: @escaping @Sendable (ScriptedSocket) -> Void) { state.withLock { $0.prepare = body } }

    func connect(to url: URL, token: String) async throws -> any BridgeSocket {
        try state.withLock { state in
            state.connects.append(Connect(url: url, token: token))
            if let failure = state.failure { throw failure }
            let socket = ScriptedSocket()
            state.prepare?(socket)
            state.sockets.append(socket)
            return socket
        }
    }
}

/// The HTTP side of a bridge for tests: it keeps every request and answers through `onRequest`; 404 until a test says otherwise.
final class ScriptedHTTP: WireHTTP {
    private struct State {
        var requests: [WireRequest] = []
        var answer: @Sendable (WireRequest) throws -> WireResponse = { _ in WireResponse(status: 404) }
    }
    private let state = Mutex(State())

    var requests: [WireRequest] { state.withLock { $0.requests } }
    func onRequest(_ answer: @escaping @Sendable (WireRequest) throws -> WireResponse) { state.withLock { $0.answer = answer } }

    func send(_ request: WireRequest) async throws -> WireResponse {
        let answer = state.withLock { state -> @Sendable (WireRequest) throws -> WireResponse in
            state.requests.append(request)
            return state.answer
        }
        return try answer(request)
    }
}

/// A clock for `WireClock`. `advance` moves the time and wakes the sleepers that are due.
final class TestClock: Sendable {
    private struct Sleeper { var seconds: Double; var due: Date; var wake: CheckedContinuation<Void, Never> }
    private struct Watcher { var seconds: Double; var wake: CheckedContinuation<Void, Never> }
    private struct State { var now: Date; var sleepers: [Sleeper] = []; var watchers: [Watcher] = [] }
    private let state: Mutex<State>

    init(_ now: Date = Date(timeIntervalSince1970: 1_000_000)) { state = Mutex(State(now: now)) }

    var now: Date { state.withLock { $0.now } }
    /// The clock as the wire module takes it.
    var wire: WireClock { WireClock(now: { self.now }, sleep: { await self.sleep($0) }) }

    func sleep(_ seconds: Double) async {
        await withCheckedContinuation { wake in
            let watchers = state.withLock { state -> [Watcher] in
                state.sleepers.append(Sleeper(seconds: seconds, due: state.now.addingTimeInterval(seconds), wake: wake))
                let ready = state.watchers.filter { $0.seconds == seconds }
                state.watchers.removeAll { $0.seconds == seconds }
                return ready
            }
            for watcher in watchers { watcher.wake.resume() }
        }
    }

    /// Returns when somebody sleeps for `seconds`, so a test moves the time knowing that the timer is set.
    func waitForSleep(_ seconds: Double) async {
        await withCheckedContinuation { wake in
            let isAsleep = state.withLock { state -> Bool in
                if state.sleepers.contains(where: { $0.seconds == seconds }) { return true }
                state.watchers.append(Watcher(seconds: seconds, wake: wake))
                return false
            }
            if isAsleep { wake.resume() }
        }
    }

    /// Moves the time and wakes the sleepers that are due, the earliest first.
    func advance(_ seconds: Double) {
        let due = state.withLock { state -> [Sleeper] in
            state.now = state.now.addingTimeInterval(seconds)
            let due = state.sleepers.filter { $0.due <= state.now }.sorted { $0.due < $1.due }
            state.sleepers.removeAll { $0.due <= state.now }
            return due
        }
        for sleeper in due { sleeper.wake.resume() }
    }
}

@MainActor struct WireTestSupportTests {
    @Test func theSocketKeepsWhatWasSentAndDeliversWhatTheTestSays() async throws {
        let sockets = ScriptedSockets()
        sockets.prepare { $0.onSend { $0 == "ask" ? ["one", "two"] : [] } }
        let url = URL(string: "ws://10.0.0.1:8787/v2/rpc")!
        let socket = try await sockets.connect(to: url, token: "tok")
        let scripted = sockets.sockets[0]
        #expect(sockets.connects == [ScriptedSockets.Connect(url: url, token: "tok")])
        try await socket.send("ask")
        #expect(await scripted.sent(at: 0) == "ask")
        scripted.receive("three")
        await socket.close()
        var arrived: [String] = []
        for try await frame in socket.frames() { arrived.append(frame) }
        #expect(arrived == ["one", "two", "three"] && scripted.isClosed)
        await #expect(throws: BridgeError.self) { try await socket.send("late") }
        sockets.refuse(BridgeError(.unauthorized))
        await #expect(throws: BridgeError.self) { _ = try await sockets.connect(to: url, token: "tok") }
        #expect(sockets.connects.count == 2 && sockets.sockets.count == 1)
    }

    @Test func aPingWithoutAPongEndsWhenTheSocketCloses() async {
        let socket = ScriptedSocket()
        socket.setPongs(false)
        let ping = Task { try await socket.ping() }
        await socket.close()
        await #expect(throws: BridgeError.self) { try await ping.value }
    }

    @Test func httpKeepsItsRequests() async throws {
        let http = ScriptedHTTP()
        let request = WireRequest(method: "GET", url: URL(string: "http://10.0.0.1:8787/health")!)
        #expect(try await http.send(request).status == 404)
        http.onRequest { _ in WireResponse(status: 200, body: Data("{}".utf8)) }
        #expect(try await http.send(request).status == 200 && http.requests == [request, request])
    }

    @Test func theClockWakesTheSleepersThatAreDue() async {
        let clock = TestClock()
        let wire = clock.wire
        let woke = Mutex<[String]>([])
        let late = Task { await wire.sleep(30); woke.withLock { $0.append("late") } }
        let early = Task { await wire.sleep(10); woke.withLock { $0.append("early") } }
        await clock.waitForSleep(30)
        await clock.waitForSleep(10)
        clock.advance(10)
        await early.value
        #expect(woke.withLock { $0 } == ["early"])
        clock.advance(20)
        await late.value
        #expect(woke.withLock { $0 } == ["early", "late"] && wire.now() == Date(timeIntervalSince1970: 1_000_030))
    }
}
