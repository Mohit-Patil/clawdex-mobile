import ClawdexDomain
import Foundation

/// How a choice of a request card is drawn.
public enum ChoiceLook: String, Sendable, Equatable { case prominent, raised, destructive }

/// What a notification action may do.
public enum PushRules {
    /// The longest subject a notification shows whole (the bridge cuts its text at 180 characters).
    public static let wholeSubject = 180

    /// Whether the "Allow once" or "Reject" action of a notification may answer its request before the person has seen the
    /// card. All of these must hold, else the action only opens the session with the card in view:
    /// 1. notifications show text on this phone (`AppSettings.notifyShowsText`), so the command was on the notification;
    /// 2. the request is known, open and an approval (never a plan review, a question or a sign-in);
    /// 3. `optionID` is one of its options and that option allows once or rejects once;
    /// 4. its subject (`RequestRules.subject`) is one line of at most 180 characters, so nothing of it was cut.
    public static func mayAnswer(_ request: Request?, optionID: String?, showsText: Bool) -> Bool {
        guard showsText, let request, request.state == .open, case .approval = request.body, let optionID,
              let option = request.options.first(where: { $0.id == optionID }), option.kind == .allowOnce || option.kind == .rejectOnce else { return false }
        let subject = RequestRules.subject(request)
        return !subject.contains("\n") && subject.count <= wholeSubject
    }
}

/// The pure rules of request cards: order and look of choices, the tap guard, the words of a closed request.
public enum RequestRules {
    /// Seconds a card's buttons ignore taps after it arrives, so a tap aimed at the composer cannot approve.
    public static let tapGuard = 0.4
    /// A request card takes at most this share of the thread's height between the top bar and the keyboard or the
    /// bottom edge. What is taller scrolls inside the card, so the thread never disappears behind it.
    public static let cardShare = 0.7

    /// Order: allow once, allow always, other, reject once, reject always. Within a kind the agent's order is kept.
    public static func ordered(_ options: [RequestOption]) -> [RequestOption] {
        let rank: [OptionKind: Int] = [.allowOnce: 0, .allowAlways: 1, .other: 2, .rejectOnce: 3, .rejectAlways: 4]
        return options.enumerated().sorted { a, b in
            let (ra, rb) = (rank[a.element.kind] ?? 2, rank[b.element.kind] ?? 2)
            return ra == rb ? a.offset < b.offset : ra < rb
        }.map(\.element)
    }

    /// The look of a choice. The label is always the agent's text. The symbol is chosen by the view (UI spec 5.11).
    public static func look(_ kind: OptionKind) -> ChoiceLook {
        switch kind {
        case .allowOnce: .prominent
        case .allowAlways, .other: .raised
        case .rejectOnce, .rejectAlways: .destructive
        }
    }

    /// The upper-case line of a card.
    public static func eyebrow(_ request: Request) -> String {
        switch request.body {
        case .question: "QUESTION"
        case .planReview: "APPROVE A PLAN"
        case .signIn: "SIGN IN"
        case .unknown: "NEEDS YOU"
        case .approval(let detail, _):
            switch detail.toolKind {
            case .execute: "APPROVE A COMMAND"
            case .edit: "APPROVE AN EDIT"
            case .read, .search: "APPROVE ACCESS"
            case .fetch: "APPROVE WEB ACCESS"
            case .think, .agent, .mcp, .other: "APPROVE A TOOL"
            }
        }
    }

    /// The headline of a card. Every approval names the computer it acts on.
    public static func title(_ request: Request, agentName: String, computerName: String) -> String {
        switch request.body {
        case .question(let fields): return fields.first?.title ?? request.title
        case .planReview: return "\(agentName) has a plan and wants to start"
        case .signIn: return "Sign in to \(agentName)"
        case .unknown: return request.title
        case .approval(let detail, _):
            switch detail.toolKind {
            case .execute: return "\(agentName) wants to run this on \(computerName)"
            case .edit: return "\(agentName) wants to edit \(Wording.count(max(1, detail.paths.count), "file")) on \(computerName)"
            case .read, .search: return "\(agentName) wants to read \(detail.paths.count == 1 ? "a file" : "files") on \(computerName)"
            case .fetch: return "\(agentName) wants to open a web address from \(computerName)"
            case .think, .agent, .mcp, .other: return "\(agentName) wants to use a tool on \(computerName)"
            }
        }
    }

