import ClawdexDomain
import Foundation

/// The colour a line about a computer or an agent takes. `off`: a hollow dot.
public enum StateTone: Sendable, Equatable { case good, attention, failed, off }

/// What a row of the Agents group says, and its one control.
public struct AgentLine: Sendable, Equatable {
    public enum Control: Sendable, Equatable { case none, busy, signIn, how, details }
    /// The first words, in the colour of `tone`. The rest follows after a middle dot.
    public var lead: String?
    public var tone: StateTone
    public var rest: [String]
    public var control: Control
}

/// The words of the Computers tab (UI spec 6.9 and 6.10).
public enum ComputerRules {
    /// "Connected · Tailscale", "Offline · last seen 9:36". `lastSeen`: the clock time of the last contact, when there was one.
    public static func state(_ link: LinkState, network: NetworkKind?, lastSeen: String?) -> (text: String, tone: StateTone) {
        switch link {
        case .online: (NewSessionRules.connection(link, network: network), .good)
        case .idle, .connecting: ("Connecting…", .attention)
        case .blocked(.bridgeTooOld): ("Needs a bridge update", .attention)
        case .blocked(.unauthorized): ("Pairing no longer valid", .failed)
        case .blocked(.appTooOld): ("Needs a newer Clawdex", .attention)
        case .blocked(.bridgeHasNoToken): ("Has no pairing key", .attention)
        case .waiting, .blocked: (lastSeen.map { "Offline · last seen \($0)" } ?? "Offline", .off)
        }
    }

    /// The address that answered last. The connection tries it first.
    public static func current(_ computer: Computer) -> Endpoint? {
        computer.endpoints.enumerated().max { ($0.element.lastConnectedAt ?? .distantPast, -$0.offset) < ($1.element.lastConnectedAt ?? .distantPast, -$1.offset) }?.element
    }

    /// Host, port and path of an address, without the scheme: "100.101.102.103:8787". `https` stays, because it says more.
    public static func address(_ url: URL) -> String {
        let text = url.absoluteString
        return text.hasPrefix("http://") ? String(text.dropFirst(7)) : text
    }

    /// Why the last try failed, for the five checks on the page of a computer that is not connected.
    public static func failure(_ link: LinkState) -> LinkFailure? {
        switch link {
        case .waiting(_, let cause), .blocked(let cause): cause
        case .idle, .connecting, .online: nil
        }
    }

    /// The line under the five checks: when the next try comes, or that it is the person's turn.
    public static func nextTry(_ link: LinkState, isRetrying: Bool, now: Date) -> String {
        switch link {
        case .waiting(.distantFuture, _): "Trying again when this phone is online."
        case .waiting(let date, _) where !isRetrying: Wording.tryingAgain(in: Int(date.timeIntervalSince(now).rounded(.up)))
        case .blocked where !isRetrying: "Tap Check again when this is fixed."
        default: Wording.tryingAgain(in: 0)
        }
    }

    public static func agent(_ agent: Agent) -> AgentLine {
        let version = [agent.version].compactMap { $0 }
        func line(_ lead: String?, _ tone: StateTone, _ rest: [String] = [], _ control: AgentLine.Control = .none) -> AgentLine {
            AgentLine(lead: lead, tone: tone, rest: rest, control: control)
        }
        switch agent.state {
        case .ready, .stopped: return agent.auth == .signedIn ? line("Signed in", .good, [agent.account].compactMap { $0 } + version) : line(nil, .off, version)
        case .starting: return line("Starting…", .off, [], .busy)
        case .checking: return line("Checking…", .off, [], .busy)
        case .signedOut: return line("Needs sign-in", .attention, version, .signIn)
        case .notInstalled: return line("Not installed", .off, [], .how)
        case .unsupportedVersion: return line("Too old", .off, version, .how)
        case .adapterMissing: return line("Needs a helper", .off, [], .how)
        case .disabled: return line("Turned off on the computer", .off)
        case .crashed: return line("Stopped unexpectedly", .failed, [], .details)
        case .unresponsive: return line("Not answering", .failed, [], .details)
        case .unknown: return line("Not ready", .off, version, .details)
        }
    }

    /// "5-hour limit · 38% used · resets 11:41".
    public static func quota(_ quota: AgentQuota, resets: String?) -> String {
        ([quota.name, "\(Int(quota.usedPercent.rounded()))% used"] + [resets.map { "resets \($0)" }].compactMap { $0 }).joined(separator: " · ")
    }

    public static func agentsFooter(_ computer: String) -> String {
        "Agents run on \(computer) and use the accounts that are signed in there. More agents are added on the computer."
    }

    public static func forget(_ computer: String) -> (title: String, text: String) {
        ("Forget \(computer)?", "Its sessions, drafts and waiting messages are removed from this phone. Nothing changes on \(computer).")
    }

