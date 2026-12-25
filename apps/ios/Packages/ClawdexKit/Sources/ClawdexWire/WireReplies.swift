import ClawdexDomain
import Foundation

extension WireCodec {
    /// The answer to `call`, from the `result` of its frame or from the body of its HTTP answer (`Data`). Rules for
    /// `revisions`: the answers to `OpenSession` and `CreateSession` are cuts, so the session's revision is stored
    /// and the next event must follow it; `LeaveSession` forgets it; a row of `LoadSessions` whose `listRev` is
    /// lower than the one held is left out, every other row is recorded.
    static func reply<C: BridgeCall>(to call: C, result: Any?, context: WireContext, revisions: inout WireRevisions) throws -> C.Reply {
        if C.Reply.self == NoReply.self, let done = NoReply() as? C.Reply {
            if let leave = call as? LeaveSession { revisions.sessions[leave.session] = nil }
            return done
        }
        let value: Any?
        if let body = result as? Data {
            if call is UploadFile { value = uploadID(body) } else { value = body }
        } else {
            value = answer(to: call, result as? [String: Any] ?? [:], context: context, revisions: &revisions)
        }
        guard let reply = value as? C.Reply else { throw unreadable }
        return reply
    }

    /// The hello's answer, the context for everything that follows on this link, and the revisions of the rows it
    /// brought. `resume` is the cursor that was sent with the hello, `receivedAt` the phone's time when the answer
    /// arrived. Rule: `Hello.isNewInstance` is true when no cursor was sent or the bridge's process is another one
    /// than the cursor's.
    static func hello(_ result: [String: Any], resume: Cursor?, receivedAt: Date, base: URL,
                      token: String) throws -> (hello: Hello, context: WireContext, revisions: WireRevisions) {
        guard let bridge = result.object("bridge"), let id = bridge.text("id"), let instance = bridge.text("instanceId"),
              let index = result.object("sessions") else { throw BridgeError(.notABridge) }
        var context = WireContext(base: base, token: token, instanceID: instance)
        if let now = bridge.date("now", context) { context.clockOffset = receivedAt.timeIntervalSince(now) }

        let sizes = result.object("limits") ?? [:]
        var limits = BridgeLimits()
        limits.requestBytes = sizes.int("requestBytes") ?? limits.requestBytes
        limits.uploadBytes = sizes.int("uploadBytes") ?? limits.uploadBytes
        limits.fileBytes = sizes.int("fileBytes") ?? limits.fileBytes
        limits.pageItems = sizes.int("pageItems") ?? limits.pageItems
        limits.messageIDLifetime = sizes.number("messageIdTtlMs").map { $0 / 1000 } ?? limits.messageIDLifetime

        let info = BridgeInfo(
            bridgeID: id, instanceID: instance, version: bridge.text("version") ?? "", name: bridge.text("name") ?? "", root: bridge.text("root") ?? "/",
            allowsOutsideRoot: bridge.flag("allowOutsideRoot"),
            features: Set((result["features"] as? [String] ?? []).compactMap { BridgeFeature(rawValue: $0) }), limits: limits,
            defaultAgent: result.id("defaultAgentId"))
        var revisions = WireRevisions()
        let isDelta = index.text("mode") == "delta"
        let hello = Hello(
            bridge: info, agents: result.objects("agents").compactMap { agent($0, context: context) }, replacesIndex: !isDelta,
            sessions: rows(index, context: context, revisions: &revisions), removed: removed(index),
            nextPage: isDelta ? nil : index.text("nextCursor"), openRequests: requests(result, context: context),
            cursor: cursor(index.int("rev"), context: context), isNewInstance: resume?.fields[CursorField.instance] != instance)
        return (hello, context, revisions)
    }

    /// The rows of a hello, a page or a change of the index. A row older than the one held is left out.
    static func rows(_ json: [String: Any], context: WireContext, revisions: inout WireRevisions) -> [SessionSummary] {
        json.objects("sessions").compactMap { json in
            guard let row = summary(json, context: context) else { return nil }
            let rev = json.int("listRev") ?? 0
            if let held = revisions.rows[row.id], rev < held { return nil }
            revisions.rows[row.id] = rev
            return row
        }
    }

    static func removed(_ json: [String: Any]) -> [SessionID] { (json["removed"] as? [String] ?? []).map { SessionID($0) } }

    static func cursor(_ rev: Int?, context: WireContext) -> Cursor {
        Cursor([CursorField.instance: context.instanceID, CursorField.rev: String(rev ?? 0)])
    }

    private static let unreadable = BridgeError(.other, message: "The bridge's answer could not be read.")

    private static func uploadID(_ body: Data) -> UploadID? {
        (try? JSONSerialization.jsonObject(with: body) as? [String: Any])?.id("uploadId")
    }

    private static func requests(_ json: [String: Any], context: WireContext) -> [Request] {
        json.objects("requests").compactMap { request($0, context: context) }
    }

