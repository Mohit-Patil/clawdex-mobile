import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedActionWork {}

/// What a person does in a thread besides sending: stopping, answering, the queue, copies, and reading what was cut.
extension SessionFeed {
    /// "Try again" on a failed run: sends the message that started `turn` again, as a new message with a new id.
    /// Returns the sentence to show when there is no such message on the phone any more.
    @discardableResult public func tryAgain(_ turn: TurnID) async -> String? { nil }

    /// Stops the running turn. Safe to repeat. Returns the sentence to show when the call failed.
    @discardableResult public func stop() async -> String? { nil }

    /// Answers a request. Needs the link: an answer is never queued. The card closes when the bridge confirms; when
    /// another device was first, the closed row says who answered.
    public func answer(_ request: RequestID, _ choice: RequestChoice) async {}

    /// The computer's open requests changed, or the thread came on screen (the store and `appear()` call this).
    /// Rule: the oldest open request of this session gets `arrivedAt[id] = now` once, which starts its tap guard
    /// (`RequestRules.acceptsTaps`); a request that is no longer open loses its entry, and `answering` and
    /// `answerFailure` are cleared when they were about it. A request that opens while the thread is on screen
    /// is seen (`markSeen()`).
    package func requestsChanged() {}

    /// Remove a queued message, send it now, send the held queue, or clear it. "Edit" on a queued message is
    /// `AppModel.editQueued`. Returns the sentence to show when the call failed.
    @discardableResult public func editQueue(_ edit: QueueEdit) async -> String? { nil }

    /// "Continue in a copy": `ForkSession` with a new client id; the copy joins the index (`ComputerStore.adopt`) and
    /// its address is returned, so the caller can open it. Nil with `load` unchanged on failure.
    public func fork() async -> SessionRef? { nil }

    /// "Hand back to the terminal". Returns the sentence to show when it failed.
    @discardableResult public func release() async -> String? { nil }

    /// Reads the folder's branches into `branches`.
    public func loadBranches() async {}

    /// The whole text of a truncated message, a tool's whole output or input, or one file's patch.
    public func fullText(of item: ItemID, part: BodyPart) async -> BodyChunk? { nil }

    /// The patch of one file of an edit step, from what was read before or from the computer. Nil when it cannot be read now.
    public func patch(of item: ItemID, path: String) async -> FileDiff? {
        // Seam body: the feed actions piece reads a missing patch with `LoadBody(.diff(path:))` and keeps it.
        patches[SessionFeed.patchKey(item, path)]
    }
}
