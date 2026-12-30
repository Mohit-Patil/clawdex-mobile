import ClawdexKit
#if canImport(Network)
import Dispatch
import Network
#endif

/// Tells when the phone has a network. Why not SwiftUI alone: SwiftUI does not know. Always online where the framework is missing.
nonisolated struct PathMonitor: Reachability {
    func changes() -> AsyncStream<PhoneNetwork> {
        AsyncStream { continuation in
            #if canImport(Network)
            let monitor = NWPathMonitor()
            // A path that comes up when it is used (a VPN on demand) counts as one. Every change of path is told, so what waits tries the new one.
            monitor.pathUpdateHandler = { continuation.yield(PhoneNetwork(isUp: $0.status != .unsatisfied, savesData: $0.isConstrained)) }
            continuation.onTermination = { _ in monitor.cancel() }
            monitor.start(queue: DispatchQueue(label: "clawdex.path"))
            #else
            continuation.yield(PhoneNetwork(isUp: true))
            #endif
        }
    }
}
