import ClawdexDomain
import Foundation

/// The old contract, used for one thing only: asking a 5.x bridge to update itself so this app can talk to it.
/// Methods, on the old socket `GET /rpc`: `bridge/runtime/read`, `bridge/update/start`, `bridge/restart/start`.
public struct LegacyUpdater: LegacyBridgeUpdater {
    private let sockets: any BridgeSocketFactory

    public init(sockets: any BridgeSocketFactory) {
        self.sockets = sockets
    }

    /// Asks an old bridge to update itself and reports each step. The steps are in the work order, piece 1, rule 12.
    public func update(_ endpoint: Endpoint, token: String) -> AsyncStream<BridgeUpdateStep> {
        // Seam body, written by the wire piece.
        AsyncStream { continuation in
            continuation.yield(.failed("Updating from the phone is not built yet."))
            continuation.finish()
        }
    }
}
