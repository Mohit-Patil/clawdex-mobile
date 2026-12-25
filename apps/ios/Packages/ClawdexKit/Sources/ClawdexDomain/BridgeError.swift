import Foundation

/// Every failure a bridge call or a run can end in. `message` is the bridge's own sentence and can be shown as it is.
/// What the screen says for each code, and the one next action, is in the design doc's error catalogue.
public struct BridgeError: Error, Sendable, Codable, Equatable {
    /// Every failure the app tells apart. Each has exactly one sentence and one action (`Wording.failure`, design 9.2).
    public enum Code: String, Sendable, Codable, CaseIterable {
        // Made on the phone: the link itself.
        case offline, timeout, unauthorized, bridgeTooOld, appTooOld, notABridge, bridgeHasNoToken, insecureAddress
        // From the bridge.
        case invalid, notFound, unsupported, tooLarge, internalError, shuttingDown
        case sessionGone, sessionOpenElsewhere, sessionActiveElsewhere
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

    public init(_ code: Code, message: String = "", retryable: Bool = false, retryAt: Date? = nil, fix: AgentFix? = nil) {
        self.code = code
        self.message = message
        self.retryable = retryable
        self.retryAt = retryAt
        self.fix = fix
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
