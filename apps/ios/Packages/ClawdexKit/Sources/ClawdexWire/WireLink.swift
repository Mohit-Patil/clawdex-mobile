import ClawdexDomain
import Foundation
import Synchronization
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Timing the link applies. Sizes come from the bridge's hello (`BridgeLimits`).
public enum WireLimits {
    /// The protocol numbers this app speaks.
    public static let protocolRange = 1...1
    public static let pingEverySeconds = 20.0
    public static let pongWithinSeconds = 10.0
    public static let handshakeSeconds = 10.0
    /// A call without an answer after this long throws `.timeout`.
    public static let callSeconds = 30.0
    /// The limit for calls that can take long on the computer.
    /// The contract: up to 90 s to start an agent's program, then up to 90 s for its answer.
    public static let slowCallSeconds = 190.0
    /// Git gives an ordinary command 30 s; the phone waits longer, so Git's own words arrive.
    public static let gitCallSeconds = 40.0

    /// The time limit of a call. Slow: Git over the network, a clone, a commit (its hooks may run tests), and every call
    /// that may have to start an agent and wait for its answer (a new session, a copy, the controls of a new session, a
    /// setting, a new name, a deletion, a sign-in, a sign-out, a restart).
    /// Nil: no limit in all. An upload or a file takes as long as its bytes move; the HTTP layer ends one that stands still.
    public static func seconds(for call: any BridgeCall) -> Double? {
        switch call {
        case is UploadFile, is FetchFile:
            return nil
        case is CreateSession, is ForkSession, is LoadControls, is CloneRepository, is DeleteSession:
            return slowCallSeconds
        case let change as ChangeSession:
            if case .archive = change.change { return callSeconds }
            return slowCallSeconds
        case is LoadChanges, is LoadFileDiff, is ListBranches:
            return gitCallSeconds
        case let git as RunGit:
            switch git.action {
            case .commit, .push, .pull, .fetch: return slowCallSeconds
            default: return gitCallSeconds
            }
        case let agent as ChangeAgent:
            switch agent.action {
            case .signIn, .signOut, .restart: return slowCallSeconds
            default: return callSeconds
            }
        default:
            return callSeconds
        }
    }
}

/// The clock the link's timers run on: the pings, the time limit of a call and of the handshake, the old bridge's
/// update. Tests pass a scripted one, so no test waits.
public struct WireClock: Sendable {
    public var now: @Sendable () -> Date
    public var sleep: @Sendable (_ seconds: Double) async -> Void
    public init(now: @escaping @Sendable () -> Date = { Date() },
                sleep: @escaping @Sendable (Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) }) {
        self.now = now
        self.sleep = sleep
    }
}

/// Who this app is, as the handshake says it.
public struct WireClient: Sendable, Equatable {
    public var name: String
    public var version: String
    /// Stable per installation. Ties sockets to the device's push registration.
    public var deviceID: String
    public init(name: String = "clawdex-ios", version: String, deviceID: String) {
        self.name = name
        self.version = version
        self.deviceID = deviceID
    }
}

/// Which wire methods each call uses. The only table of wire names outside the codec; the codec's tests check every
/// name here against a fixture file of the contract.
public enum WireMethods {
    public static let table: [String: [String]] = [
        "OpenSession": ["session.open"], "LeaveSession": ["session.leave"], "LoadEarlier": ["session.history"],
        "LoadSessions": ["sessions.list"], "CreateSession": ["session.create"], "ForkSession": ["session.fork"],
        "SendMessage": ["session.send"], "StopTurn": ["session.stop"], "AnswerRequest": ["request.resolve"],
        "EditQueue": ["queue.update"], "ChangeSession": ["session.rename", "session.archive", "session.setOption"],
        "DeleteSession": ["session.delete"], "ReleaseSession": ["session.release"], "MarkSeen": ["session.seen"],
        "LoadControls": ["agents.options"], "TrustFolder": ["agents.trustFolder"], "LoadBody": ["item.read"],
        "SetPresence": ["client.setState"],
        "ChangeAgent": ["agents.list", "agents.signIn", "agents.signOut", "agents.restart"],
        "LoadBridgeStatus": ["bridge.status"], "ChangeBridge": ["bridge.update", "bridge.restart"],
        "ListProjects": ["workspaces.list"], "ListFolder": ["fs.list"], "SearchFiles": ["fs.search"],
        "LoadChanges": ["git.status"], "LoadFileDiff": ["git.diff"],
        "RunGit": ["git.stage", "git.unstage", "git.stageAll", "git.unstageAll", "git.commit", "git.push", "git.pull", "git.fetch", "git.switch", "git.restore"],
        "CloneRepository": ["git.clone"],
        "ListBranches": ["git.branches"], "UploadFile": ["POST /v2/uploads"], "FetchFile": ["GET /v2/files"],
        "RegisterPush": ["push.register", "push.unregister"], "Transcribe": ["voice.transcribe"],
        "FindPreviews": ["preview.discover"], "OpenPreview": ["preview.create"], "ClosePreview": ["preview.close"],
    ]
}

