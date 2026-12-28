import ClawdexDomain
import Foundation

/// Computed English copy. It lives in the package so the exact words are tested on Linux. Fixed labels live in the views.
public enum Wording {
    /// The app's page in the App Store, behind "Open App Store".
    public static let appStorePage = "https://apps.apple.com/app/id6759833757"
    /// Edit or Delete on a queued message came too late.
    static let alreadyStarted = "This message has already started."
    /// Messages whose computer is no longer known, on the first screen.
    static func neverSent(_ count: Int) -> String {
        count == 1 ? "A message that waited to be sent is gone with it." : "\(count) messages that waited to be sent are gone with it."
    }

    /// In the question before a session is deleted. Nil when no message of it waits on this phone.
    static func unsentGoes(_ count: Int) -> String? {
        switch count {
        case 0: nil
        case 1: "A message that was not sent is deleted with it."
        default: "\(count) messages that were not sent are deleted with it."
        }
    }

    public static let backOnline = "Back online"
    public static let pairingKeyNotSaved = "This phone could not save the pairing key. Try again."
    public static let cameraIsOff = "Camera access is off. Allow it in Settings."
    public static let noCamera = "The camera is not available."
    public static func cannotRead(_ name: String) -> String { "\(name) could not be read." }
    public static func tooLarge(_ name: String) -> String { "\(name) is larger than 20 MB." }
    /// Above a card's choices after an answer from its notification did not go out.
    static let notSentFromNotification = "Not sent from the notification. Answer here."

