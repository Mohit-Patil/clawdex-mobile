import ClawdexDomain
import Foundation
import Synchronization
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Opens real sockets with URLSession. Works on Linux too, which is how the end-to-end tests run without a Mac.
/// This file is the only one that may call `sendPing` (Tools/check-sources.sh): the socket's `ping()` resumes its
/// caller once, because the system calls the pong handler a second time when the socket is cancelled while a ping is out.
public struct URLSessionSocketFactory: BridgeSocketFactory {
    private static let connectSeconds = 10.0

    public init() {}

    /// Opens a WebSocket with the bearer token in its header.
    public func connect(to url: URL, token: String) async throws -> any BridgeSocket {
        var request = URLRequest(url: url)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let socket = URLSessionSocket(request)
        let limit = Task {
            try await Task.sleep(for: .seconds(Self.connectSeconds))
            socket.end(.timedOut)
        }
        defer { limit.cancel() }
        do {
            try await socket.opened()
            return socket
        } catch {
            await socket.close()
            switch error {
            case .refused(let status): throw Self.refusal(status)
            case .timedOut: throw BridgeError(.timeout, retryable: true)
            case .insecure: throw BridgeError(.insecureAddress)
            case .unknown: throw await Self.asked(url, token: token)
            }
        }
    }
}

extension URLSessionSocketFactory {
    private static func refusal(_ status: Int) -> BridgeError {
        switch status {
        case 401: BridgeError(.unauthorized)
        case 403: BridgeError(.bridgeHasNoToken)
        case 404: BridgeError(.notFound)
        case 500...599: BridgeError(.offline, message: "The computer answered with status \(status).", retryable: true) // something in front of a bridge that is away
        default: BridgeError(.other, message: "The computer answered with status \(status).", retryable: true)
        }
    }

    /// The system did not say why it could not connect: the files address without a path answers the same question.
    private static func asked(_ url: URL, token: String) async -> BridgeError {
        guard url.path.hasSuffix(WireURL.socketPath), var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return BridgeError(.offline, retryable: true)
        }
        parts.path.removeLast(WireURL.socketPath.count)
        guard let base = parts.url, let files = WireURL.http(for: base, path: WireURL.filePath) else { return BridgeError(.offline, retryable: true) }
        do {
            return refusal(try await URLSessionHTTP().send(WireRequest(method: "GET", url: files, headers: ["Authorization": "Bearer \(token)"])).status)
        } catch {
            return error as? BridgeError ?? BridgeError(.offline, retryable: true)
        }
    }
}

/// Why a socket did not open.
private enum ConnectFailure: Error, Equatable {
    case refused(status: Int), timedOut, insecure
    /// The system gave no status: nothing is there, or it hides the answer.
    case unknown
}

/// One `URLSessionWebSocketTask` with a session of its own, whose delegate says when the socket is open.
private final class URLSessionSocket: BridgeSocket {
    private let session: URLSession
    private let task: URLSessionWebSocketTask
    private let opening: Opening
    private let unpacker = Mutex(Unpacker())
    private let pings = Mutex<(last: Int, waiting: [Int: CheckedContinuation<Void, any Error>])>((0, [:]))

    init(_ request: URLRequest) {
        opening = Opening()
        session = URLSession(configuration: .ephemeral, delegate: opening, delegateQueue: nil)
        task = session.webSocketTask(with: request)
        task.resume()
    }

    func opened() async throws(ConnectFailure) {
        if let failure = await opening.failure() { throw failure }
    }

    /// Ends a socket that is still opening.
    func end(_ failure: ConnectFailure) {
        opening.settle(failure)
    }

    func frames() -> AsyncThrowingStream<String, any Error> {
        AsyncThrowingStream { [self] in
            do {
                switch try await task.receive() {
                case .string(let text): return text
                // The hello said that this app reads them.
                case .data(let packed): return try unpacker.withLock { try $0.text(of: packed) }
                @unknown default: throw BridgeError(.invalid)
                }
            } catch let error as BridgeError {
                throw error
            } catch {
                switch task.closeCode.rawValue {
                // 4008: the phone fell behind and connects again, as after a restart.
                case 1000, 1001, 4008: return nil
                case 1002...4999: throw BridgeError(.invalid)
                default: throw BridgeError(.offline, retryable: true)
                }
            }
        }
    }