/// Classifies a refused socket or hello (contract 3.3).
public enum Handshake {
    /// What a refused socket means. `health` is the body of the health address, read after the refusal (nil: it did
    /// not answer), `status` the HTTP status that answered last. Rule (contract, section 3.3), first match wins: 401 -> `.unauthorized`; 403 -> `.bridgeHasNoToken`;
    /// nothing answered -> `.unreachable`; the attempt timed out -> `.timedOut`; any 5xx, with a page or without -> `.unreachable`
    /// (something in front of the bridge answers while the bridge is away, which passes); then by the health answer: no JSON
    /// with `"status":"ok"` -> `.notABridge`; JSON without `protocols` -> `.bridgeTooOld`; JSON with `protocols` (a
    /// bridge is there, the refusal was something in between) -> `.closedByBridge`, which the connection retries.
    public static func failure(socket: BridgeError.Code, health: Data?, status: Int? = nil) -> LinkFailure {
        switch socket {
        case .unauthorized: return .unauthorized
        case .bridgeHasNoToken: return .bridgeHasNoToken
        case .offline: return .unreachable
        case .timeout: return .timedOut
        default:
            if let status, (500...599).contains(status) { return .unreachable }
            guard let health, let root = try? JSONSerialization.jsonObject(with: health) as? [String: Any], root["status"] as? String == "ok" else {
                return .notABridge
            }
            return root["protocols"] == nil ? .bridgeTooOld : .closedByBridge
        }
    }
}

/// Makes real links: one socket, the handshake, then calls and events translated by the codec of the contract
/// (docs/bridge-protocol.md). This module is the only code in the app that knows a wire name.
public struct WireLinkFactory: BridgeLinkFactory {
    private let sockets: any BridgeSocketFactory
    private let http: any WireHTTP
    private let client: WireClient
    private let clock: WireClock

    public init(sockets: any BridgeSocketFactory, http: any WireHTTP, client: WireClient, clock: WireClock = WireClock()) {
        self.sockets = sockets
        self.http = http
        self.client = client
        self.clock = clock
    }

    /// Opens the socket with the token, says hello with the cursor, and returns the link and the hello.
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        guard let address = WireURL.socket(for: endpoint.url) else { throw BridgeError(.notABridge) }
        let socket: any BridgeSocket
        do {
            socket = try await sockets.connect(to: address, token: token)
        } catch {
            throw await reason(error as? BridgeError ?? BridgeError(.offline, retryable: true), base: endpoint.url)
        }
        let link = WireLink(socket: socket, http: http, clock: clock, context: WireContext(base: endpoint.url, token: token))
        link.start()
        do {
            return (link, try await link.hello(client, resume: resume))
        } catch {
            await link.close()
            throw error
        }
    }

    /// Why a socket was refused. What the refusal leaves open, the health address answers.
    private func reason(_ refusal: BridgeError, base: URL) async -> BridgeError {
        guard [.notFound, .other].contains(refusal.code), let address = WireURL.http(for: base, path: WireURL.healthPath) else { return refusal }
        let health: WireResponse
        do {
            health = try await http.send(WireRequest(method: "GET", url: address))
        } catch {
            // The computer went away between the two questions. That passes, unlike "not a bridge".
            return error as? BridgeError ?? BridgeError(.offline, retryable: true)
        }
        switch Handshake.failure(socket: refusal.code, health: health.status == 200 ? health.body : nil, status: health.status) {
        case .bridgeTooOld: return BridgeError(.bridgeTooOld)
        case .notABridge: return BridgeError(.notABridge)
        default: return BridgeError(.other, message: refusal.message, retryable: true)
        }
    }
}

/// Joins the pieces in which a long frame arrives on Linux.
struct FrameJoiner {
    private var pieces = ""

