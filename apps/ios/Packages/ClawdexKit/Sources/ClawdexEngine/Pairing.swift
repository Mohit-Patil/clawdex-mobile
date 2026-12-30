import ClawdexDomain
import Foundation
import Observation

/// The five checks of a pairing attempt, in order.
public enum PairingCheck: String, Sendable, CaseIterable { case phoneOnline, reached, isBridge, keyAccepted, versionsMatch }

/// How one check ended.
public enum CheckResult: Sendable, Equatable {
    case passed
    /// The sentence that says what to do.
    case failed(String)
    case notReached
}

/// One line of the list a failed attempt shows.
public struct PairingCheckLine: Sendable, Equatable, Identifiable {
    public var id: PairingCheck { check }
    public var check: PairingCheck
    public var title: String
    public var result: CheckResult
    /// The failed line has a button "Open Settings" (the app's page in the Settings app).
    public var offersSettings = false
    public init(check: PairingCheck, title: String, result: CheckResult) {
        self.check = check
        self.title = title
        self.result = result
    }
}

/// Where a pairing attempt is. The table is design 6.7.
public enum PairingState: Sendable, Equatable {
    /// Scanning, or the by-hand form.
    case idle
    /// A code was read that is not ours.
    case notClawdex
    /// A code with the pairing key alone was read: the by-hand form shows with the key filled in and the cursor in
    /// Address, under the line "This code has the pairing key only. Enter the computer's address."
    case keyOnly(token: String)
    /// The card is up. Nothing has connected.
    case offer(PairingOffer)
    case checking(PairingOffer)
    /// The check lines of the attempt. An empty list: the handshake passed, but eight computers are paired; the
    /// screen shows `PairingRules.full` in place of the list.
    case failed(PairingOffer, [PairingCheckLine])
    case paired(ComputerID, name: String, agents: [String])
}

/// Pairing's pure rules.
public enum PairingRules {
    public static let maxComputers = 8
    /// What a pairing says when `maxComputers` are paired already.
    public static let full = "Eight computers are paired. Forget one first."

    static let tooOld = "The bridge is older than this app needs. Update it from here, or run clawdex update on the computer."

    /// The five check lines for a failed attempt: of a pairing, or of the last try to reach a paired computer (its
    /// page shows them while it is offline). Rule: checks before the failing one passed, the failing one carries the
    /// sentence, later ones were not reached. Order: phoneOnline, reached, isBridge, keyAccepted, versionsMatch.
    /// A local address that does not answer also names the Local Network switch, and its line offers "Open Settings":
    /// iOS reports a denied local network as no answer.
    public static func lines(for failure: LinkFailure, address url: URL, computerName: String) -> [PairingCheckLine] {
        let host = url.host ?? url.absoluteString
        let address = url.port.map { "\(host):\($0)" } ?? host
        let isLocal = PairingOffer.network(ofHost: host) == .local
        let noAnswer = "No answer from \(address). Is the computer awake, and on the same network or Tailscale?"
            + (isLocal ? " If you chose Don't Allow when iOS asked about the local network, allow Clawdex under Settings > Privacy & Security > Local Network." : "")
        let failing: (PairingCheck, String) = switch failure {
        case .phoneOffline: (.phoneOnline, "Connect this phone to Wi-Fi or mobile data.")
        case .unreachable, .timedOut, .closedByBridge: (.reached, noAnswer)
        case .notABridge, .protocolError: (.isBridge, "Something answered, but it is not a Clawdex bridge.")
        case .unauthorized: (.keyAccepted, "The pairing key is wrong or was replaced. Run clawdex init again and scan the new code.")
        case .bridgeHasNoToken: (.keyAccepted, "This bridge runs without a pairing key. Run clawdex init on the computer to set one up.")
        case .bridgeTooOld: (.versionsMatch, tooOld)
        case .appTooOld: (.versionsMatch, "The bridge is newer than this app. Update Clawdex from the App Store.")
        }
        let titles: [PairingCheck: String] = [
            .phoneOnline: "This phone is online", .reached: "Found \(computerName) at \(host)", .isBridge: "A Clawdex bridge answered",
            .keyAccepted: "Pairing key accepted", .versionsMatch: "Versions match",
        ]
        let order = PairingCheck.allCases
        let failingIndex = order.firstIndex(of: failing.0) ?? 0
        return order.enumerated().map { index, check in
            let result: CheckResult = index < failingIndex ? .passed : index == failingIndex ? .failed(failing.1) : .notReached
            var line = PairingCheckLine(check: check, title: titles[check] ?? "", result: result)
            line.offersSettings = isLocal && check == .reached && index == failingIndex
            return line
        }
    }

    /// The name shown for a computer before the bridge has told its own: the offer's name, else the host.
    public static func name(for offer: PairingOffer) -> String {
        if let name = offer.name, !name.isEmpty { return name }
        return offer.url.host ?? "Computer"
    }
}

/// One pairing attempt, from a scan, a link or the by-hand form. The table is in the design document (state machines, pairing).
@MainActor @Observable public final class PairingFlow {
    public package(set) var state = PairingState.idle
    package var pair: @MainActor (PairingOffer) async -> PairingState = { .failed($0, []) }
    package var parse: @Sendable (String) -> PairingScan? = { _ in nil }

    public init() {}

    /// The scanner read a code, or a link arrived. Shows the card, the form for a code with the key alone, or "not
    /// from Clawdex". Never connects.
    public func received(_ payload: String) {
        guard case .idle = state else { return }
        switch parse(payload) {
        case .offer(let offer)?: state = .offer(offer)
        case .keyOnly(let token)?: state = .keyOnly(token: token)
        case nil: state = .notClawdex
        }
    }

    /// An offer arrived by link or from the form: shows the card. Never connects.
    public func received(_ offer: PairingOffer) { state = .offer(offer) }

    /// "Scan again", or closing the failure list.
    public func reset() { state = .idle }

    /// "Pair with <name>" and "Try again". A pairing that passes adds the computer, or, when a paired computer already
    /// has that bridge id, adds the address to it; it also removes the sample computer when samples were on.
    public func confirm() async {
        let offer: PairingOffer
        switch state {
        case .offer(let value), .failed(let value, _): offer = value
        default: return
        }
        state = .checking(offer)
        state = await pair(offer)
    }
}
