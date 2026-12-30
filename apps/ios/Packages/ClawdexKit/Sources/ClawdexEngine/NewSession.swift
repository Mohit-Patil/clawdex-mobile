import ClawdexDomain
import Foundation

/// What the person picked in New session. Nil: what was used last, or what the computer suggests (`NewSessionForm`).
public struct NewSessionChoice: Equatable, Sendable {
    public private(set) var computer: ComputerID?
    public private(set) var agent: AgentID?
    public var cwd: String?
    /// The agent's options changed under "Options…", the mode among them. They hold for this one session.
    public var options: [String: OptionValue] = [:]
    public init(computer: ComputerID? = nil, cwd: String? = nil) {
        self.computer = computer
        self.cwd = cwd
    }

    /// Another computer has other folders and other agents.
    public mutating func pick(_ computer: ComputerID) { if computer != self.computer { self = NewSessionChoice(computer: computer) } }
    /// Another agent has other options.
    public mutating func pick(_ agent: AgentID) {
        if agent != self.agent { options = [:] }
        self.agent = agent
    }
}

/// New session as it is shown and as it will be sent: one value, so that a session starts with what the person saw.
@MainActor public struct NewSessionForm {
    public let store: ComputerStore
    public let agent: Agent?
    public let cwd: String?
    /// The agent's options in this folder. Nil until the computer named them once.
    public let controls: SessionControls?
    /// Shown as chosen, by option id: the agent's own values, what was chosen last, the mode, and what was picked here.
    public let values: [String: OptionValue]
    /// The mode the session starts in. Nil: the agent chooses, or nobody knows yet.
    public let mode: OptionChoice?
    /// What the person set for new sessions, when the mode shown stands in for it.
    private let missing: AccessTier?
    /// Why the computer did not name the options for this agent and folder.
    private let failure: FailureCopy?

    /// Rules, first match wins. Computer: the pick, the one used last, the first that is online, the first. Agent: the pick, the one used last, the
    /// bridge's default, the first that can be used, the first. Folder: the pick, the newest project, the first pinned folder, where the bridge
    /// starts. Options: the pick, what was chosen last as far as the agent still offers it, the agent's own value; the mode is
    /// `SessionControls.initialMode` unless it was picked. Nil without a computer. `failure`: what `loadControls` last answered for this agent and folder.
    public init?(_ choice: NewSessionChoice, in model: AppModel, failure: FailureCopy? = nil) {
        let settings = model.settings.value
        let known = [choice.computer, settings.lastComputer].compactMap { $0 }.compactMap(model.computer).first
        guard let store = known ?? model.computers.first(where: \.isOnline) ?? model.computers.first else { return nil }
        self.store = store
        let ids = [choice.agent, settings.lastAgent, store.bridge?.defaultAgent].compactMap { $0 }
        let agent = ids.compactMap(store.agent).first ?? store.agents.first(where: \.isUsable) ?? store.agents.first
        let cwd = choice.cwd ?? NewSessionRules.projects(of: store).first ?? settings.pinnedFolders.first ?? store.bridge?.root
        self.agent = agent
        self.cwd = cwd
        self.failure = store.isOnline ? failure : nil
        var controls: SessionControls?
        if let agent, let cwd { controls = store.controls(agent: agent.id, cwd: cwd) }
        self.controls = controls

        var values: [String: OptionValue] = [:]
        let last = agent.flatMap { settings.lastOptions[AppSettings.optionsKey(store.id, $0.id)] } ?? [:]
        for option in controls?.options ?? [] where option.category != .mode {
            values[option.id] = [choice.options[option.id], last[option.id]].compactMap { $0 }.first { NewSessionRules.offers(option, $0) } ?? option.value
        }
        var mode: OptionChoice?, missing: AccessTier?
        if let option = controls?.option(.mode) {
            let picked = choice.options[option.id].flatMap { value in option.choices.first { .text($0.value) == value } }
            mode = picked ?? controls?.initialMode(phoneChoice: settings.newSessionAccess)
            if picked == nil, mode?.access != settings.newSessionAccess { missing = settings.newSessionAccess }
            if let mode { values[option.id] = .text(mode.value) }
        }
        self.values = values
        self.mode = mode
        self.missing = missing
    }

    // MARK: - What it shows

    private var agentName: String { agent?.name ?? "The agent" }
    private var computer: String { store.computer.name }

