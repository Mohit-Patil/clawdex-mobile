import ClawdexDomain
import Foundation

/// The old contract, used for one thing only: asking a 5.x bridge to update itself so this app can talk to it.
/// Methods, on the old socket `GET /rpc`: `bridge/runtime/read`, `bridge/update/start`.
public struct LegacyUpdater: LegacyBridgeUpdater {
    private let sockets: any BridgeSocketFactory
    private let http: any WireHTTP
    private let clock: WireClock

    /// `http` reads the health address while the bridge restarts.
    public init(sockets: any BridgeSocketFactory, http: any WireHTTP = URLSessionHTTP(), clock: WireClock = WireClock()) {
        self.sockets = sockets
        self.http = http
        self.clock = clock
    }

    /// Asks an old bridge to update itself and reports each step, ending in `.done`, `.failed` or `.manual`. The
    /// steps are in the design document (12.4 A bridge older than the app).
    public func update(_ endpoint: Endpoint, token: String) -> AsyncStream<BridgeUpdateStep> {
        AsyncStream { steps in
            let work = Task {
                do {
                    steps.yield(try await run(endpoint, token: token) { steps.yield($0) })
                } catch {
                    steps.yield(.failed(Self.sentence(error as? BridgeError ?? BridgeError(.offline))))
                }
                steps.finish()
            }
            steps.onTermination = { _ in work.cancel() }
        }
    }

    private static let pollSeconds = 2.0
    private static let restartSeconds = 180.0

    /// The steps, up to the last one, which it returns.
    private func run(_ endpoint: Endpoint, token: String, step: @Sendable (BridgeUpdateStep) -> Void) async throws -> BridgeUpdateStep {
        step(.starting)
        guard let address = WireURL.socket(for: endpoint.url, path: "/rpc"), let health = WireURL.http(for: endpoint.url, path: WireURL.healthPath) else {
            throw BridgeError(.notABridge)
        }
        let socket = try await sockets.connect(to: address, token: token)
        let version: String
        do {
            let runtime = try await ask("bridge/runtime/read", id: 1, on: socket) { (canUpdate: $0.flag("selfUpdateSupported"), latest: $0.text("latestVersion")) }
            guard runtime.canUpdate else {
                await socket.close()
                return .manual
            }
            step(.installing)
            let named = try await ask("bridge/update/start", params: #"{"version":"latest"}"#, id: 2, on: socket) { $0.text("targetVersion") }
            // An old bridge repeats the word it was sent.
            version = (named == "latest" ? nil : named) ?? runtime.latest ?? "the newest version"
        } catch {
            await socket.close()
            throw error
        }
        await socket.close()
        step(.restarting)
        let start = clock.now()
        while clock.now().timeIntervalSince(start) < Self.restartSeconds {
            await clock.sleep(Self.pollSeconds)
            guard !Task.isCancelled else { break }
            // No answer is what a restart looks like.
            if let answer = try? await http.send(WireRequest(method: "GET", url: health)),
               let body = try? JSONSerialization.jsonObject(with: answer.body) as? [String: Any], body["protocols"] != nil {
                return .done(version: version)
            }
        }
        return .failed("The bridge did not come back within three minutes. Look at it on the computer.")
    }

    /// One request of the old contract and what `read` takes from its answer. Everything else that arrives is skipped.
    private func ask<Answer>(_ method: String, params: String = "{}", id: Int, on socket: any BridgeSocket,
                             read: ([String: Any]) -> Answer) async throws -> Answer {
        let limit = Task {
            await clock.sleep(WireLimits.callSeconds)
            if !Task.isCancelled { await socket.close() }
        }
        defer { limit.cancel() }
        try await socket.send(#"{"id":\#(id),"method":"\#(method)","params":\#(params)}"#)
        var joiner = FrameJoiner()
        for try await piece in socket.frames() {
            guard let frame = joiner.frame(piece), frame.int("id") == id else { continue }
            if let error = frame.object("error") { throw BridgeError(.other, message: error.text("message") ?? "") }
            return read(frame.object("result") ?? [:])
        }
        throw BridgeError(.offline)
    }

    private static func sentence(_ error: BridgeError) -> String {
        switch error.code {
        case .unauthorized: "The computer does not accept this phone's pairing key. Pair it again."
        case .timeout, .offline: "The computer did not answer."
        case .insecureAddress: "iOS does not allow a connection to this address."
        default: error.message.isEmpty ? "The bridge refused the update." : error.message
        }
    }
}
