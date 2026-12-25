import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedLifeWork {}

/// A session's feed from the moment its thread shows to the moment it leaves: opening, staying current, saving.
extension SessionFeed {
    /// The thread came on screen (`isOnScreen` turns true): show saved rows at once, give a request card that is
    /// already there its arrival time (`requestsChanged()`), tell the computer that the session was seen
    /// (`markSeen()`), then subscribe (`OpenSession` with the cursor the phone holds). The answer goes through
    /// `FeedState.apply`, its requests through `ComputerStore.replaceRequests`; then the store's `onChange` is
    /// called, which settles the outbox. `load` afterwards: `.live`; `.gone` when the computer answers that the
    /// session does not exist and its agent's list has been read (`IndexRules.isGone`), else the saved copy stays
    /// and the feed opens again after the next agent list; `.failed` with the catalogue's copy for any other error
    /// when nothing is saved.
    public func appear() async {}

    /// Events of this session arrived, in wire order (`LinkEvent.feed`; the store calls this). Each goes through
    /// `FeedState.apply`. Then, once for the batch: text deltas grow the item's `LiveText`, made on its first delta
    /// and released when the item settles; a structural change derives the rows, and so does a delta that began or ended a
    /// block (`LiveText.append` and `flush` say so); a position is stored; lost frames
    /// open the session again with its cursor, a reset empties turns, items and cursors and opens it without one.
    /// A run that ends while the thread is on screen is reported (`runEnded`) and seen (`markSeen()`).
    package func apply(_ events: [FeedEvent]) {}

    /// The computer's link is gone (the store calls this): `load` becomes `.saved(at: now)`, rows and live text stay.
    package func linkLost() {}

    /// Opens the session again when its thread is on screen or it is kept subscribed (the store calls this): after a
    /// handshake, without the session's cursors when `dropCursors` (the bridge restarted), and after an agent's list
    /// was read when an earlier open answered "not found".
    package func reopen(dropCursors: Bool = false) async {}

    /// The thread left the screen (`isOnScreen` turns false). The subscription is kept for the three most recent
    /// sessions.
    public func disappear() async {}

    /// Writes `feeds/<computer>/<session>.json` (`FeedSnapshot.trimmed`) when the feed changed since the last write.
    /// The feed calls it at most every 5 s after a structural change; `ComputerStore.saveNow` calls it when the app
    /// leaves the front.
    package func saveSnapshot() async {}
}