    /// `48s`, `2m 14s`, `3m 02s`, `1h 05m`. Rule: whole seconds, rounded down. Under a minute: seconds. Under an hour:
    /// minutes and two-digit seconds. From an hour: hours and two-digit minutes.
    public static func duration(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded(.down)))
        if total < 60 { return "\(total)s" }
        if total < 3600 { return "\(total / 60)m \(String(total % 60).leftPadded(to: 2))s" }
        return "\(total / 3600)h \(String(total % 3600 / 60).leftPadded(to: 2))m"
    }

    /// How long ago, for the quiet status slot: `now` (under a minute), `12m`, `3h`, then the weekday (`Mon`) within
    /// six days, then `14 Jan`, and `14 Jan 2025` when the year differs.
    public static func age(of date: Date, now: Date, calendar: Calendar = .current) -> String {
        let seconds = now.timeIntervalSince(date)
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(Int(seconds / 60))m" }
        if seconds < 86_400 { return "\(Int(seconds / 3600))h" }
        let parts = calendar.dateComponents([.year, .month, .day, .weekday], from: date)
        if seconds < 6 * 86_400, let weekday = parts.weekday { return ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(weekday - 1) % 7] }
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        let month = months[((parts.month ?? 1) - 1) % 12]
        let sameYear = calendar.component(.year, from: now) == parts.year
        return sameYear ? "\(parts.day ?? 1) \(month)" : "\(parts.day ?? 1) \(month) \(parts.year ?? 0)"
    }

    /// Clock time for "saved at" lines and message times: `9:36`, or `9:36 PM` when `twelveHour`. Rule: hours are not
    /// padded, minutes are. A time that is not on the day of `now` leads with its day, worded as `age` words days:
    /// `Mon 9:36` within six days, then `14 Jan 9:36`, and `14 Jan 2025 9:36` when the year differs.
    public static func clock(_ date: Date, now: Date, calendar: Calendar = .current, twelveHour: Bool = false) -> String {
        let parts = calendar.dateComponents([.hour, .minute], from: date)
        let hour = parts.hour ?? 0
        let minute = String(parts.minute ?? 0).leftPadded(to: 2)
        let time = twelveHour ? "\(hour % 12 == 0 ? 12 : hour % 12):\(minute) \(hour < 12 ? "AM" : "PM")" : "\(hour):\(minute)"
        if calendar.isDate(date, inSameDayAs: now) { return time }
        return "\(age(of: date, now: max(now, date.addingTimeInterval(86_400)), calendar: calendar)) \(time)"
    }

    /// A token count for the context line: `870`, `41K`, `272K`, `1.2M`. Rule: under 1,000 as it is; under a million in
    /// whole thousands, rounded down; else millions with one decimal.
    public static func tokens(_ count: Int) -> String {
        if count < 1_000 { return "\(max(0, count))" }
        if count < 1_000_000 { return "\(count / 1_000)K" }
        return "\(count / 1_000_000).\(count % 1_000_000 / 100_000)M"
    }

    /// The explanation line of a failed run's card. Rule: "The run stopped while `<step>` was running." when a step was
    /// cut off; "The N files it changed are still changed." when the run changed files; both, one or neither.
    public static func failedRun(cutOffStep: String?, changedFiles: Int) -> String {
        var parts: [String] = []
        if let cutOffStep, !cutOffStep.isEmpty { parts.append("The run stopped while \(cutOffStep) was running.") }
        if changedFiles > 0 { parts.append("The \(count(changedFiles, "file")) it changed \(changedFiles == 1 ? "is" : "are") still changed.") }
        return parts.joined(separator: " ")
    }

    /// How VoiceOver reads a path: the name first, then the folder. "useCheckout.test.ts, in src/checkout";
    /// a file at the top of the project is its name alone.
    public static func spokenPath(_ path: String) -> String {
        let parts = path.split(separator: "/")
        guard parts.count > 1, let name = parts.last else { return path }
        return "\(name), in \(parts.dropLast().joined(separator: "/"))"
    }

    /// `1 step`, `9 steps`; `1 file`, `3 files`.
    public static func count(_ value: Int, _ singular: String) -> String { "\(value) \(singular)\(value == 1 ? "" : "s")" }

    /// The fold header: a strong lead and the rest. "Running" + "2m 14s · 9 steps". Without a duration (`seconds` nil:
    /// history the bridge did not time) the lead needs no number: "Ran" + "9 steps", "Stopped", "You stopped it".
    public static func fold(_ state: FoldState, seconds: Double?, steps: Int) -> (lead: String, rest: String) {
        let lead = switch state {
        case .running: "Running"
        case .waiting: "Waiting for you"
        case .finished: seconds == nil ? "Ran" : "Ran for"
        case .failed: seconds == nil ? "Stopped" : "Stopped after"
        case .stopped: seconds == nil ? "You stopped it" : "You stopped it after"
        }
        let parts = [seconds.map(duration), steps > 0 ? count(steps, "step") : nil].compactMap { $0 }
        return (lead, parts.joined(separator: " · "))
    }

    /// The row that stands for the steps a running fold does not show: "112 earlier steps", "1 earlier step";
    /// "Earlier in this run" when only text is hidden.
    public static func hiddenSteps(_ count: Int) -> String {
        count > 0 ? "\(count) earlier \(count == 1 ? "step" : "steps")" : "Earlier in this run"
    }

    /// What stops on a computer when its bridge is updated or restarted, or when one of its agents is restarted or
    /// signed out. Nil when nothing is at stake. "2 runs on studio-mac will stop. 1 request and 3 queued messages are
    /// dropped."
    public static func stops(runs: Int, requests: Int, queued: Int, computer: String) -> String? {
        var parts: [String] = []
        if runs > 0 { parts.append("\(count(runs, "run")) on \(computer) will stop.") }
        var dropped: [String] = []
        if requests > 0 { dropped.append(count(requests, "request")) }
        if queued > 0 { dropped.append(count(queued, "queued message")) }
        if !dropped.isEmpty { parts.append("\(dropped.joined(separator: " and ").capitalizedFirst) \(requests + queued == 1 ? "is" : "are") dropped.") }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }

    /// The same for a bridge that is too old for this app: nobody can count what runs there, so the update sheet always says it.
    public static func stopsUncounted(computer: String) -> String { "Runs on \(computer) stop while the bridge updates." }

    /// "Showing 500 of 1,240 files." Nil when all are shown.
    public static func cutFiles(_ changes: ChangeSet) -> String? {
        changes.isTruncated ? "Showing \(changes.files.count) of \(changes.total.formatted(.number.locale(Locale(identifier: "en_US")))) files." : nil
    }

    /// `+71 −2 in 3 files`. The minus is U+2212.
    public static func changes(additions: Int, deletions: Int, files: Int) -> String {
        "+\(additions) \u{2212}\(deletions) in \(count(files, "file"))"
    }

    /// What a row of a failed run's reason says on the home list. Nil: show the preview instead.
    public static func endReason(_ reason: TurnEndReason?) -> String? {
        switch reason {
        case .error?: "Stopped with an error"
        case .agentExited?: "The agent stopped unexpectedly"
        case .refusal?: "The agent declined to continue"
        case .maxTokens?: "Reached the output limit"
        case .maxTurnRequests?: "Reached the step limit"
        case .bridgeRestarted?: "The bridge restarted during the run"
        default: nil
        }
    }

    /// "Try again" on a run whose message this phone does not hold any more.
    public static let startIsGone = "The message that started this run is no longer on this phone."

    /// What Face ID asks before an "always" choice.
    public static func confirmAlways(agent: String) -> String { "Confirm that \(agent) may always do this." }

    /// The error catalogue: what the screen says for a failed call or a failed run, and the one next action.
    /// Rule: the sentence is fixed per code; for `.other`, `.invalid`, `.timeout`, `.cwdInvalid`, `.agentError` and `.providerError` the bridge's own
    /// message is shown under it as detail (`FailureCopy.detail`). `agent` and `computer` are display names.
    public static func failure(_ error: BridgeError, agent: String = "The agent", computer: String = "the computer") -> FailureCopy {
        let detail = error.message.isEmpty ? nil : error.message
        func copy(_ text: String, _ action: FailureAction = .none, detail: String? = nil) -> FailureCopy {
            FailureCopy(text: text, action: action, detail: detail)
        }
        // The name of a computer stays as it is.
        let first = computer == "the computer" ? "The computer" : computer
        switch error.code {
        case .offline: return copy("\(first) cannot be reached.", .retry)
        case .timeout: return copy("\(first) did not answer in time.", .retry, detail: detail)
        case .unauthorized: return copy("\(first) no longer accepts this phone.", .pairAgain)
        case .bridgeTooOld: return copy("The bridge on \(computer) is older than this app needs.", .updateBridge)
        case .appTooOld: return copy("The bridge on \(computer) is newer than this app.", .updateApp)
        case .notABridge: return copy("Something answered, but it is not a Clawdex bridge.", .openComputer)
        case .bridgeHasNoToken: return copy("The bridge on \(computer) runs without a pairing key.", .copyCommand("clawdex init"))
        case .insecureAddress: return copy("Files cannot be sent over this address. Use the computer's Tailscale or local address, or https.", .openComputer)
        case .invalid: return copy("The bridge did not accept this request.", .copyDetails, detail: detail)
        case .notFound: return copy("This is no longer on \(computer).")
        case .unsupported: return copy("The bridge on \(computer) cannot do this.")
        case .tooLarge: return copy("This is too large to send.")
        case .internalError: return copy("The bridge ran into a problem.", .retry, detail: detail)
        case .shuttingDown: return copy("The bridge on \(computer) is restarting.", .retry)
        case .folderUntrusted:
            let files = error.untrusted?.files.joined(separator: ", ") ?? ""
            return copy("This folder has its own settings for \(agent)\(files.isEmpty ? "" : " (\(files))"). They can start programs on \(computer).", .trustFolder,
                        detail: "Trust them only if you know this project.")
        case .cursorExpired: return copy("The list changed on \(computer).", .retry)
        case .sessionGone: return copy("This session no longer exists on \(computer).", .closeSession)
        case .sessionOpenElsewhere:
            return copy("This session is open in another program on \(computer).", .tryAgainOrCopy, detail: "Close it there, wait a minute, then try again.")
        case .sessionActiveElsewhere: return copy("This session was just used on \(computer). Sending from here too can mix up its history.", .sendAnyway)
        case .turnRunning: return copy("A run is in progress. Wait for it to end, or stop it.")
        case .agentNotInstalled: return copy("\(agent) is not installed on \(computer).", fix(error, else: .openComputer))
        case .agentUnsupportedVersion: return copy("\(agent) on \(computer) is too old for Clawdex.", fix(error, else: .openComputer))
        case .agentAdapterMissing: return copy("\(agent) needs a helper that is not installed on \(computer).", fix(error, else: .openComputer))
        case .agentDisabled: return copy("\(agent) is turned off on \(computer).", fix(error, else: .openComputer))
        case .agentSignedOut: return copy("\(agent) is signed out on \(computer).", .signIn)
        case .agentCrashed: return copy("\(agent) stopped unexpectedly.", .restartAgent)
        case .agentUnresponsive: return copy("\(agent) is not answering.", .restartAgent)
        case .agentError: return copy("\(agent) reported a problem.", .tryAgain, detail: detail)
        case .quotaExceeded: return copy("\(agent) hit a usage limit.", .tryAgain, detail: detail)
        case .optionRejected: return copy("\(agent) did not accept this setting.")
        case .optionUnknown: return copy("This choice is no longer offered.")
        case .invalidAnswer: return copy("\(agent) did not accept this answer.", detail: detail)
        case .cwdInvalid: return copy("This folder cannot be used.", .chooseFolder, detail: detail)
        case .pathOutsideRoot: return copy("This folder is outside what the bridge allows.", .chooseFolder)
        case .pathNotFound: return copy("This file or folder no longer exists on \(computer).")
        case .notAGitRepo: return copy("This folder is not a Git repository.")
        case .uploadNotFound: return copy("The attachment is no longer on \(computer).", .retry)
        case .transcriptionUnavailable: return copy("Voice typing is not set up on \(computer).")
        case .refused: return copy("\(agent) declined to continue.")
        case .outputLimit: return copy("The answer was cut off at the model's output limit. Send a message to go on.")
        case .requestLimit: return copy("\(agent) reached its limit of steps for one run. Send a message to go on.")
        case .providerError: return copy("\(agent)'s provider reported an error.", .tryAgain, detail: detail)
        case .bridgeRestarted: return copy("The bridge restarted while this was running.", .tryAgain)
        case .other: return copy(detail ?? "Something went wrong.", error.retryable ? .retry : .copyDetails)
        }
    }

    private static func fix(_ error: BridgeError, else fallback: FailureAction) -> FailureAction {
        switch error.fix {
        case .command(_, let command)?: .copyCommand(command)
        case .signIn?: .signIn
        case .restart?: .restartAgent
        case nil: fallback
        }
    }

    /// The banner for a computer that is not connected: one line and the one next action.
    /// `seconds` is the time to the next automatic try, when one is planned.
    public static func tryingAgain(in seconds: Int) -> String { seconds <= 0 ? "Trying again now." : "Trying again in \(seconds) s." }

    public static func link(_ failure: LinkFailure, computer: String, retryIn seconds: Int? = nil) -> FailureCopy {
        let again = seconds.map(tryingAgain)
        switch failure {
        case .phoneOffline: return FailureCopy(text: "This phone is offline.", action: .none, detail: "Showing what was saved.")
        case .unreachable: return FailureCopy(text: "\(computer) cannot be reached.", action: .retry, detail: again)
        case .timedOut: return FailureCopy(text: "\(computer) did not answer in time.", action: .retry, detail: again)
        case .closedByBridge: return FailureCopy(text: "\(computer) closed the connection.", action: .retry, detail: again)
        case .protocolError: return FailureCopy(text: "\(computer) sent something this app does not understand.", action: .retry, detail: again)
        case .notABridge: return FailureCopy(text: "No Clawdex bridge answers at \(computer)'s address.", action: .openComputer, detail: nil)
        case .unauthorized: return FailureCopy(text: "\(computer) no longer accepts this phone.", action: .pairAgain, detail: nil)
        case .bridgeHasNoToken: return FailureCopy(text: "The bridge on \(computer) runs without a pairing key.", action: .copyCommand("clawdex init"), detail: nil)
        case .bridgeTooOld: return FailureCopy(text: "\(computer) needs a bridge update.", action: .updateBridge, detail: "Until then, answer requests on the computer.")
        case .appTooOld: return FailureCopy(text: "Update Clawdex to use \(computer).", action: .updateApp, detail: nil)
        }
    }
}