    /// The domain's value for an answer, or nil when something that must be there is missing.
    private static func answer(to call: any BridgeCall, _ json: [String: Any], context: WireContext, revisions: inout WireRevisions) -> Any? {
        switch call {
        case is OpenSession: return opening(json, context: context, revisions: &revisions)
        case is CreateSession:
            return opening(json, context: context, revisions: &revisions).map {
                SessionCreated(opening: $0, receipt: json.object("send").flatMap(receipt), duplicate: json.flag("duplicate"))
            }
        case is LoadEarlier:
            return FeedPage(turns: json.objects("turns").compactMap { turn($0, context: context) },
                            items: json.objects("items").compactMap { item($0, context: context) }, earlier: json.text("before"))
        case is LoadSessions: return SessionPage(sessions: rows(json, context: context, revisions: &revisions), nextPage: json.text("nextCursor"))
        case is ForkSession:
            return json.object("session").flatMap { summary($0, context: context) }.map { SessionCopied(summary: $0, duplicate: json.flag("duplicate")) }
        case is SendMessage: return receipt(json)
        case is StopTurn: return StopReceipt(isStopping: json.flag("stopped"))
        case is AnswerRequest:
            return json.object("request").flatMap { request($0, context: context) }.map { AnswerReceipt(applied: json.flag("applied"), request: $0) }
        case is EditQueue: return QueueReceipt(removed: json.flag("removed"))
        case is LoadControls: return SessionControls(options: options(json), commands: commands(json), startMode: json.object("start")?.text("mode"))
        case is LoadBody:
            return json.text("text").map {
                BodyChunk(text: $0, nextOffset: json.int("nextOffset"), totalBytes: json.int("bytes") ?? 0, droppedBytes: json.int("dropped") ?? 0,
                          tooLarge: json.flag("tooLarge"), hasLineNumbers: json["lineNumbers"] as? Bool ?? true)
            }
        case is ChangeAgent: return AgentReply(signIn: json.object("request").flatMap { request($0, context: context) })
        case is LoadBridgeStatus: return bridgeStatus(json, context: context)
        case is ListProjects:
            return json.objects("workspaces").compactMap { folder in
                folder.text("path").map { Project(path: $0, sessionCount: folder.int("sessions") ?? 0, lastActivityAt: folder.date("updatedAt", context)) }
            }
        case is ListFolder:
            return json.text("path").map { path in
                let folders = json.objects("entries").filter { $0.text("kind") == "directory" }
                return FolderListing(path: path, parent: json.text("parentPath"), entries: folders.compactMap { folder in
                    folder.text("path").map { FolderEntry(path: $0, name: folder.text("name") ?? Project.name(ofPath: $0), isRepository: folder.flag("isGitRepo")) }
                }, isTruncated: json.flag("truncated"))
            }
        case is SearchFiles:
            return json.objects("entries").compactMap { entry -> String? in
                guard let path = entry.text("path") else { return nil }
                return entry.text("kind") == "directory" && !path.hasSuffix("/") ? path + "/" : path
            }
        case is LoadChanges: return changeSet(json, context: context)
        case is LoadFileDiff: return json.text("diff").map { FileDiff(text: $0, tooLarge: json.flag("tooLarge")) }
        case is RunGit: return GitResult(ok: json.flag("ok"), output: gitWords(json))
        case is CloneRepository:
            return CloneResult(ok: json.flag("ok"), path: json.flag("ok") ? json.text("cwd") : nil, output: gitWords(json))
        case is ListBranches: return branches(json)
        case is Transcribe: return json.text("text")
        case is FindPreviews:
            return json.objects("suggestions").compactMap { server in
                server.text("targetUrl").map { PreviewSuggestion(targetURL: $0, name: server.text("label") ?? $0) }
            }
        case is OpenPreview: return preview(json, context: context)
        default: return nil
        }
    }

    /// The answer to `session.open` and `session.create`: a cut, so the next event of the session follows its `rev`.
    private static func opening(_ json: [String: Any], context: WireContext, revisions: inout WireRevisions) -> FeedOpening? {
        guard let session = json.object("session"), let summary = summary(session, context: context), let rev = json.int("rev") else { return nil }
        revisions.sessions[summary.id] = rev
        return FeedOpening(cursor: cursor(rev, context: context), replaces: json.text("mode") != "delta", summary: summary,
                           head: head(session, context: context), turns: json.objects("turns").compactMap { turn($0, context: context) },
                           items: json.objects("items").compactMap { item($0, context: context) }, requests: requests(json, context: context),
                           earlier: json.text("before"))
    }

    private static func receipt(_ json: [String: Any]) -> SendReceipt? {
        guard let turn = json.text("turnId") else { return nil }
        // After a word this version does not know, the phone keeps its row until the message arrives, as for a queued one.
        return SendReceipt(outcome: json.word("disposition") ?? .queued, turn: TurnID(turn), item: json.id("itemId"), queueItem: json.id("queueItemId"),
                           duplicate: json.flag("duplicate"))
    }

    private static func gitWords(_ json: [String: Any]) -> String {
        let errors = json.text("stderr") ?? ""
        return errors.isEmpty ? json.text("stdout") ?? "" : errors
    }

    /// A remote branch is left out when the folder has a local one of its name (`origin/main` beside `main`).
    private static func branches(_ json: [String: Any]) -> BranchList {
        let all = json.objects("branches").filter { $0.text("name") != nil }
        let local = all.filter { !$0.flag("remote") }.compactMap { $0.text("name") }, known = Set(local)
        let remote = all.filter { $0.flag("remote") }.compactMap { $0.text("name") }
            .filter { name in !known.contains(name.split(separator: "/", maxSplits: 1).last.map(String.init) ?? name) }
        return BranchList(current: json.text("current"), branches: local + remote, isTruncated: json.flag("truncated"))
    }

    /// The bridge names the preview's address as the phone reaches it, or as its operator set it. Only an address that
    /// means the computer itself gets the host the phone is connected to.
    private static func preview(_ json: [String: Any], context: WireContext) -> WebPreview? {
        guard let id = json.text("previewId"), let target = json.text("targetUrl"), let base = json.text("previewBaseUrl"),
              let path = json.text("bootstrapPath") else { return nil }
        let isLoopback = ["127.0.0.1", "localhost", "::1", "[::1]", "0.0.0.0"].contains(URLComponents(string: base)?.host ?? "")
        let url = isLoopback ? WireURL.preview(base: base, bootstrapPath: path, connectedTo: context.base) : URL(string: base + path)
        return url.map { WebPreview(id: id, targetURL: target, url: $0) }
    }
}
