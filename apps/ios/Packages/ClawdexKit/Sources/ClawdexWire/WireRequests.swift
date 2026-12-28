import ClawdexDomain
import Foundation

extension WireCodec {
    /// The params of the hello: the protocol numbers this app speaks (`WireLimits.protocolRange`), who it is, and
    /// with a cursor the place to resume from. A JSON object as UTF-8 bytes.
    static func helloParams(client: WireClient, resume: Cursor?) -> Data {
        var params: [String: Any] = [
            "protocol": ["min": WireLimits.protocolRange.lowerBound, "max": WireLimits.protocolRange.upperBound],
            "client": ["name": client.name, "version": client.version, "platform": "ios", "deviceId": client.deviceID],
            // Packed frames (`Unpacker`), and of a session's detail only what changed (`WireRevisions.details`).
            "accepts": ["deflate", "patch"],
        ]
        if let instance = resume?.fields[CursorField.instance] {
            var place: [String: Any] = ["instanceId": instance]
            place["listRev"] = resume?.fields[CursorField.rev].flatMap { Int($0) }
            params["resume"] = place
        }
        return data(params)
    }

    /// What `call` sends: the method of `WireMethods.table` that fits its case, with its params, or the HTTP request
    /// of an upload or a file. Throws `.unsupported` for a call the codec does not know. A session's cursor is sent
    /// only to the bridge process that made it (`WireContext.instanceID`).
    static func outgoing<C: BridgeCall>(_ call: C, context: WireContext) throws -> WireOutgoing {
        switch call {
        case let upload as UploadFile:
            // The name may hold any letter, and a header may not.
            let name = upload.name.addingPercentEncoding(withAllowedCharacters: plainCharacters) ?? "upload"
            return .http(try http("POST", WireURL.uploadPath, context: context, headers: [
                "Content-Type": upload.mimeType.isEmpty ? "application/octet-stream" : upload.mimeType, "X-Upload-Id": upload.id.rawValue, "X-File-Name": name,
            ], body: upload.data))
        case let file as FetchFile:
            var query = ["path": file.path], headers: [String: String] = [:]
            query["maxPixel"] = file.maxPixel.map(String.init)
            headers["If-None-Match"] = file.tag
            return .http(try http("GET", WireURL.filePath, query: query, context: context, headers: headers))
        default:
            let (method, params) = try frame(call, context: context)
            return .frame(method: method, params: data(params))
        }
    }