/// The one next action offered with a failure. The button's label is `FailureAction.label`.
public enum FailureAction: Sendable, Codable, Equatable {
    case none, retry, tryAgain, pairAgain, updateBridge, updateApp, openComputer, signIn, restartAgent, closeSession, chooseFolder, copyDetails
    /// Two buttons: "Try again" and "Continue in a copy".
    case tryAgainOrCopy
    /// After a confirmation: send with `force`.
    case sendAnyway
    /// Creates a session whose mode the phone could not show when the message was written (`AppModel.startHeld`).
    case start
    /// Opens this app's page in the Settings app.
    case openSettings
    /// After `.folderUntrusted`: records the trust on the computer (`TrustFolder`) and repeats what was refused.
    case trustFolder
    /// Shows the command in mono with a Copy button.
    case copyCommand(String)

    public var label: String? {
        switch self {
        case .none: nil
        case .retry: "Retry"
        case .tryAgain, .tryAgainOrCopy: "Try again"
        case .pairAgain: "Pair again"
        case .updateBridge: "Update bridge"
        case .updateApp: "Open App Store"
        case .openComputer: "Open computer"
        case .signIn: "Sign in"
        case .restartAgent: "Restart agent"
        case .closeSession: "Close"
        case .chooseFolder: "Choose folder"
        case .copyDetails: "Copy details"
        case .sendAnyway: "Send anyway"
        case .start: "Start"
        case .openSettings: "Open Settings"
        case .trustFolder: "Trust folder"
        case .copyCommand: "Copy command"
        }
    }
}

/// A failure as the person reads it: one sentence, one action, and details to copy.
public struct FailureCopy: Sendable, Codable, Equatable {
    public var text: String
    public var action: FailureAction
    /// A second line: the bridge's own words, or when the next try happens.
    public var detail: String?
    public init(text: String, action: FailureAction = .none, detail: String? = nil) {
        self.text = text
        self.action = action
        self.detail = detail
    }
}

extension String {
    /// The same text with an upper-case first letter, for a name that starts a sentence ("the computer" -> "The computer").
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