    /// The JSON object that `piece` completes, or nil while a part of it is missing.
    mutating func frame(_ piece: String) -> [String: Any]? {
        func object(_ text: String) -> [String: Any]? {
            text.utf8.last == UInt8(ascii: "}") ? try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] : nil
        }
        pieces += piece
        // A piece that is whole by itself follows something that never became a frame.
        guard let whole = object(pieces) ?? object(piece) else { return nil }
        pieces = ""
        return whole
    }
}

/// One socket to a bridge after its upgrade. A single task reads it, so answers and events are decoded in wire order and
/// the codec's revisions belong to that task alone.
private final class WireLink: BridgeLink {
    /// A call without its answer. `answer` decodes the frame and hands the value to the caller.
    private struct Waiting: Sendable {
        var answer: @Sendable (_ frame: [String: Any], _ revisions: inout WireRevisions) -> Void
        var fail: @Sendable (BridgeError) -> Void
        var timer: Task<Void, Never>?
    }

    private struct State {
        var context: WireContext
        /// The largest frame the bridge accepts. It closes the socket after a larger one.
        var requestBytes = BridgeLimits().requestBytes
        var lastID = 0
        var waiting: [Int: Waiting] = [:]
        var tasks: [Task<Void, Never>] = []
        var isOver = false
        /// How often each session was opened on this link.
        var opens: [SessionID: Int] = [:]
    }

    private let socket: any BridgeSocket
    private let http: any WireHTTP
    private let clock: WireClock
    private let state: Mutex<State>
    private let stream: AsyncStream<LinkEvent>
    private let output: AsyncStream<LinkEvent>.Continuation

    init(socket: any BridgeSocket, http: any WireHTTP, clock: WireClock, context: WireContext) {
        self.socket = socket
        self.http = http
        self.clock = clock
        state = Mutex(State(context: context))
        (stream, output) = AsyncStream.makeStream()
    }

    func start() {
        let reader = Task { await read() }
        state.withLock { $0.tasks.append(reader) }
    }

    /// Says hello and, once the bridge answered, starts the pings.
    func hello(_ client: WireClient, resume: Cursor?) async throws -> Hello {
        let hello = try await ask("hello", WireCodec.helloParams(client: client, resume: resume), within: WireLimits.handshakeSeconds) { [self] result, revisions in
            let context = state.withLock { $0.context }
            let answer = try WireCodec.hello(result, resume: resume, receivedAt: clock.now(), base: context.base, token: context.token)
            revisions = answer.revisions
            state.withLock {
                $0.context = answer.context
                $0.requestBytes = answer.hello.bridge.limits.requestBytes
            }
            return answer.hello
        }
        let pings = Task { await keepAlive() }
        state.withLock { $0.tasks.append(pings) }
        return hello
    }

    func events() -> AsyncStream<LinkEvent> { stream }

    func call<C: BridgeCall>(_ call: C) async throws -> C.Reply {
        let (context, isOver) = state.withLock { ($0.context, $0.isOver) }
        guard !isOver else { throw BridgeError(.offline, retryable: true) }
        switch try WireCodec.outgoing(call, context: context) {
        case .frame(let method, let params):
            let session = (call as? OpenSession)?.session ?? (call as? LeaveSession)?.session
            let opens = session.map { session in
                state.withLock { state in
                    if call is OpenSession { state.opens[session, default: 0] += 1 }
                    return state.opens[session]
                }
            }
            return try await ask(method, params, within: WireLimits.seconds(for: call)) { [self] result, revisions in
                // The session was opened again in the meantime: the answer to leaving it must not end that.
                if call is LeaveSession, let session, state.withLock({ $0.opens[session] }) != opens, let done = NoReply() as? C.Reply { return done }
                return try WireCodec.reply(to: call, result: result, context: context, revisions: &revisions)
            }
        case .http(let request):
            let response = try await http.send(request)
            guard response.status < 400 else { throw refusal(response, context) }
            if call is FetchFile, let file = WireCodec.file(response) as? C.Reply { return file }
            var none = WireRevisions()
            return try WireCodec.reply(to: call, result: response.body, context: context, revisions: &none)
        }
    }

    func close() async {
        finish(nil)
        await socket.close()
    }

    // MARK: - Calls

