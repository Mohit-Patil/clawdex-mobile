import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ComputersWork {
    /// Where the next pairing starts. Demo scenes set it, to show how one ends without a computer.
    var pairingStart = PairingState.idle
}

/// Pairing, merging two pairings of one bridge, and the sample computer.
extension AppModel {
    /// A new pairing attempt. The flow adds the computer when the handshake passes.
    public func pairing() -> PairingFlow {
        let flow = PairingFlow()
        flow.state = computersWork.pairingStart
        flow.parse = env.parsePairing
        flow.pair = { [weak self] offer in await self?.pair(offer) ?? .failed(offer, []) }
        return flow
    }

    /// Two paired computers turned out to be one bridge. Rule: the one paired first stays; it takes the other's
    /// addresses (in front of its own: the newest pairing is the likeliest to answer), its pins, drafts and waiting messages; the other's store, token entries, index and
    /// feed files are removed; routes that named it name the one that stays.
    package func mergeComputers(_ duplicate: ComputerID, into kept: ComputerID) async {
        guard duplicate != kept, let from = computer(duplicate), let to = computer(kept) else { return }
        let isProven = from.liveLink != nil
        var endpoints = to.computer.endpoints, newer: [Endpoint] = []
        do {
            for endpoint in from.computer.endpoints {
                guard let token = try env.secrets.read(.token(duplicate, endpoint: endpoint.id)) else { continue }
                if let same = endpoints.first(where: { $0.url == endpoint.url }) {
                    if isProven { try env.secrets.write(token, for: .token(kept, endpoint: same.id)) }
                } else {
                    var moved = endpoint
                    moved.id = env.newID() // two pairings can use the same id for different addresses
                    try env.secrets.write(token, for: .token(kept, endpoint: moved.id))
                    newer.append(moved)
                }
            }
        } catch { return } // nothing is given up while its key is not safe
        endpoints = newer + endpoints
        from.handle(.stop)
        if to.savedAt ?? .distantPast < from.savedAt ?? .distantPast {
            to.bridge = from.bridge
            to.agents = from.agents
            to.sessions = from.sessions
            to.unconfirmed = from.unconfirmed
            to.openRequests = from.openRequests
            to.indexCursor = from.indexCursor
            to.savedAt = from.savedAt
        }
        for index in outbox.entries.indices where outbox.entries[index].computer == duplicate { outbox.entries[index].computer = kept }
        let old = "\(duplicate)/", new = "\(kept)/"
        for (key, text) in drafts.texts where key.hasPrefix(old) {
            let target = new + key.dropFirst(old.count)
            if drafts.text(for: target).isEmpty { drafts.set(text, for: target) }
        }
        pins.keys = pins.keys.reduce(into: []) { keys, key in
            let key = key.hasPrefix(old) ? new + key.dropFirst(old.count) : key
            if !keys.contains(key) { keys.append(key) }
        }
        pins.changed()
        for route in router.sessionsPath {
            switch route {
            case .session(let ref) where ref.computer == duplicate, .changes(let ref, _, _) where ref.computer == duplicate:
                router.replace(ref, with: SessionRef(computer: kept, session: ref.session))
            default: break
            }
        }
        router.computersPath = router.computersPath.map { $0 == .computer(duplicate) ? .computer(kept) : $0 }
        await remove(duplicate) {
            self.reconnect(to, with: endpoints)
            self.outboxChanged()
        }
    }

    /// "Look around with sample sessions": pairs the sample computer and sets `isSample`. Pairing a real computer
    /// removes the sample computer and everything kept for it.
    public func useSamples() {
        guard !computers.contains(where: \.computer.isSample), let url = URL(string: "sample://studio-mac") else { return }
        let sample = Computer(id: ComputerID(env.newID()), name: "studio-mac", endpoints: [Endpoint(id: "sample", url: url)], pairedAt: env.now(), isSample: true)
        do { try env.secrets.write("sample", for: .token(sample.id, endpoint: "sample")) } catch { return }
        isSample = true
        add(sample)
    }

    /// Takes a computer off this phone: its connection, keys, saved files, drafts, pins and waiting messages. Routes to
    /// it close. `then` runs in the same step, before the files are deleted.
    func remove(_ id: ComputerID, then: @MainActor () -> Void = {}) async {
        guard let store = computer(id) else { return }
        store.handle(.stop)
        computers.removeAll { $0.id == id }
        for endpoint in store.computer.endpoints { try? env.secrets.write(nil, for: .token(id, endpoint: endpoint.id)) }
        let key = "\(id)/"
        for draft in drafts.texts.keys where draft.hasPrefix(key) { drafts.set("", for: draft) }
        if pins.keys.contains(where: { $0.hasPrefix(key) }) {
            pins.keys.removeAll { $0.hasPrefix(key) }
            pins.changed()
        }
        let gone = outbox.entries.filter { $0.computer == id }
        if !gone.isEmpty {
            outbox.entries.removeAll { $0.computer == id }
            outboxChanged()
        }
        changesStores = changesStores.filter { $0.value.ref.computer != id }
        archived?.removeAll { $0.ref.computer == id }
        if router.selectedSession?.computer == id { router.popToRoot(.sessions) }
        router.computersPath.removeAll { $0 == .computer(id) }
        saveSoon(Storage.computers)
        refreshHome()
        then()
        for file in gone.flatMap(\.attachments) where file.kind != .mention { try? await env.files.remove(Storage.outboxFile(file.id)) }
        await store.removeSaved()
    }

