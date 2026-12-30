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
    public func loadMoreSessions() async {
        guard hasMoreSessions, isOnline, !actionWork.isLoadingPage else { return }
        actionWork.isLoadingPage = true
        defer { actionWork.isLoadingPage = false }
        // Read from the top, the first pages can hold nothing new: the shelf would never ask for the next one.
        while hasMoreSessions {
            let page = actionWork.nextPage, link = linkNumber
            do {
                let answer = try await call(LoadSessions(page: page))
                guard link == linkNumber else { return }
                showNextPage(answer.nextPage)
                if addRows(answer.sessions) { return }
            } catch {
                guard link == linkNumber, page != nil, (error as? BridgeError)?.code == .cursorExpired else { return }
                actionWork.nextPage = nil
            }
        }
    }

    /// Takes rows the index does not hold yet. The rows it holds are kept current by events. True when there were any.
    @discardableResult func addRows(_ rows: [SessionSummary]) -> Bool {
        let held = Set(sessions.map(\.id)).subtracting(unconfirmed)
        let new = rows.filter { !held.contains($0.id) }
        guard !new.isEmpty else { return false }
        let ids = Set(new.map(\.id))
        sessions = IndexRules.sorted(sessions.filter { !ids.contains($0.id) } + new)
        unconfirmed.subtract(ids)
        onChange()
        return true
    }

    /// Asks the computer for sessions that match `query` and merges them into `sessions`, so that home's search also
    /// finds sessions older than the index the phone holds.
    public func search(_ query: String) async {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty, isOnline, let found = try? await call(LoadSessions(query: query)) else { return }
        addRows(found.sessions)
    }

    /// Rename, archive or unarchive, or one of the agent's settings, for a session by id (it need not be open).
    /// Returns the sentence to show when it failed.
    @discardableResult public func changeSession(_ session: SessionID, _ change: SessionChange) async -> String? {
        do {
            _ = try await call(ChangeSession(session: session, change: change))
            return nil
        } catch { return sentence(for: error, agent: self.session(session)?.agentID) }
    }

    /// Deletes a session on the computer. Returns the sentence to show when it failed.
    @discardableResult public func deleteSession(_ session: SessionID) async -> String? {
        do { _ = try await call(DeleteSession(session: session)) } catch { return sentence(for: error, agent: self.session(session)?.agentID) }
        sessions.removeAll { $0.id == session }
        unconfirmed.remove(session)
        feeds[session]?.load = .gone
        linkWork.onDeleted([session])
        let file = Storage.feed(SessionRef(computer: id, session: session))
        afterFiling { try? await $0.remove(file) }
        onChange()
        return nil
    }

    /// Refresh, sign in, sign out, restart. The new state arrives in `agents` and `openRequests`.
    /// Returns the sentence to show on failure.
    @discardableResult public func changeAgent(_ agent: AgentID, _ action: AgentAction) async -> String? {
        do {
            if let request = try await call(ChangeAgent(agent: agent, action: action)).signIn, take(request) { onChange() }
            return nil
        } catch { return sentence(for: error, agent: agent) }
    }

    /// Updates or restarts the bridge. A bridge that is too old to connect is asked over the old contract; progress is
    /// then in `legacyUpdate`, else in `status`.
    public func changeBridge(_ action: BridgeAction) async {
        if machine.state == .blocked(.bridgeTooOld) {
            if action == .update { await updateOldBridge() }
            return
        }
        let wasLive = liveLink != nil
        // How the last job ended says nothing about this one.
        status?.job = nil
        status?.jobMessage = nil
        do { _ = try await call(ChangeBridge(action: action)) } catch {
            // The bridge can be gone before its answer is out. What became of it arrives with the next handshake.
            if wasLive, (error as? BridgeError)?.code == .offline { return }
            var failed = status ?? BridgeStatus(version: bridge?.version ?? "")
            failed.job = .failed
            failed.jobMessage = sentence(for: error, agent: nil)
            status = failed
        }
    }

    private func updateOldBridge() async {
        switch legacyUpdate {
        case .starting, .installing, .restarting: return
        case nil, .done, .failed, .manual: break
        }
        guard let env, let updater = env.updater,
              let endpoint = computer.endpoints.indices.contains(machine.endpoint) ? computer.endpoints[machine.endpoint] : computer.endpoints.first else { return }
        guard let token = try? env.secrets.read(.token(id, endpoint: endpoint.id)) else {
            legacyUpdate = .failed(sentence(for: BridgeError(.unauthorized), agent: nil))
            return
        }
        legacyUpdate = .starting
        for await step in updater.update(endpoint, token: token) {
            legacyUpdate = step
            if case .done = step { handle(.retryNow) }
        }
    }

    private func sentence(for error: any Error, agent: AgentID?) -> String {
        Wording.failure(error as? BridgeError ?? BridgeError(.other), agent: agent.flatMap(self.agent)?.name ?? "The agent", computer: computer.name).text
    }
}
