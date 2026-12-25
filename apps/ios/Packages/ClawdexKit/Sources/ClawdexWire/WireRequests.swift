import ClawdexDomain
import Foundation

extension WireCodec {
    /// The params of the hello: the protocol numbers this app speaks (`WireLimits.protocolRange`), who it is, and
    /// with a cursor the place to resume from. A JSON object as UTF-8 bytes.
    static func helloParams(client: WireClient, resume: Cursor?) -> Data {
        // Seam body. The requests piece writes it.
        Data("{}".utf8)
    }

    /// What `call` sends: the method of `WireMethods.table` that fits its case, with its params, or the HTTP request
    /// of an upload or a file. Throws `.unsupported` for a call the codec does not know. A session's cursor is sent
    /// only to the bridge process that made it (`WireContext.instanceID`).
    static func outgoing<C: BridgeCall>(_ call: C, context: WireContext) throws -> WireOutgoing {
        // Seam body. The requests piece writes it against the request frames of the contract.
        throw BridgeError(.unsupported, message: "The wire codec is not built yet.")
    }
}
