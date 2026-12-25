import ClawdexDomain
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Opens real sockets with URLSession. Works on Linux too, which is how the end-to-end tests run without a Mac.
/// This file is the only one that may call `sendPing` (Tools/check-sources.sh): the socket's `ping()` resumes its
/// caller once, because the system calls the pong handler a second time when the socket is cancelled while a ping is out.
public struct URLSessionSocketFactory: BridgeSocketFactory {
    public init() {}

    /// Opens a WebSocket with the bearer token in its header.
    public func connect(to url: URL, token: String) async throws -> any BridgeSocket {
        // Seam body, written by the socket piece.
        throw BridgeError(.unsupported, message: "The socket is not built yet.")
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