    /// The question before an agent is restarted or signed out. Without work at stake there is nothing more to say.
    public static func ask(_ action: AgentAction, agent: String) -> String { action == .signOut ? "Sign out of \(agent)?" : "Restart \(agent)?" }

    /// An agent's problem in two parts: the sentence, and the raw output under it.
    public static func problem(_ message: String) -> (sentence: String, output: String?) {
        let parts = message.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
        let output = parts.count > 1 ? String(parts[1]).trimmingCharacters(in: .newlines) : ""
        return (parts.first.map(String.init) ?? "", output.isEmpty ? nil : output)
    }

    /// What gets an agent working again: the bridge's word, else what its state allows.
    public static func fix(_ agent: Agent) -> AgentFix? {
        if let fix = agent.problem?.fix { return fix }
        return switch agent.state {
        case .signedOut: .signIn(label: "Sign in")
        case .crashed, .unresponsive: .restart(label: "Restart")
        default: nil
        }
    }

    public static func runOn(_ computer: String) -> String { "Run this on \(computer)." }
}

/// What the sign-in sheet shows (UI spec 6.12).
public enum SignInPage: Sendable, Equatable {
    case offline
    /// Several ways: the person picks one.
    case choose([SignInMethod])
    case starting
    case page(url: URL?, code: String?)
    /// To be done on the computer.
    case computer(command: String?)
    case failed(String)
    case done

    /// The agent's ways to sign in; those the phone can finish come first.
    public static func methods(_ agent: Agent) -> [SignInMethod] { agent.signInMethods.filter(\.fromPhone) + agent.signInMethods.filter { !$0.fromPhone } }

    /// First match wins: signed in; no connection; the failure of the last try; the open page; how a page ended; the way that was
    /// picked, or the only one. `request`: the sign-in of this sheet, open or closed.
    public static func resolve(_ agent: Agent, picked: SignInMethod?, request: Request?, isOnline: Bool, failure: String?) -> SignInPage {
        let isIn = agent.state != .signedOut && (agent.auth == .signedIn || agent.isUsable)
        if isIn || (request?.state == .answered && request?.resolution?.declined != true) { return .done }
        if !isOnline { return .offline }
        if let failure { return .failed(failure) }
        if let request, case .signIn(let url, let code, _) = request.body {
            return request.state == .open ? .page(url: url, code: code) : .failed("The sign-in ended before \(agent.name) was signed in.")
        }
        let all = methods(agent)
        guard let method = picked ?? (all.count == 1 ? all[0] : nil) else {
            guard all.isEmpty else { return .choose(all) }
            if case .command(_, let command)? = agent.problem?.fix { return .computer(command: command) }
            return .computer(command: nil)
        }
        return method.fromPhone ? .starting : .computer(command: method.command)
    }
}

/// What the bridge update sheet shows (UI spec 6.13).
public enum BridgeUpdatePage: Sendable, Equatable {
    public enum Step: Int, Sendable, CaseIterable {
        case starting, installing, restarting
        public var title: String {
            switch self {
            case .starting: "Starting the update"
            case .installing: "Installing"
            case .restarting: "Restarting the bridge"
            }
        }
    }
    /// The sentence, and whether "Update now" and "Restart the bridge" are offered.
    case ready(String, canUpdate: Bool, canRestart: Bool)
    case tooOld
    case working(BridgeAction, Step)
    case done(String)
    /// The bridge's own words.
    case failed(String)
    /// The bridge cannot update itself: the command to run.
    case manual
    case offline
    /// The bridge has not told its version yet.
    case loading

    public static let command = "npm install -g clawdex-mobile@latest"
    public static let notBack = "The bridge did not come back. Look at it on the computer."

    /// What the person started in this sheet. `instance`: the bridge as it was then; a new one means that it came back.
    public struct Start: Sendable, Equatable {
        public var action: BridgeAction
        public var instance: String?
        /// It took too long.
        public var isLate = false
        public init(_ action: BridgeAction, instance: String?) {
            self.action = action
            self.instance = instance
        }
    }

