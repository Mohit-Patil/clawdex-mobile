import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct SessionsWork {}

/// Starting a session and reading the archived ones.
extension AppModel {
    /// Under `onlyStartedHere` the newest part of the index can hold few rows that show. Reads on until there are 20 or
    /// 10 more pages were read; "Show older sessions" goes on from there.
    public func fillHome() async {
        for _ in 0..<10 {
            let more = computers.filter { $0.isOnline && $0.hasMoreSessions }
            guard home.onlyStartedHere, !more.isEmpty, home.sections.reduce(0, { $0 + $1.rows.count }) < 20, !Task.isCancelled else { return }
            for store in more { await store.loadMoreSessions() }
        }
    }

    /// Creates a session with its first message and opens it. Works offline: the row shows Queued and the session
    /// starts when the computer is back. Returns nil with `banner` set when it cannot even be queued.
    public func startSession(on computer: ComputerID, plan: NewSessionPlan, text: String, attachments: [DraftAttachment] = []) async -> SessionRef? {
        if banner?.tone == .trouble { banner = nil } // what an earlier try said
        let ref = SessionRef(computer: computer, session: SessionID(env.newID()))
        let refusal = self.computer(computer) == nil ? "This computer is no longer paired."
            : await enqueue(text: text, attachments: attachments, to: ref, create: plan)
        if let refusal {
            showRefusal(refusal)
            return nil
        }
        // The same step as the message's place in the outbox: the session cannot get its real id before its thread is open.
        router.open(ref)
        return ref
    }

    /// Reads the archived sessions of every computer that is online into `archived`.
    public func loadArchived() async {
        let online = computers.filter(\.isOnline)
        archived?.removeAll { row in !online.contains { $0.id == row.ref.computer } }
        let reads = online.map { store in
            Task {
                guard let found = await store.archivedSessions() else { return }
                let rows = found.map { ArchivedRow(ref: SessionRef(computer: store.id, session: $0.id), summary: $0, computerName: store.computer.name) }
                archived = ((archived ?? []).filter { $0.ref.computer != store.id } + rows).sorted { $0.summary.lastActivityAt > $1.summary.lastActivityAt }
            }
        }
        for read in reads { await read.value }
        if archived == nil { archived = [] }
    }
}

private extension ComputerStore {
    /// How many pages of archived sessions are read at most.
    static let archivedPages = 4

    /// Reads the archived sessions, and keeps their rows so that a tap can open one. Nil: the computer did not answer.
    func archivedSessions() async -> [SessionSummary]? {
        var rows: [SessionSummary] = [], page: String?
        for _ in 0..<ComputerStore.archivedPages {
            guard let answer = try? await call(LoadSessions(page: page, archived: true)) else { return nil }
            rows += answer.sessions
            page = answer.nextPage
            if page == nil { break }
        }
        addRows(rows)
        return rows
    }
}
