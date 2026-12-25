import Foundation

/// The bridge's verdict on an agent's program. `.stopped` is healthy: the process starts on first use.
public enum AgentState: String, Sendable, Codable, CaseIterable {
    case checking, notInstalled, unsupportedVersion, adapterMissing, disabled, stopped, starting, ready, signedOut, crashed, unresponsive
    /// A state this app version does not know. Treated as not ready.
    case unknown
}

/// The one thing that gets an agent working again.
public enum AgentFix: Sendable, Codable, Equatable {
    /// Shown in a mono box with a copy button: it has to be run on the computer.
    case command(label: String, command: String)
    case signIn(label: String)
    case restart(label: String)
}

/// Why an agent cannot be used right now, with the fix when the bridge knows one.
public struct AgentProblem: Sendable, Codable, Equatable {
    public var code: BridgeError.Code
    /// The bridge's sentence. Shown as it is.
    public var message: String
    public var fix: AgentFix?
    public init(code: BridgeError.Code, message: String, fix: AgentFix? = nil) {
        self.code = code
        self.message = message
        self.fix = fix
    }
}

/// How a sign-in is carried out.
public enum SignInKind: String, Sendable, Codable { case deviceCode, browser, terminal, apiKey, other }

/// One way to sign in that an agent offers. `fromPhone` false: it can only be done on the computer.
public struct SignInMethod: Hashable, Sendable, Codable, Identifiable {
    public var id: String
    /// The agent's own name for the method.
    public var name: String
    public var kind: SignInKind
    /// True: `ChangeAgent(.signIn)` can finish it from the phone. False: `command` has to be run on the computer.
    public var fromPhone: Bool
    public var command: String?
    public init(id: String, name: String, kind: SignInKind, fromPhone: Bool, command: String? = nil) {
        self.id = id
        self.name = name
        self.kind = kind
        self.fromPhone = fromPhone
        self.command = command
    }
}

/// Whether an agent is signed in, as far as the bridge can tell.
public enum AuthState: String, Sendable, Codable { case signedIn, signedOut, unknown }

/// A usage limit the agent reports, for the computer's page.
public struct AgentQuota: Hashable, Sendable, Codable, Identifiable {
    public var id: String
    public var name: String
    /// 0 to 100.
    public var usedPercent: Double
    public var resetsAt: Date?
    public init(id: String, name: String, usedPercent: Double, resetsAt: Date? = nil) {
        self.id = id
        self.name = name
        self.usedPercent = usedPercent
        self.resetsAt = resetsAt
    }
}

/// What stands for an agent on a tile: a bundled one-colour mark, or two letters when the app has no mark for it.
public struct AgentBadge: Sendable, Equatable {
    /// The marks in the app's `Assets.xcassets/Agents`. A hosted test checks that every picture is there.
    public static let bundledMarks: Set<String> = ["codex", "opencode", "claude", "cursor"]
    /// The name of the picture. Nil: draw the letters.
    public var mark: String?
    public var monogram: String

    /// Rule: the letters are the first two letters of the name, first upper case, second lower case.
    public init(iconKey: String, name: String) {
        mark = Self.bundledMarks.contains(iconKey) ? iconKey : nil
        let letters = name.filter(\.isLetter).prefix(2)
        monogram = letters.first.map { String($0).uppercased() + letters.dropFirst().lowercased() } ?? "?"
    }
}

/// A coding agent on a computer: its state, version, account and sign-in methods.
public struct Agent: Sendable, Codable, Equatable, Identifiable {
    public var id: AgentID
    /// Used in every sentence that names the agent.
    public var name: String
    /// Which mark the tile shows (`AgentBadge.bundledMarks`). Any other word, such as `generic`, shows two letters.
    public var iconKey: String
    public var state: AgentState
    /// Present when the agent cannot be used now.
    public var problem: AgentProblem?
    public var version: String?
    /// True for agents that were not tested end to end: the tile carries the pill "Experimental".
    public var isExperimental: Bool
    public var auth: AuthState
    /// A short label of the account. Never an email address.
    public var account: String?
    public var signInMethods: [SignInMethod]
    public var canSteer: Bool
    public var canFork: Bool
    public var canAttachImages: Bool
    public var canSignOut: Bool
    /// False: this agent cannot delete a session. Delete is then not offered; Archive always is.
    public var canDelete: Bool
    /// The mode the bridge gives new sessions of this agent when the phone names none. Nil: the agent's own default.
    public var defaultModeID: String?
    public var quota: [AgentQuota]
    /// False until this bridge instance has read the agent's session list. Until then the index lacks this agent's
    /// sessions, and that says nothing about whether they exist.
    public var isListed: Bool

    public init(id: AgentID, name: String, iconKey: String = "generic", state: AgentState = .ready, problem: AgentProblem? = nil, version: String? = nil,
                isExperimental: Bool = false, auth: AuthState = .signedIn, account: String? = nil, signInMethods: [SignInMethod] = [],
                canSteer: Bool = false, canFork: Bool = false, canAttachImages: Bool = true, canSignOut: Bool = false,
                canDelete: Bool = true, defaultModeID: String? = nil, quota: [AgentQuota] = [], isListed: Bool = true) {
        self.id = id
        self.name = name
        self.iconKey = iconKey
        self.state = state
        self.problem = problem
        self.version = version
        self.isExperimental = isExperimental
        self.auth = auth
        self.account = account
        self.signInMethods = signInMethods
        self.canSteer = canSteer
        self.canFork = canFork
        self.canAttachImages = canAttachImages
        self.canSignOut = canSignOut
        self.canDelete = canDelete
        self.defaultModeID = defaultModeID
        self.quota = quota
        self.isListed = isListed
    }

    /// Offered in New session. Rule: `ready`, `stopped` or `starting`.
    public var isUsable: Bool { state == .ready || state == .stopped || state == .starting }
    /// The bridge is still reading this agent's sessions: an empty index then means "loading", not "no sessions".
    /// Rule: not listed yet, and the agent can be asked (`isUsable`, or still `checking`).
    public var isListing: Bool { !isListed && (isUsable || state == .checking) }

    public var badge: AgentBadge { AgentBadge(iconKey: iconKey, name: name) }
}
