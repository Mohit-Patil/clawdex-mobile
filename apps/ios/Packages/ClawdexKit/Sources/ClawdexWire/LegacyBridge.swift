import ClawdexDomain
import Foundation

/// The old contract, used for one thing only: asking a 5.x bridge to update itself so this app can talk to it.
/// Methods, on the old socket `GET /rpc`: `bridge/runtime/read`, `bridge/update/start`, `bridge/restart/start`.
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
        // Seam body, written by the old bridge piece.
        AsyncStream { continuation in
            continuation.yield(.failed("Updating from the phone is not built yet."))
            continuation.finish()
        }
    }
}
