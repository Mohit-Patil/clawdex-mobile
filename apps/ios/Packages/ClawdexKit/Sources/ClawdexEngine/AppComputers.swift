import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ComputersWork {}

/// Pairing, merging two pairings of one bridge, and the sample computer.
extension AppModel {
    /// A new pairing attempt. The flow adds the computer when the handshake passes.
    public func pairing() -> PairingFlow {
        let flow = PairingFlow()
        flow.parse = env.parsePairing
        return flow
    }

    /// Two paired computers turned out to be one bridge. Rule: the one paired first stays; it takes the other's
    /// addresses (after its own), its pins, drafts and waiting messages; the other's store, token entries, index and
    /// feed files are removed; routes that named it name the one that stays.
    package func mergeComputers(_ duplicate: ComputerID, into kept: ComputerID) async {
        // Seam body. The pairing piece implements it.
    }

    /// "Look around with sample sessions": pairs the sample computer and sets `isSample`. Pairing a real computer
    /// removes the sample computer and everything kept for it.
    public func useSamples() {}
}
