import ClawdexDomain
import Foundation

extension WireCodec {
    /// What one notification of the bridge means, or nil for a method this version does not know. Rules: a session's
    /// frame whose `prev` is not the revision held for that session is `[.lost]` and nothing of it is applied; else
    /// its events in order, then `.position` with the new cursor. A session the link is not subscribed to has no
    /// revision held: its frames are dropped. A row of the index whose `listRev` is lower than the one held is left
    /// out.
    static func event(method: String, params: [String: Any], context: WireContext, revisions: inout WireRevisions) -> LinkEvent? {
        // Seam body. The events piece writes it against the notification frames of the contract.
        nil
    }
}
