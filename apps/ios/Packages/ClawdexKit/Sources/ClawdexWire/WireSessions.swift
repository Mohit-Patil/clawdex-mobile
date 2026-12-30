import ClawdexDomain
import Foundation

// A session's objects, read from the contract's JSON. Each returns nil when the object lacks what identifies it.
extension WireCodec {
    /// One row of the index.
    static func summary(_ json: [String: Any], context: WireContext) -> SessionSummary? {
        guard let id = json.text("id"), let agent = json.text("agentId") else { return nil }
        let open = json.object("open") ?? [:]
        let lastTurn = json.object("lastTurn").map { turn in
            TurnEnd(state: turn.word("state") ?? .completed, reason: turn.text("endReason").map(endReason), at: turn.date("endedAt", context),
                    errorCode: turn.text("errorCode").map(errorCode))
        }
        return SessionSummary(
            id: SessionID(id), agentID: AgentID(agent), title: json.text("title") ?? "", cwd: json.text("cwd") ?? "", phase: json.word("phase") ?? .idle,
            phaseSince: json.date("phaseAt", context),
            lastActivityAt: json.date("updatedAt", context) ?? json.date("createdAt", context) ?? Date(timeIntervalSince1970: 0),
            activeTurnID: json.id("activeTurnId"), turnSince: json.date("activeTurnStartedAt", context), lastTurn: lastTurn,
            unread: json.flag("unread"), archived: json.flag("archived"), openApprovals: open.int("approvals") ?? 0,
            openQuestions: open.int("questions") ?? 0, queued: json.int("queued") ?? 0, preview: json.text("preview") ?? "",
            origin: json.word("origin") ?? .bridge, lock: json.word("lock") ?? .none, elsewhereAt: json.date("elsewhereAt", context))
    }

    /// What only an open session has: options, commands, queue, abilities, usage, the state of its history. A list that is
    /// not there did not change (`SessionHead.omits`).
    static func head(_ json: [String: Any], context: WireContext) -> SessionHead {
        let can = json.object("can") ?? [:], queue = json.object("queue") ?? [:], history = json.object("history") ?? [:]
        let hold = queue.object("held").map { held in
            let reason: QueueHold.Reason = switch held.text("reason") {
            case "stopped": .stopped
            case "failed": .failed
            case "declined": .declined
            case "agent_exited": .agentExited
            case "open_elsewhere": .openElsewhere
            default: .unknown
            }
            return QueueHold(reason: reason, message: held.text("message") ?? "")
        }
        // Without a word that says "ready", the phone keeps the copy it has.
        let state: HistoryState = switch history.text("state") {
        case "ready": .ready
        case "loading": .loading
        default: .unavailable(message: history.text("message") ?? "")
        }
        var omits: SessionHead.Lists = []
        if json["options"] == nil { omits.insert(.options) }
        if json["commands"] == nil { omits.insert(.commands) }
        return SessionHead(
            options: options(json), commands: commands(json),
            can: SessionAbilities(send: can.flag("send"), steer: can.flag("steer"), stop: can.flag("stop"), queue: can.flag("queue"),
                                  fork: can.flag("fork"), rename: can.flag("rename"), delete: can.flag("delete"), images: can.flag("images"),
                                  release: can.flag("release"), setOptions: can.flag("setOptions")),
            usage: json.object("usage").map { ContextUsage(used: $0.int("used") ?? 0, size: $0.int("size") ?? 0) },
            queue: queue.objects("items").compactMap { queueItem($0, context: context) }, queueHold: hold, history: state, omits: omits)
    }

    static func turn(_ json: [String: Any], context: WireContext) -> Turn? {
        guard let id = json.text("id") else { return nil }
        let endedAt = json.date("endedAt", context)
        return Turn(
            id: TurnID(id), origin: json.word("origin") ?? .user, state: json.word("state") ?? (endedAt == nil ? .running : .completed),
            startedAt: json.date("startedAt", context), endedAt: endedAt, endReason: json.text("endReason").map(endReason),
            error: json.object("error").map {
                TurnError(code: errorCode($0.text("code") ?? ""), message: $0.text("message") ?? "", retryable: $0.flag("retryable"),
                          retryAt: $0.date("retryAt", context))
            },
            clientMessageID: json.text("messageId"), finalItem: json.id("finalItemId"), files: json.objects("files").compactMap(fileChange),
            steps: json.int("steps") ?? 0)
    }

