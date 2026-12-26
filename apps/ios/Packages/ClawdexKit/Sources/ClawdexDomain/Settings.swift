import Foundation

/// Light, dark, or as the system says.
public enum Appearance: String, Sendable, Codable, CaseIterable { case system, dark, light }

/// The size of code and diff text.
public enum CodeSize: String, Sendable, Codable, CaseIterable {
    case followsSystem, small, medium, large
    /// Added to the three mono type roles on top of Dynamic Type.
    public var pointOffset: Double {
        switch self {
        case .small: -1
        case .followsSystem: 0
        case .medium: 1
        case .large: 2
        }
    }
}

/// Whether the steps of a finished run start folded or open.
public enum StepsDefault: String, Sendable, Codable, CaseIterable { case folded, open }

/// settings.json, version 1. Unknown keys are ignored and missing keys take the default, so older and newer builds can share the file.
public struct AppSettings: Sendable, Codable, Equatable {
    public var version = 1
    public var appearance = Appearance.system
    public var codeSize = CodeSize.followsSystem
    /// What new sessions started on this phone begin with. Nil (the default): each agent starts the way the computer
    /// says (`SessionControls.startMode`). `.ask`, `.auto` or `.full`: the agent's mode of that tier is preselected
    /// (`SessionControls.initialMode`). Set in Settings, or by the one question on the Import screen.
    public var newSessionAccess: AccessTier?
    public var confirmAlwaysWithDeviceAuth = false
    public var notifyRequests = true
    public var notifyResults = true
    /// False: notifications carry only the agent's name and the folder, never a command or reply text.
    public var notifyShowsText = true
    /// True once the notifications question (UI spec 6.27) was shown. It is shown once.
    public var askedForNotifications = false
    public var steps = StepsDefault.folded
    public var showReasoning = false
    public var wrapCode = false
    /// Home leaves out the sessions that were started in a terminal or another program (`HomeSections.build`).
    public var onlyStartedHere = false
    /// Seconds the app has been in front, for the one review prompt after 600 s.
    public var foregroundSeconds: Double = 0
    public var reviewAskedAt: Date?
    /// Folder paths the person pinned, newest first, at most 8. They lead the "Recent projects" chips.
    public var pinnedFolders: [String] = []
    /// The computer New session starts on, when it is still paired.
    public var lastComputer: ComputerID?
    public var lastAgent: AgentID?
    /// The options the person last chose for an agent on a computer, by `optionsKey`: option id to value. New session
    /// shows them as chosen. The mode is never kept here: it comes from `newSessionAccess`.
    public var lastOptions: [String: [String: OptionValue]] = [:]

    public init() {}

    /// The key of `lastOptions`.
    public static func optionsKey(_ computer: ComputerID, _ agent: AgentID) -> String { "\(computer.rawValue)/\(agent.rawValue)" }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        func value<T: Decodable>(_ key: CodingKeys, _ fallback: T) -> T { (try? c.decodeIfPresent(T.self, forKey: key)) ?? fallback }
        version = value(.version, 1)
        appearance = value(.appearance, .system)
        codeSize = value(.codeSize, .followsSystem)
        newSessionAccess = (try? c.decodeIfPresent(AccessTier.self, forKey: .newSessionAccess)).flatMap { tier in
            tier == .ask || tier == .auto || tier == .full ? tier : nil
        }
        confirmAlwaysWithDeviceAuth = value(.confirmAlwaysWithDeviceAuth, false)
        notifyRequests = value(.notifyRequests, true)
        notifyResults = value(.notifyResults, true)
        notifyShowsText = value(.notifyShowsText, true)
        askedForNotifications = value(.askedForNotifications, false)
        steps = value(.steps, .folded)
        showReasoning = value(.showReasoning, false)
        wrapCode = value(.wrapCode, false)
        onlyStartedHere = value(.onlyStartedHere, false)
        foregroundSeconds = value(.foregroundSeconds, 0)
        reviewAskedAt = try? c.decodeIfPresent(Date.self, forKey: .reviewAskedAt)
        pinnedFolders = value(.pinnedFolders, [])
        lastComputer = try? c.decodeIfPresent(ComputerID.self, forKey: .lastComputer)
        lastAgent = try? c.decodeIfPresent(AgentID.self, forKey: .lastAgent)
        lastOptions = value(.lastOptions, [:])
    }
}

/// A saved prompt. The first three show under "Start with" in New session.
public struct SavedPrompt: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var text: String
    public init(id: String, title: String, text: String) {
        self.id = id
        self.title = title
        self.text = text
    }
    /// What a fresh install starts with. The ids match the old app's seeds, so an import never doubles them.
    public static let seeds = [
        SavedPrompt(id: "seed-2", title: "Review my uncommitted changes", text: "Review the uncommitted changes for correctness, security, and edge cases. List concrete issues with file and line references, then propose fixes."),
        SavedPrompt(id: "seed-1", title: "Run the tests and fix what fails", text: "Run the full test suite. If anything fails, diagnose the root cause and fix it, then re-run the tests to confirm they pass."),
        SavedPrompt(id: "seed-3", title: "Explain this codebase", text: "Give me a concise tour of this codebase: the entry points, the main modules, how they fit together, and where the core business logic lives."),
        SavedPrompt(id: "seed-4", title: "Write a commit message", text: "Write a clear conventional-commit message for the currently staged changes. Keep the subject under 72 characters and summarize the why in the body."),
    ]
}

/// What a scanned code or an opened link turned out to be.
public enum PairingScan: Sendable, Hashable {
    case offer(PairingOffer)
    /// The code a bridge prints when it has no address a phone can use: the pairing key alone. The by-hand form opens
    /// with the key filled in and asks for the address.
    case keyOnly(token: String)

    /// The offer, when the code carried an address.
    public var offer: PairingOffer? { if case .offer(let offer) = self { offer } else { nil } }
}

/// What a QR code, a link or the by-hand form asks to pair with. Nothing connects until the person confirms it.
public struct PairingOffer: Sendable, Hashable {
    /// Where the offer came from.
    public enum Source: String, Sendable { case qr, link, manual }
    public var url: URL
    public var token: String
    public var name: String?
    public var source: Source
    public init(url: URL, token: String, name: String? = nil, source: Source) {
        self.url = url
        self.token = token
        self.name = name
        self.source = source
    }
    /// "Pairing key ends in 4f2a". Rule: the last four characters; the whole key is never shown.
    public var tokenEnding: String { String(token.suffix(4)) }
    /// Rule: 100.64.0.0/10 or a `.ts.net` host is Tailscale; 10/8, 172.16/12, 192.168/16, 169.254/16, `.local` and `localhost` are local; else other.
    public var network: NetworkKind { PairingOffer.network(ofHost: url.host ?? "") }

    /// The kind of network a host name is on.
    public static func network(ofHost host: String) -> NetworkKind {
        let lower = host.lowercased()
        if lower.hasSuffix(".ts.net") { return .tailscale }
        if lower == "localhost" || lower.hasSuffix(".local") { return .local }
        let parts = lower.split(separator: ".").compactMap { Int($0) }
        guard parts.count == 4 else { return .other }
        switch (parts[0], parts[1]) {
        case (100, 64...127): return .tailscale
        case (10, _), (192, 168), (169, 254), (127, _): return .local
        case (172, 16...31): return .local
        default: return .other
        }
    }
}