    private static func frame(_ call: any BridgeCall, context: WireContext) throws -> (String, [String: Any]) {
        switch call {
        case let call as OpenSession:
            var params: [String: Any] = ["sessionId": call.session.rawValue, "limit": 60]
            if let have = call.have?.fields, have[CursorField.instance] == context.instanceID, let rev = have[CursorField.rev].flatMap({ Int($0) }) {
                var place: [String: Any] = ["rev": rev]
                place["firstItemId"] = call.oldest?.rawValue
                params["have"] = place
            }
            return ("session.open", params)
        case let call as LeaveSession: return ("session.leave", ["sessionId": call.session.rawValue])
        case let call as LoadEarlier: return ("session.history", ["sessionId": call.session.rawValue, "before": call.page, "limit": call.limit])
        case let call as LoadSessions:
            var params: [String: Any] = ["limit": call.limit, "archived": call.archived]
            params["cursor"] = call.page
            params["query"] = call.query
            if call.refresh { params["refresh"] = true }
            return ("sessions.list", params)
        case let call as CreateSession:
            var params: [String: Any] = ["createId": call.clientSessionID, "agentId": call.agent.rawValue, "cwd": call.cwd]
            if !call.options.isEmpty { params["options"] = call.options.mapValues(json) }
            if let first = call.first { params["message"] = ["messageId": first.clientMessageID, "content": try content(first)] as [String: Any] }
            return ("session.create", params)
        case let call as ForkSession: return ("session.fork", ["sessionId": call.session.rawValue, "createId": call.clientSessionID])
        case let call as SendMessage:
            var params: [String: Any] = ["sessionId": call.session.rawValue, "messageId": call.message.clientMessageID,
                                         "content": try content(call.message), "delivery": call.intent.rawValue]
            if call.force { params["force"] = true }
            return ("session.send", params)
        case let call as StopTurn: return ("session.stop", ["sessionId": call.session.rawValue])
        case let call as AnswerRequest:
            var params: [String: Any] = ["requestId": call.request.rawValue]
            switch call.choice {
            case .option(let id): params["optionId"] = id
            case .answers(let answers): params["answers"] = try answers.mapValues(json)
            case .decline: params["action"] = "decline"
            case .cancel: params["action"] = "cancel"
            }
            return ("request.resolve", params)
        case let call as EditQueue:
            var params: [String: Any] = ["sessionId": call.session.rawValue]
            switch call.edit {
            case .remove(let id): (params["op"], params["queueItemId"]) = ("remove", id.rawValue)
            case .steer(let id): (params["op"], params["queueItemId"]) = ("steer", id.rawValue)
            case .resume: params["op"] = "resume"
            case .clear: params["op"] = "clear"
            }
            return ("queue.update", params)
        case let call as ChangeSession:
            let session = call.session.rawValue
            return switch call.change {
            case .rename(let title): ("session.rename", ["sessionId": session, "title": title])
            case .archive(let archived): ("session.archive", ["sessionId": session, "archived": archived])
            case .option(let id, let value): ("session.setOption", ["sessionId": session, "optionId": id, "value": json(value)])
            }
        case let call as DeleteSession: return ("session.delete", ["sessionId": call.session.rawValue])
        case let call as ReleaseSession: return ("session.release", ["sessionId": call.session.rawValue])
        // Without a time: the bridge takes its own, and the two clocks may differ.
        case let call as MarkSeen: return ("session.seen", ["sessionId": call.session.rawValue])
        case let call as LoadControls: return ("agents.options", ["agentId": call.agent.rawValue, "cwd": call.cwd])
        case let call as TrustFolder: return ("agents.trustFolder", ["agentId": call.agent.rawValue, "cwd": call.cwd])
        case let call as LoadBody:
            var params: [String: Any] = ["sessionId": call.session.rawValue, "itemId": call.item.rawValue, "offset": call.offset, "limit": call.limit]
            switch call.part {
            case .text: params["part"] = "text"
            case .output: params["part"] = "output"
            case .input: params["part"] = "input"
            case .diff(let path): (params["part"], params["path"]) = ("diff", path)
            }
            return ("item.read", params)
        case let call as SetPresence:
            var params: [String: Any] = ["foreground": call.active]
            params["calm"] = call.savesData
            return ("client.setState", params)
        case let call as ChangeAgent:
            let agent = call.agent.rawValue
            return switch call.action {
            case .refresh: ("agents.list", ["refresh": true])
            case .signIn(let method): ("agents.signIn", ["agentId": agent, "methodId": method])
            case .signOut: ("agents.signOut", ["agentId": agent])
            case .restart: ("agents.restart", ["agentId": agent])
            }
        case is LoadBridgeStatus: return ("bridge.status", [:])
        case let call as ChangeBridge: return (call.action == .update ? "bridge.update" : "bridge.restart", [:])
        case let call as ListProjects: return ("workspaces.list", ["limit": call.limit])
        case let call as ListFolder:
            var params: [String: Any] = ["includeHidden": false, "directoriesOnly": true]
            params["path"] = call.path
            return ("fs.list", params)
        case let call as SearchFiles: return ("fs.search", ["cwd": call.cwd, "query": call.query, "limit": call.limit])
        case let call as LoadChanges: return ("git.status", ["cwd": call.cwd])
        case let call as LoadFileDiff: return ("git.diff", ["cwd": call.cwd, "path": call.path, "staged": call.staged])
        case let call as RunGit:
            let cwd = call.cwd
            return switch call.action {
            case .stage(let path): ("git.stage", ["cwd": cwd, "path": path])
            case .unstage(let path): ("git.unstage", ["cwd": cwd, "path": path])
            case .stageAll: ("git.stageAll", ["cwd": cwd])
            case .unstageAll: ("git.unstageAll", ["cwd": cwd])
            case .commit(let message): ("git.commit", ["cwd": cwd, "message": message])
            case .push: ("git.push", ["cwd": cwd])
            case .pull: ("git.pull", ["cwd": cwd])
            case .fetch: ("git.fetch", ["cwd": cwd])
            case .switchBranch(let branch): ("git.switch", ["cwd": cwd, "branch": branch])
            case .discard(let path): ("git.restore", ["cwd": cwd, "path": path])
            }
        case let call as CloneRepository:
            var params: [String: Any] = ["url": call.url, "directoryName": call.name]
            params["parentPath"] = call.parent
            return ("git.clone", params)
        case let call as ListBranches: return ("git.branches", ["cwd": call.cwd])
        case let call as RegisterPush:
            guard let token = call.token else { return ("push.unregister", ["deviceId": call.deviceID]) }
            return ("push.register", [
                "deviceId": call.deviceID, "provider": "expo", "token": token, "name": call.deviceName,
                "events": ["finished": call.results, "failed": call.results, "approval": call.requests, "question": call.requests],
                "detail": call.showsText ? "full" : "minimal",
            ])
        case let call as Transcribe: return ("voice.transcribe", ["uploadId": call.audio.rawValue])
        case is FindPreviews: return ("preview.discover", [:])
        case let call as OpenPreview: return ("preview.create", ["targetUrl": call.targetURL])
        case let call as ClosePreview: return ("preview.close", ["previewId": call.id])
        default: throw BridgeError(.unsupported)
        }
    }

