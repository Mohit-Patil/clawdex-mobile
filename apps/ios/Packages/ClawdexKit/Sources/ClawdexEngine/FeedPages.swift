import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedPagesWork {}

/// Older pages of a session, and telling the computer that the person saw it.
extension SessionFeed {
    /// "Show earlier messages". Rule: when rows were cut on the phone (`rows` is at `rowLimit`), the limit grows by
    /// `TimelineDeriver.window` and nothing is asked of the computer; else the page before the oldest item held is read
    /// (`LoadEarlier`) and the limit grows by the same amount. A failure sets `earlierFailed`. `isLoadingEarlier` is
    /// true from the call until the rows are in `rows`: the list reads it to keep the row that is read in its place.
    public func loadEarlier() async {}

    /// Tells the computer that the person saw this session (`MarkSeen`), when the thread is on screen, the computer
    /// is online and the row is unread; at most once every 2 s. Called when the thread comes on screen, when a run
    /// ends and when a request opens. In the background nothing is sent: the links are closed.
    public func markSeen() async {}
}