    /// An item of any kind; a kind this version does not know becomes `.unknown` with its title and text.
    static func item(_ json: [String: Any], context: WireContext) -> Item? {
        guard let id = json.text("id") else { return nil }
        return Item(id: ItemID(id), seq: json.int("seq") ?? 0, turnID: json.id("turnId"), status: json.word("status") ?? .done,
                    at: json.date("createdAt", context), title: json.text("title") ?? "", text: json.text("text") ?? "",
                    isTruncated: json.flag("truncated"), textBytes: json.int("textBytes") ?? 0, parent: json.id("parentItemId"),
                    content: content(json, context: context))
    }

    /// The agent's settings, from a session's detail and from `agents.options`. One whose type, category or value this
    /// version does not know is kept as a text without choices, so it is shown and cannot be changed.
    static func options(_ json: [String: Any]) -> [SessionOption] {
        json.objects("options").compactMap { option in
            guard let id = option.text("id") else { return nil }
            let name = option.text("label") ?? id, detail = option.text("description")
            let category = option.text("category").map { OptionCategory(rawValue: $0) } ?? .other
            switch (option.text("type"), category) {
            case ("select", let category?):
                guard let value = option.text("value") else { break }
                let choices = option.objects("choices").compactMap { choice -> OptionChoice? in
                    guard let value = choice.text("value") else { return nil }
                    return OptionChoice(value: value, name: choice.text("label") ?? value, detail: choice.text("description"), group: choice.text("group"),
                                        access: choice.text("access").map { AccessTier(rawValue: $0) ?? .unknown })
                }
                return SessionOption(id: id, name: name, detail: detail, category: category, value: .text(value), choices: choices)
            case ("switch", let category?):
                guard let value = option["value"] as? Bool else { break }
                return SessionOption(id: id, name: name, detail: detail, category: category, isSwitch: true, value: .flag(value))
            default: break
            }
            let chosen = option.objects("choices").first { $0.text("value") == option.text("value") }?.text("label")
            let shown = chosen ?? option.text("value") ?? option["value"].flatMap { value in
                (try? JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed)).map { String(decoding: $0, as: UTF8.self) }
            }
            return SessionOption(id: id, name: name, detail: detail, category: .other, value: .text(shown ?? ""))
        }
    }

    /// The slash commands, from a session's detail and from `agents.options`.
    static func commands(_ json: [String: Any]) -> [SlashCommand] {
        json.objects("commands").compactMap { command in
            command.text("name").map { SlashCommand(name: $0, detail: command.text("description"), hint: command.text("hint")) }
        }
    }

    private static func content(_ json: [String: Any], context: WireContext) -> ItemContent {
        switch json.text("kind") {
        case "user":
            let user = json.object("user") ?? [:]
            return .user(UserMessage(clientMessageID: user.text("messageId"), attachments: attachments(user.objects("content")),
                                     isSteer: user.text("intent") == "steer", fromElsewhere: user.text("origin") == "elsewhere"))
        case "assistant": return .assistant
        case "thought": return .thought
        case "tool": return json.object("tool").map { .tool(tool($0, context: context)) } ?? .unknown
        case "plan":
            guard let plan = json.object("plan") else { return .unknown }
            let entries = plan.objects("entries").enumerated().map { index, entry in
                let state: PlanEntryState = switch entry.text("status") {
                case "in_progress": .inProgress
                case "completed": .done
                default: .pending
                }
                return PlanEntry(id: index, text: entry.text("text") ?? "", state: state)
            }
            return .plan(Plan(entries: entries, markdown: plan.text("markdown")))
        case "request": return json.object("request").flatMap { request($0, context: context) }.map { .request($0) } ?? .unknown
        case "notice":
            let notice = json.object("notice") ?? [:]
            return .notice(Notice(level: notice.word("level") ?? .info, code: notice.text("code") ?? "", retryAt: notice.date("retryAt", context),
                                  attempt: notice.int("attempt")))
        default: return .unknown
        }
    }

    private static func tool(_ json: [String: Any], context: WireContext) -> ToolCall {
        let output = json.object("output") ?? [:], mcp = json.object("mcp") ?? [:]
        let review = json.object("review").flatMap { review in
            (review.word("status") as ToolReview.Status?).map { ToolReview(status: $0, rationale: review.text("rationale")) }
        }
        return ToolCall(
            kind: json.word("kind") ?? .other, name: json.text("name") ?? mcp.text("tool"), command: json.text("command"), cwd: json.text("cwd"),
            exitCode: json.int("exitCode"), isBackground: json.flag("background"), startedAt: json.date("startedAt", context),
            endedAt: json.date("endedAt", context),
            locations: json.objects("locations").compactMap { place in place.text("path").map { FileLocation(path: $0, line: place.int("line")) } },
            input: json.text("input"), outputTail: output.text("tail") ?? "", outputBytes: output.int("bytes") ?? 0,
            outputTruncated: output.flag("truncated"), files: json.objects("files").compactMap(fileChange), server: mcp.text("server"), review: review,
            made: json["made"] == nil ? nil : json.objects("made").compactMap(made))
    }

    /// A kind that this version does not know is a file: it can still be opened. An address that is not https is none.
    private static func made(_ json: [String: Any]) -> Made? {
        let path = json.text("path"), url = json.text("url").flatMap(URL.init).flatMap { $0.scheme == "https" ? $0 : nil }
        guard let name = json.text("name"), path != nil || url != nil else { return nil }
        return Made(json.word("kind") ?? .file, name: name, path: path, url: url)
    }

    private static func fileChange(_ json: [String: Any]) -> FileChange? {
        guard let path = json.text("path") else { return nil }
        return FileChange(path: path, oldPath: json.text("oldPath"), change: json.word("change") ?? .modify, additions: json.int("added") ?? 0,
                          deletions: json.int("removed") ?? 0, tooLarge: json.flag("tooLarge"), noDiff: json.flag("noDiff"))
    }

    private static func queueItem(_ json: [String: Any], context: WireContext) -> QueueItem? {
        guard let id = json.text("id") else { return nil }
        let content = json.objects("content"), texts = content.filter { $0.text("type") == "text" }
        return QueueItem(id: QueueItemID(id), turnID: json.id("turnId"), clientMessageID: json.text("messageId"),
                         text: texts.compactMap { $0.text("text") }.joined(separator: "\n"), isTruncated: texts.contains { $0.flag("truncated") },
                         attachments: attachments(content), createdAt: json.date("createdAt", context) ?? Date(timeIntervalSince1970: 0))
    }

    /// The blocks of a message that are not its text. A mention and an uploaded file are both `file` blocks: the app
    /// mentions paths relative to the session's folder, an upload has an absolute one.
    private static func attachments(_ blocks: [[String: Any]]) -> [Attachment] {
        blocks.enumerated().compactMap { index, block in
            let type = block.text("type"), path = block.text("path")
            if type == "text" { return nil }
            let kind: AttachmentKind = type == "image" ? .image : type == "file" && path?.hasPrefix("/") == false ? .mention : .file
            return Attachment(id: "\(index):\(path ?? "")", kind: kind, name: block.text("name") ?? path.map(Project.name(ofPath:)) ?? "Attachment", path: path,
                              mimeType: block.text("mime"), bytes: block.int("bytes"), width: block.int("width"), height: block.int("height"))
        }
    }

    private static func endReason(_ word: String) -> TurnEndReason {
        switch word {
        case "end_turn": .endTurn
        case "stopped": .stopped
        case "declined": .declined
        case "refusal": .refusal
        case "max_tokens": .maxTokens
        case "max_turn_requests": .maxTurnRequests
        case "error": .error
        case "agent_exited": .agentExited
        case "bridge_restarted": .bridgeRestarted
        default: .unknown
        }
    }
}

/// Reading JSON objects. A missing field, `null` and a value of another type are all "not there".
extension [String: Any] {
    func text(_ key: String) -> String? { self[key] as? String }
    func flag(_ key: String) -> Bool { self[key] as? Bool ?? false }
    func int(_ key: String) -> Int? { self[key] as? Int ?? number(key).flatMap { Int(exactly: $0.rounded()) } }
    func number(_ key: String) -> Double? { self[key] as? Double }
    func object(_ key: String) -> [String: Any]? { self[key] as? [String: Any] }
    func objects(_ key: String) -> [[String: Any]] { (self[key] as? [Any] ?? []).compactMap { $0 as? [String: Any] } }
    func id<Scope>(_ key: String) -> Identifier<Scope>? { text(key).map { Identifier($0) } }
    /// A word that the app spells the same way; nil for one it does not know.
    func word<Word: RawRepresentable>(_ key: String) -> Word? where Word.RawValue == String { text(key).flatMap { Word(rawValue: $0) } }
    /// A time of the bridge's clock (milliseconds since 1970), on the phone's clock.
    func date(_ key: String, _ context: WireContext) -> Date? {
        number(key).map { Date(timeIntervalSince1970: $0 / 1000 + context.clockOffset) }
    }
}