    /// `wasTooOld`: the bridge was too old for this app while the sheet was up.
    public static func resolve(computer: String, link: LinkState, bridge: BridgeInfo?, status: BridgeStatus?, legacy: BridgeUpdateStep?, wasTooOld: Bool, start: Start?) -> BridgeUpdatePage {
        func now(_ version: String) -> BridgeUpdatePage { .done("\(computer) now runs \(version).") }
        if wasTooOld {
            if link.isOnline, let bridge { return now(bridge.version) }
            switch legacy {
            case .starting?: return .working(.update, .starting)
            case .installing?: return .working(.update, .installing)
            case .restarting?: return .working(.update, .restarting)
            case .done(let version)?: return now(version)
            case .failed(let words)?: return .failed(words)
            case .manual?: return .manual
            case nil: return .tooOld
            }
        }
        if let start {
            if link.isOnline, let bridge, bridge.instanceID != start.instance { return now(bridge.version) }
            if status?.job == .failed { return .failed(status?.jobMessage ?? "") }
            if start.isLate { return .failed(notBack) }
            if start.action == .restart || !link.isOnline || status?.isShuttingDown == true { return .working(start.action, .restarting) }
            return .working(.update, status?.job == .running ? .installing : .starting)
        }
        switch link {
        case .online: break
        case .idle, .connecting: return .loading
        case .waiting, .blocked: return .offline
        }
        guard let status else { return .loading }
        if status.job == .running { return .working(.update, .installing) }
        if status.updateAvailable, !status.canUpdate { return .manual }
        let newest = status.updateAvailable ? "\(status.latestVersion ?? "A newer version") is available." : nil
        let text = newest.map { "\(computer) runs \(status.version). \($0)" }
            ?? (status.latestVersion == nil ? "\(computer) runs \(status.version)." : "\(computer) runs \(status.version), the newest version.")
        return .ready(text, canUpdate: status.updateAvailable, canRestart: status.canRestart)
    }

    /// The button says what it stops: "Update and stop 2 runs".
    public static func button(_ action: BridgeAction, runs: Int) -> String {
        if runs > 0 { return "\(action == .update ? "Update" : "Restart") and stop \(Wording.count(runs, "run"))" }
        return action == .update ? "Update now" : "Restart the bridge"
    }

    public static func tooOldText(_ computer: String) -> String { "The bridge on \(computer) is older than this app needs." }
}

/// Web preview (UI spec 6.21).
public enum PreviewRules {
    public static let notLocal = "Use a local address like localhost:3000, or a port."
    public static let nothingFound = "No web server found. Enter a port."

    /// What was typed as an address on the computer. Digits are a port. Nil: not a local address.
    public static func target(_ typed: String) -> String? {
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.isEmpty, text.allSatisfy({ $0.isASCII && $0.isNumber }) {
            guard let port = Int(text), (1...65_535).contains(port) else { return nil }
            return "http://127.0.0.1:\(port)"
        }
        guard let url = URL(string: text.contains("://") ? text : "http://" + text), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
              let host = url.host?.lowercased(), ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host) else { return nil }
        return url.absoluteString
    }
}

extension PairingRules {
    public static let keyOnlyNote = "This code has the pairing key only. Enter the computer's address."
    public static let notClawdex = "That code is not from Clawdex. Run `clawdex init` on your computer and scan the code it shows."
    public static let badAddress = "Enter an address like 100.101.102.103:8787."

    public static func network(_ kind: NetworkKind) -> String {
        switch kind {
        case .tailscale: "Tailscale"
        case .local: "Local network"
        case .other: "Other"
        }
    }

    /// Traffic to this address can be read on its way: plain http to a host that is neither local nor on Tailscale.
    public static func isReadable(_ offer: PairingOffer) -> Bool { offer.network == .other && ["http", "ws"].contains(offer.url.scheme?.lowercased()) }

    /// What the card says before the person confirms. The first line is always there; those in `attention` are about this address.
    public static func warnings(_ offer: PairingOffer) -> [(text: String, isAttention: Bool)] {
        var lines = [("This phone will be able to run agents and commands on \(name(for: offer)). Pair only with a computer you trust.", false)]
        if offer.source == .link { lines.append(("Check that this address is your own computer.", true)) }
        if isReadable(offer) { lines.append(("This address is not on a private network. Anyone between this phone and the computer can read the traffic.", true)) }
        return lines
    }

    /// "2 agents are ready: Codex, OpenCode."
    public static func ready(_ agents: [String]) -> String {
        agents.isEmpty ? "No agent is ready yet." : "\(Wording.count(agents.count, "agent")) \(agents.count == 1 ? "is" : "are") ready: \(agents.joined(separator: ", "))."
    }

    /// The bridge is what is too old, not this app: the update can start from the phone.
    public static func needsBridgeUpdate(_ lines: [PairingCheckLine]) -> Bool {
        lines.contains { $0.result == .failed(tooOld) }
    }

    /// "Copy details": the checks as text. The address is in it, the key is not.
    public static func details(_ lines: [PairingCheckLine]) -> String {
        lines.map { line in
            switch line.result {
            case .passed: "[ok] \(line.title)"
            case .failed(let sentence): "[failed] \(line.title)\n\(sentence)"
            case .notReached: "[not checked] \(line.title)"
            }
        }.joined(separator: "\n")
    }
}

extension ImportReport {
    /// What came over, one line each. What there was none of is left out.
    public var lines: [String] {
        [(computers, "computer"), (prompts, "saved prompt"), (drafts, "draft"), (pinnedFolders.count, "pinned folder")].filter { $0.0 > 0 }.map { Wording.count($0.0, $0.1) }
    }
}
