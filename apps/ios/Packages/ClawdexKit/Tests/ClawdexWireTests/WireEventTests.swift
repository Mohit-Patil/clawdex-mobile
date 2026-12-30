import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

struct WireEventTests {
    private let context = Fixtures.context
    private let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"

    /// The event of a notification file. The session it names is subscribed and stands right before the frame.
    private func event(_ name: String, _ revisions: inout WireRevisions) throws -> LinkEvent? {
        let frame = try Fixtures.object(name + ".notification"), params = try #require(frame.object("params"))
        if let session = params.text("sessionId"), revisions.sessions.isEmpty { 
            revisions.sessions[SessionID(session)] = params.int("prev")
            revisions.keep(try #require(try Fixtures.result("session.open.response").object("session")), of: SessionID(session))
        }
        return WireCodec.event(method: try #require(frame.text("method")), params: params, context: context, revisions: &revisions)
    }

    private func feed(_ name: String) throws -> [FeedEvent] {
        var revisions = WireRevisions()
        guard case .feed(let id, let events)? = try event(name, &revisions) else { Issue.record("\(name) is no feed event"); return [] }
        #expect(id == codex)
        return events
    }

    private func position(_ rev: Int) -> FeedEvent { .position(Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: String(rev)])) }

    @Test func aSessionsEventsInOrderThenThePosition() throws {
        var revisions = WireRevisions()
        guard case .feed(codex, let events)? = try event("session.event", &revisions), events.count == 4 else { Issue.record("not four events"); return }
        guard case .turn(let turn) = events[0], case .item(let item) = events[1], case .session(let row, let head) = events[2] else {
            Issue.record("another order")
            return
        }
        #expect(turn.state == .starting && item.turnID == turn.id && row.activeTurnID == turn.id && head.options.count == 5)
        #expect(events[3] == position(2232) && revisions.sessions == [codex: 2232])
    }

    @Test func deltaPlanSubagentRetryingAndReset() throws {
        #expect(try feed("session.event.delta") == [.textDelta(item: "msg_1c9e4f", output: false, offset: 0, text: "Fixed two lint errors "), position(2240)])
        #expect(try feed("session.event.plan").count == 4)
        let steps = try feed("session.event.subagent")
        #expect(steps.count == 4 && steps.last == position(2243))
        #expect(try feed("session.event.retrying").count == 2)
        guard case .item(let picture)? = try feed("session.event.made").first, case .tool(let tool) = picture.content else {
            Issue.record("no picture")
            return
        }
        #expect(tool.made == [Made(.image, name: "cat.png", path: "/home/dev/.clawdex/uploads/2d711642b726b044.png")])
        #expect(try feed("session.event.reset") == [.reset])
        // A type and a field of a newer bridge are skipped, and the position still moves.
        var revisions = WireRevisions(sessions: [codex: 1])
        let odd = try Fixtures.json(#"{"sessionId":"\#(codex)","prev":1,"rev":2,"events":[{"type":"party"},{"type":"delta","itemId":"i","field":"smell","offset":0,"text":"x"},{"type":"delta","itemId":"i","field":"output","offset":7,"text":"y"}]}"#)
        #expect(WireCodec.event(method: "session.event", params: odd, context: context, revisions: &revisions)
            == .feed(codex, [.textDelta(item: "i", output: true, offset: 7, text: "y"), position(2)]))
    }

