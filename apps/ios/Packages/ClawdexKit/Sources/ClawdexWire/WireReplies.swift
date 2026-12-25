import ClawdexDomain
import Foundation

extension WireCodec {
    /// The answer to `call`, from the `result` of its frame or from the body of its HTTP answer (`Data`). Rules for
    /// `revisions`: the answers to `OpenSession` and `CreateSession` are cuts, so the session's revision is stored
    /// and the next event must follow it; `LeaveSession` forgets it; a row of `LoadSessions` whose `listRev` is
    /// lower than the one held is left out, every other row is recorded.
    static func reply<C: BridgeCall>(to call: C, result: Any?, context: WireContext, revisions: inout WireRevisions) throws -> C.Reply {
        // Seam body. The replies piece writes it against the answer frames of the contract.
        throw BridgeError(.unsupported, message: "The wire codec is not built yet.")
    }

    /// The hello's answer, the context for everything that follows on this link, and the revisions of the rows it
    /// brought. `resume` is the cursor that was sent with the hello, `receivedAt` the phone's time when the answer
    /// arrived. Rule: `Hello.isNewInstance` is true when no cursor was sent or the bridge's process is another one
    /// than the cursor's.
    static func hello(_ result: [String: Any], resume: Cursor?, receivedAt: Date, base: URL,
                      token: String) throws -> (hello: Hello, context: WireContext, revisions: WireRevisions) {
        // Seam body. The replies piece writes it.
        throw BridgeError(.unsupported, message: "The wire codec is not built yet.")
    }
}
