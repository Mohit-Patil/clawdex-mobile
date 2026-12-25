import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LifeWork {
    /// The app is not on screen: nothing connects until it comes back.
    var isAway = false
    /// When the app came to the front. Nil while it is away.
    var frontSince: Date?
}

/// The app's way to the background and back, and forgetting a computer.
extension AppModel {
    /// The app came to the front. In this order: every computer gets `.retryNow`, which connects an idle, waiting or
    /// blocked link at once; every computer that is online is sent `SetPresence(active: true)`, which also proves
    /// its link: without an answer within `Backoff.returnAnswerSeconds` the store gets `.lost(.timedOut)`; when
    /// `PushRegistration.isCurrent` is false, every computer that answered gets `registerPush(with:)`. The outbox
    /// needs no call here: every handshake drains it.
    package func becameActive() async {
        lifeWork.isAway = false
        countTimeInFront()
        guard launch != .loading else { return } // `start()` connects
        let pushIsDue = Task { await self.pushIsDue() }
        for store in computers {
            if store.isOnline, store.liveLink != nil {
                // Not awaited: the next phase waits for this one, and leaving must not wait for a silent computer.
                Task { if await prove(store), await pushIsDue.value { await registerPush(with: store) } }
            } else {
                store.handle(.retryNow)
                if !phoneOnline, !store.computer.isSample { store.handle(.phoneOffline) }
            }
        }
    }

    /// The app left the screen. Everything runs inside `env.background`, in this order: `SetPresence(active: false)`
    /// to every online computer, waiting at most 1 s for the answers, so the bridge sends pushes again at once; every
    /// changed file is written (`saveNow()`, and `ComputerStore.saveNow()` of every computer); every computer gets
    /// `.stop`. No timer is involved: the return sends `.retryNow`. The seconds the app was in front are added to
    /// `AppSettings.foregroundSeconds`.
    package func enteredBackground() async {
        await env.background { [weak self] in await self?.leave() }
    }

    /// Removes a computer, its token, its caches, its drafts and its waiting messages, and unregisters this phone's
    /// pushes there when it is online. Nothing else changes on the computer.
    public func forget(_ id: ComputerID) async {
        guard let store = computer(id) else { return }
        if store.isOnline, store.has(.push), !store.computer.isSample {
            await within(2) { _ = try? await store.call(RegisterPush(deviceID: self.env.deviceID, token: nil, deviceName: self.env.deviceName)) }
        }
        await remove(id)
        isSample = computers.contains { $0.computer.isSample }
    }

    /// From now on the time counts as time in front, if it does not already.
    func countTimeInFront() { if lifeWork.frontSince == nil { lifeWork.frontSince = env.now() } }

    /// Runs `work` and returns its answer, or nil when it has none after `seconds`. The work itself goes on.
    @discardableResult func within<Value: Sendable>(_ seconds: Double, _ work: @escaping @MainActor () async -> Value) async -> Value? {
        let race = Race<Value>()
        return await withCheckedContinuation { waiter in
            race.waiter = waiter
            let timer = Task { [env] in
                await env.sleep(seconds)
                race.end(nil)
            }
            Task {
                race.end(await work())
                timer.cancel()
            }
        }
    }

    private func leave() async {
        lifeWork.isAway = true
        if let since = lifeWork.frontSince { settings.value.foregroundSeconds += max(0, env.now().timeIntervalSince(since)) }
        lifeWork.frontSince = nil
        let goodbyes = computers.filter { $0.isOnline && $0.liveLink != nil }.map { store in Task { _ = try? await store.call(SetPresence(active: false)) } }
        if !goodbyes.isEmpty { await within(1) { for goodbye in goodbyes { await goodbye.value } } }
        await saveNow()
        await saveViewedNow()
        for store in computers {
            await store.saveNow()
            store.handle(.stop)
        }
    }

    /// Asks a computer whose link was open while the app was away. True when it answered in time; else the link is lost.
    private func prove(_ store: ComputerStore) async -> Bool {
        let link = store.linkNumber
        let answered = await within(Backoff.returnAnswerSeconds) {
            do { _ = try await store.call(SetPresence(active: true)) } catch let error as BridgeError {
                return ![.offline, .timeout].contains(error.code)
            } catch { return false }
            return true
        }
        guard store.linkNumber == link, store.liveLink != nil else { return false }
        if answered != true { store.handle(.lost(.timedOut)) }
        return answered == true
    }
}

/// The first of two answers.
@MainActor private final class Race<Value: Sendable> {
    var waiter: CheckedContinuation<Value?, Never>?
    func end(_ value: Value?) {
        waiter?.resume(returning: value)
        waiter = nil
    }
}
