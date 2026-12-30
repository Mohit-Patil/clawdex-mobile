import ClawdexDomain
import Foundation

// What answers and events share besides a session's objects, read from the contract's JSON. Each returns nil when
// the object lacks what identifies it.
extension WireCodec {
    /// An approval, plan review, question or sign-in; a kind this version does not know keeps its options.
    static func request(_ json: [String: Any], context: WireContext) -> Request? {
        guard let id = json.text("id") else { return nil }
        return Request(
            id: RequestID(id), sessionID: json.id("sessionId"), agentID: AgentID(json.text("agentId") ?? ""), turnID: json.id("turnId"),
            aboutItem: json.id("aboutItemId"), title: json.text("title") ?? "", body: requestBody(json),
            // A state this version does not know is not open: no buttons.
            state: json.word("state") ?? .withdrawn, createdAt: json.date("createdAt", context) ?? Date(timeIntervalSince1970: 0),
            resolvedAt: json.date("resolvedAt", context),
            resolution: json.object("resolution").map { resolution in
                let client = resolution.object("client") ?? [:]
                return RequestResolution(by: resolution.word("by") ?? .client, clientName: client.text("name"), deviceID: client.text("deviceId"),
                                         optionID: resolution.text("optionId"), declined: ["decline", "cancel"].contains(resolution.text("action")))
            },
            declineEndsTurn: json["declineEndsTurn"] as? Bool)
    }

    static func agent(_ json: [String: Any], context: WireContext) -> Agent? {
        guard let id = json.text("id") else { return nil }
        let auth = json.object("auth") ?? [:], can = json.object("can") ?? [:]
        return Agent(
            id: AgentID(id), name: json.text("name") ?? id, iconKey: json.text("iconKey") ?? "generic", state: json.word("state") ?? .unknown,
            problem: json.object("problem").map {
                AgentProblem(code: errorCode($0.text("code") ?? ""), message: $0.text("message") ?? "", fix: $0.object("action").flatMap(fix))
            },
            version: json.text("version"), isExperimental: json.flag("experimental"), auth: auth.word("state") ?? .unknown, account: auth.text("account"),
            signInMethods: auth.objects("methods").compactMap { method in
                guard let id = method.text("id") else { return nil }
                return SignInMethod(id: id, name: method.text("label") ?? id, kind: method.word("kind") ?? .other, fromPhone: method.flag("fromPhone"),
                                    command: method.text("command"))
            },
            canSteer: can.flag("steer"), canFork: can.flag("fork"), canAttachImages: can.flag("images"), canSignOut: can.flag("signOut"),
            canDelete: can.flag("delete"), defaultModeID: json.object("defaults")?.text("mode"),
            quota: json.objects("quota").compactMap { quota in
                guard let id = quota.text("id"), let used = quota.number("usedPercent") else { return nil }
                return AgentQuota(id: id, name: quota.text("label") ?? id, usedPercent: used, resetsAt: quota.date("resetsAt", context))
            },
            isListed: json.int("listedAt") != nil)
    }

    /// Version, update state and "shutting down", from `bridge.status` and `bridge.changed`.
    static func bridgeStatus(_ json: [String: Any], context: WireContext) -> BridgeStatus? {
        guard let version = json.text("version") else { return nil }
        let job = json.object("update") ?? [:]
        return BridgeStatus(version: version, latestVersion: json.text("latestVersion"), updateAvailable: json.flag("updateAvailable"),
                            canUpdate: json.flag("canUpdate"), canRestart: json.flag("canRestart"), job: job.word("state"), jobMessage: job.text("message"),
                            isShuttingDown: json.flag("shuttingDown"))
    }