    /// The blocks of a message: its files, then its text. A file from the phone that was never uploaded stops the
    /// message; it is not left out silently.
    private static func content(_ message: OutgoingMessage) throws -> [[String: Any]] {
        var blocks = try message.attachments.map { file -> [String: Any] in
            if let upload = file.upload { return ["type": "upload", "uploadId": upload.rawValue] }
            guard let path = file.path else { throw BridgeError(.uploadNotFound) }
            return file.kind == .image ? ["type": "image", "path": path] : ["type": "file", "path": path, "name": file.name]
        }
        if !message.text.isEmpty || blocks.isEmpty { blocks.append(["type": "text", "text": message.text]) }
        return blocks
    }

    private static func json(_ value: OptionValue) -> Any {
        switch value {
        case .text(let text): text
        case .flag(let flag): flag
        }
    }

    private static func json(_ value: AnswerValue) throws -> Any {
        switch value {
        case .text(let text): return text
        case .list(let list): return list
        case .flag(let flag): return flag
        case .number(let number):
            // JSON has no such number, and writing one ends the app.
            guard number.isFinite else { throw BridgeError(.invalidAnswer) }
            return number
        }
    }

    private static func data(_ params: [String: Any]) -> Data {
        // Every value above is a string, a finite number, a flag, or a list or object of them.
        (try? JSONSerialization.data(withJSONObject: params, options: [.sortedKeys, .withoutEscapingSlashes])) ?? Data("{}".utf8)
    }

    private static let plainCharacters = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")

    private static func http(_ method: String, _ path: String, query: [String: String] = [:], context: WireContext, headers: [String: String] = [:],
                             body: Data? = nil) throws -> WireRequest {
        guard let url = WireURL.http(for: context.base, path: path, query: query) else { throw BridgeError(.notABridge) }
        return WireRequest(method: method, url: url, headers: headers.merging(["Authorization": "Bearer \(context.token)"]) { $1 }, body: body)
    }
}
