import ClawdexDomain
import Foundation

extension WireCodec {
    /// What one notification of the bridge means, or nil for a method this version does not know. Rules: a session's
    /// frame whose `prev` is not the revision held for that session is `[.lost]` and nothing of it is applied; else
    /// its events in order, then `.position` with the new cursor. A session the link is not subscribed to has no
    /// revision held: its frames are dropped. A row of the index whose `listRev` is lower than the one held is left
    /// out.
    static func event(method: String, params: [String: Any], context: WireContext, revisions: inout WireRevisions) -> LinkEvent? {
        switch method {
        case "session.event": return sessionEvent(params, context: context, revisions: &revisions)
        case "sessions.changed":
            return .sessions(changed: rows(params, context: context, revisions: &revisions), removed: removed(params),
                             cursor: cursor(params.int("rev"), context: context))
        case "request.changed": return params.object("request").flatMap { request($0, context: context) }.map { .request($0) }
        case "agents.changed":
            return params["agents"] is [Any] ? .agents(params.objects("agents").compactMap { agent($0, context: context) }) : nil
        case "git.changed": return params.object("status").flatMap { changeSet($0, context: context) }.map { .git($0) }
        case "bridge.changed": return params.object("bridge").flatMap { bridgeStatus($0, context: context) }.map { .bridge($0) }
        default: return nil
        }
    }

    private static func sessionEvent(_ params: [String: Any], context: WireContext, revisions: inout WireRevisions) -> LinkEvent? {
        guard let id: SessionID = params.id("sessionId"), let held = revisions.sessions[id] else { return nil }
        // After a gap or a reset the session has no place any more until it is opened again: what still arrives is dropped.
        guard params.int("prev") == held, let rev = params.int("rev") else {
            revisions.sessions[id] = nil
            return .feed(id, [.lost])
        }
        let events = params.objects("events")
        if events.contains(where: { $0.text("type") == "reset" }) {
            revisions.sessions[id] = nil
            return .feed(id, [.reset])
        }
        revisions.sessions[id] = rev
        return .feed(id, events.compactMap { feedEvent($0, context: context) } + [.position(cursor(rev, context: context))])
    }

    /// Nil for a type or a field this version does not know: the frame's position still counts.
    private static func feedEvent(_ json: [String: Any], context: WireContext) -> FeedEvent? {
        switch json.text("type") {
        case "session":
            guard let session = json.object("session"), let row = summary(session, context: context) else { return nil }
            return .session(row, head(session, context: context))
        case "turn": return json.object("turn").flatMap { turn($0, context: context) }.map { .turn($0) }
        case "item": return json.object("item").flatMap { item($0, context: context) }.map { .item($0) }
        case "delta":
            guard let item: ItemID = json.id("itemId"), let field = json.text("field"), ["text", "output"].contains(field),
                  let offset = json.int("offset"), let text = json.text("text") else { return nil }
            return .textDelta(item: item, output: field == "output", offset: offset, text: text)
        default: return nil
        }
    }
}
