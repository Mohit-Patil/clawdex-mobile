import ClawdexDomain
import Foundation

// What answers and events share besides a session's objects, read from the contract's JSON. Each returns nil when
// the object lacks what identifies it.
// Seam bodies. The objects piece writes them against the answers, events and errors of the contract.
extension WireCodec {
    /// An approval, plan review, question or sign-in; a kind this version does not know keeps its options.
    static func request(_ json: [String: Any], context: WireContext) -> Request? { nil }

    static func agent(_ json: [String: Any], context: WireContext) -> Agent? { nil }

    /// Version, update state and "shutting down", from `bridge.status` and `bridge.changed`.
    static func bridgeStatus(_ json: [String: Any], context: WireContext) -> BridgeStatus? { nil }

    /// Git's status of a folder, from `git.status` and `git.changed`.
    static func changeSet(_ json: [String: Any], context: WireContext) -> ChangeSet? { nil }

    /// The error object of a frame or of an HTTP answer, as the app's error: code, the bridge's sentence, whether it
    /// can be tried again and when, the fix it names, and for an untrusted folder the folder and its files. Codes
    /// with no case of their own: a method or feature the bridge lacks, a disabled terminal and a command that is
    /// not allowed are `.unsupported`; params the bridge rejects and a call before the hello are `.invalid`; an
    /// unknown code is `.other` and keeps the bridge's sentence.
    static func error(_ json: [String: Any], context: WireContext) -> BridgeError {
        BridgeError(.other, message: json["message"] as? String ?? "")
    }
}