    /// Model and effort by the agent's own names: "Atlas Medium", "Medium".
    public var details: [String] {
        [OptionCategory.model, .effort].compactMap { category in
            guard let option = controls?.option(category), case .text(let value)? = values[option.id] else { return nil }
            return option.choices.first { $0.value == value }?.name
        }
    }
    /// The second line of the Agent row waits for the computer.
    public var isLoading: Bool { store.isOnline && agent?.isUsable == true && controls == nil && failure == nil && cwd != nil }
    /// In place of the details, while nobody can name them.
    public var laterNote: String? { !store.isOnline && controls == nil ? "Options load when \(computer) is back" : nil }
    /// Under the card: how the session starts when it is not what the person set, or not known. `isWarning`: in `attention`.
    public var modeNote: (text: String, isWarning: Bool)? {
        guard let controls, agent?.isUsable == true else { return nil }
        guard let mode else { return ("\(agentName) chooses the mode when the session starts.", false) }
        guard let missing, controls.option(.mode) != nil else { return nil }
        return ("\(agentName) has no \(NewSessionRules.name(of: missing)) mode. This session starts in \(mode.name).", true)
    }

    /// What the line under the card says or offers.
    public enum Footer: Equatable, Sendable {
        /// Whose account the agent runs with.
        case account(String)
        case noAgent(String)
        /// The agent cannot be used: the button that opens what helps. Nil: nothing helps but waiting.
        case agent(button: String?)
        /// The computer refused this folder or did not name the options.
        case failure(FailureCopy)
    }
    public var footer: Footer {
        guard let agent else { return .noAgent("No agent is ready on \(computer).") }
        if !agent.isUsable { return .agent(button: store.isOnline ? NewSessionRules.help(agent, computer: computer) : nil) }
        if let failure, blocks { return .failure(failure) }
        return .account("\(agent.name) runs on \(computer) with the account that is signed in there.")
    }
    /// Under the composer while the computer cannot be reached.
    public var offlineNote: String? { store.isOnline ? nil : "The session starts when \(computer) is back." }
    public var placeholder: String { "What should \(agentName) do\(cwd.map { " in \(Project.name(ofPath: $0))" } ?? "")?" }

    // MARK: - What it sends

    /// A refused folder stops the session. Any other failure does so only while the options are unknown.
    private var blocks: Bool { failure.map { $0.action == .trustFolder || $0.action == .chooseFolder || controls == nil } ?? false }

    /// Nil: this cannot start. Rules: the agent can be used, the folder was not refused, and while the computer is online its options are known.
    /// The plan carries the mode and every option that differs from the agent's own value; an option the person left alone stays the agent's.
    public var plan: NewSessionPlan? {
        guard let agent, agent.isUsable, let cwd, !blocks, controls != nil || !store.isOnline else { return nil }
        var options: [String: OptionValue] = [:]
        for option in controls?.options ?? [] where option.category == .mode ? mode != nil : values[option.id] != option.value { options[option.id] = values[option.id] }
        return NewSessionPlan(agent: agent.id, cwd: cwd, options: options, modeShown: controls != nil)
    }

    /// The choice of an option, as the next session of this agent on this computer shows it. The mode is not kept.
    public func remember(_ id: String, _ value: OptionValue, in settings: inout AppSettings) {
        guard let agent, let option = controls?.options.first(where: { $0.id == id }), option.category != .mode else { return }
        settings.lastOptions[AppSettings.optionsKey(store.id, agent.id), default: [:]][id] = value
    }
}

public enum NewSessionRules {
    /// How many folders the chips show.
    public static let recentFolders = 8
    /// How many folders can be pinned.
    public static let pinnedFolders = 8

    /// The computer's folders with sessions, newest first. Before it named them, those of the sessions this phone holds.
    @MainActor static func projects(of store: ComputerStore) -> [String] {
        let listed = store.projects.sorted { ($0.lastActivityAt ?? .distantPast) > ($1.lastActivityAt ?? .distantPast) }.map(\.path)
        return listed.isEmpty ? unique(store.sessions.sorted { $0.lastActivityAt > $1.lastActivityAt }.map(\.cwd)) : listed
    }

