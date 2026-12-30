import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

/// iOS's side of notifications: what the person decided, Apple's token, and taps.
final class FakePushes: PushService {
    struct State { var authorization: PushAuthorization; var token = Data([0x0a, 0xff]); var asked = 0 }
    let state: Mutex<State>
    let stream = AsyncStream<PushEvent>.makeStream()
    init(_ authorization: PushAuthorization = .allowed) { state = Mutex(State(authorization: authorization)) }
    func authorization() async -> PushAuthorization { state.withLock { $0.authorization } }
    func requestAuthorization() async -> PushAuthorization {
        state.withLock {
            $0.asked += 1
            $0.authorization = .allowed
            return .allowed
        }
    }
    func deviceToken() async throws -> Data { state.withLock { $0.token } }
    func taps() -> AsyncStream<PushEvent> { stream.stream }
    func removeDelivered(requests: [RequestID], sessions: [SessionID]) async {}
}

final class FakeRelay: PushRelay {
    let trades = Mutex(0)
    let isDown = Mutex(false)
    func relayToken(deviceToken: Data, deviceID: String, sandbox: Bool) async throws -> String {
        if isDown.withLock({ $0 }) { throw BridgeError(.offline) }
        return trades.withLock { $0 += 1; return "relay-\($0)" }
    }
}

@MainActor struct AppPushTests {
    let pushes = FakePushes(), relay = FakeRelay()

    private func registrations(_ link: ScriptedLink?) -> [RegisterPush] { link?.calls.compactMap { $0 as? RegisterPush } ?? [] }
    private func answers(_ link: ScriptedLink?) -> [AnswerRequest] { link?.calls.compactMap { $0 as? AnswerRequest } ?? [] }

    private nonisolated static func approval(_ command: String = "npm test") -> Request {
        Request(id: "r1", sessionID: "codex:s1", agentID: "codex", title: "Run", body: .approval(
            ApprovalDetail(toolKind: .execute, command: command),
            options: [RequestOption(id: "yes", name: "Yes", kind: .allowOnce), RequestOption(id: "no", name: "No", kind: .rejectOnce)]), createdAt: Date(timeIntervalSince1970: 0))
    }

    private func tap(_ action: PushEvent.Action = .open, session: SessionID = "codex:s1", bridge: String? = "b1") -> PushEvent {
        PushEvent(kind: .approval, bridgeID: bridge, session: session, request: "r1", allowOptionID: "yes", rejectOptionID: "no", action: action)
    }

    private func hello(_ phone: Phone, sessions: [SessionSummary] = [Phone.session], requests: [Request] = []) {
        phone.links.setHello(Hello(bridge: Phone.bridge, agents: [Agent(id: "codex", name: "Codex")], sessions: sessions, openRequests: requests))
    }

    @Test func theQuestionIsAskedOnce() async throws {
        let pushes = FakePushes(.notDetermined), phone = Phone(push: pushes, relay: relay), store = try await phone.startOnline()
        await phone.model.askAboutNotificationsIfDue()
        #expect(phone.model.router.sheets == [.allowNotifications])
        phone.model.router.closeSheets()
        await phone.model.askAboutNotificationsIfDue()
        #expect(phone.model.router.sheets.isEmpty && pushes.state.withLock { $0.asked } == 0)
        await phone.model.enableNotifications()
        #expect(await until { registrations(phone.links.links.first).last?.token == "relay-1" } && store.isOnline)
        // A person who already decided is not asked, nor one who turned notifications off in the old app.
        let decided = Phone(push: FakePushes(.denied)), off = Phone(push: FakePushes(.notDetermined))
        off.model.settings.value.notifyRequests = false
        off.model.settings.value.notifyResults = false
        await decided.model.askAboutNotificationsIfDue()
        await off.model.askAboutNotificationsIfDue()
        #expect(decided.model.router.sheets.isEmpty && off.model.router.sheets.isEmpty)
    }

    @Test func registersAfterAHandshake() async throws {
        let phone = Phone(push: pushes, relay: relay), store = try await phone.startOnline(), link = phone.links.links.first
        #expect(await until { registrations(link).count == 1 })
        let first = try #require(registrations(link).first)
        #expect(first.deviceID == "device" && first.token == "relay-1" && first.requests && first.results && first.showsText)
        #expect(try await phone.files.stored(Storage.push) == PushRegistration(apnsToken: "0aff", relayToken: "relay-1", exchangedAt: phone.clock.now))
        // Current: no second trade. After 7 days, or with another token of Apple's: a new one.
        await phone.model.registerPush(with: store)
        #expect(relay.trades.withLock { $0 } == 1)
        await phone.clock.advance(7 * 86_400)
        await phone.model.registerPush(with: store)
        pushes.state.withLock { $0.token = Data([1]) }
        await phone.model.registerPush(with: store)
        #expect(registrations(link).map(\.token) == ["relay-1", "relay-1", "relay-2", "relay-3"])
        // A relay that is down does not end notifications.
        await phone.clock.advance(7 * 86_400)
        relay.isDown.withLock { $0 = true }
        await phone.model.registerPush(with: store)
        #expect(registrations(link).last?.token == "relay-3")
    }

