import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct SessionsWork {}

/// Starting a session and reading the archived ones.
extension AppModel {
    /// Creates a session with its first message and opens it. Works offline: the row shows Queued and the session
    /// starts when the computer is back. Returns nil with `banner` set when it cannot even be queued.
    public func startSession(on computer: ComputerID, plan: NewSessionPlan, text: String, attachments: [DraftAttachment] = []) async -> SessionRef? { nil }

    /// Reads the archived sessions of every computer that is online into `archived`.
    public func loadArchived() async {}
}