    // The completion handler and not `async`: the frame is in line when this function first waits, so two calls keep their order.
    func send(_ text: String) async throws {
        try await withCheckedThrowingContinuation { (sent: CheckedContinuation<Void, any Error>) in
            task.send(.string(text)) { error in
                if error == nil { sent.resume() } else { sent.resume(throwing: BridgeError(.offline, retryable: true)) }
            }
        }
    }

    func ping() async throws {
        try await withCheckedThrowingContinuation { (pong: CheckedContinuation<Void, any Error>) in
            let id = pings.withLock { pings in
                pings.last += 1
                pings.waiting[pings.last] = pong
                return pings.last
            }
            task.sendPing { [weak self] error in self?.answer(id, error == nil) }
        }
    }

    /// Resumes the caller of a ping, the first time only.
    private func answer(_ id: Int, _ isPong: Bool) {
        let waiting = pings.withLock { $0.waiting.removeValue(forKey: id) }
        if isPong { waiting?.resume() } else { waiting?.resume(throwing: BridgeError(.offline, retryable: true)) }
    }

    func close() async {
        task.cancel(with: .normalClosure, reason: nil)
        session.finishTasksAndInvalidate()
        for id in pings.withLock({ Array($0.waiting.keys) }) { answer(id, false) }
    }
}

/// Waits for the end of the upgrade.
private final class Opening: NSObject, URLSessionWebSocketDelegate {
    private enum State { case waiting(CheckedContinuation<ConnectFailure?, Never>?), settled(ConnectFailure?) }
    private let state = Mutex(State.waiting(nil))

    /// Nil when the socket is open.
    func failure() async -> ConnectFailure? {
        await withCheckedContinuation { caller in
            let settled = state.withLock { state -> ConnectFailure?? in
                if case .settled(let failure) = state { return .some(failure) }
                state = .waiting(caller)
                return nil
            }
            if let settled { caller.resume(returning: settled) }
        }
    }

    func settle(_ failure: ConnectFailure?) {
        let caller = state.withLock { state -> CheckedContinuation<ConnectFailure?, Never>? in
            guard case .waiting(let caller) = state else { return nil }
            state = .settled(failure)
            return caller
        }
        caller?.resume(returning: failure)
    }

    func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?) {
        // On Linux this is called for a refused upgrade too.
        if let status = Self.refusal(of: webSocketTask) { settle(.refused(status: status)) } else { settle(nil) }
    }

    private static func refusal(of task: URLSessionTask) -> Int? {
        (task.response as? HTTPURLResponse).map(\.statusCode).flatMap { $0 == 101 ? nil : $0 }
    }

    // Foundation on Linux asks for this one. The reader learns of a close from its next `receive`.
    func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didCloseWith closeCode: URLSessionWebSocketTask.CloseCode, reason: Data?) {}

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        if let status = Self.refusal(of: task) {
            settle(.refused(status: status))
        } else {
            switch (error as? URLError)?.errorCode {
            case -1001: settle(.timedOut)
            // App Transport Security refused a plain address.
            case -1022: settle(.insecure)
            default: settle(.unknown)
            }
        }
    }
}

/// HTTP through URLSession, for uploads, files and the health check.
public struct URLSessionHTTP: WireHTTP {
    public init() {}

    /// Sends one HTTP request with the bearer token.
    public func send(_ request: WireRequest) async throws -> WireResponse {
        var native = URLRequest(url: request.url)
        native.httpMethod = request.method
        native.httpBody = request.body
        for (name, value) in request.headers { native.setValue(value, forHTTPHeaderField: name) }
        do {
            let (data, response) = try await URLSession.shared.data(for: native)
            guard let http = response as? HTTPURLResponse else { throw BridgeError(.notABridge) }
            var headers: [String: String] = [:]
            for (name, value) in http.allHeaderFields { headers["\(name)".lowercased()] = "\(value)" }
            return WireResponse(status: http.statusCode, headers: headers, body: data)
        } catch let error as BridgeError {
            throw error
        } catch let error as URLError {
            // -1022: App Transport Security refused a plain HTTP load.
            if error.errorCode == -1022 { throw BridgeError(.insecureAddress) }
            throw BridgeError(error.code == .timedOut ? .timeout : .offline, retryable: true)
        } catch {
            throw BridgeError(.offline, retryable: true)
        }
    }
}