    /// Sends one frame and waits for the answer with its id, for `seconds` at most.
    private func ask<Reply: Sendable>(_ method: String, _ params: Data, within seconds: Double?,
                                      read: @escaping @Sendable ([String: Any], inout WireRevisions) throws -> Reply) async throws -> Reply {
        let (answers, input) = AsyncThrowingStream<Reply, any Error>.makeStream()
        let waiting = Waiting(answer: { [self] frame, revisions in
            do {
                if let error = frame.object("error") { throw WireCodec.error(error, context: state.withLock { $0.context }) }
                input.yield(try read(frame.object("result") ?? [:], &revisions))
                input.finish()
            } catch {
                input.finish(throwing: error)
            }
        }, fail: { input.finish(throwing: $0) })
        let (id, limit) = try state.withLock { state in
            if state.isOver { throw BridgeError(.offline, retryable: true) }
            state.lastID += 1
            state.waiting[state.lastID] = waiting
            return (state.lastID, state.requestBytes)
        }
        let text = #"{"jsonrpc":"2.0","id":\#(id),"method":"\#(method)","params":\#(String(decoding: params, as: UTF8.self))}"#
        if text.utf8.count > limit {
            fail(id, BridgeError(.tooLarge))
        } else {
            if let seconds { limitTime(of: id, to: seconds) }
            do { try await socket.send(text) } catch { fail(id, BridgeError(.offline, retryable: true)) }
        }
        for try await answer in answers { return answer }
        // Only a caller that was cancelled gets here. The call stays: its answer still moves the codec's revisions.
        throw BridgeError(.offline, retryable: true)
    }

    private func limitTime(of id: Int, to seconds: Double) {
        let timer = Task { [weak self, clock] in
            await clock.sleep(seconds)
            self?.fail(id, BridgeError(.timeout, retryable: true))
        }
        state.withLock { $0.waiting[id]?.timer = timer }
    }

    private func take(_ id: Int) -> Waiting? {
        let waiting = state.withLock { $0.waiting.removeValue(forKey: id) }
        waiting?.timer?.cancel()
        return waiting
    }

    private func fail(_ id: Int, _ error: BridgeError) { take(id)?.fail(error) }

    /// What an HTTP status of 400 or above means: the error in its body, or the status alone.
    private func refusal(_ response: WireResponse, _ context: WireContext) -> BridgeError {
        let body = try? JSONSerialization.jsonObject(with: response.body) as? [String: Any]
        if let error = body?.object("error") { return WireCodec.error(error, context: context) }
        let code: BridgeError.Code = response.status == 401 ? .unauthorized : response.status == 404 ? .notFound : .other
        return BridgeError(code, message: body?.text("message") ?? "")
    }

    // MARK: - The socket

    private func read() async {
        var revisions = WireRevisions()
        var joiner = FrameJoiner()
        do {
            for try await piece in socket.frames() {
                guard let frame = joiner.frame(piece) else { continue }
                if let method = frame.text("method") {
                    let context = state.withLock { $0.context }
                    if let event = WireCodec.event(method: method, params: frame.object("params") ?? [:], context: context, revisions: &revisions) {
                        output.yield(event)
                    }
                } else if let id = frame.int("id") {
                    take(id)?.answer(frame, &revisions)
                }
            }
            await end(.closedByBridge)
        } catch {
            let error = error as? BridgeError
            await end(error?.linkFailure ?? (error?.code == .invalid ? .protocolError : .unreachable))
        }
    }

    private func keepAlive() async {
        while true {
            await clock.sleep(WireLimits.pingEverySeconds)
            guard !Task.isCancelled else { return }
            let limit = Task { [clock] in
                await clock.sleep(WireLimits.pongWithinSeconds)
                if !Task.isCancelled { await end(.timedOut) }
            }
            do { try await socket.ping() } catch { await end(.unreachable) }
            limit.cancel()
        }
    }

    /// The link is gone by itself.
    private func end(_ failure: LinkFailure) async {
        finish(failure)
        await socket.close()
    }

    /// Ends the link once: whatever waits throws `.offline`, and the events end, with `.closed` when `failure` says why.
    private func finish(_ failure: LinkFailure?) {
        let (waiting, tasks) = state.withLock { state in
            defer { (state.isOver, state.waiting, state.tasks) = (true, [:], []) }
            return (state.waiting.values, state.tasks)
        }
        if let failure { output.yield(.closed(failure)) }
        output.finish()
        for call in waiting {
            call.timer?.cancel()
            call.fail(BridgeError(.offline, retryable: true))
        }
        for task in tasks { task.cancel() }
    }
}