    /// Only the fields that changed come. The others are those of the last one, and a list that did not come is the one the phone has.
    @Test func aPatchChangesOnlyItsFields() throws {
        var revisions = WireRevisions()
        guard case .feed(codex, let events)? = try event("session.event.patch", &revisions), case .session(let row, let head)? = events.first else { Issue.record("no patch"); return }
        #expect(row.title == "Fix flaky upload test" && head.usage?.used == 48210 && head.omits == [.options, .commands] && events.last == position(2241))
        func next(_ fields: String) throws -> [FeedEvent] {
            let rev = try #require(revisions.sessions[codex])
            let params = try Fixtures.json(#"{"sessionId":"\#(codex)","prev":\#(rev),"rev":\#(rev + 1),"events":[{"type":"patch","session":\#(fields)}]}"#)
            guard case .feed(_, let events)? = WireCodec.event(method: "session.event", params: params, context: context, revisions: &revisions) else { return [] }
            return events
        }
        // `null`: gone. What the patch before changed stays changed.
        guard case .session(let renamed, let same)? = try next(#"{"title":"New","usage":null}"#).first, case .session(let last, _)? = try next(#"{"unread":false}"#).first else {
            Issue.record("no patch")
            return
        }
        #expect(renamed.title == "New" && same.usage == nil && last.title == "New" && !last.unread)
        guard case .session(_, let commands)? = try next(#"{"commands":[]}"#).first else { Issue.record("no patch"); return }
        #expect(commands.omits == [.options] && commands.commands.isEmpty)
        // Without the detail before it a patch says nothing: the thread is read again.
        revisions.details = [:]
        #expect(try next(#"{"title":"Newer"}"#) == [.lost] && revisions.sessions[codex] == nil)
    }

    @Test func aGapIsLost() throws {
        var revisions = WireRevisions(sessions: [codex: 2200])
        #expect(try event("session.event", &revisions) == .feed(codex, [.lost]))
    }

    @Test func aSessionThatIsNotSubscribedIsDropped() throws {
        var revisions = WireRevisions(sessions: ["codex:another": 2231])
        #expect(try event("session.event", &revisions) == nil && revisions == WireRevisions(sessions: ["codex:another": 2231]))
    }

    @Test func rowsOfTheIndexChange() throws {
        let place = Cursor([CursorField.instance: "in_01KDA7M2Q4", CursorField.rev: "1847"])
        var revisions = WireRevisions(rows: [codex: 1844])
        guard case .sessions(let changed, let removed, let cursor)? = try event("sessions.changed", &revisions) else { Issue.record("no rows"); return }
        #expect(changed.map(\.phase) == [.working] && removed.isEmpty && cursor == place && revisions.rows == [codex: 1847])
        revisions.rows[codex] = 1850
        #expect(try event("sessions.changed", &revisions) == .sessions(changed: [], removed: [], cursor: place))
        let gone = try Fixtures.json(#"{"rev":1851,"sessions":[],"removed":["a","b"]}"#)
        guard case .sessions(_, ["a", "b"], _)? = WireCodec.event(method: "sessions.changed", params: gone, context: context, revisions: &revisions) else {
            Issue.record("nothing removed")
            return
        }
    }

    @Test func requestsAgentsGitAndTheBridge() throws {
        var revisions = WireRevisions()
        let states: [(String, RequestState)] = [("request.changed", .open), ("request.changed.edit", .open), ("request.changed.question", .open),
                                                ("request.changed.expired", .expired), ("request.changed.legacy", .answered)]
        for (name, state) in states {
            guard case .request(let request)? = try event(name, &revisions) else { Issue.record("\(name) is no request"); continue }
            #expect(request.state == state, "\(name)")
        }
        guard case .agents(let agents)? = try event("agents.changed", &revisions), case .git(let changes)? = try event("git.changed", &revisions),
              case .bridge(let bridge)? = try event("bridge.changed", &revisions) else { Issue.record("an event is missing"); return }
        #expect(agents.count == 4 && agents[0].state == .crashed && agents[0].problem?.fix == .restart(label: "Restart Codex"))
        #expect(changes.files.count == 2)
        #expect(bridge.isShuttingDown && bridge.job == .succeeded && bridge.jobMessage == "Updated to 6.0.1. Restarting.")
    }

    @Test func aMethodNobodyKnowsIsNil() {
        var revisions = WireRevisions()
        #expect(WireCodec.event(method: "weather.changed", params: [:], context: context, revisions: &revisions) == nil)
    }

    @Test func everyNotificationFileIsRead() throws {
        let files = Fixtures.names.filter { $0.hasSuffix(".notification") }.map { String($0.dropLast(13)) }
        #expect(files.count == 17)
        for file in files {
            var revisions = WireRevisions()
            #expect(try event(file, &revisions) != nil, "\(file)")
        }
    }
}