    @Test func withoutPermissionTheRegistrationIsRemoved() async throws {
        let phone = Phone(push: pushes, relay: relay), store = try await phone.startOnline(), link = phone.links.links.first
        #expect(await until { registrations(link).count == 1 })
        // Both switches off, saved: the computer hears of it without a new connection.
        phone.model.settings.value.notifyRequests = false
        phone.model.settings.value.notifyResults = false
        await phone.model.saveNow()
        #expect(await until { registrations(link).count == 2 })
        #expect(registrations(link).last?.token == nil)
        phone.model.settings.value.notifyRequests = true
        pushes.state.withLock { $0.authorization = .denied }
        await phone.model.registerPush(with: store)
        #expect(registrations(link).last?.token == nil && phone.model.pushAuthorization == .denied)
    }

    @Test func aTapWaitsForTheLaunchAndOpensTheSession() async throws {
        let phone = Phone(push: pushes, relay: relay)
        try await phone.pair()
        try await phone.files.put(IndexSnapshot(bridgeID: "b1", cursor: nil, savedAt: phone.clock.now, bridge: Phone.bridge, agents: [], sessions: [Phone.session]), at: Storage.index("c1"))
        let early = Task { await phone.model.open(tap()) }
        await settle()
        #expect(phone.model.router.selectedSession == nil)
        await phone.model.start()
        await early.value
        #expect(phone.model.router.selectedSession == SessionRef(computer: "c1", session: "codex:s1"))
        // A bridge before 6.0 does not name itself: Sessions.
        pushes.stream.continuation.yield(tap(bridge: nil))
        #expect(await until { phone.model.router.sessionsPath.isEmpty })
    }

    @Test func aTapForAnUnknownSessionWaitsForTheNextHandshake() async throws {
        let phone = Phone(push: pushes, relay: relay)
        phone.links.refuse(BridgeError(.offline))
        try await phone.pair()
        await phone.model.start()
        phone.model.router.tab = .settings
        let opening = Task { await phone.model.open(tap()) }
        #expect(await until { phone.model.router.tab == .sessions && phone.clock.asked.contains(0.25) })
        phone.links.refuse(nil)
        phone.model.computers[0].retryNow()
        #expect(await until { phone.model.computers[0].session("codex:s1") != nil })
        await phone.clock.advance(0.25)
        await opening.value
        #expect(phone.model.router.selectedSession?.session == "codex:s1")
        // Never heard of: Sessions, and no longer than 10 s.
        let lost = Task { await phone.model.open(tap(session: "codex:gone")) }
        #expect(await until { phone.clock.asked.count(where: { $0 == 0.25 }) == 2 })
        await phone.clock.advance(10)
        await lost.value
        #expect(phone.model.router.sessionsPath.isEmpty && phone.model.router.tab == .sessions)
    }

    @Test func pushActionAnswersOnlyWhenTheRuleAllows() async throws {
        let phone = Phone(push: pushes, relay: relay)
        hello(phone, requests: [Self.approval()])
        let store = try await phone.startOnline(), link = phone.links.links.first
        link?.on(AnswerRequest.self) { _ in AnswerReceipt(applied: true, request: Self.approval()) }
        await phone.model.open(tap(.reject))
        #expect(answers(link).map(\.choice) == [.option(id: "no")] && phone.model.pushAnswer == nil && store.openRequests.isEmpty)
        // Part of this command was not on the notification.
        store.openRequests = [Self.approval("npm test\nrm -rf /")]
        await phone.model.open(tap(.allow))
        #expect(answers(link).count == 1 && phone.model.pushAnswer?.state == .failed("Not sent from the notification. Answer here."))
        #expect(phone.model.router.selectedSession?.session == "codex:s1")
        // An option that does not do what the button said.
        store.openRequests = [Self.approval()]
        await phone.model.open(PushEvent(kind: .approval, bridgeID: "b1", session: "codex:s1", request: "r1", allowOptionID: "no", rejectOptionID: "yes", action: .reject))
        #expect(answers(link).count == 1)
    }

    @Test func anAnswerThatDidNotGoOutSaysSo() async throws {
        let failed = PushAnswer.State.failed("Not sent from the notification. Answer here.")
        let phone = Phone(push: pushes, relay: relay)
        hello(phone, requests: [Self.approval()])
        let store = try await phone.startOnline(), link = phone.links.links.first
        // Notifications without text: the command was not on it.
        phone.model.settings.value.notifyShowsText = false
        await phone.model.open(tap(.allow))
        #expect(phone.model.pushAnswer?.state == failed)
        phone.model.settings.value.notifyShowsText = true
        // Refused by the bridge.
        link?.fail("AnswerRequest", with: BridgeError(.internalError))
        await phone.model.open(tap(.allow))
        #expect(answers(link).count == 1 && phone.model.pushAnswer?.state == failed)
        // The computer does not come back within 10 s.
        phone.links.refuse(BridgeError(.offline))
        store.handle(.lost(.unreachable))
        let waiting = Task { await phone.model.open(tap(.allow)) }
        #expect(await until { phone.clock.asked.contains(0.25) })
        #expect(phone.model.pushAnswer?.state == .waiting)
        await phone.clock.advance(10)
        await waiting.value
        #expect(answers(link).count == 1 && phone.model.pushAnswer?.state == failed)
    }
}