    /// Git's status of a folder, from `git.status` and `git.changed`.
    static func changeSet(_ json: [String: Any], context: WireContext) -> ChangeSet? {
        guard let cwd = json.text("cwd") else { return nil }
        let files = json.objects("files").compactMap { file -> ChangedFile? in
            guard let path = file.text("path") else { return nil }
            let isUntracked = file.flag("untracked")
            return ChangedFile(path: path, oldPath: file.text("originalPath"), change: isUntracked ? .add : fileChangeKind(file),
                               additions: file.int("added") ?? 0, deletions: file.int("removed") ?? 0, isStaged: file.flag("staged"),
                               isUnstaged: file.flag("unstaged") || isUntracked, isUntracked: isUntracked)
        }
        var total = files.count
        if json.flag("truncated") {
            // The bridge counts a file with staged and unstaged changes twice.
            let counts = json.object("counts") ?? [:]
            let counted = ["staged", "unstaged", "untracked"].reduce(0) { $0 + (counts.int($1) ?? 0) }
            total = max(total + 1, counted - files.count { $0.isStaged && $0.isUnstaged })
        }
        return ChangeSet(cwd: cwd, branch: json.text("branch"), files: files, ahead: json.int("ahead") ?? 0, behind: json.int("behind") ?? 0,
                         upstream: json.text("upstream"), hasRemote: json.flag("hasRemote"), isDetached: json.flag("detached"), total: total,
                         topLevel: json.text("topLevel"))
    }

    /// The error object of a frame or of an HTTP answer, as the app's error: code, the bridge's sentence, whether it
    /// can be tried again and when, the fix it names, and for an untrusted folder the folder and its files. Codes
    /// with no case of their own: a method or feature the bridge lacks, a disabled terminal and a command that is
    /// not allowed are `.unsupported`; params the bridge rejects and a call before the hello are `.invalid`; an
    /// unknown code is `.other` and keeps the bridge's sentence.
    static func error(_ json: [String: Any], context: WireContext) -> BridgeError {
        // A frame has its details under `data`, an HTTP answer has them beside the sentence.
        let data = json.object("data") ?? json
        let word = data.text("code") ?? ""
        var code = errorCode(word)
        if word == "protocol_unsupported" { code = data.text("side") == "app_too_old" ? .appTooOld : .bridgeTooOld }
        let wait = data.number("retryAfterMs").map { Date(timeIntervalSinceNow: $0 / 1000) }
        return BridgeError(code, message: json.text("message") ?? "", retryable: data.flag("retryable"), retryAt: data.date("retryAt", context) ?? wait,
                           fix: data.object("action").flatMap(fix),
                           untrusted: code == .folderUntrusted ? data.text("root").map { UntrustedFolder(root: $0, files: data["files"] as? [String] ?? []) } : nil)
    }

    /// The app's code for an error word of the contract, wherever the word stands: an error, an agent's problem, a failed run.
    static func errorCode(_ word: String) -> BridgeError.Code {
        switch word {
        case "method_not_found", "not_supported", "terminal_disabled", "command_not_allowed": .unsupported
        case "invalid_params", "invalid_request", "hello_required": .invalid
        case "not_found": .notFound
        case "folder_untrusted": .folderUntrusted
        case "cursor_expired": .cursorExpired
        case "turn_running": .turnRunning
        case "session_gone": .sessionGone
        case "session_open_elsewhere": .sessionOpenElsewhere
        case "session_active_elsewhere": .sessionActiveElsewhere
        case "agent_not_installed": .agentNotInstalled
        case "agent_unsupported_version": .agentUnsupportedVersion
        case "agent_adapter_missing": .agentAdapterMissing
        case "agent_disabled": .agentDisabled
        case "agent_signed_out": .agentSignedOut
        case "agent_crashed": .agentCrashed
        case "agent_unresponsive": .agentUnresponsive
        case "agent_error": .agentError
        case "quota_exceeded": .quotaExceeded
        case "option_rejected": .optionRejected
        case "option_unknown": .optionUnknown
        case "invalid_answer": .invalidAnswer
        case "cwd_invalid": .cwdInvalid
        case "path_outside_root": .pathOutsideRoot
        case "path_not_found": .pathNotFound
        case "not_a_git_repo": .notAGitRepo
        case "too_large": .tooLarge
        case "timeout": .timeout
        case "upload_not_found": .uploadNotFound
        case "transcription_unavailable": .transcriptionUnavailable
        case "bridge_shutting_down": .shuttingDown
        case "internal": .internalError
        case "refused": .refused
        case "output_limit": .outputLimit
        case "request_limit": .requestLimit
        case "provider_error": .providerError
        case "bridge_restarted": .bridgeRestarted
        default: .other
        }
    }

