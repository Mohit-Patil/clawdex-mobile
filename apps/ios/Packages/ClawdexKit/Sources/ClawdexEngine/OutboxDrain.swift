import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct DrainWork {}

/// Sending what waits in the outbox, and keeping the outbox in step with what a computer shows.
extension AppModel {
    /// Sends what `Outbox.ready` names for the computers whose `isOnline` is true: per entry the uploads
    /// (each answer goes into `OutboxAttachment.upload`; `.uploadNotFound` clears them, so Retry uploads again), then
    /// `CreateSession` or `SendMessage`, then what the receipt or the failure says (design 6.4). One call per session
    /// at a time (`draining`); safe to call at any moment. An attachment whose bytes are no longer on the phone fails
    /// the entry with "An attachment of this message is no longer on this phone." and no action. A `CreateSession`
    /// answer without a receipt counts as started. An entry that `Outbox.isStale` names is not sent: it fails with
    /// its sentence under a new id. Before `CreateSession` the entry passes `Outbox.start`, with the agent's controls
    /// read just then (`LoadControls`) when the plan did not show how the session starts; an `.ask` fails the entry
    /// with its copy and writes the options it names into the entry's plan, so "Start" creates the session with
    /// what the bubble said. Every entry that goes out is marked `tried`. A `.removed` receipt gives the entry a new
    /// id (`OutboxStore.renew`). When a failure leaves the entry `.waiting` while the link is still up (a timeout, a
    /// bridge that is shutting down), the link is dropped with `.lost(.timedOut)`, so the next try follows the next
    /// handshake. After a receipt that says the computer took a message: `askAboutNotificationsIfDue()`.
    package func drain() {
        // Seam body. The outbox piece implements it.
    }

    /// What this model does after a computer's handshake; the store has applied the hello before it calls. In this
    /// order: `computers.json` is saved (the store may have learned its bridge id or moved an address to the front);
    /// when another paired computer has the same bridge id, the two are merged (`mergeComputers`); entries of this
    /// computer that were `.sending` wait again; when `hello.isNewInstance`, `Outbox.afterBridgeRestart` marks what
    /// the bridge had queued as unconfirmed, and every session that has such an entry and no feed on screen is opened
    /// once and left again, so `settle` can decide; `settle`; the outbox is drained; `registerPush(with:)`.
    package func afterHandshake(_ store: ComputerStore, _ hello: Hello) {
        // Seam body. The outbox piece implements it.
    }

    /// Brings the outbox in step with what the computer shows (`Outbox.afterSessionState`). For a session whose feed
    /// was opened: `started` from the feed's turns and user items, `queued` from its head's queue. For a session
    /// without a feed: an entry the bridge had queued whose row reports nothing queued waits again, so the bridge is
    /// asked what became of it. An entry the rule ends is removed.
    package func settle(_ store: ComputerStore) {
        // Seam body. The outbox piece implements it.
    }
}
