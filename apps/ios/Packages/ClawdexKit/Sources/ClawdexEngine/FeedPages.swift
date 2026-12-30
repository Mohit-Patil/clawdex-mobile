import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct FeedPagesWork {
    var seenAt = Date.distantPast
    /// A call that came too early for the 2 s waits to be made.
    var waitsToSee = false
}

/// Older pages of a session, and telling the computer that the person saw it.
extension SessionFeed {
    /// "Show earlier messages". Rule: when rows were cut on the phone (`rows` is at `rowLimit`), the limit grows by
    /// `TimelineDeriver.window` and nothing is asked of the computer; else the page before the oldest item held is read
    /// (`LoadEarlier`) and the limit grows by the same amount. A failure sets `earlierFailed`. `isLoadingEarlier` is
    /// true from the call until the rows are in `rows`: the list reads it to keep the row that is read in its place.
    public func loadEarlier() async {
        guard !isLoadingEarlier, !rowsAreScripted else { return }
        let shown = rows.count
        rowLimit += TimelineDeriver.window
        rederive()
        guard rows.count == shown, let page = state.earlier else { return }
        earlierFailed = false
        isLoadingEarlier = true
        rederive()
        do {
            guard let computer else { throw BridgeError(.offline) }
            let answer = try await computer.call(LoadEarlier(session: ref.session, page: page))
            // The timeline was opened anew in the meantime: the page belongs to the old one.
            if state.earlier == page { state.prepend(answer) }
        } catch {
            if state.earlier != page {
                // As above: the row now speaks of another page.
            } else if (error as? BridgeError)?.code == .cursorExpired {
                await reopen(dropCursors: true)
            } else {
                earlierFailed = true
            }
        }
        rederive()
        isLoadingEarlier = false
        rederive()
    }

    /// Tells the computer that the person saw this session (`MarkSeen`), when the thread is on screen, the computer
    /// is online and the row is unread; at most once every 2 s. Called when the thread comes on screen, when a run
    /// ends and when a request opens. In the background nothing is sent: the links are closed.
    public func markSeen() async {
        guard isOnScreen, isOnline, summary.unread, let computer, let env = computer.env, !pagesWork.waitsToSee else { return }
        let wait = 2 - env.now().timeIntervalSince(pagesWork.seenAt)
        if wait > 0 {
            pagesWork.waitsToSee = true
            Task { [weak self] in
                await env.sleep(wait)
                self?.pagesWork.waitsToSee = false
                await self?.markSeen()
            }
            return
        }
        pagesWork.seenAt = env.now()
        guard (try? await computer.call(MarkSeen(session: ref.session))) != nil else { return }
        computer.onClosed([], [ref.session])
    }
}
