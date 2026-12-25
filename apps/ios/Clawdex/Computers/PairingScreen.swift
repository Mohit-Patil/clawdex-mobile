import ClawdexKit
import SwiftUI

/// Pairing: the scanner or the by-hand form, then the card that names the computer, then the result.
/// UI spec: 6.11 Pairing. Machine: `PairingFlow` in the package.
struct PairingScreen: View {
    let entry: PairingEntry
    @Environment(AppModel.self) private var model
    @State private var flow: PairingFlow?

    var body: some View {
        Text("Pair a computer")
            .accessibilityIdentifier(AccessID.pairingCard)
            .task {
                let flow = model.pairing()
                if case .offer(let offer) = entry { flow.received(offer) }
                self.flow = flow
            }
    }
}