    /// What the card's mono box shows. Rule: the command; else the paths, one per line; else the request's title.
    public static func subject(_ request: Request) -> String {
        guard case .approval(let detail, _) = request.body else { return request.title }
        if let command = detail.command, !command.isEmpty { return command }
        return detail.paths.isEmpty ? request.title : detail.paths.joined(separator: "\n")
    }

    /// True once the guard time has passed.
    public static func acceptsTaps(arrivedAt: Date, now: Date) -> Bool { now.timeIntervalSince(arrivedAt) >= tapGuard }

    /// Device authentication is asked before an "always" choice when the setting is on.
    public static func needsDeviceAuth(_ kind: OptionKind, setting: Bool) -> Bool { setting && kind == .allowAlways }

    /// The row a closed request turns into, and whether it was allowed (nil: neither). First match wins:
    /// 1. not answered (withdrawn, expired) or no resolution -> "No longer needed";
    /// 2. answered by a client that is not this device -> "Answered on <client name>" ("another device" without a name);
    /// 3. answered by the agent or the bridge -> "Answered by the agent";
    /// 4. a question -> "Declined" or "Answered";
    /// 5. an allow choice -> "Approved: <subject>" with the subject cut to its first line; a reject choice -> "Rejected";
    ///    any other choice -> that choice's own name.
    public static func closedText(_ request: Request, thisDevice: String) -> (text: String, allowed: Bool?) {
        guard request.state == .answered, let resolution = request.resolution else { return ("No longer needed", nil) }
        let option = request.options.first { $0.id == resolution.optionID }
        let allowed: Bool? = switch option?.kind {
        case .allowOnce, .allowAlways: true
        case .rejectOnce, .rejectAlways: false
        default: nil
        }
        switch resolution.by {
        case .client where resolution.deviceID != thisDevice: return ("Answered on \(resolution.clientName ?? "another device")", allowed)
        case .agent, .bridge: return ("Answered by the agent", allowed)
        case .client: break
        }
        if request.isQuestion { return (resolution.declined ? "Declined" : "Answered", nil) }
        switch allowed {
        case true?:
            let line = subject(request).split(separator: "\n").first.map(String.init) ?? ""
            return (line.isEmpty ? "Approved" : "Approved: \(line)", true)
        case false?: return ("Rejected", false)
        case nil: return (option?.name ?? "Answered", nil)
        }
    }

    /// The last button of a question card, and the line under it. Rule by `Request.declineEndsTurn`: true -> "Decline"
    /// with "Ends the run"; false -> "Skip" (the agent goes on without the answer); unknown -> "Skip" with "May end the
    /// run". Both send `RequestChoice.decline`.
    public static func decline(_ request: Request) -> (label: String, caption: String?) {
        switch request.declineEndsTurn {
        case true?: ("Decline", "Ends the run")
        case false?: ("Skip", nil)
        case nil: ("Skip", "May end the run")
        }
    }

    /// What goes to the computer for a question. Rule: only fields that hold a value: a blank text and an empty list
    /// are left out. So an answer typed into a choice's "other" field is sent under that field's id alone, an option
    /// with a remark under both ids, and a field the person skipped not at all.
    public static func payload(_ answers: [String: AnswerValue]) -> [String: AnswerValue] {
        answers.filter { _, value in
            switch value {
            case .text(let text): !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            case .list(let values): !values.isEmpty
            case .number, .flag: true
            }
        }
    }

    /// "Send answer" is enabled when every required field has a value. Rules: a text counts when it is not blank, a list
    /// when it is not empty, a number or a switch always; a choice also counts when its "other" field holds text; a field
    /// that is another field's "other" field is never required by itself.
    public static func canSend(_ fields: [QuestionField], answers: [String: AnswerValue]) -> Bool {
        func filled(_ id: String?) -> Bool {
            guard let id, let value = answers[id] else { return false }
            switch value {
            case .text(let text): return !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            case .list(let values): return !values.isEmpty
            case .number, .flag: return true
            }
        }
        let others = Set(fields.compactMap(\.otherFieldID))
        return !fields.isEmpty && fields.allSatisfy { field in
            others.contains(field.id) || !field.isRequired || filled(field.id) || filled(field.otherFieldID)
        }
    }
}