    // MARK: - Pairing

    /// How long a local address is tried again: iOS may still be asking about the local network.
    private static let localPatience = 20.0
    private static let localPause = 2.0

    private func pair(_ offer: PairingOffer) async -> PairingState {
        let started = env.now()
        let endpoint = Endpoint(id: env.newID(), url: offer.url, network: offer.network)
        while true {
            let hello: Hello
            do {
                let opened = try await env.links.open(endpoint, token: offer.token, resume: nil)
                await opened.link.close()
                hello = opened.hello
            } catch {
                let failure = (error as? BridgeError)?.linkFailure ?? .unreachable
                if failure == .unreachable, phoneOnline, offer.network == .local, env.now().timeIntervalSince(started) < AppModel.localPatience {
                    await env.sleep(AppModel.localPause)
                    if Task.isCancelled { return .offer(offer) }
                    continue
                }
                return failed(offer, failure == .unreachable && !phoneOnline ? .phoneOffline : failure)
            }
            do { return try paired(offer, at: endpoint, hello) } catch {
                guard case .failed(let offer, var lines) = failed(offer, .unauthorized) else { return .failed(offer, []) }
                for index in lines.indices where lines[index].check == .keyAccepted { lines[index].result = .failed(Wording.pairingKeyNotSaved) }
                return .failed(offer, lines)
            }
        }
    }

    /// The next pairing sheet starts in this state.
    package func startPairing(in state: PairingState) { computersWork.pairingStart = state }

    /// "Update bridge" after a pairing that failed because the bridge is too old. The update needs a computer to speak to,
    /// and the bridge accepted the key, so it is kept: its connection completes the pairing when the new bridge answers.
    /// Nil when eight are paired, or the key cannot be saved.
    public func keep(_ offer: PairingOffer) -> ComputerID? {
        for known in computers {
            guard let endpoint = known.computer.endpoints.first(where: { $0.url == offer.url }) else { continue }
            guard (try? env.secrets.write(offer.token, for: .token(known.id, endpoint: endpoint.id))) != nil else { return nil }
            reconnect(known, with: known.computer.endpoints)
            return known.id
        }
        guard computers.count(where: { !$0.computer.isSample }) < PairingRules.maxComputers else { return nil }
        let id = ComputerID(env.newID()), endpoint = Endpoint(id: env.newID(), url: offer.url, network: offer.network)
        guard (try? env.secrets.write(offer.token, for: .token(id, endpoint: endpoint.id))) != nil else { return nil }
        add(Computer(id: id, name: PairingRules.name(for: offer), endpoints: [endpoint], pairedAt: env.now()))
        dropSamples()
        return id
    }

    private func dropSamples() {
        isSample = false
        for sample in computers.filter(\.computer.isSample) { Task { await remove(sample.id) } }
    }

    private func failed(_ offer: PairingOffer, _ failure: LinkFailure) -> PairingState {
        .failed(offer, PairingRules.lines(for: failure, address: offer.url, computerName: PairingRules.name(for: offer)))
    }

    /// The handshake passed: a paired computer with this bridge gets the address and the key, else a computer is added.
    private func paired(_ offer: PairingOffer, at endpoint: Endpoint, _ hello: Hello) throws -> PairingState {
        var endpoint = endpoint
        endpoint.lastConnectedAt = env.now()
        let id: ComputerID, name: String
        if let known = computers.first(where: { $0.computer.bridgeID == hello.bridge.bridgeID && !$0.computer.isSample }) {
            var endpoints = known.computer.endpoints
            if let index = endpoints.firstIndex(where: { $0.url == offer.url }) { endpoint.id = endpoints.remove(at: index).id }
            try env.secrets.write(offer.token, for: .token(known.id, endpoint: endpoint.id))
            id = known.id
            name = known.computer.name
            reconnect(known, with: [endpoint] + endpoints)
        } else {
            guard computers.count(where: { !$0.computer.isSample }) < PairingRules.maxComputers else { return .failed(offer, []) }
            id = ComputerID(env.newID())
            name = hello.bridge.name.isEmpty ? PairingRules.name(for: offer) : hello.bridge.name
            try env.secrets.write(offer.token, for: .token(id, endpoint: endpoint.id))
            add(Computer(id: id, name: name, endpoints: [endpoint], bridgeID: hello.bridge.bridgeID, pairedAt: env.now()))
        }
        lostPairing = false
        dropSamples()
        return .paired(id, name: name, agents: hello.agents.filter(\.isUsable).map(\.name))
    }

    private func add(_ computer: Computer) {
        let store = makeStore(computer)
        computers.append(store)
        if launch == .firstRun { launch = .ready }
        saveSoon(Storage.computers)
        refreshHome()
        store.handle(.start)
    }

    /// The computer's addresses changed: its connection starts again with them.
    private func reconnect(_ store: ComputerStore, with endpoints: [Endpoint]) {
        store.handle(.stop)
        store.computer.endpoints = endpoints
        store.machine = ConnectionMachine(endpointCount: endpoints.count)
        saveSoon(Storage.computers)
        store.handle(.start)
    }
}
