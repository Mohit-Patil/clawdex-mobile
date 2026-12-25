import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LinkWork {
    /// Counts opens and closes. Work that was started for an earlier value does nothing when it finishes.
    var attempt = 0
}

/// What a computer's store does with its connection: carrying out the machine's effects and applying what the link delivers.
extension ComputerStore {
    /// Carries out what the machine asked for.
    /// `.open(endpoint)`: read that address's token from the Keychain (none stored: `.lost(.unauthorized)`; the Keychain
    /// cannot be read: `.lost(.unreachable)`), open a link with it and `indexCursor`. When that fails, send `.lost`
    /// with the error's `linkFailure` (`.unreachable` when it has none). When it answers, in this order: apply the hello
    /// (bridge, agents, the index by `IndexRules.merge`, open requests, `indexCursor`, `savedAt`); set
    /// `computer.bridgeID`, stamp the address's `lastConnectedAt` and move it to the front of `computer.endpoints`;
    /// send `.opened`; send `SetPresence(active: true)`; tell every feed that the requests changed
    /// (`SessionFeed.requestsChanged`) and to open again (`SessionFeed.reopen`, dropping its cursors when the hello
    /// is a new bridge instance); call `onHello`; then, without holding anything up, `LoadBridgeStatus` and
    /// `ListProjects`.
    /// `.close`: close the live link; its waiting calls fail with `.offline`. `.schedule(after)`: send `.retryDue` after
    /// that many seconds. `.cancelSchedule`: drop that timer. Afterwards `link` follows `machine.state` through
    /// `trouble`, and `onChange()` is called when `link` changed. A link that was online and is not any more tells
    /// every feed (`SessionFeed.linkLost`).
    package func perform(_ effects: [ConnectionEffect]) {
        // Seam body. The links piece implements it.
    }

    /// Applies what the link delivers while it is up. Rules:
    /// - `.sessions`: rows are inserted or replaced by id and removed ids dropped; a row that arrives is confirmed.
    ///   A row is never copied into the feed of an open session: the feed gets the same change as its own event.
    /// - `.agents`: the list is replaced; then `IndexRules.settle` drops the unconfirmed rows of agents whose list
    ///   has been read; every feed is told to open again (`SessionFeed.reopen`), which a feed does when its open
    ///   answered "not found" while its agent was not listed.
    /// - `.request`: stored by id; a request that is not open is never replaced by one that is; a request that
    ///   closed is reported through `onClosed`; the session's feed is told (`SessionFeed.requestsChanged`).
    /// - `.feed`: handed to the session's feed (`SessionFeed.apply`). `.git`, `.bridge`: stored. `.closed`:
    ///   `handle(.lost(failure))`.
    package func apply(_ event: LinkEvent) {
        // Seam body. The links piece implements it.
    }

    /// Writes `index/<computer>.json` when the index changed since the last write, and every feed's snapshot
    /// (`SessionFeed.saveSnapshot`); returns when they are on disk. While the link is up the index is written after
    /// every hello and at most every 2 s after a change. `AppModel.enteredBackground` calls this before it stops
    /// the link.
    package func saveNow() async {
        // Seam body. The links piece implements it.
    }
}
