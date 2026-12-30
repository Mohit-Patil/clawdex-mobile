import ClawdexDomain
import Foundation

/// A WebSocket that carries text. The real one wraps `URLSessionWebSocketTask`; tests use a scripted one.
public protocol BridgeSocket: Sendable {
    /// The text of every frame in arrival order; what the bridge packed is unpacked already. Ends when the socket closes; throws `BridgeError` when it breaks.
    /// On Linux a frame over about 16 KB can arrive in pieces: the link joins pieces until they parse as one JSON value.
    func frames() -> AsyncThrowingStream<String, any Error>
    func send(_ text: String) async throws
    /// Sends a WebSocket ping and returns when the pong arrives. The link calls it every 20 s and drops a socket that
    /// does not answer within 10 s.
    /// The bridge's own pings are answered by the system and never seen here.
    /// The real socket resumes its waiting caller once: the system calls the pong handler a second time when the socket
    /// is cancelled while a ping is out.
    func ping() async throws
    func close() async
}

/// Opens a socket to a bridge. Tests pass a scripted one.
public protocol BridgeSocketFactory: Sendable {
    /// Opens a socket with `Authorization: Bearer <token>`. The token never goes into the URL.
    /// Throws `BridgeError`: `.unauthorized` for HTTP 401, `.bridgeHasNoToken` for 403, `.notFound` for 404, `.offline`
    /// when nothing answers or for any 5xx, `.timeout` after 10 s, `.other` for any other answer. After `.notFound` and `.other` the link
    /// asks the health address what answered (`Handshake.failure`). When the system does not report the status of a
    /// refused upgrade, the factory asks the files address without a path, with the same token: 401, 403 and 404 mean
    /// the same there, and 400 says the token is good.
    func connect(to url: URL, token: String) async throws -> any BridgeSocket
}

/// One HTTP exchange. Files travel this way, never over the socket.
public struct WireRequest: Sendable, Equatable {
    public var method: String
    public var url: URL
    public var headers: [String: String]
    public var body: Data?
    public init(method: String, url: URL, headers: [String: String] = [:], body: Data? = nil) {
        self.method = method
        self.url = url
        self.headers = headers
        self.body = body
    }
}

/// An HTTP answer: status, headers, body.
public struct WireResponse: Sendable, Equatable {
    public var status: Int
    /// Header names in lower case.
    public var headers: [String: String]
    public var body: Data
    public init(status: Int, headers: [String: String] = [:], body: Data = Data()) {
        self.status = status
        self.headers = headers
        self.body = body
    }
}

/// Sends one HTTP request to a bridge (uploads, files, health). Tests pass a scripted one.
public protocol WireHTTP: Sendable {
    /// Throws `BridgeError`: `.insecureAddress` when iOS refuses plain HTTP to this host, `.timeout`, else `.offline`.
    /// An HTTP status of 400 or above is a response, not an error.
    func send(_ request: WireRequest) async throws -> WireResponse
}

/// Builds every URL the app asks a bridge for. No other code joins paths.
public enum WireURL {
    public static let socketPath = "/v2/rpc"
    public static let uploadPath = "/v2/uploads"
    public static let filePath = "/v2/files"
    public static let healthPath = "/health"

    /// The socket URL for a paired address. Rule: `http` becomes `ws`, `https` becomes `wss`, `ws` and `wss` stay;
    /// `path` follows the address's own path, if it has one; query and fragment are dropped. Nil for any other scheme
    /// or a missing host.
    public static func socket(for base: URL, path: String = socketPath) -> URL? {
        url(for: base, path: path, schemes: ["http": "ws", "ws": "ws", "https": "wss", "wss": "wss"])
    }

    /// The HTTP URL for a paired address. Rule: `ws` becomes `http`, `wss` becomes `https`; path, query and fragment as above.
    /// `query` is added percent-encoded.
    public static func http(for base: URL, path: String, query: [String: String] = [:]) -> URL? {
        guard let plain = url(for: base, path: path, schemes: ["http": "http", "ws": "http", "https": "https", "wss": "https"]),
              var parts = URLComponents(url: plain, resolvingAgainstBaseURL: false) else { return nil }
        if !query.isEmpty { parts.queryItems = query.sorted { $0.key < $1.key }.map { URLQueryItem(name: $0.key, value: $0.value) } }
        return parts.url
    }

    /// A preview address the phone can reach: the bridge's preview address, then the bootstrap path. Rule: the bridge
    /// names the address as the phone reaches it, or as its operator set it. Only a host that means the computer itself
    /// is replaced by the host the phone is connected to.
    public static func preview(base: String, bootstrapPath: String, connectedTo endpoint: URL) -> URL? {
        guard var parts = URLComponents(string: base), let host = endpoint.host else { return nil }
        if ["127.0.0.1", "localhost", "::1", "[::1]", "0.0.0.0"].contains(parts.host ?? "") { parts.host = host }
        guard let root = parts.url?.absoluteString else { return nil }
        return URL(string: root + bootstrapPath)
    }

    private static func url(for base: URL, path: String, schemes: [String: String]) -> URL? {
        guard var parts = URLComponents(url: base, resolvingAgainstBaseURL: false), let host = parts.host, !host.isEmpty,
              let scheme = parts.scheme?.lowercased(), let mapped = schemes[scheme] else { return nil }
        parts.scheme = mapped
        var prefix = parts.path
        while prefix.hasSuffix("/") { prefix.removeLast() }
        parts.path = prefix + (path.hasPrefix("/") ? path : "/" + path)
        parts.query = nil
        parts.fragment = nil
        return parts.url
    }
}
