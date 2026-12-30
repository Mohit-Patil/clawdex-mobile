import Foundation

/// A folder whose own settings for an agent wait for a decision. Such settings can start programs on the computer, so
/// the bridge hands the folder to the agent only after the person trusted it (`TrustFolder`).
public struct UntrustedFolder: Sendable, Codable, Equatable {
    /// The project root the decision is recorded for.
    public var root: String
    /// The settings files that were found, relative to `root`.
    public var files: [String]
    public init(root: String, files: [String]) {
        self.root = root
        self.files = files
    }
}

/// Every failure a bridge call or a run can end in. `message` is the bridge's own sentence and can be shown as it is.
/// What the screen says for each code, and the one next action, is in the design doc's error catalogue.
public struct BridgeError: Error, Sendable, Codable, Equatable {
    /// Every failure the app tells apart. Each has exactly one sentence and one action (`Wording.failure`, design 9.2).
    public enum Code: String, Sendable, Codable, CaseIterable {
        // Made on the phone: the link itself.
        case offline, timeout, unauthorized, bridgeTooOld, appTooOld, notABridge, bridgeHasNoToken, insecureAddress
        // From the bridge.
        case invalid, notFound, unsupported, tooLarge, internalError, shuttingDown
        /// The folder has settings of its own for the agent and nobody has decided to trust them (`BridgeError.untrusted`).
        case folderUntrusted
        /// A paging cursor is from another bridge instance or from a timeline that was reset. Never shown: the engine
        /// starts again from the top.
        case cursorExpired
        case sessionGone, sessionOpenElsewhere, sessionActiveElsewhere
        /// The call needs the session to be at rest (handing it back to the terminal).
        case turnRunning
        case agentNotInstalled, agentUnsupportedVersion, agentAdapterMissing, agentDisabled, agentSignedOut, agentCrashed, agentUnresponsive, agentError
        case quotaExceeded, optionRejected, optionUnknown, invalidAnswer
        case cwdInvalid, pathOutsideRoot, pathNotFound, notAGitRepo, uploadNotFound, transcriptionUnavailable
        // Only as the reason of a failed run.
        case refused, outputLimit, requestLimit, providerError, bridgeRestarted
        // Anything else, including codes this app version does not know: `message` is shown, `retryable` decides the retry button.
        case other
    }

    public var code: Code
    public var message: String
    public var retryable: Bool
    public var retryAt: Date?
    /// For agent failures: what to run on the computer, or which control to offer.
    public var fix: AgentFix?
    /// For `.folderUntrusted`: what was found, so the screen can show it before it asks.
    public var untrusted: UntrustedFolder?

    public init(_ code: Code, message: String = "", retryable: Bool = false, retryAt: Date? = nil, fix: AgentFix? = nil,
                untrusted: UntrustedFolder? = nil) {
        self.code = code
        self.message = message
        self.retryable = retryable
        self.retryAt = retryAt
        self.fix = fix
        self.untrusted = untrusted
    }

    /// The link failure a failed handshake stands for, if any.
    public var linkFailure: LinkFailure? {
        switch code {
        case .offline: .unreachable
        case .timeout: .timedOut
        case .unauthorized: .unauthorized
        case .bridgeTooOld: .bridgeTooOld
        case .appTooOld: .appTooOld
        case .notABridge: .notABridge
        case .bridgeHasNoToken: .bridgeHasNoToken
        default: nil
        }
    }
}
