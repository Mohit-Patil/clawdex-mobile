import ClawdexDomain
import Foundation

// A session's objects, read from the contract's JSON. Each returns nil when the object lacks what identifies it.
// Seam bodies. The session objects piece writes them against the answers and events of the contract.
extension WireCodec {
    /// One row of the index.
    static func summary(_ json: [String: Any], context: WireContext) -> SessionSummary? { nil }

    /// What only an open session has: options, commands, queue, abilities, usage, the state of its history.
    static func head(_ json: [String: Any], context: WireContext) -> SessionHead { SessionHead() }

    static func turn(_ json: [String: Any], context: WireContext) -> Turn? { nil }

    /// An item of any kind; a kind this version does not know becomes `.unknown` with its title and text.
    static func item(_ json: [String: Any], context: WireContext) -> Item? { nil }
}
