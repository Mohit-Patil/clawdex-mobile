import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedActionWork {
    /// The open requests of the last look, to notice one that is new.
    var known: Set<RequestID> = []
    /// The request `answerFailure` is about.
    var failed: RequestID?
    /// Kept until a copy was made: a try after a lost answer gets the same copy, not a second one.
    var copyID: String?
    /// Patches on their way, by `patchKey`, so two readers of one patch make one call.
    var reading: [String: Task<FileDiff?, Never>] = [:]
}

/// What a person does in a thread besides sending: stopping, answering, the queue, copies, and reading what was cut.
extension SessionFeed {
    /// "Try again" on a failed run: sends the message that started `turn` again, as a new message with a new id.
    /// Returns the sentence to show when there is no such message on the phone any more.
    @discardableResult public func tryAgain(_ turn: TurnID) async -> String? {
        let started = state.turns.first { $0.id == turn }?.clientMessageID
        func first(_ matches: (Item, UserMessage) -> Bool) -> Item? {
            state.items.first { item in if case .user(let user) = item.content { matches(item, user) } else { false } }
        }
        let message = first { started != nil && $1.clientMessageID == started } ?? first { item, _ in item.turnID == turn }
        guard let message, case .user(let user) = message.content else { return Wording.startIsGone }
        var text = message.text
        if message.isTruncated || state.incomplete.contains(message.id) {
            guard let whole = await fullText(of: message.id, part: .text) else { return sentence(for: BridgeError(isOnline ? .other : .offline)) }
            text = whole.text
        }
        var attachments: [DraftAttachment] = []
        for file in user.attachments {
            var draft = DraftAttachment(id: file.id, kind: file.kind, name: file.name, path: file.path)
            if file.kind != .mention {
                // A message carries bytes: they are read back from the computer and go out as a new upload.
                guard let path = file.path, let data = await computer?.file(path) else { return sentence(for: BridgeError(isOnline ? .uploadNotFound : .offline)) }
                draft = DraftAttachment(id: newID(), kind: file.kind, name: file.name, mimeType: file.mimeType ?? "application/octet-stream", data: data)
            }
            attachments.append(draft)
        }
        return await submit(text, attachments, .auto)
    }

    /// Stops the running turn. Safe to repeat. Returns the sentence to show when the call failed.
    @discardableResult public func stop() async -> String? { await failure(of: StopTurn(session: ref.session)) }

    /// Answers a request. Needs the link: an answer is never queued. The card closes when the bridge confirms; when
    /// another device was first, the closed row says who answered.
    public func answer(_ request: RequestID, _ choice: RequestChoice) async {
        guard answering == nil, let computer, let asked = openRequests.first(where: { $0.id == request }) else { return }
        answerFailure = nil
        actionWork.failed = request
        guard isOnline else { return answerFailure = sentence(for: BridgeError(.offline)) }
        answering = request
        defer { if answering == request { answering = nil } }
        if case .option(let id) = choice, let option = asked.options.first(where: { $0.id == id }),
           RequestRules.needsDeviceAuth(option.kind, setting: settings().confirmAlwaysWithDeviceAuth) {
            guard await computer.env?.deviceAuth?.confirm(reason: Wording.confirmAlways(agent: agentName)) == true, openRequests.contains(where: { $0.id == request }) else { return }
        }
        var choice = choice
        if case .answers(let values) = choice { choice = .answers(RequestRules.payload(values)) }
        do {
            _ = try await computer.call(AnswerRequest(request: request, choice: choice))
            // Closed by this answer or by an earlier one: the card leaves, and the item event brings the closed row.
            if openRequests.contains(where: { $0.id == request }) { computer.replaceRequests(of: ref.session, with: openRequests.filter { $0.id != request }) }
        } catch {
            if openRequests.contains(where: { $0.id == request }) { answerFailure = sentence(for: error) }
        }
    }

    /// The computer's open requests changed, or the thread came on screen (the store and `appear()` call this).
    /// Rule: the oldest open request of this session gets `arrivedAt[id] = now` once, which starts its tap guard
    /// (`RequestRules.acceptsTaps`); a request that is no longer open loses its entry, and `answering` and
    /// `answerFailure` are cleared when they were about it. A request that opens while the thread is on screen
    /// is seen (`markSeen()`).
    package func requestsChanged() {
        let open = openRequests, ids = Set(open.map(\.id))
        var arrived = arrivedAt.filter { ids.contains($0.key) }
        if let oldest = open.first, arrived[oldest.id] == nil { arrived[oldest.id] = computer?.env?.now() ?? Date() }
        if arrived != arrivedAt { arrivedAt = arrived }
        if answerFailure != nil, let id = actionWork.failed, !ids.contains(id) { answerFailure = nil }
        if let id = answering, !ids.contains(id) { answering = nil }
        let isNew = !ids.isSubset(of: actionWork.known)
        actionWork.known = ids
        if isNew, isOnScreen { Task { await markSeen() } }
    }

