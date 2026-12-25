import Foundation

/// The kind decides the look of a choice, never its label. The label is the agent's text, unchanged.
public enum OptionKind: String, Sendable, Codable { case allowOnce, allowAlways, rejectOnce, rejectAlways, other }

/// One answer an agent offers for a request. The order is the agent's.
public struct RequestOption: Sendable, Codable, Equatable, Identifiable {
    /// The agent's id of the option. Sent back unchanged.
    public var id: String
    public var name: String
    public var kind: OptionKind
    /// True when choosing this option also ends the run. The card says "Ends the run" under such a choice.
    public var endsTurn: Bool
    public init(id: String, name: String, kind: OptionKind, endsTurn: Bool = false) {
        self.id = id
        self.name = name
        self.kind = kind
        self.endsTurn = endsTurn
    }
}

/// What an approval is about. All fields may be missing: the card then shows the request's title alone.
public struct ApprovalDetail: Sendable, Codable, Equatable {
    public var toolKind: ToolKind
    public var command: String?
    public var cwd: String?
    public var paths: [String]
    public init(toolKind: ToolKind = .other, command: String? = nil, cwd: String? = nil, paths: [String] = []) {
        self.toolKind = toolKind
        self.command = command
        self.cwd = cwd
        self.paths = paths
    }
}

/// The kind of input a question asks for.
public enum QuestionFieldKind: String, Sendable, Codable { case choice, multi, text, number, boolean }

/// One choice of a question.
public struct QuestionOption: Sendable, Codable, Equatable, Identifiable {
    public var id: String { value }
    public var value: String
    public var title: String
    public var detail: String?
    public init(value: String, title: String, detail: String? = nil) {
        self.value = value
        self.title = title
        self.detail = detail
    }
}

/// A value of an answer, typed as its field says.
public enum AnswerValue: Sendable, Codable, Equatable {
    case text(String)
    case list([String])
    case number(Double)
    case flag(Bool)
}

/// One question of a question request.
public struct QuestionField: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var detail: String?
    public var kind: QuestionFieldKind
    public var options: [QuestionOption]
    public var isRequired: Bool
    public var defaultValue: AnswerValue?
    /// Typed into a secure field and never shown in the timeline.
    public var isSecret: Bool
    /// For a choice that has an "Other" entry: the id of the free-text field that goes with it. That field is drawn
    /// inside this one, not as a field of its own.
    public var otherFieldID: String?
    public init(id: String, title: String, detail: String? = nil, kind: QuestionFieldKind, options: [QuestionOption] = [], isRequired: Bool = true,
                defaultValue: AnswerValue? = nil, isSecret: Bool = false, otherFieldID: String? = nil) {
        self.id = id
        self.title = title
        self.detail = detail
        self.kind = kind
        self.options = options
        self.isRequired = isRequired
        self.defaultValue = defaultValue
        self.isSecret = isSecret
        self.otherFieldID = otherFieldID
    }
}

/// What a request asks for: an approval, a plan review, answers to questions, or a sign-in.
public enum RequestBody: Sendable, Codable, Equatable {
    /// `options` are the agent's own, complete and in the agent's order.
    case approval(ApprovalDetail, options: [RequestOption])
    /// The agent wants to act on a plan. The plan's Markdown is the text of the item `Request.aboutItem` (`Plan.markdown`).
    case planReview(options: [RequestOption])
    case question(fields: [QuestionField])
    /// A sign-in started from the phone: the page to open, the code to type there, the agent's sentence.
    case signIn(url: URL?, code: String?, message: String?)
    /// A kind this app version does not know. With options it is drawn like an approval; without, the card says
    /// "Answer this on the computer".
    case unknown(options: [RequestOption])
}

/// `.withdrawn`: the agent took it back, or the run was stopped. `.expired`: the agent's process ended.
public enum RequestState: String, Sendable, Codable { case open, answered, withdrawn, expired }

/// Who closed a request and how. The text for it is made by `RequestRules.closedText`.
public struct RequestResolution: Sendable, Codable, Equatable {
    /// Who closed it: a client (this phone or another), the agent, or the bridge.
    public enum Actor: String, Sendable, Codable { case client, agent, bridge }
    public var by: Actor
    /// For `.client`: the name and the device id of the client that answered ("Answered on dev-laptop").
    public var clientName: String?
    public var deviceID: String?
    /// The chosen option of an approval or plan review.
    public var optionID: String?
    /// True when a question was declined or dismissed.
    public var declined: Bool
    public init(by: Actor, clientName: String? = nil, deviceID: String? = nil, optionID: String? = nil, declined: Bool = false) {
        self.by = by
        self.clientName = clientName
        self.deviceID = deviceID
        self.optionID = optionID
        self.declined = declined
    }
}

/// Something an agent waits on the person for. Lives on the bridge until answered; never queued on the phone.
/// Replaced whole by id. A request that is not open is never replaced by one that is.
public struct Request: Sendable, Codable, Equatable, Identifiable {
    public var id: RequestID
    /// Missing for a sign-in.
    public var sessionID: SessionID?
    public var agentID: AgentID
    public var turnID: TurnID?
    /// The item the request is about: the tool item of an approval (an edit approval reads its files and patches from it),
    /// the plan item of a plan review. The card works without it: the item may not be on the phone.
    public var aboutItem: ItemID?
    /// One line: the command, the file, or the question.
    public var title: String
    public var body: RequestBody
    public var state: RequestState
    public var createdAt: Date
    public var resolvedAt: Date?
    public var resolution: RequestResolution?
    /// For a question: true when declining it ends the run, false when the agent goes on without the answer, nil when
    /// the bridge does not know. The card's last button follows it (`RequestRules.decline`).
    public var declineEndsTurn: Bool?

    public init(id: RequestID, sessionID: SessionID? = nil, agentID: AgentID, turnID: TurnID? = nil, aboutItem: ItemID? = nil, title: String,
                body: RequestBody, state: RequestState = .open, createdAt: Date, resolvedAt: Date? = nil,
                resolution: RequestResolution? = nil, declineEndsTurn: Bool? = nil) {
        self.id = id
        self.sessionID = sessionID
        self.agentID = agentID
        self.turnID = turnID
        self.aboutItem = aboutItem
        self.title = title
        self.body = body
        self.state = state
        self.createdAt = createdAt
        self.resolvedAt = resolvedAt
        self.resolution = resolution
        self.declineEndsTurn = declineEndsTurn
    }

    public var isQuestion: Bool { if case .question = body { true } else { false } }
    public var isSignIn: Bool { if case .signIn = body { true } else { false } }
    /// The options of an approval, a plan review or an unknown kind.
    public var options: [RequestOption] {
        switch body {
        case .approval(_, let options), .planReview(let options), .unknown(let options): options
        case .question, .signIn: []
        }
    }
}

/// The person's answer to a request.
public enum RequestChoice: Sendable, Codable, Equatable {
    case option(id: String)
    /// Field id to value.
    case answers([String: AnswerValue])
    /// A question the person will not answer. The agent is told so; `Request.declineEndsTurn` says what it does then.
    case decline
    /// Dismisses a sign-in.
    case cancel
}
