import ClawdexKit
import SwiftUI

/// The camera view that reads QR codes for pairing. It calls `onCode` with each payload it sees; the caller parses it
/// and decides what to do. UI spec: 6.11 Pairing.
/// Why not SwiftUI alone: the system's scanner (VisionKit) is a view controller. The platform piece adds that branch in
/// this file behind `#if canImport(VisionKit) && !LINUX_TYPECHECK`. What is here is the other branch: the simulator,
/// a device without a camera, and the Linux type check.
struct QRScannerView: View {
    /// False where scanning cannot work. The pairing screen then opens the by-hand form instead of the scanner.
    static var isAvailable: Bool { false }

    let onCode: (String) -> Void

    var body: some View {
        EmptyState(title: "The camera is not available", message: "Enter the address by hand instead.") {}
    }
}