    /// Remove a queued message, send it now, send the held queue, or clear it. "Edit" on a queued message is
    /// `AppModel.editQueued`. Returns the sentence to show when the call failed.
    @discardableResult public func editQueue(_ edit: QueueEdit) async -> String? { await failure(of: EditQueue(session: ref.session, edit: edit)) }

    /// "Continue in a copy": `ForkSession` with a new client id; the copy joins the index (`ComputerStore.adopt`) and
    /// its address is returned, so the caller can open it. On failure the sentence to show, with `load` unchanged.
    public func fork() async -> (copy: SessionRef?, failure: String?) {
        let id = actionWork.copyID ?? newID()
        actionWork.copyID = id
        do {
            guard let computer else { throw BridgeError(.offline) }
            let copied = try await computer.call(ForkSession(session: ref.session, clientSessionID: id))
            actionWork.copyID = nil
            return (computer.adopt(copied), nil)
        } catch {
            return (nil, sentence(for: error))
        }
    }

    /// "Hand back to the terminal". Returns the sentence to show when it failed.
    @discardableResult public func release() async -> String? { await failure(of: ReleaseSession(session: ref.session)) }

    /// Reads the folder's branches into `branches`.
    public func loadBranches() async {
        if let list = try? await computer?.call(ListBranches(cwd: summary.cwd)) { branches = list }
    }

    /// The whole text of a truncated message, a tool's whole output or input, or one file's patch.
    public func fullText(of item: ItemID, part: BodyPart) async -> BodyChunk? {
        // A step that is over does not change, and an edit that comes again with other files has another name.
        let name = self.item(item).flatMap { SessionFeed.bodyName($0, part, session: ref.session) }
        if let name, let saved = await computer?.kept(name), let whole = try? Storage.decoder().decode(BodyChunk.self, from: saved) { return whole }
        guard let computer, var whole = try? await computer.call(LoadBody(session: ref.session, item: item, part: part)) else { return nil }
        var offset = 0
        while let next = whole.nextOffset, next > offset {
            offset = next
            guard let more = try? await computer.call(LoadBody(session: ref.session, item: item, part: part, offset: next)) else { return nil }
            whole.text += more.text
            whole.nextOffset = more.nextOffset
        }
        if part == .text { keep(whole.text, of: item) }
        if let name, let data = try? Storage.encoder().encode(whole) { await computer.keep(data, as: name) }
        return whole
    }

    /// Under what name the phone keeps a text that was read. Nil for one that is not kept: the text of a message is in the saved chat.
    private static func bodyName(_ item: Item, _ part: BodyPart, session: SessionID) -> String? {
        guard case .tool(let tool) = item.content, item.status != .running, item.status != .pending else { return nil }
        return switch part {
        case .text: nil
        case .output: "output \(session) \(item.id) \(tool.outputBytes)"
        case .input: "input \(session) \(item.id)"
        case .diff(let path): tool.files.first { $0.path == path }.map { "diff \(session) \(item.id) \($0.additions)/\($0.deletions) \(path)" }
        }
    }

    /// A message that was read whole is shown whole from now on.
    private func keep(_ text: String, of id: ItemID) {
        guard let index = state.items.firstIndex(where: { $0.id == id }), text.utf8.count >= state.items[index].text.utf8.count else { return }
        state.items[index].text = text
        state.items[index].isTruncated = false
        state.incomplete.remove(id)
        live[id] = nil
        rederive()
    }

    /// The patch of one file of an edit step, from what was read before or from the computer. Nil when it cannot be read now.
    public func patch(of item: ItemID, path: String) async -> FileDiff? {
        let key = SessionFeed.patchKey(item, path)
        if let held = patches[key] { return held }
        if let reading = actionWork.reading[key] { return await reading.value }
        let reading = Task { () -> FileDiff? in
            guard let chunk = await fullText(of: item, part: .diff(path: path)) else { return nil }
            return FileDiff(text: chunk.text, tooLarge: chunk.tooLarge, hasLineNumbers: chunk.hasLineNumbers)
        }
        actionWork.reading[key] = reading
        let diff = await reading.value
        actionWork.reading[key] = nil
        if let diff { patches[key] = diff }
        return diff
    }

    private func newID() -> String { computer?.env?.newID() ?? UUID().uuidString.lowercased() }

    private var agentName: String { computer?.agent(summary.agentID)?.name ?? "The agent" }

    private func sentence(for error: any Error) -> String {
        Wording.failure(error as? BridgeError ?? BridgeError(.other), agent: agentName,
                        computer: computer?.computer.name ?? "the computer").text
    }

    /// Sends a call whose answer changes nothing here: what it did arrives as an event.
    private func failure(of call: some BridgeCall) async -> String? {
        do {
            guard let computer else { throw BridgeError(.offline) }
            _ = try await computer.call(call)
            return nil
        } catch {
            return sentence(for: error)
        }
    }
}
