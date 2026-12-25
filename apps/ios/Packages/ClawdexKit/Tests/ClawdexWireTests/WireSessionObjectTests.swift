import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

/// Shared by the codec's tests: parts of the contract's frames as JSON objects.
extension Fixtures {
    static func json(_ text: String) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
    }
    static func object(_ name: String) throws -> [String: Any] { try json(String(decoding: frame(name), as: UTF8.self)) }
    static func result(_ name: String) throws -> [String: Any] { try #require(try object(name).object("result"), "\(name) has no result") }
    static func params(_ name: String) throws -> [String: Any] { try #require(try object(name).object("params"), "\(name) has no params") }
    /// The frames of a scenario, in order.
    static func scenario(_ name: String) throws -> [[String: Any]] {
        let data = try Data(contentsOf: folder.appendingPathComponent("scenario.\(name).json"))
        return try json(String(decoding: data, as: UTF8.self)).objects("frames").compactMap { $0.object("frame") }
    }
    static let context = WireContext(base: URL(string: "http://100.101.102.103:8787")!, token: "tok", instanceID: "in_01KDA7M2Q4")
    static func date(_ milliseconds: Double) -> Date { Date(timeIntervalSince1970: milliseconds / 1000) }
}

struct WireSessionObjectTests {
    private let context = Fixtures.context
    private let codex: SessionID = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10"

    private func items(_ json: [[String: Any]]) -> [Item] { json.compactMap { WireCodec.item($0, context: context) } }

    @Test func rowsOfTheIndex() throws {
        let hello = try #require(try Fixtures.result("hello.response").object("sessions"))
        for page in [hello, try Fixtures.result("sessions.list.response")] {
            let rows = page.objects("sessions").compactMap { WireCodec.summary($0, context: context) }
            #expect(rows.count == page.objects("sessions").count)
            #expect(rows[0].phase == .needsApproval && rows[0].openApprovals == 1 && rows[0].activeTurnID == "t_01KDA7T4J7P0R3V6X9Z2C5E8G1")
            #expect(rows[1] == SessionSummary(
                id: codex, agentID: "codex", title: "Fix flaky upload test", cwd: "/home/dev/app", phase: .idle, phaseSince: Fixtures.date(1_798_190_172_870),
                lastActivityAt: Fixtures.date(1_798_190_172_870),
                lastTurn: TurnEnd(state: .completed, reason: .endTurn, at: Fixtures.date(1_798_190_172_870)), unread: true,
                preview: "The upload test was flaky because the retry timer was shared. I moved it into the request."))
        }
        // The running turn's own start is there: the timer does not start again at an approval.
        let changed = try #require(try Fixtures.params("sessions.changed.notification").objects("sessions").first)
        let working = try #require(WireCodec.summary(changed, context: context))
        #expect(working.phase == .working && working.lock == .here && working.turnSince == Fixtures.date(1_798_190_400_012))
    }

    @Test func theHeadOfAnOpenSession() throws {
        let session = try #require(try Fixtures.result("session.open.response").object("session"))
        let head = WireCodec.head(session, context: context)
        #expect(head.options.map(\.category) == [.mode, .model, .effort, .other, .other])
        #expect(head.mode == OptionChoice(value: "agent", name: "Auto review", detail: "Only ask for actions detected as potentially unsafe", access: .auto))
        #expect(head.commands.last == SlashCommand(name: "plan", detail: "Switch to plan mode.", hint: "what to plan") && head.commands.count == 3)
        #expect(head.can == SessionAbilities(send: true, steer: false, stop: false, queue: true, fork: true, rename: true, delete: true, images: true,
                                             release: false, setOptions: true))
        #expect(head.usage == ContextUsage(used: 58_210, size: 200_000) && head.queue.isEmpty && head.queueHold == nil && head.history == .ready)

        let closed = try #require(try Fixtures.result("session.open.unavailable.response").object("session"))
        let sentence = try #require(closed.object("history")?.text("message"))
        #expect(WireCodec.head(closed, context: context).history == .unavailable(message: sentence))

        var held = session
        held["queue"] = try Fixtures.json(#"{"held":{"reason":"open_elsewhere","message":"Open in a terminal."},"items":[{"id":"q1","turnId":"t1","messageId":"m1","createdAt":1000,"content":[{"type":"text","text":"Look","truncated":true},{"type":"file","path":"notes.md","name":"notes.md"}]}]}"#)
        let queued = WireCodec.head(held, context: context)
        #expect(queued.queueHold == QueueHold(reason: .openElsewhere, message: "Open in a terminal."))
        #expect(queued.queue == [QueueItem(id: "q1", turnID: "t1", clientMessageID: "m1", text: "Look", isTruncated: true,
                                           attachments: [Attachment(id: "1:notes.md", kind: .mention, name: "notes.md", path: "notes.md")],
                                           createdAt: Fixtures.date(1000))])
    }

    @Test func turnsAndItemsOfEveryKind() throws {
        let open = try Fixtures.result("session.open.response")
        let turn = try #require(open.objects("turns").first.flatMap { WireCodec.turn($0, context: context) })
        let edited = FileChange(path: "src/upload.ts", change: .modify, additions: 6, deletions: 2)
        #expect(turn == Turn(id: "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3", origin: .user, state: .completed, startedAt: Fixtures.date(1_798_190_020_002),
                             endedAt: Fixtures.date(1_798_190_172_870), endReason: .endTurn, clientMessageID: "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33",
                             finalItem: "msg_0b7d1e", files: [edited], steps: 2))
        let page = items(open.objects("items"))
        #expect(page.map(\.seq) == [3, 4, 5, 6, 7])
        #expect(page[0].content == .user(UserMessage(clientMessageID: "6f1d2c1e-0c7b-4e0e-9a51-0d0e6f1b2a33")))
        #expect(page[1].content == .thought && page[4].content == .assistant && page[4].textBytes == 90 && page[4].turnID == turn.id)
        guard case .tool(let command) = page[2].content, case .tool(let edit) = page[3].content else { Issue.record("no tools"); return }
        #expect(command.kind == .execute && command.command == "npm test -- upload" && command.exitCode == 0 && command.outputBytes == 44)
        #expect(command.outputTail.hasSuffix("upload.spec.ts (3)\n") && !command.outputTruncated && command.endedAt == Fixtures.date(1_798_190_059_095))
        #expect(edit.kind == .edit && edit.files == [edited] && edit.exitCode == nil && edit.locations == [FileLocation(path: "/home/dev/app/src/upload.ts")])

        // Every item of the event frames and of a whole run: no kind falls through.
        let names = Fixtures.names.filter { $0.hasPrefix("session.event.") }
        #expect(names.count == 6)
        var frames = try names.map { try Fixtures.params($0) }
        frames += try Fixtures.scenario("text-turn-command-diff").filter { $0.text("method") == "session.event" }.compactMap { $0.object("params") }
        let raw = frames.flatMap { $0.objects("events") }.compactMap { $0.object("item") }
        let read = items(raw)
        #expect(read.count == raw.count && read.count > 12)
        for (item, json) in zip(read, raw) {
            #expect(item.content != .unknown && item.seq == json.int("seq") && item.text == json.text("text") && item.status.rawValue == json.text("status"))
        }
        let byID = Dictionary(read.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
        #expect(byID["msg_sub_1"]?.parent == "call_sub_41")
        #expect(byID["t_01KDA7P8H2M5Q9T3V6X1Z4B7C0:x2"]?.content == .notice(Notice(level: .warning, code: "retrying", attempt: 3)))
        #expect(byID["t_01KDA7R1K6N9S2U5W8Y3A6D9F2:plan:01a2aaa0-4326-7b43-83d2-c2c290ee2148"]?.content
            == .plan(Plan(markdown: "# Greeting plan\n\n1. Read src/greet.txt\n2. Change the greeting\n")))
        guard case .request(let review)? = byID["r_01KDA7RK3M6P9S2V5Y8B1D4G7J"]?.content else { Issue.record("no request"); return }
        #expect(review.options.map(\.id) == ["implement_plan", "revise_plan"])

        let tasks = try Fixtures.json(#"{"id":"p","kind":"plan","plan":{"entries":[{"text":"a","status":"completed"},{"text":"b","status":"in_progress"},{"text":"c","status":"later"}]}}"#)
        guard case .plan(let plan)? = WireCodec.item(tasks, context: context)?.content else { Issue.record("no plan"); return }
        #expect(plan.entries.map(\.state) == [.done, .inProgress, .pending])
        let cut = try #require(WireCodec.item(try Fixtures.json(#"{"id":"a","kind":"assistant","text":"start","textBytes":150000,"truncated":true}"#), context: context))
        #expect(cut.isTruncated && cut.textBytes == 150_000)
    }

    @Test func anImageOfAMessageKeepsItsPlaceAndSize() throws {
        let events = try Fixtures.scenario("upload-and-send").compactMap { $0.object("params") }.flatMap { $0.objects("events") }
        let item = try #require(items(events.compactMap { $0.object("item") }).first)
        guard case .user(let message) = item.content, let image = message.attachments.first else { Issue.record("no image"); return }
        #expect(image.kind == .image && image.name == "screenshot.png" && image.path?.hasPrefix("/home/dev/") == true && image.mimeType == "image/png")
        #expect(image.bytes == 48213 && image.width == 1170 && image.height == 2532 && message.attachments.count == 1)
    }

    @Test func unknownValuesBecomeCatchAlls() throws {
        let item = try #require(WireCodec.item(try Fixtures.json(#"{"id":"i","seq":9,"kind":"hologram","status":"glowing","title":"A thing","text":"words"}"#), context: context))
        #expect(item == Item(id: "i", seq: 9, status: .done, title: "A thing", text: "words", content: .unknown))
        let row = try #require(WireCodec.summary(try Fixtures.json(#"{"id":"s","agentId":"a","phase":"dreaming","lock":"odd","origin":"odd","updatedAt":1000}"#), context: context))
        #expect(row.phase == .idle && row.lock == .none && row.origin == .bridge)
        #expect(WireCodec.turn(try Fixtures.json(#"{"id":"t","state":"odd"}"#), context: context)?.state == .running)
        #expect(WireCodec.turn(try Fixtures.json(#"{"id":"t","state":"odd","endedAt":5}"#), context: context)?.state == .completed)
        // A setting of a new type or a new category stays visible and offers nothing to choose.
        let options = WireCodec.options(try Fixtures.json(#"{"options":[{"id":"x","label":"Budget","category":"money","type":"slider","value":3},{"id":"z","label":"Tone","category":"voice","type":"select","value":"a","choices":[{"value":"a","label":"Calm"}]},{"id":"y","label":"Fast","type":"switch","value":true}]}"#))
        #expect(options == [SessionOption(id: "x", name: "Budget", value: .text("3")), SessionOption(id: "z", name: "Tone", value: .text("Calm")),
                            SessionOption(id: "y", name: "Fast", isSwitch: true, value: .flag(true))])
        #expect(WireCodec.head(try Fixtures.json(#"{"history":{"state":"odd"}}"#), context: context).history == .unavailable(message: ""))
        #expect(WireCodec.summary([:], context: context) == nil && WireCodec.turn([:], context: context) == nil && WireCodec.item([:], context: context) == nil)
    }

    @Test func datesMoveToThePhonesClock() throws {
        var late = context
        late.clockOffset = 90
        let open = try Fixtures.result("session.open.response")
        let session = try #require(open.object("session"))
        let row = try #require(WireCodec.summary(session, context: late))
        #expect(row.lastActivityAt == Fixtures.date(1_798_190_172_870 + 90_000) && row.lastTurn?.at == row.lastActivityAt)
        #expect(WireCodec.item(open.objects("items")[0], context: late)?.at == Fixtures.date(1_798_190_020_002 + 90_000))
    }
}