    private static func fix(_ json: [String: Any]) -> AgentFix? {
        let label = json.text("label") ?? ""
        return switch json.text("kind") {
        case "command": json.text("command").map { .command(label: label, command: $0) }
        case "signIn": .signIn(label: label)
        case "restart": .restart(label: label)
        default: nil
        }
    }

    private static func requestBody(_ json: [String: Any]) -> RequestBody {
        let detail = json.object("detail") ?? [:]
        let options = json.objects("options").compactMap { option -> RequestOption? in
            guard let id = option.text("optionId") else { return nil }
            let kind: OptionKind = switch option.text("kind") {
            case "allow_once": .allowOnce
            case "allow_always": .allowAlways
            case "reject_once": .rejectOnce
            case "reject_always": .rejectAlways
            default: .other
            }
            return RequestOption(id: id, name: option.text("name") ?? id, kind: kind, endsTurn: option.flag("endsTurn"))
        }
        switch json.text("kind") {
        case "approval":
            return .approval(ApprovalDetail(toolKind: detail.word("toolKind") ?? .other, command: detail.text("command"), cwd: detail.text("cwd"),
                                            paths: detail["paths"] as? [String] ?? []), options: options)
        case "planReview": return .planReview(options: options)
        case "question":
            let fields = json.objects("fields")
            // A field that must be answered and that this version cannot draw: the person answers on the computer.
            if fields.contains(where: { $0.flag("required") && ($0.word("type") as QuestionFieldKind?) == nil }) { return .unknown(options: []) }
            return .question(fields: fields.compactMap(questionField))
        case "signIn":
            // The contract allows only https here; the page opens in the browser.
            let url = json.text("url").flatMap { URL(string: $0) }.flatMap { $0.scheme?.lowercased() == "https" ? $0 : nil }
            return .signIn(url: url, code: json.text("code"), message: json.text("message"))
        default: return .unknown(options: options)
        }
    }

    private static func questionField(_ json: [String: Any]) -> QuestionField? {
        guard let id = json.text("id") else { return nil }
        let kind: QuestionFieldKind = json.word("type") ?? .text
        let value: AnswerValue? = switch kind {
        case .choice, .text: json.text("default").map { .text($0) }
        case .multi: (json["default"] as? [String]).map { .list($0) }
        case .number: json.number("default").map { .number($0) }
        case .boolean: (json["default"] as? Bool).map { .flag($0) }
        }
        let options = json.objects("options").compactMap { option in
            option.text("value").map { QuestionOption(value: $0, title: option.text("label") ?? $0, detail: option.text("description")) }
        }
        return QuestionField(id: id, title: json.text("label") ?? "", detail: json.text("description"), kind: kind, options: options,
                             isRequired: json.flag("required"), defaultValue: value, isSecret: json.flag("secret"), otherFieldID: json.text("otherFieldId"))
    }

    /// From Git's two letters: the index, then the working tree. The working tree has the last word on a deletion.
    private static func fileChangeKind(_ file: [String: Any]) -> FileChangeKind {
        let index = file.text("indexStatus"), tree = file.text("worktreeStatus")
        if index == "U" || tree == "U" { return .modify }
        if tree == "D" { return .delete }
        if index == "R" || tree == "R" { return .rename }
        if index == "A" || index == "C" || tree == "A" { return .add }
        return index == "D" ? .delete : .modify
    }
}
