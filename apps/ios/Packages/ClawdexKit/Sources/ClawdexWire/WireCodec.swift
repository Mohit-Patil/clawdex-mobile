import ClawdexDomain
import Foundation

/// The codec of the contract (docs/bridge-protocol.md). Its parts are extensions in files of their own: what a call
/// sends (`WireRequests.swift`), a session's objects (`WireSessions.swift`), the other objects and the error
/// (`WireObjects.swift`), every answer and the hello (`WireReplies.swift`), and what the bridge pushes
/// (`WireEvents.swift`). JSON is what `JSONSerialization` gives (`[String: Any]`); such a value never leaves the
/// function that reads it. A value this version does not know never throws: it becomes the Domain's catch-all case,
/// as the contract's section on unknown values says.
enum WireCodec {}

/// What one call sends: a frame, or an HTTP request (uploads and files).
enum WireOutgoing: Sendable, Equatable {
    /// `params` is a JSON object as UTF-8 bytes.
    case frame(method: String, params: Data)
    case http(WireRequest)
}

/// What the codec knows about the link it works for. Made from the hello's answer.
struct WireContext: Sendable, Equatable {
    /// The address the link is connected to. HTTP requests and preview addresses are built on it (`WireURL`).
    var base: URL
    var token: String
    /// Seconds to add to a time on the bridge's clock, so every date the link hands out is on the phone's clock:
    /// the phone's time when the hello's answer arrived, less the bridge's `now`.
    var clockOffset: TimeInterval = 0
    /// The bridge process. A session's cursor goes back only to the process that made it.
    var instanceID = ""
}

/// The fields of the cursors this module makes (`Cursor.fields`). No other module reads a cursor.
enum CursorField {
    /// The bridge process the cursor belongs to (`bridge.instanceId` of the hello).
    static let instance = "instance"
    /// The counter the cursor stands at: the list's in a hello's or an index event's cursor, the session's in a
    /// session's cursor.
    static let rev = "rev"
}

/// The revisions a link has seen, so it can tell a frame it missed and a row that is older than the one it holds.
/// The codec keeps it: the hello fills it, answers and events move it. The link only holds it.
struct WireRevisions: Sendable, Equatable {
    /// The last `rev` of every session the link is subscribed to.
    var sessions: [SessionID: Int] = [:]
    /// The detail of every session the link is subscribed to, as JSON without its options and commands: a `patch` holds only
    /// the fields that changed.
    var details: [SessionID: Data] = [:]
    /// The `listRev` of every row of the index the link has handed out.
    var rows: [SessionID: Int] = [:]
}

extension WireRevisions {
    /// Remembers a session's detail for the next patch.
    mutating func keep(_ detail: [String: Any], of id: SessionID) {
        details[id] = try? JSONSerialization.data(withJSONObject: detail.filter { !["options", "commands"].contains($0.key) })
    }

    /// The detail held with the fields of `patch` in it. A list that is neither in the patch nor in the result did not change.
    func detail(_ id: SessionID, with patch: [String: Any]) -> [String: Any]? {
        guard let held = details[id], let detail = try? JSONSerialization.jsonObject(with: held) as? [String: Any] else { return nil }
        return detail.merging(patch) { $1 }
    }

    /// The link is no longer subscribed.
    mutating func forget(_ id: SessionID) {
        sessions[id] = nil
        details[id] = nil
    }
}
