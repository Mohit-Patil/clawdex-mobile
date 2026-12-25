import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LinkActionWork {
    /// Where the index continues. Nil while `hasMoreSessions`: from the top.
    var nextPage: String?
    /// The computer said since the launch whether there are older rows.
    var knowsPages = false
    var isLoadingPage = false
}

/// What a person does to a computer's sessions, agents and bridge. Each call reports its failure as the catalogue's sentence.
extension ComputerStore {
    /// A hello was applied: where the index continues now. A hello that holds only changes says nothing about it, so
    /// what was known stays; after a launch from the saved index nothing is known, and the index is read from the top.
    func showPages(after hello: Hello) {
        if hello.replacesIndex {
            showNextPage(hello.nextPage)
        } else if !actionWork.knowsPages {
            hasMoreSessions = sessions.count >= LoadSessions().limit
        }
    }

    private func showNextPage(_ page: String?) {
        actionWork.nextPage = page
        actionWork.knowsPages = true
        hasMoreSessions = page != nil
    }

    /// The Earlier shelf reached its end: loads the next page of the index.
    public func loadMoreSessions() async {}

    /// Asks the computer for sessions that match `query` and merges them into `sessions`, so that home's search also
    /// finds sessions older than the index the phone holds.
    public func search(_ query: String) async {}

    /// Rename, archive or unarchive, or one of the agent's settings, for a session by id (it need not be open).
    /// Returns the sentence to show when it failed.
    @discardableResult public func changeSession(_ session: SessionID, _ change: SessionChange) async -> String? { nil }

    /// Deletes a session on the computer. Returns the sentence to show when it failed.
    @discardableResult public func deleteSession(_ session: SessionID) async -> String? { nil }

    /// Refresh, sign in, sign out, restart. The new state arrives in `agents` and `openRequests`.
    /// Returns the sentence to show on failure.
    @discardableResult public func changeAgent(_ agent: AgentID, _ action: AgentAction) async -> String? { nil }

    /// Updates or restarts the bridge. A bridge that is too old to connect is asked over the old contract; progress is
    /// then in `legacyUpdate`, else in `status`.
    public func changeBridge(_ action: BridgeAction) async {}
}
