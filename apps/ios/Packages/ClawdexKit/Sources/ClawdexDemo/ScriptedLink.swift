import ClawdexDomain
import ClawdexEngine
import Foundation
import Synchronization

/// A bridge that lives in memory. Three uses: the sample sessions on a phone without a computer, the engine's tests,
/// and UI tests that need something to answer. It speaks the domain protocol, so no wire name appears here.
public final class ScriptedLink: BridgeLink {
    /// The address a sample computer is paired with. `LiveLinks` sends this scheme here instead of to a socket.
    public static let scheme = "sample"

    private struct State {
        var openings: [SessionID: FeedOpening]
        var continuation: AsyncStream<LinkEvent>.Continuation?
        var calls: [any BridgeCall] = []
        var failures: [String: BridgeError] = [:]
        var replies: [String: @Sendable (Any) throws -> Any] = [:]
    }

    private let state: Mutex<State>
    private let stream: AsyncStream<LinkEvent>
    /// The sample computer this link belongs to. Nil for a link of a test.
    private let world: SampleWorld?

    /// `openings`: what `OpenSession` answers, by session.
    public convenience init(openings: [SessionID: FeedOpening] = [:]) { self.init(openings: openings, world: nil) }

    init(openings: [SessionID: FeedOpening] = [:], world: SampleWorld?) {
        self.world = world
        let (stream, continuation) = AsyncStream<LinkEvent>.makeStream()
        self.stream = stream
        state = Mutex(State(openings: openings, continuation: continuation))
    }

    /// The calls received so far, in order, for tests that check what was sent:
    /// `link.calls.compactMap { $0 as? SendMessage }.map(\.text)`.
    public var calls: [any BridgeCall] { state.withLock { $0.calls } }
    /// Their type names: `["OpenSession", "SendMessage"]`.
    public var received: [String] { calls.map { String(describing: type(of: $0)) } }

    /// Pushes an event as if the bridge had sent it.
    public func emit(_ event: LinkEvent) {
        state.withLock { _ = $0.continuation?.yield(event) }
    }

    /// Makes the next calls of one type fail, for tests: `link.fail("SendMessage", with: BridgeError(.sessionOpenElsewhere))`.
    /// Nil lets them pass again.
    public func fail(_ call: String, with error: BridgeError?) {
        state.withLock { $0.failures[call] = error }
    }

    /// Scripts the answer to one kind of call, for tests: `link.on(SendMessage.self) { _ in SendReceipt(outcome: .started, turn: "t2") }`.
    /// A scripted answer wins over the built-in ones; `fail` wins over both.
    public func on<C: BridgeCall>(_ type: C.Type, reply: @escaping @Sendable (C) throws -> C.Reply) {
        state.withLock { state in
            state.replies[String(describing: C.self)] = { call in
                guard let call = call as? C else { throw BridgeError(.other, message: "The scripted answer got another call type.") }
                return try reply(call)
            }
        }
    }

    /// The link's one stream of events; `emit` feeds it.
    public func events() -> AsyncStream<LinkEvent> { stream }

    /// Answers a call. Order: a failure set with `fail`, then an answer set with `on`, then the sample computer's answer.
    /// A link without a sample computer knows only the calls a connection makes by itself. What cannot be done throws
    /// `.unsupported` with one sentence.
    public func call<C: BridgeCall>(_ call: C) async throws -> C.Reply {
        let name = String(describing: C.self)
        if let failure = state.withLock({ state -> BridgeError? in
            state.calls.append(call)
            return state.failures[name]
        }) { throw failure }
        if let scripted = state.withLock({ $0.replies[name] }) { return try cast(try scripted(call)) }
        if state.withLock({ $0.continuation == nil }) { throw BridgeError(.offline) }
        if let world { return try cast(try world.answer(call)) }
        switch call {
        case let call as OpenSession:
            guard let opening = state.withLock({ $0.openings[call.session] }) else { throw BridgeError(.sessionGone, message: "This sample session does not exist.") }
            return try cast(opening)
        case is LeaveSession, is MarkSeen, is SetPresence, is RegisterPush, is ChangeSession, is TrustFolder:
            return try cast(NoReply())
        case is EditQueue:
            return try cast(QueueReceipt(removed: true))
        case is LoadControls:
            return try cast(DemoFixtures.controls())
        case is ListProjects:
            return try cast(DemoFixtures.projects)
        case is LoadBridgeStatus:
            return try cast(DemoFixtures.studioStatus)
        default:
            throw SampleWorld.refusal
        }
    }

    /// Ends the stream of events.
    public func close() async {
        state.withLock {
            $0.continuation?.finish()
            $0.continuation = nil
        }
    }

    private func cast<Value, Reply>(_ value: Value) throws -> Reply {
        guard let reply = value as? Reply else { throw BridgeError(.other, message: "The sample link answered \(Value.self) where \(Reply.self) was expected.") }
        return reply
    }
}

/// Opens links to the sample computer. One factory is one computer: what happened there stays for its next link.
public struct ScriptedLinkFactory: BridgeLinkFactory {
    private let world: SampleWorld

    /// `sleep` paces the runs. `deviceID`: this phone's id, so that a closed request says that it was answered here.
    public init(now: @escaping @Sendable () -> Date = { Date() }, sleep: @escaping @Sendable (Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) },
                deviceID: String = DemoFixtures.deviceID) {
        world = SampleWorld(now: now, sleep: sleep, deviceID: deviceID)
    }

    /// Answers with a new link and the sample computer's hello.
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        let link = ScriptedLink(world: world)
        return (link, world.connect(link, resume: resume))
    }
}