    /// The chips under "Recent projects": pinned folders, then the newest ones, 8 in all. A chosen folder that is not among them leads.
    @MainActor public static func recent(on store: ComputerStore, pinned: [String], chosen: String?) -> [String] {
        let found = Array(unique(pinned + projects(of: store)).prefix(recentFolders))
        guard let chosen, !found.contains(chosen) else { return found }
        return [chosen] + found.prefix(recentFolders - 1)
    }

    /// Pins a folder in front of the others, or unpins it. The oldest pin drops out above 8.
    public static func togglingPin(_ path: String, in pinned: [String]) -> [String] {
        pinned.contains(path) ? pinned.filter { $0 != path } : Array(([path] + pinned).prefix(pinnedFolders))
    }

    static func offers(_ option: SessionOption, _ value: OptionValue) -> Bool {
        switch value {
        case .flag: option.isSwitch
        case .text(let text): option.choices.contains { $0.value == text }
        }
    }

    /// The kinds of mode, as Settings names them.
    public static func name(of tier: AccessTier) -> String {
        switch tier {
        case .ask: "Ask first"
        case .auto: "Auto"
        case .full: "Full access"
        case .plan: "Plan"
        case .unknown: "such"
        }
    }

    /// Whether the agent menu lets an agent be chosen. A signed-out one too: the sheet then offers its sign-in.
    public static func canPick(_ agent: Agent) -> Bool { agent.isUsable || agent.state == .signedOut }

    /// Why an agent cannot be used, in two or three words. Nil: it can.
    public static func state(_ agent: Agent) -> String? {
        switch agent.state {
        case .ready, .stopped, .starting: nil
        case .checking: "Checking…"
        case .notInstalled: "Not installed"
        case .unsupportedVersion: "Too old for Clawdex"
        case .adapterMissing: "Needs a helper"
        case .disabled: "Turned off"
        case .signedOut: "Needs sign-in"
        case .crashed: "Stopped unexpectedly"
        case .unresponsive: "Not answering"
        case .unknown: "Not ready"
        }
    }

    /// The button that opens what gets the agent working again.
    static func help(_ agent: Agent, computer: String) -> String? {
        switch agent.state {
        case .ready, .stopped, .starting, .checking: nil
        case .signedOut: "Sign in to \(agent.name) on \(computer)"
        case .crashed, .unresponsive: "Restart \(agent.name)"
        case .notInstalled, .adapterMissing: "How to install \(agent.name)"
        case .unsupportedVersion: "How to update \(agent.name)"
        case .disabled, .unknown: "What \(agent.name) needs"
        }
    }

    /// "Connected · Tailscale": the state and the network of the address used last.
    public static func connection(_ link: LinkState, network: NetworkKind?) -> String {
        guard link.isOnline else { if case .connecting = link { return "Connecting…" } else { return "Offline" } }
        switch network {
        case .tailscale?: return "Connected · Tailscale"
        case .local?: return "Connected · Local network"
        case .other?, nil: return "Connected"
        }
    }

    /// "3 on studio-mac in the last day".
    public static func elsewhere(_ count: Int, computer: String) -> String { "\(count) on \(computer) in the last day" }

    /// The folder name Git would give a clone: the last part of the address without ".git".
    public static func folderName(ofRepository address: String) -> String {
        let last = address.trimmingCharacters(in: .whitespaces).split { $0 == "/" || $0 == ":" }.last.map(String.init) ?? ""
        return last.hasSuffix(".git") ? String(last.dropLast(4)) : last
    }

    public static func cloneTarget(_ parent: String?, _ name: String) -> String {
        let folder = parent.map(ThreadRules.shortPath) ?? "~"
        return "Will clone into \(folder.hasSuffix("/") ? folder : folder + "/")\(name)"
    }

    public static func cutFolders(_ shown: Int) -> String { "Only the first \(shown) folders are listed." }

    private static func unique(_ paths: [String]) -> [String] {
        var seen = Set<String>()
        return paths.filter { seen.insert($0).inserted }
    }
}

/// What the editor of saved prompts keeps.
public enum PromptRules {
    public static let titleLength = 80
    public static let textLength = 4_000

    /// Nil: both fields are empty, there is nothing to save. An empty title takes the first line of the text.
    public static func prompt(id: String, title: String, text: String) -> SavedPrompt? {
        let text = String(text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(textLength))
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = title.isEmpty ? text.split(separator: "\n").first.map(String.init) ?? "" : title
        return name.isEmpty ? nil : SavedPrompt(id: id, title: String(name.prefix(titleLength)), text: text)
    }
}
