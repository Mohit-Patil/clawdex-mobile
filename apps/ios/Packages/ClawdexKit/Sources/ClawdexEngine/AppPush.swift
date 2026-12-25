import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct PushWork {
    /// What waits for the end of the launch.
    var launchWaiters: [CheckedContinuation<Void, Never>] = []
    /// Counts the taps: only the last one moves the screen.
    var tap = 0
    /// The trade of Apple's token that runs, so computers that connect together share one.
    var trade: Task<String?, Never>?
    /// The two switches and "Include commands and replies" as last seen.
    var switches: [Bool]?
}

/// Notifications: permission, registration, and what a tap does.
extension AppModel {
    /// A notification was tapped. In this order: wait until `launch` is no longer `.loading`; without a paired
    /// computer for `push.bridgeID`, or without a session id, show Sessions; when the session is not in that computer's
    /// index, wait up to 10 s for its next handshake and look again (still unknown: Sessions); open the session.
    /// With `push.action` allow or reject: set `pushAnswer` to `.waiting`; wait up to 10 s until the computer is
    /// online and the request is among its open requests; answer with the option id the notification carried, but only
    /// when `PushRules.mayAnswer` holds. Whenever an action was tapped and no answer went out (the rule forbids it, 10 s
    /// are over, the bridge refused), `pushAnswer.state` becomes
    /// `.failed("Not sent from the notification. Answer here.")`.
    public func open(_ push: PushEvent) async {
        if launch == .loading { await withCheckedContinuation { pushWork.launchWaiters.append($0) } }
        pushWork.tap += 1
        let tap = pushWork.tap, deadline = env.now().addingTimeInterval(AppModel.tapPatience)
        guard let bridge = push.bridgeID, let session = push.session, let store = computers.first(where: { $0.computer.bridgeID == bridge }) else {
            return showSessions()
        }
        let ref = SessionRef(computer: store.id, session: session)
        if push.action != .open, let request = push.request { pushAnswer = PushAnswer(ref: ref, request: request, allow: push.action == .allow) }
        if store.session(session) != nil { router.open(ref) } else {
            showSessions()
            let isKnown = await wait(until: deadline, for: { store.session(session) != nil })
            // A person who went somewhere else meanwhile stays there.
            if isKnown, tap == pushWork.tap, router.tab == .sessions, router.sessionsPath.isEmpty, router.sheets.isEmpty { router.open(ref) }
        }
        if push.action != .open, let request = push.request { await answer(push, request, in: ref, on: store, before: deadline) }
    }

    /// "Allow notifications" on the notifications question: asks the system, then registers with every computer
    /// that is online (`registerPush(with:)`).
    public func enableNotifications() async {
        guard let push = env.push else { return }
        pushAuthorization = await push.requestAuthorization()
        registerEverywhere()
    }

    /// Shows the notifications question (UI spec 6.27) when it is due: the system says "not determined" and the
    /// question was never shown (`AppSettings.askedForNotifications`, set here). Called by the drain after the first
    /// message of this phone was taken by a computer.
    package func askAboutNotificationsIfDue() async {
        guard let push = env.push, wantsPushes, !settings.value.askedForNotifications else { return }
        pushAuthorization = await push.authorization()
        guard pushAuthorization == .notDetermined, !settings.value.askedForNotifications else { return }
        settings.value.askedForNotifications = true
        router.present(.allowNotifications)
    }

    /// Tells one computer where this phone's notifications go (`RegisterPush`), when its bridge offers push and it is
    /// online. With permission and at least one of the two switches on: the relay's token, traded for Apple's first
    /// when `PushRegistration.isCurrent` is false. Else without a token, which removes the registration. A failure
    /// is not shown: the next handshake sends it again. Called after every handshake, when the app comes to the
    /// front, and when a notification setting changes.
    package func registerPush(with store: ComputerStore) async {
        guard let push = env.push, !store.computer.isSample, store.isOnline, store.has(.push) else { return }
        pushAuthorization = await push.authorization()
        var token: String?
        if pushAuthorization == .allowed, wantsPushes {
            token = await relayToken(push)
            if token == nil { return }
        }
        let now = settings.value // the person may have changed it while the token was on its way
        _ = try? await store.call(RegisterPush(deviceID: env.deviceID, token: wantsPushes ? token : nil, deviceName: env.deviceName, requests: now.notifyRequests,
                                               results: now.notifyResults, showsText: now.notifyShowsText))
    }

    /// `launch` is no longer `.loading`: taps that came before go on.
    func launchEnded() {
        pushWork.switches = switches
        for waiter in pushWork.launchWaiters { waiter.resume() }
        pushWork.launchWaiters = []
    }

    /// The settings are on disk: what depends on them outside this phone follows.
    func settingsWereSaved() {
        closeImportQuestion()
        guard let before = pushWork.switches, before != switches else { return }
        pushWork.switches = switches
        registerEverywhere()
    }

    /// Whether the computers must hear from this phone again: the person changed the permission in iOS, or the relay's
    /// token is not current.
    func pushIsDue() async -> Bool {
        guard let push = env.push else { return false }
        let before = pushAuthorization
        pushAuthorization = await push.authorization()
        if pushAuthorization != before { return true }
        guard pushAuthorization == .allowed, wantsPushes, let token = try? await push.deviceToken() else { return false }
        return await registration()?.isCurrent(apnsToken: AppModel.hex(token), now: env.now()) != true
    }

    // MARK: - Registration

    private var wantsPushes: Bool { settings.value.notifyRequests || settings.value.notifyResults }
    private var switches: [Bool] { [settings.value.notifyRequests, settings.value.notifyResults, settings.value.notifyShowsText] }

    private func registerEverywhere() { for store in computers { Task { await registerPush(with: store) } } }

    private func relayToken(_ push: any PushService) async -> String? {
        if let running = pushWork.trade { return await running.value }
        let trade = Task { await self.trade(push) }
        pushWork.trade = trade
        defer { pushWork.trade = nil }
        return await trade.value
    }

    private func trade(_ push: any PushService) async -> String? {
        guard let token = try? await push.deviceToken() else { return nil }
        let apns = AppModel.hex(token), known = await registration()
        if let known, known.isCurrent(apnsToken: apns, now: env.now()) { return known.relayToken }
        guard let fresh = try? await env.relay?.relayToken(deviceToken: token, deviceID: env.deviceID, sandbox: env.pushSandbox) else {
            return known?.apnsToken == apns ? known?.relayToken : nil // an old trade of the same token still arrives
        }
        if let data = try? Storage.encoder().encode(Stored(PushRegistration(apnsToken: apns, relayToken: fresh, exchangedAt: env.now()))) {
            _ = await put(data, to: Storage.push)
        }
        return fresh
    }

    private func registration() async -> PushRegistration? {
        guard let data = try? await env.files.read(Storage.push) else { return nil }
        return try? Storage.decoder().decode(Stored<PushRegistration>.self, from: data).data
    }

    private static func hex(_ data: Data) -> String { data.map { String($0, radix: 16).leftPadded(to: 2) }.joined() }

    // MARK: - Taps

    /// How long a tap waits for its computer.
    private static let tapPatience = 10.0

    private func showSessions() {
        router.closeSheets()
        router.tab = .sessions
        router.popToRoot(.sessions)
    }

    private func wait(until deadline: Date, for condition: () -> Bool) async -> Bool {
        while !condition() {
            guard env.now() < deadline else { return false }
            await env.sleep(0.25)
        }
        return true
    }

    /// Answers with the option the notification carried, when the rule allows it. Nothing is tried twice.
    private func answer(_ push: PushEvent, _ request: RequestID, in ref: SessionRef, on store: ComputerStore, before deadline: Date) async {
        let isSent = await send(push, request, in: ref, on: store, before: deadline)
        if isSent {
            store.replaceRequests(of: ref.session, with: store.openRequests.filter { $0.sessionID == ref.session && $0.id != request })
        }
        guard pushAnswer?.request == request else { return }
        if isSent { pushAnswer = nil } else { pushAnswer?.state = .failed(Wording.notSentFromNotification) }
    }

    private func send(_ push: PushEvent, _ request: RequestID, in ref: SessionRef, on store: ComputerStore, before deadline: Date) async -> Bool {
        let allows = push.action == .allow
        guard settings.value.notifyShowsText, let option = allows ? push.allowOptionID : push.rejectOptionID,
              await wait(until: deadline, for: { store.isOnline && store.liveLink != nil && store.openRequests.contains { $0.id == request } }),
              let asked = store.openRequests.first(where: { $0.id == request }), asked.sessionID == ref.session,
              asked.options.first(where: { $0.id == option })?.kind == (allows ? .allowOnce : .rejectOnce),
              PushRules.mayAnswer(asked, optionID: option, showsText: settings.value.notifyShowsText), store.feeds[ref.session]?.answering == nil else { return false }
        return await within(max(1, deadline.timeIntervalSince(env.now()))) {
            do { _ = try await store.call(AnswerRequest(request: request, choice: .option(id: option))) } catch { return false }
            return true
        } ?? false
    }
}
