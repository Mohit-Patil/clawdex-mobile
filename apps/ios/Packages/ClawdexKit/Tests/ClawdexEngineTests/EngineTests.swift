import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Testing

struct ShellLayoutTests {
    @Test func breakpoints() {
        #expect(ShellLayout.resolve(width: 402, height: 874) == .phone)
        #expect(ShellLayout.resolve(width: 699, height: 900) == .phone)
        #expect(ShellLayout.resolve(width: 874, height: 402) == .phone) // an iPhone on its side is too low for panes
        #expect(ShellLayout.resolve(width: 744, height: 1133) == .twoPane(sidebar: 280))
        #expect(ShellLayout.resolve(width: 1099, height: 800) == .twoPane(sidebar: 297))
        #expect(ShellLayout.resolve(width: 1194, height: 834) == .threePane(sidebar: 322, inspector: 364))
        #expect(ShellLayout.resolve(width: 1366, height: 1024) == .threePane(sidebar: 340, inspector: 417))
    }

    @Test func conversationKeepsItsMinimum() {
        guard case .threePane(let sidebar, let inspector) = ShellLayout.resolve(width: 1100, height: 800) else { Issue.record("not three panes"); return }
        #expect(1100 - sidebar - inspector - 4 * ShellLayout.paneGap >= ShellLayout.minimumConversation)
    }
}

struct StatusSlotTests {
    let base = SessionSummary(id: "s", agentID: "a", title: "t", cwd: "/p", lastActivityAt: Date(timeIntervalSince1970: 1000))

    @Test func order() {
        var summary = base
        summary.phase = .needsApproval
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: true) == .approve)
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 1, isOnline: false) == .queued)
        // What cannot be checked shows the row's own age, never a status that may be out of date.
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: false) == .stale(at: base.lastActivityAt))
        summary.phase = .idle
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: true) == .quiet(at: base.lastActivityAt))
        summary.unread = true
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: true) == .done)
        summary.phase = .failed
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: true) == .failed)
        summary.phase = .working
        summary.phaseSince = Date(timeIntervalSince1970: 900)
        #expect(StatusSlot.resolve(summary, waitingOnPhone: 0, isOnline: true) == .running(since: Date(timeIntervalSince1970: 900)))
    }
}

struct HomeSectionsTests {
    func source(online: Bool = true) -> HomeSource {
        HomeSource(computer: Computer(id: DemoFixtures.studio, name: "studio-mac", endpoints: [], pairedAt: DemoFixtures.now), isOnline: online,
                   savedAt: DemoFixtures.ago(300), agents: DemoFixtures.agents, sessions: DemoFixtures.studioSessions(),
                   openRequests: [DemoFixtures.commandRequest, DemoFixtures.storageQuestion, DemoFixtures.migrateQuestion])
    }

    @Test func groupsByWhatNeedsThePerson() {
        let sections = HomeSections.build([source()], filter: HomeFilter(), search: "", now: DemoFixtures.now)
        #expect(sections.map(\.title) == ["Needs you", "Running", "Recent", "Earlier"])
        #expect(sections[0].rows.map(\.title) == ["Move settings to the new schema", "Add rate limiting to the upload API"]) // longest wait first
        #expect(sections[1].rows.first?.title == "Extract strings for translation") // newest start first
        #expect(sections[3].rows.map(\.title) == ["Replace the icon font with symbols"])
        #expect(sections[0].rows[1].contextIsCode && sections[0].rows[1].context == "npm run db:migrate -- --env staging")
        #expect(sections[0].rows[0].context == "Which storage should the cache use?" && !sections[0].rows[0].contextIsCode) // the oldest open request
        #expect(sections[0].rows[1].computerName == nil) // one computer: no name on the row
    }

    @Test func pinnedSessionsHaveTheirOwnSection() {
        var pinned = source()
        pinned.pinned = [DemoFixtures.readme.session, DemoFixtures.rateLimit.session]
        let sections = HomeSections.build([pinned], filter: HomeFilter(), search: "", now: DemoFixtures.now)
        #expect(sections.map(\.title) == ["Needs you", "Running", "Pinned", "Recent", "Earlier"])
        #expect(sections[2].rows.map(\.title) == ["Explain how uploads are stored"]) // a pinned row that needs the person stays in Needs you
        #expect(sections[0].rows.contains { $0.ref == DemoFixtures.rateLimit && $0.isPinned })
        #expect(!sections[3].rows.contains { $0.ref == DemoFixtures.readme }) // a row is in exactly one section
    }

    @Test func offlineComputerLosesItsSections() {
        let sections = HomeSections.build([source(online: false)], filter: HomeFilter(), search: "", now: DemoFixtures.now)
        #expect(sections.map(\.title) == ["Recent", "Earlier"])
        #expect(sections[0].rows.allSatisfy { $0.isStale })
        #expect(sections[0].rows.contains { $0.context == "Was waiting for your answer" })
    }

    @Test func searchAndFilters() {
        var untitled = source()
        untitled.sessions[0].title = ""
        let found = HomeSections.build([untitled], filter: HomeFilter(), search: "new session", now: DemoFixtures.now).flatMap(\.rows)
        #expect(found.contains { $0.id.session == untitled.sessions[0].id && $0.title == "New session" })
        #expect(HomeSections.build([source()], filter: HomeFilter(), search: "flaky STORE", now: DemoFixtures.now).flatMap(\.rows).map(\.title) == ["Fix flaky checkout test"])
        var filter = HomeFilter()
        filter.agent = DemoFixtures.claude
        #expect(HomeSections.build([source()], filter: filter, search: "", now: DemoFixtures.now).flatMap(\.rows).count == 1)
        filter = HomeFilter()
        filter.grouping = .project
        #expect(HomeSections.build([source()], filter: filter, search: "", now: DemoFixtures.now).first?.title == "storefront-web")
    }
}

struct StartedHereTests {
    private func row(_ id: SessionID, _ origin: SessionOrigin, phase: SessionPhase = .idle) -> SessionSummary {
        var row = SessionSummary(id: id, agentID: "codex", title: id.rawValue, cwd: "/x", lastActivityAt: DemoFixtures.now)
        row.origin = origin
        row.phase = phase
        return row
    }
    private func source(_ rows: [SessionSummary], waiting: [SessionID: Int] = [:]) -> HomeSource {
        HomeSource(computer: Computer(id: "c1", name: "studio-mac", endpoints: [], pairedAt: DemoFixtures.now), isOnline: true, agents: [], sessions: rows, waitingOnPhone: waiting)
    }

    @Test func theSettingLeavesOutWhatWasStartedElsewhere() {
        let sources = [source([row("ours", .bridge), row("theirs", .elsewhere), row("asks", .elsewhere, phase: .needsAnswer), row("queued", .elsewhere)], waiting: ["queued": 1])]
        func shown(_ only: Bool) -> Set<String> {
            Set(HomeSections.build(sources, filter: HomeFilter(), search: "", onlyStartedHere: only, now: DemoFixtures.now).flatMap(\.rows).map(\.title))
        }
        #expect(shown(false) == ["ours", "theirs", "asks", "queued"])
        #expect(shown(true) == ["ours", "asks", "queued"])
    }

    @Test func anEmptyListSaysWhy() {
        let sources = [source([row("theirs", .elsewhere)])]
        #expect(HomeEmpty.resolve(sources, notices: [], filter: HomeFilter(), search: "", onlyStartedHere: true) == .noneStartedHere)
        #expect(HomeEmpty.resolve(sources, notices: [], filter: HomeFilter(), search: "zzz", onlyStartedHere: true) == .noResults)
        #expect(HomeEmpty.resolve([source([])], notices: [], filter: HomeFilter(), search: "", onlyStartedHere: true) == .noSessions)
    }

    @Test @MainActor func theListReadsOnUntilItHasRows() async {
        let bench = Bench(), theirs = row("codex:t", .elsewhere), ours = row("codex:o", .bridge)
        bench.links.setHello(Hello(bridge: BridgeInfo(bridgeID: "b1", instanceID: "i", version: "6.0.0"), agents: [Agent(id: "codex", name: "Codex")],
                                   sessions: [row("codex:s1", .elsewhere)], nextPage: "p2"))
        bench.store.handle(.start)
        await settle()
        bench.links.links[0].on(LoadSessions.self) { $0.page == "p2" ? SessionPage(sessions: [theirs], nextPage: "p3") : SessionPage(sessions: [ours]) }
        await bench.model.fillHome()
        #expect(bench.store.hasMoreSessions)
        bench.model.settings.value.onlyStartedHere = true
        #expect(bench.model.home.onlyStartedHere)
        await bench.model.fillHome()
        #expect(!bench.store.hasMoreSessions && bench.store.sessions.contains { $0.id == "codex:o" })
    }
}

struct WordingTests {
    @Test func durations() {
        #expect(Wording.duration(48.9) == "48s")
        #expect(Wording.duration(134) == "2m 14s")
        #expect(Wording.duration(182) == "3m 02s")
        #expect(Wording.duration(3900) == "1h 05m")
    }

    @Test func ages() {
        let now = DemoFixtures.now, calendar = DemoFixtures.calendar
        #expect(Wording.age(of: now.addingTimeInterval(-30), now: now, calendar: calendar) == "now")
        #expect(Wording.age(of: now.addingTimeInterval(-720), now: now, calendar: calendar) == "12m")
        #expect(Wording.age(of: now.addingTimeInterval(-3 * 3600), now: now, calendar: calendar) == "3h")
        #expect(Wording.age(of: now.addingTimeInterval(-2 * 86_400), now: now, calendar: calendar) == "Mon")
        #expect(Wording.age(of: now.addingTimeInterval(-9 * 86_400), now: now, calendar: calendar) == "5 Jan")
        #expect(Wording.age(of: now.addingTimeInterval(-40 * 86_400), now: now, calendar: calendar) == "5 Dec 2025")
        #expect(Wording.clock(now.addingTimeInterval(-300), now: now, calendar: calendar) == "9:36")
        #expect(Wording.clock(now.addingTimeInterval(-300), now: now, calendar: calendar, twelveHour: true) == "9:36 AM")
        // A time that is not today names its day, as `age` does.
        #expect(Wording.clock(now.addingTimeInterval(-2 * 86_400 - 300), now: now, calendar: calendar) == "Mon 9:36")
        #expect(Wording.clock(now.addingTimeInterval(-9 * 86_400 - 300), now: now, calendar: calendar) == "5 Jan 9:36")
    }

    @Test func tokensAndFailedRuns() {
        #expect(Wording.tokens(870) == "870" && Wording.tokens(41_200) == "41K" && Wording.tokens(272_000) == "272K" && Wording.tokens(1_250_000) == "1.2M")
        #expect(Wording.failedRun(cutOffStep: "swift test", changedFiles: 2) == "The run stopped while swift test was running. The 2 files it changed are still changed.")
        #expect(Wording.failedRun(cutOffStep: nil, changedFiles: 1) == "The 1 file it changed is still changed.")
        #expect(Wording.failedRun(cutOffStep: nil, changedFiles: 0).isEmpty)
        let plan = Plan(entries: [PlanEntry(id: 1, text: "a", state: .done), PlanEntry(id: 2, text: "b", state: .inProgress), PlanEntry(id: 3, text: "c", state: .pending)])
        #expect(plan.current?.number == 2 && plan.current?.total == 3 && plan.current?.text == "b")
        #expect(Plan(entries: [PlanEntry(id: 1, text: "a", state: .pending)]).current == nil)
        #expect(HomeSections.startedElsewhere(DemoFixtures.studioSessions(), now: DemoFixtures.now).map(\.id) == [DemoFixtures.readme.session])
    }

    @Test func foldAndChanges() {
        #expect(Wording.fold(.running, seconds: 134, steps: 9) == ("Running", "2m 14s · 9 steps"))
        #expect(Wording.fold(.stopped, seconds: 40, steps: 1) == ("You stopped it after", "40s · 1 step"))
        // A run the phone holds no times for has no number to show.
        #expect(Wording.fold(.finished, seconds: nil, steps: 3) == ("Ran", "3 steps"))
        #expect(Wording.fold(.stopped, seconds: nil, steps: 0) == ("You stopped it", ""))
        #expect(Wording.hiddenSteps(112) == "112 earlier steps" && Wording.hiddenSteps(1) == "1 earlier step" && Wording.hiddenSteps(0) == "Earlier in this run")
        #expect(Wording.stops(runs: 2, requests: 1, queued: 3, computer: "studio-mac") == "2 runs on studio-mac will stop. 1 request and 3 queued messages are dropped.")
        #expect(Wording.stops(runs: 0, requests: 0, queued: 0, computer: "studio-mac") == nil)
        #expect(Wording.stopsUncounted(computer: "studio-mac") == "Runs on studio-mac stop while the bridge updates.")
        let files = [ChangedFile(path: "a.ts"), ChangedFile(path: "b.ts")]
        #expect(Wording.cutFiles(ChangeSet(cwd: "/x", files: files)) == nil)
        #expect(Wording.cutFiles(ChangeSet(cwd: "/x", files: files, total: 1240)) == "Showing 2 of 1,240 files.")
        // The computer's own words about a time-out are kept; an unknown choice of a card is not a setting.
        #expect(Wording.failure(BridgeError(.timeout, message: "Git took too long.")).detail == "Git took too long.")
        #expect(Wording.failure(BridgeError(.optionUnknown)).text == "This choice is no longer offered.")
        #expect(Wording.changes(additions: 71, deletions: 2, files: 3) == "+71 \u{2212}2 in 3 files")
    }
}

struct ConnectionMachineTests {
    let now = Date(timeIntervalSince1970: 0)

    @Test func backoff() {
        #expect((1...6).map { Backoff.delay(attempt: $0, jitter: 0) } == [1, 2, 5, 10, 10, 10]) // the contract's schedule
        #expect(Backoff.delay(attempt: 2, jitter: 1) == 2.4)
        #expect(Backoff.delay(attempt: 2, jitter: -5) == 1.6)
    }

    @Test func connectLoseRetry() {
        var machine = ConnectionMachine(endpointCount: 1)
        #expect(machine.handle(.start, now: now) == [.open(endpoint: 0)])
        #expect(machine.handle(.opened, now: now) == [])
        #expect(machine.state == .online)
        #expect(machine.handle(.lost(.closedByBridge), now: now) == [.close, .schedule(after: 1)])
        #expect(machine.state == .waiting(retryAt: now.addingTimeInterval(1), cause: .closedByBridge))
        #expect(machine.handle(.retryDue, now: now) == [.open(endpoint: 0)])
        #expect(machine.handle(.lost(.unreachable), now: now) == [.close, .schedule(after: 2)])
        #expect(machine.handle(.retryNow, now: now) == [.cancelSchedule, .open(endpoint: 0)])
        #expect(machine.handle(.opened, now: now) == [])
        #expect(machine.failures == 0)
    }

    @Test func failuresThatNeedThePersonStopRetrying() {
        var machine = ConnectionMachine(endpointCount: 1)
        _ = machine.handle(.start, now: now)
        #expect(machine.handle(.lost(.unauthorized), now: now) == [.close])
        #expect(machine.state == .blocked(.unauthorized))
        var noToken = ConnectionMachine(endpointCount: 1)
        _ = noToken.handle(.start, now: now)
        #expect(noToken.handle(.lost(.bridgeHasNoToken), now: now) == [.close])
        #expect(machine.handle(.retryDue, now: now) == [])
        #expect(machine.handle(.retryNow, now: now) == [.cancelSchedule, .open(endpoint: 0)])
    }

    @Test func secondAddressIsTriedBeforeWaiting() {
        var machine = ConnectionMachine(endpointCount: 2)
        _ = machine.handle(.start, now: now)
        #expect(machine.handle(.lost(.unreachable), now: now) == [.close, .open(endpoint: 1)])
        #expect(machine.handle(.lost(.unreachable), now: now) == [.close, .schedule(after: 1)])
        #expect(machine.endpoint == 0)
    }

    @Test func phoneOfflineWaitsWithoutATimer() {
        var machine = ConnectionMachine(endpointCount: 1)
        _ = machine.handle(.start, now: now)
        _ = machine.handle(.opened, now: now)
        #expect(machine.handle(.phoneOffline, now: now) == [.cancelSchedule, .close])
        #expect(machine.handle(.retryDue, now: now) == [])
        #expect(machine.handle(.retryNow, now: now) == [.cancelSchedule, .open(endpoint: 0)])
        #expect(machine.handle(.stop, now: now) == [.cancelSchedule, .close])
        #expect(machine.state == .idle)
    }

    @Test func returnAfterStopReconnects() {
        // The app went to the background (`.stop`) and came back (`.retryNow`): the computer connects again.
        var machine = ConnectionMachine(endpointCount: 1)
        _ = machine.handle(.start, now: now)
        _ = machine.handle(.opened, now: now)
        _ = machine.handle(.stop, now: now)
        #expect(machine.handle(.retryNow, now: now) == [.open(endpoint: 0)])
        #expect(machine.state == .connecting(attempt: 1))
        #expect(machine.handle(.retryNow, now: now) == []) // a second return while connecting changes nothing
    }

    @Test func troubleIsShownLateAndRecoveryAtOnce() {
        var delay = TroubleDelay()
        #expect(delay.update(.connecting(attempt: 1), now: now) == .connecting(attempt: 1))
        #expect(delay.update(.online, now: now) == .online)
        #expect(delay.update(.connecting(attempt: 1), now: now.addingTimeInterval(1)) == .online)
        #expect(delay.update(.online, now: now.addingTimeInterval(1.3)) == .online)
        #expect(delay.update(.connecting(attempt: 1), now: now.addingTimeInterval(2)) == .online)
        #expect(delay.update(.connecting(attempt: 1), now: now.addingTimeInterval(2.8)) == .connecting(attempt: 1))
    }

    @Test func aFailureStaysWhileANewTryRuns() {
        var delay = TroubleDelay()
        func at(_ seconds: Double) -> Date { now.addingTimeInterval(seconds) }
        let first = LinkState.waiting(retryAt: at(10), cause: .unreachable), next = LinkState.waiting(retryAt: at(20), cause: .timedOut)
        #expect(delay.update(.connecting(attempt: 1), now: now) == .connecting(attempt: 1))
        #expect(delay.update(first, now: now) == first && !delay.isRetrying)
        // The try is refused within milliseconds. It shows for 0.8 s, and the cause never leaves the screen.
        #expect(delay.update(.connecting(attempt: 2), now: at(10)) == .waiting(retryAt: at(10), cause: .unreachable) && delay.isRetrying)
        #expect(delay.update(next, now: at(10.01)) == .waiting(retryAt: at(10), cause: .unreachable) && delay.isRetrying)
        #expect(delay.due == at(10.8))
        #expect(delay.update(next, now: at(10.8)) == next && !delay.isRetrying && delay.due == nil)
        // A second address belongs to the same try, and a slow try says what came of it at once.
        _ = delay.update(.connecting(attempt: 3), now: at(20))
        #expect(delay.update(.connecting(attempt: 4), now: at(25)) == .waiting(retryAt: at(20), cause: .timedOut))
        #expect(delay.update(.blocked(.unauthorized), now: at(26)) == .blocked(.unauthorized))
        // Blocked stays blocked while it is checked; an answer shows at once.
        #expect(delay.update(.connecting(attempt: 5), now: at(30)) == .blocked(.unauthorized) && delay.isRetrying)
        #expect(delay.update(.online, now: at(30.1)) == .online && !delay.isRetrying)
    }

    @Test func aPhoneThatIsBackOnlineAndAStopLeaveNoFailure() {
        var delay = TroubleDelay()
        _ = delay.update(.waiting(retryAt: .distantFuture, cause: .phoneOffline), now: now)
        #expect(delay.update(.connecting(attempt: 1), now: now) == .connecting(attempt: 1) && !delay.isRetrying)
        _ = delay.update(.waiting(retryAt: now, cause: .unreachable), now: now)
        _ = delay.update(.connecting(attempt: 2), now: now)
        #expect(delay.update(.idle, now: now) == .idle && !delay.isRetrying)
    }

    @Test func theNextTryIsAlwaysSaid() {
        func line(_ link: LinkState, _ isRetrying: Bool = false) -> String { ComputerRules.nextTry(link, isRetrying: isRetrying, now: now) }
        let waiting = LinkState.waiting(retryAt: now.addingTimeInterval(7.2), cause: .unreachable)
        #expect(line(waiting) == "Trying again in 8 s." && line(waiting, true) == "Trying again now.")
        #expect(line(.waiting(retryAt: .distantFuture, cause: .phoneOffline)) == "Trying again when this phone is online.")
        #expect(line(.blocked(.notABridge)) == "Tap Check again when this is fixed." && line(.blocked(.notABridge), true) == "Trying again now.")
    }
}

struct RuleTests {
    @Test func composerTriggers() {
        #expect(ComposerRules.trigger(in: "fix @src/li") == .mention(query: "src/li"))
        #expect(ComposerRules.trigger(in: "/rev") == .command(query: "rev"))
        #expect(ComposerRules.trigger(in: "run /rev") == nil)
        #expect(ComposerRules.trigger(in: "fix @src ") == nil)
        #expect(ComposerRules.trigger(in: "mail a@b.c") == nil)
        #expect(ComposerRules.completing("fix @src/li", with: "@src/lib/dates.ts") == "fix @src/lib/dates.ts ")
        #expect(ComposerRules.completing("/rev", with: "/review") == "/review ")
    }

    @Test func composerButtons() {
        #expect(ComposerRules.button(hasDraft: false, turnRunning: false, isOnline: true, canSend: true, canStop: true) == .disabled)
        #expect(ComposerRules.button(hasDraft: false, turnRunning: true, isOnline: true, canSend: true, canStop: true) == .stop)
        #expect(ComposerRules.button(hasDraft: true, turnRunning: true, isOnline: true, canSend: true, canStop: true) == .send)
        #expect(ComposerRules.button(hasDraft: true, turnRunning: false, isOnline: false, canSend: true, canStop: true) == .queue)
        #expect(ComposerRules.button(hasDraft: true, turnRunning: false, isOnline: true, canSend: false, canStop: true) == .disabled)
        // Send becomes Stop in the same place. A tap that lands within the guard after a send stops nothing.
        #expect(ComposerRules.button(hasDraft: false, turnRunning: true, isOnline: true, canSend: true, canStop: true, sinceSend: 0.3) == .disabled)
        #expect(ComposerRules.button(hasDraft: false, turnRunning: true, isOnline: true, canSend: true, canStop: true, sinceSend: ComposerRules.stopGuard) == .stop)
        #expect(ComposerRules.accessory(hasDraft: true, turnRunning: true, canStop: true, voiceOffered: true, isOnline: true, largeText: false) == .stop)
        #expect(ComposerRules.accessory(hasDraft: false, turnRunning: false, canStop: true, voiceOffered: true, isOnline: true, largeText: true) == .none)
        #expect(ComposerRules.accessory(hasDraft: false, turnRunning: false, canStop: true, voiceOffered: true, isOnline: true, largeText: false) == .mic)
        #expect(ComposerRules.placeholder(agentName: "Codex") == "Message Codex")
        #expect(ComposerRules.placeholder(agentName: "A very long agent name") == "Message")
    }

    @Test func requestRules() {
        let t0 = Date(timeIntervalSince1970: 0)
        let options = [RequestOption(id: "n", name: "No", kind: .rejectOnce), RequestOption(id: "x", name: "Custom", kind: .other),
                       RequestOption(id: "a", name: "Always", kind: .allowAlways), RequestOption(id: "y", name: "Yes", kind: .allowOnce)]
        #expect(RequestRules.ordered(options).map(\.id) == ["y", "a", "x", "n"])
        let request = Request(id: "r", sessionID: "s", agentID: "codex", title: "npm test", body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: options), createdAt: t0)
        #expect(RequestRules.eyebrow(request) == "APPROVE A COMMAND")
        #expect(RequestRules.title(request, agentName: "Codex", computerName: "studio-mac") == "Codex wants to run this on studio-mac")
        #expect(RequestRules.subject(request) == "npm test")
        let edit = Request(id: "e", agentID: "codex", title: "Edit 2 files", body: .approval(ApprovalDetail(toolKind: .edit, paths: ["a.ts", "b.ts"]), options: options), createdAt: t0)
        #expect(RequestRules.title(edit, agentName: "Codex", computerName: "studio-mac") == "Codex wants to edit 2 files on studio-mac")
        #expect(RequestRules.subject(edit) == "a.ts\nb.ts")
        #expect(!RequestRules.acceptsTaps(arrivedAt: t0, now: Date(timeIntervalSince1970: 0.3)))
        #expect(RequestRules.acceptsTaps(arrivedAt: t0, now: Date(timeIntervalSince1970: 0.5)))
        #expect(RequestRules.needsDeviceAuth(.allowAlways, setting: true) && !RequestRules.needsDeviceAuth(.allowOnce, setting: true))
    }

    @Test func whenANotificationActionMayAnswer() {
        let request = DemoFixtures.commandRequest
        #expect(PushRules.mayAnswer(request, optionID: "approved", showsText: true))
        #expect(PushRules.mayAnswer(request, optionID: "abort", showsText: true))
        #expect(!PushRules.mayAnswer(request, optionID: "approved-always", showsText: true)) // never "always" from a notification
        #expect(!PushRules.mayAnswer(request, optionID: "approved", showsText: false)) // the command was not on the notification
        #expect(!PushRules.mayAnswer(request, optionID: "gone", showsText: true))
        #expect(!PushRules.mayAnswer(nil, optionID: "approved", showsText: true))
        var closed = request
        closed.state = .answered
        #expect(!PushRules.mayAnswer(closed, optionID: "approved", showsText: true))
        var long = request
        long.body = .approval(ApprovalDetail(toolKind: .execute, command: String(repeating: "x", count: 181)), options: request.options)
        #expect(!PushRules.mayAnswer(long, optionID: "approved", showsText: true)) // part of the command was cut
        var twoLines = request
        twoLines.body = .approval(ApprovalDetail(toolKind: .execute, command: "cd /tmp\nrm -rf build"), options: request.options)
        #expect(!PushRules.mayAnswer(twoLines, optionID: "approved", showsText: true))
        let plan = Request(id: "p", agentID: "codex", title: "Ready?", body: .planReview(options: request.options), createdAt: DemoFixtures.now)
        #expect(!PushRules.mayAnswer(plan, optionID: "approved", showsText: true))
        #expect(request.options.last?.endsTurn == true)
    }

    @Test func closedRequests() {
        let options = [RequestOption(id: "y", name: "Yes", kind: .allowOnce), RequestOption(id: "n", name: "No", kind: .rejectOnce), RequestOption(id: "x", name: "Ask me later", kind: .other)]
        var request = Request(id: "r", sessionID: "s", agentID: "codex", title: "npm test", body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: options),
                              createdAt: Date(timeIntervalSince1970: 0))
        #expect(RequestRules.closedText(request, thisDevice: "d1").text == "No longer needed") // still open: nothing to say yet
        request.state = .answered
        request.resolution = RequestResolution(by: .client, clientName: "Clawdex", deviceID: "d1", optionID: "y")
        #expect(RequestRules.closedText(request, thisDevice: "d1") == ("Approved: npm test", true))
        request.resolution = RequestResolution(by: .client, clientName: "Clawdex", deviceID: "d1", optionID: "n")
        #expect(RequestRules.closedText(request, thisDevice: "d1") == ("Rejected", false))
        request.resolution = RequestResolution(by: .client, clientName: "Clawdex", deviceID: "d1", optionID: "x")
        #expect(RequestRules.closedText(request, thisDevice: "d1").text == "Ask me later")
        request.resolution = RequestResolution(by: .client, clientName: "dev-laptop", deviceID: "d2", optionID: "y")
        #expect(RequestRules.closedText(request, thisDevice: "d1") == ("Answered on dev-laptop", true))
        request.resolution = RequestResolution(by: .agent, optionID: "n")
        #expect(RequestRules.closedText(request, thisDevice: "d1").text == "Answered by the agent")
        request.state = .withdrawn
        #expect(RequestRules.closedText(request, thisDevice: "d1").text == "No longer needed")
    }

    @Test func whenAnAnswerCanBeSent() {
        let fields = [
            QuestionField(id: "storage", title: "Storage", kind: .choice, options: [QuestionOption(value: "sqlite", title: "SQLite")], otherFieldID: "other"),
            QuestionField(id: "other", title: "Something else", kind: .text),
            QuestionField(id: "note", title: "Note", kind: .text, isRequired: false),
        ]
        #expect(!RequestRules.canSend(fields, answers: [:]))
        #expect(RequestRules.canSend(fields, answers: ["storage": .text("sqlite")]))
        #expect(RequestRules.canSend(fields, answers: ["other": .text("a flat file")])) // the "other" text stands for the choice
        #expect(!RequestRules.canSend(fields, answers: ["storage": .text("  ")]))
        #expect(!RequestRules.canSend([], answers: [:]))
        #expect(RequestRules.canSend([QuestionField(id: "m", title: "Pick", kind: .multi)], answers: ["m": .list(["a"])]))
        #expect(!RequestRules.canSend([QuestionField(id: "m", title: "Pick", kind: .multi)], answers: ["m": .list([])]))
    }

    @Test func outboxOrderAndFailures() {
        let t = Date(timeIntervalSince1970: 0)
        let entries = [
            OutboxEntry(id: "2", computer: "c1", session: "s1", text: "second", createdAt: t.addingTimeInterval(2)),
            OutboxEntry(id: "1", computer: "c1", session: "s1", text: "first", createdAt: t.addingTimeInterval(1)),
            OutboxEntry(id: "3", computer: "c2", session: "s9", text: "other computer", createdAt: t),
            OutboxEntry(id: "4", computer: "c1", session: "s2", text: "failed first", createdAt: t, state: .failed(FailureCopy(text: "x"))),
            OutboxEntry(id: "0", computer: "c1", session: "s1", text: "on the bridge", createdAt: t, state: .queuedOnBridge),
        ]
        #expect(Outbox.ready(entries, online: ["c1"]).map(\.id) == ["1"]) // an entry the bridge holds does not block the next one
        #expect(Outbox.ready(entries, online: ["c1", "c2"]).map(\.id) == ["3", "1"])
        #expect(Outbox.afterFailure(BridgeError(.offline)) == .waiting)
        #expect(Outbox.afterFailure(BridgeError(.timeout)) == .waiting)
        #expect(Outbox.afterFailure(BridgeError(.shuttingDown)) == .waiting)
        // Everything else stops and is shown: nothing is sent again without a tap, so nothing can loop.
        #expect(Outbox.afterFailure(BridgeError(.other, message: "Disk is full.", retryable: true)) == .failed(FailureCopy(text: "Disk is full.", action: .retry)))
        #expect(Outbox.afterFailure(BridgeError(.tooLarge)) == .failed(FailureCopy(text: "This is too large to send.")))
        #expect(Outbox.afterFailure(BridgeError(.sessionOpenElsewhere), computer: "studio-mac")
            == .failed(FailureCopy(text: "This session is open in another program on studio-mac.", action: .tryAgainOrCopy, detail: "Close it there, wait a minute, then try again.")))
        #expect(Outbox.refusal(adding: [OutboxAttachment(id: "a", kind: .image, name: "big.png", bytes: 21 * 1024 * 1024)], to: []) == "big.png is larger than 20 MB.")
    }

    @Test func outboxAndTheBridgesQueue() {
        let t = Date(timeIntervalSince1970: 0)
        #expect(Outbox.afterReceipt(SendReceipt(outcome: .started, turn: "t1")) == nil)
        #expect(Outbox.afterReceipt(SendReceipt(outcome: .steered, turn: "t1")) == nil)
        #expect(Outbox.afterReceipt(SendReceipt(outcome: .queued, turn: "t2", queueItem: "q1")) == .queuedOnBridge)
        // Only a repeat can be answered "removed": another device took the message out of the queue.
        #expect(Outbox.afterReceipt(SendReceipt(outcome: .removed, turn: "t3", duplicate: true)) == .failed(FailureCopy(text: "Removed from the queue on another device.", action: .retry)))
        let held = [
            OutboxEntry(id: "m1", computer: "c1", session: "s1", text: "a", createdAt: t, state: .queuedOnBridge),
            OutboxEntry(id: "m2", computer: "c1", session: "s1", text: "b", createdAt: t, state: .queuedOnBridge),
            OutboxEntry(id: "m3", computer: "c2", session: "s1", text: "c", createdAt: t, state: .queuedOnBridge),
        ]
        // A turn or a user item that carries the message's id settles it. A message still in the queue stays.
        #expect(Outbox.afterSessionState(held[0], started: ["m1"], queued: ["m1"]) == nil)
        #expect(Outbox.afterSessionState(held[0], started: [], queued: ["m1"]) == .queuedOnBridge)
        // The bridge shows it neither as run nor as queued: the phone does not guess, it asks with a repeat of the send.
        #expect(Outbox.afterSessionState(held[0], started: [], queued: []) == .waiting)
        // A new bridge process has lost its queue. The message may have run before: nothing is sent until the session says.
        let after = Outbox.afterBridgeRestart(held, computer: "c1")
        #expect(after.map(\.state) == [.unconfirmed, .unconfirmed, .queuedOnBridge])
        #expect(Outbox.ready(after, online: ["c1"]).isEmpty && Outbox.row(for: after[0]).delivery == .waitingOnPhone)
        #expect(Outbox.afterSessionState(after[0], started: ["m1"], queued: []) == nil)
        #expect(Outbox.afterSessionState(after[0], started: [], queued: []) == .failed(FailureCopy(text: "Not sent. The bridge restarted first.", action: .retry)))
        // Entries the bridge never held are not touched by a session's state.
        let waiting = OutboxEntry(id: "m4", computer: "c1", session: "s1", text: "d", createdAt: t)
        #expect(Outbox.afterSessionState(waiting, started: [], queued: []) == .waiting)
        #expect(Outbox.afterSessionState(OutboxEntry(id: "m5", computer: "c1", session: "s1", text: "e", createdAt: t, state: .sending), started: ["m5"], queued: []) == .sending)
    }

    @Test func aMessageTheBridgeForgotIsNotSentAgainByItself() {
        let t = Date(timeIntervalSince1970: 0)
        var entry = OutboxEntry(id: "m1", computer: "c1", session: "s1", text: "a", createdAt: t)
        let life = BridgeLimits().messageIDLifetime
        #expect(life == 86_400)
        #expect(!Outbox.isStale(entry, now: t.addingTimeInterval(life + 60), lifetime: life)) // never tried: it cannot run twice
        entry.tried = true
        #expect(!Outbox.isStale(entry, now: t.addingTimeInterval(life - 60), lifetime: life))
        #expect(Outbox.isStale(entry, now: t.addingTimeInterval(life + 60), lifetime: life))
    }

    @Test @MainActor func aRenewedMessageIsANewOne() {
        let t = Date(timeIntervalSince1970: 0)
        let store = OutboxStore()
        var entry = OutboxEntry(id: "m1", computer: "c1", session: "s1", text: "a", createdAt: t, state: .failed(FailureCopy(text: "x", action: .retry)))
        entry.tried = true
        store.add(entry)
        store.renew("m1", as: "m9", now: t.addingTimeInterval(500))
        #expect(store.entries.map(\.id) == ["m9"] && store.entries[0].tried == false && store.entries[0].createdAt == t.addingTimeInterval(500))
        #expect(store.entries[0].state == .failed(FailureCopy(text: "x", action: .retry))) // it still waits for the person's tap
        store.retry("m9")
        #expect(store.entries[0].state == .waiting)
    }

    @Test func theErrorCatalogueCoversEveryCode() {
        for code in BridgeError.Code.allCases {
            let copy = Wording.failure(BridgeError(code), agent: "Codex", computer: "studio-mac")
            #expect(!copy.text.isEmpty, "\(code)")
            #expect(copy.text.first?.isUppercase == true || copy.text.hasPrefix("studio-mac "), "\(code)")
        }
        #expect(Wording.failure(BridgeError(.offline)).text == "The computer cannot be reached.")
        #expect(Wording.failure(BridgeError(.agentSignedOut), agent: "Codex", computer: "studio-mac") == FailureCopy(text: "Codex is signed out on studio-mac.", action: .signIn))
        let missing = BridgeError(.agentNotInstalled, fix: .command(label: "Install", command: "npm install -g @openai/codex"))
        #expect(Wording.failure(missing, agent: "Codex", computer: "studio-mac").action == .copyCommand("npm install -g @openai/codex"))
        #expect(Wording.failure(BridgeError(.other, message: "Disk is full.", retryable: true)) == FailureCopy(text: "Disk is full.", action: .retry))
        #expect(Wording.failure(BridgeError(.providerError, message: "529 overloaded"), agent: "Codex").detail == "529 overloaded")
        for failure in LinkFailure.allCases {
            let copy = Wording.link(failure, computer: "studio-mac", retryIn: 8)
            #expect(!copy.text.isEmpty)
            #expect((copy.action == .none || copy.action == .retry) != failure.needsPerson, "\(failure)")
        }
        #expect(Wording.link(.unreachable, computer: "studio-mac", retryIn: 8) == FailureCopy(text: "studio-mac cannot be reached.", action: .retry, detail: "Trying again in 8 s."))
        #expect(FailureAction.tryAgainOrCopy.label == "Try again" && FailureAction.none.label == nil)
        #expect(Wording.endReason(.agentExited) == "The agent stopped unexpectedly" && Wording.endReason(.endTurn) == nil)
    }

    @Test func pairingLines() {
        let offer = PairingOffer(url: URL(string: "http://100.101.102.103:8787")!, token: "k", source: .qr)
        let lines = PairingRules.lines(for: .unauthorized, address: offer.url, computerName: "studio-mac")
        #expect(lines.map(\.result) == [.passed, .passed, .passed, .failed("The pairing key is wrong or was replaced. Run clawdex init again and scan the new code."), .notReached])
        #expect(lines[1].title == "Found studio-mac at 100.101.102.103")
        #expect(PairingRules.lines(for: .phoneOffline, address: offer.url, computerName: "x").first?.result != .passed)
        // iOS reports a denied local network as no answer, so a local address names the switch and offers Settings.
        let local = PairingRules.lines(for: .unreachable, address: URL(string: "http://192.168.1.40:8787")!, computerName: "x")
        #expect(local[1].offersSettings && local[1].result == .failed("No answer from 192.168.1.40:8787. Is the computer awake, and on the same network or Tailscale? If you chose Don't Allow when iOS asked about the local network, allow Clawdex under Settings > Privacy & Security > Local Network."))
        #expect(!PairingRules.lines(for: .unreachable, address: offer.url, computerName: "x")[1].offersSettings) // a Tailscale address
    }

    @Test func storagePaths() {
        #expect(Storage.safe("a/b c") == "a%2Fb%20c")
        #expect(Storage.feed(SessionRef(computer: "c-1", session: "codex:s/1")).path == "feeds/c-1/codex%3As%2F1.json")
    }
}

struct FeedStateTests {
    let summary = SessionSummary(id: "s", agentID: "a", title: "t", cwd: "/p", lastActivityAt: Date(timeIntervalSince1970: 0))

    @Test func wholeObjectsReplaceByIDAndKeepTheirPlace() {
        var state = FeedState(summary: summary)
        #expect(state.apply(.item(Item(id: "i1", text: "a", content: .user(UserMessage())))) == .structure)
        #expect(state.apply(.item(Item(id: "i2", status: .running, text: "b", content: .assistant))) == .structure)
        #expect(state.apply(.item(Item(id: "i1", text: "a2", content: .user(UserMessage())))) == .structure)
        #expect(state.items.map(\.id) == ["i1", "i2"])
        #expect(state.items[0].text == "a2")
        #expect(state.apply(.turn(Turn(id: "t1", state: .running))) == .structure)
        #expect(state.apply(.turn(Turn(id: "t1", state: .completed))) == .structure)
        #expect(state.turns.map(\.state) == [.completed])
        #expect(TimelineDeriver.rows(state).map(\.id) == ["u:i1", "p:i2:0"])
        #expect(state.apply(.position(Cursor(["rev": "7"]))) == .none)
        #expect(state.cursor == Cursor(["rev": "7"]))
        #expect(state.apply(.lost) == .reopen(withCursor: true))
        #expect(state.apply(.reset) == .reopen(withCursor: false))
    }

    @Test func textDeltasFollowTheOffsetRule() {
        var state = FeedState(summary: summary)
        _ = state.apply(.item(Item(id: "i1", status: .running, text: "Hé", content: .assistant))) // 3 bytes
        #expect(state.apply(.textDelta(item: "i1", output: false, offset: 3, text: "llo")) == .textOnly)
        #expect(state.items[0].text == "Héllo")
        // A delta that overlaps what is held: only the new part is appended, cut on a character boundary.
        _ = state.apply(.textDelta(item: "i1", output: false, offset: 1, text: "éllo, w"))
        #expect(state.items[0].text == "Héllo, w")
        // A repeat adds nothing.
        _ = state.apply(.textDelta(item: "i1", output: false, offset: 6, text: ", w"))
        #expect(state.items[0].text == "Héllo, w")
        #expect(state.incomplete.isEmpty)
        // A delta that is ahead: appended, and the item is marked so that opening it reads the whole text.
        _ = state.apply(.textDelta(item: "i1", output: false, offset: 40, text: "!"))
        #expect(state.items[0].text == "Héllo, w!" && state.incomplete == ["i1"])
        // The whole item replaces whatever deltas built.
        _ = state.apply(.item(Item(id: "i1", text: "Hello, world!", content: .assistant)))
        #expect(state.items[0].text == "Hello, world!" && state.incomplete.isEmpty)
        #expect(state.apply(.textDelta(item: "missing", output: false, offset: 0, text: "x")) == .none)
    }

    @Test func outputDeltasGrowATail() {
        var state = FeedState(summary: summary)
        _ = state.apply(.item(Item(id: "i1", status: .running, content: .tool(ToolCall(kind: .execute, command: "npm test", outputTail: "ab", outputBytes: 2)))))
        #expect(state.apply(.textDelta(item: "i1", output: true, offset: 2, text: "cd")) == .textOnly)
        guard case .tool(let tool) = state.items[0].content else { Issue.record("not a tool"); return }
        #expect(tool.outputTail == "abcd" && tool.outputBytes == 4 && !tool.outputTruncated)
        _ = state.apply(.textDelta(item: "i1", output: true, offset: 4, text: String(repeating: "x", count: FeedState.maxOutputTail)))
        guard case .tool(let grown) = state.items[0].content else { Issue.record("not a tool"); return }
        #expect(grown.outputTail.utf8.count == FeedState.maxOutputTail && grown.outputTruncated && grown.outputBytes == FeedState.maxOutputTail + 4)
        // An output delta for an item that is no tool is ignored.
        _ = state.apply(.item(Item(id: "i2", content: .assistant)))
        #expect(state.apply(.textDelta(item: "i2", output: true, offset: 0, text: "x")) == .none)
    }

    @Test func openingsPagesAndThePlan() {
        var state = FeedState(summary: summary)
        let first = Item(id: "i1", text: "a", content: .user(UserMessage()))
        let plan = Item(id: "i2", content: .plan(Plan(entries: [PlanEntry(id: 1, text: "One", state: .done)])))
        state.apply(FeedOpening(cursor: Cursor(["rev": "3"]), summary: summary, items: [first, plan], earlier: "p1"))
        #expect(state.items.count == 2 && state.earlier == "p1" && state.cursor == Cursor(["rev": "3"]))
        #expect(state.plan?.entries.count == 1)
        // A patch keeps what is held and inserts or replaces by id.
        state.apply(FeedOpening(cursor: Cursor(["rev": "5"]), replaces: false, summary: summary, items: [Item(id: "i3", text: "c", content: .assistant)]))
        #expect(state.items.map(\.id) == ["i1", "i2", "i3"] && state.earlier == "p1")
        state.prepend(FeedPage(items: [Item(id: "i0", text: "z", content: .assistant), first], earlier: nil))
        #expect(state.items.map(\.id) == ["i0", "i1", "i2", "i3"] && state.earlier == nil)
        #expect(TimelineDeriver.rows(state).first?.id == "p:i0:0")
    }

    @Test func aMessageKeepsOneRowFromPhoneToTimeline() {
        var state = FeedState(summary: summary)
        _ = state.apply(.item(Item(id: "i1", text: "first", content: .user(UserMessage(clientMessageID: "m1")))))
        state.head.queue = [QueueItem(id: "q1", clientMessageID: "m1", text: "first", createdAt: Date(timeIntervalSince1970: 1)),
                            QueueItem(id: "q2", clientMessageID: "m2", text: "second", createdAt: Date(timeIntervalSince1970: 2)),
                            QueueItem(id: "q3", text: "typed elsewhere", createdAt: Date(timeIntervalSince1970: 3))]
        let waiting = [UserRow(text: "second", delivery: .queuedOnBridge, outboxID: "m2"), UserRow(text: "third", delivery: .waitingOnPhone, outboxID: "m3")]
        // m1 is an item already, m2 is in the bridge's queue: each is shown once, under the same id all the way.
        #expect(TimelineDeriver.rows(state, waitingOnPhone: waiting).map(\.id) == ["m:m1", "m:m2", "q:q3", "m:m3"])
    }

    @Test @MainActor func aLongOpenBlockIsParsedLessOften() {
        let start = Date(timeIntervalSince1970: 100)
        let live = LiveText("Intro\n\n```\n" + String(repeating: "x", count: LiveText.slowTailBytes))
        live.append("a\n", now: start) // the tail is large now: this append is parsed, the next ones wait
        live.append("b\n", now: start.addingTimeInterval(0.05))
        #expect(live.held == "b\n" && live.text.hasSuffix("a\nb\n"))
        live.append("c\n", now: start.addingTimeInterval(0.25))
        #expect(live.held.isEmpty && live.markdown.text.hasSuffix("b\nc\n"))
        live.append("d", now: start.addingTimeInterval(0.26))
        live.flush()
        #expect(live.held.isEmpty && live.markdown.text.hasSuffix("d"))
        let small = LiveText("short")
        small.append(" text", now: start)
        #expect(small.held.isEmpty && small.blocks.count == 1)
    }

    @Test func whatIsSavedOfALongSession() {
        var state = FeedState(summary: summary)
        state.cursor = Cursor(["rev": "9"])
        state.turns = [Turn(id: "old", state: .completed), Turn(id: "new", state: .completed)]
        state.items = (0..<(FeedSnapshot.maxItems + 50)).map { Item(id: ItemID("i\($0)"), turnID: $0 < 50 ? "old" : "new", content: .assistant) }
        let saved = FeedSnapshot.trimmed(state)
        #expect(saved.items.count == FeedSnapshot.maxItems && saved.items.first?.id == "i50")
        #expect(saved.turns.map(\.id) == ["new"])
        // The next open goes on from the place, and says where the part begins.
        #expect(saved.cursor == state.cursor && saved.cut == "i50" && saved.earlier == nil)
        var short = state
        short.items = Array(state.items.prefix(3))
        #expect(FeedSnapshot.trimmed(short) == short)
        let data = try? Storage.encoder().encode(FeedSnapshot(bridgeID: "b", instanceID: "i", savedAt: Date(timeIntervalSince1970: 1), state: short))
        #expect(data.flatMap { try? Storage.decoder().decode(FeedSnapshot.self, from: $0) }?.state == short)
    }
}

struct LegacyImportTests {
    @Test func profilesAndPlan() {
        let json = #"{"activeProfileId":"b2","profiles":[{"id":"b1","name":"mac.local","bridgeUrl":"http://192.168.1.40:8787","bridgeToken":"t1"},{"id":"b2","name":"","bridgeUrl":"100.101.102.103:8787","bridgeToken":"t2"},{"id":"b3","bridgeUrl":"","bridgeToken":"t3"}]}"#
        let parsed = LegacyImport.profiles(fromJSON: json)
        #expect(parsed.profiles.map(\.id) == ["b1", "b2"])
        #expect(parsed.profiles[1].name == "100.101.102.103")
        var snapshot = LegacySnapshot()
        snapshot.profiles = parsed.profiles
        snapshot.activeProfileID = parsed.active
        snapshot.drafts = ["__new_chat__": "hello", "thread-9": "later"]
        var ids = ["c1", "c2"].makeIterator()
        let plan = LegacyImport.plan(snapshot, now: Date(timeIntervalSince1970: 0), newID: { ids.next() ?? "x" })
        #expect(plan.computers.map(\.name) == ["100.101.102.103", "mac.local"]) // the active profile first
        #expect(plan.computers[0].endpoints[0].network == .tailscale)
        #expect(plan.tokens[ComputerID("c1")] == "t2")
        #expect(plan.settings.newSessionAccess == nil && plan.report.needsAccessChoice)
        #expect(plan.report.needsAccessChoice)
        #expect(plan.drafts == [DraftStore.newSessionKey: "hello", DraftStore.key(SessionRef(computer: "c1", session: "thread-9")): "later"])
        #expect(plan.prompts == SavedPrompt.seeds)
        // A bridge behind a proxy: the path is a prefix and comes over.
        let proxied = LegacyImport.profiles(fromJSON: #"{"profiles":[{"id":"b1","name":"p","bridgeUrl":"https://host.example/clawdex/","bridgeToken":"t"}]}"#)
        #expect(proxied.profiles.first?.url.absoluteString == "https://host.example/clawdex")
    }

    @Test func pinsComeOver() {
        var snapshot = LegacySnapshot()
        snapshot.profiles = [LegacyProfile(id: "b1", name: "mac", url: URL(string: "http://192.168.1.40:8787")!, token: "t")]
        snapshot.pinnedChats = ["codex:s1", "opencode:s2"]
        snapshot.pinnedFolders = ["/a", "/b", "/c", "/d", "/e"]
        let plan = LegacyImport.plan(snapshot, now: Date(timeIntervalSince1970: 0), newID: { "c1" })
        #expect(plan.pins == ["c1/codex:s1", "c1/opencode:s2"])
        #expect(plan.settings.pinnedFolders == ["/a", "/b", "/c", "/d"])
        #expect(LegacyImport.plan(LegacySnapshot(), now: Date(timeIntervalSince1970: 0), newID: { "c" }).pins.isEmpty) // no computer, no pins
    }

    @Test func aPersonWhoChoseToBeAskedKeepsIt() {
        var snapshot = LegacySnapshot()
        snapshot.approval = .normal
        let plan = LegacyImport.plan(snapshot, now: Date(timeIntervalSince1970: 0), newID: { "c" })
        #expect(plan.settings.newSessionAccess == .ask && !plan.report.needsAccessChoice)
    }
}

@MainActor struct StoreTests {
    @Test func routesFollowASessionToItsRealID() {
        let router = Router()
        let old = SessionRef(computer: "c1", session: "client-1"), new = SessionRef(computer: "c1", session: "codex:real")
        let other = SessionRef(computer: "c1", session: "codex:other")
        router.showChanges(old, scope: .uncommitted, path: "a.swift")
        router.present(.options(old))
        router.replace(old, with: new)
        #expect(router.sessionsPath == [.session(new), .changes(new, .uncommitted, path: "a.swift")])
        #expect(router.sheet == .options(new) && router.selectedSession == new)
        router.present(.stepDetail(old, "i1")) // a second sheet goes on top; the first one stays under it
        router.present(.stepDetail(old, "i1"))
        router.replace(old, with: new)
        #expect(router.sheets == [.options(new), .stepDetail(new, "i1")] && router.sheet(at: 1) == .stepDetail(new, "i1"))
        router.present(.plan(other))
        router.closeSheets(from: 1) // level 1 went away: everything from there up closes
        #expect(router.sheets == [.options(new)] && router.sheet(at: 1) == nil)
        router.dismissSheet()
        router.dismissSheet()
        #expect(router.sheets.isEmpty && router.dockVisible == false) // a thread is open
        router.present(.plan(other))
        router.replace(old, with: new) // nothing names the old address any more
        #expect(router.sheet == .plan(other) && router.sessionsPath.first == .session(new))
        router.open(other)
        #expect(router.sheets.isEmpty)
    }

    @Test func aComputerShowsItsSavedIndexBeforeAnyLink() async throws {
        let files = MemoryFileStore()
        var env = DemoFixtures.environment()
        env.files = files
        let model = AppModel(env: env)
        let computer = Computer(id: "c1", name: "mac", endpoints: [], bridgeID: "b1", pairedAt: DemoFixtures.now)
        let summary = SessionSummary(id: "codex:s1", agentID: "codex", title: "Saved", cwd: "/x", lastActivityAt: DemoFixtures.now)
        let snapshot = IndexSnapshot(bridgeID: "b1", cursor: Cursor(["instance": "i1", "listRev": "7"]), savedAt: DemoFixtures.now,
                                     bridge: DemoFixtures.studioBridge, agents: DemoFixtures.agents, sessions: [summary])
        try await files.write(Storage.encoder().encode(Stored(snapshot)), to: Storage.index("c1"))
        let store = model.makeStore(computer)
        model.computers = [store]
        await store.restore()
        #expect(store.sessions == [summary] && store.savedAt == DemoFixtures.now && store.indexCursor == snapshot.cursor)
        #expect(model.home.sections.flatMap(\.rows).map(\.ref.session) == ["codex:s1"]) // home was told
        #expect(store.link == .idle && store.machine.state == .idle) // nothing connected

        // The index of another bridge, and a file that does not decode, are deleted and not shown.
        let stranger = model.makeStore(Computer(id: "c2", name: "other", endpoints: [], bridgeID: "b9", pairedAt: DemoFixtures.now))
        try await files.write(Storage.encoder().encode(Stored(snapshot)), to: Storage.index("c2"))
        await stranger.restore()
        #expect(stranger.sessions.isEmpty)
        #expect(try await files.read(Storage.index("c2")) == nil)
        try await files.write(Data("{".utf8), to: Storage.index("c1"))
        let again = model.makeStore(computer)
        await again.restore()
        #expect(again.sessions.isEmpty)
        #expect(try await files.read(Storage.index("c1")) == nil)
    }

    @Test func connectionEventsReachTheMachine() {
        let model = AppModel(env: DemoFixtures.environment())
        let endpoint = Endpoint(id: "e1", url: URL(string: "http://studio.local:8787")!)
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [endpoint], pairedAt: DemoFixtures.now))
        store.jitter = { 0 }
        store.handle(.start)
        #expect(store.machine.state == .connecting(attempt: 1))
        store.handle(.lost(.unreachable))
        #expect(store.machine.state == .waiting(retryAt: DemoFixtures.now.addingTimeInterval(1), cause: .unreachable))
        store.retryNow()
        #expect(store.machine.state == .connecting(attempt: 2))
        store.handle(.phoneOffline)
        #expect(store.machine.state == .waiting(retryAt: .distantFuture, cause: .phoneOffline))
        store.handle(.stop)
        #expect(store.machine.state == .idle)
    }

    @Test func aFeedShowsWhatWaitsInTheOutbox() {
        let model = AppModel(env: DemoFixtures.environment())
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        store.sessions = [SessionSummary(id: "codex:s1", agentID: "codex", title: "T", cwd: "/x", lastActivityAt: DemoFixtures.now)]
        let ref = SessionRef(computer: "c1", session: "codex:s1")
        let feed = model.feed(ref)
        var entry = OutboxEntry(id: "m1", computer: "c1", session: "codex:s1", text: "Also the tests",
                                attachments: [OutboxAttachment(id: "a1", kind: .image, name: "shot.png", mimeType: "image/png", bytes: 9)],
                                createdAt: DemoFixtures.now)
        #expect(model.outbox.add(entry) == nil)
        #expect(feed?.rows.map(\.id) == ["m:m1"]) // derived again because the outbox changed
        let row = Outbox.row(for: entry)
        #expect(row.delivery == .waitingOnPhone && row.outboxID == "m1" && row.attachments.map(\.name) == ["shot.png"] && row.failure == nil)
        entry.state = .queuedOnBridge
        #expect(Outbox.row(for: entry).delivery == .queuedOnBridge)
        let copy = FailureCopy(text: "The bridge restarted before this message was sent.", action: .retry)
        entry.state = .failed(copy)
        #expect(Outbox.row(for: entry).delivery == .failed && Outbox.row(for: entry).failure == copy)
    }

    @Test func sendGoesThroughTheOutbox() async throws {
        let files = MemoryFileStore()
        var env = DemoFixtures.environment()
        env.files = files
        let model = AppModel(env: env)
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        store.sessions = [SessionSummary(id: "codex:s1", agentID: "codex", title: "T", cwd: "/x", lastActivityAt: DemoFixtures.now)]
        let feed = try #require(model.feed(SessionRef(computer: "c1", session: "codex:s1")))
        feed.composer.text = "Look at @src/a.ts and this"
        feed.composer.attachments = [
            DraftAttachment(id: "a1", kind: .image, name: "shot.png", mimeType: "image/png", data: Data([1, 2, 3])),
            DraftAttachment(id: "mention:src/a.ts", kind: .mention, name: "a.ts", path: "src/a.ts"),
        ]
        #expect(model.drafts.texts.count == 1)
        #expect(await feed.send(.queue) == nil)
        #expect(!feed.composer.hasDraft && model.drafts.texts.isEmpty) // the composer is empty and the draft is gone
        let entry = try #require(model.outbox.entries.first)
        #expect(entry.id == "demo-id" && entry.text == "Look at @src/a.ts and this" && entry.state == .waiting && entry.intent == .queue)
        #expect(entry.attachments.map(\.bytes) == [3, 0] && entry.createdAt == DemoFixtures.now)
        #expect(try await files.read(Storage.outboxFile("a1")) == Data([1, 2, 3])) // the bytes were on disk first
        let message = Outbox.message(for: entry)
        #expect(message.clientMessageID == "demo-id" && message.attachments.map(\.upload) == [nil, nil]) // nothing is uploaded yet
        var uploaded = entry
        uploaded.attachments[0].upload = "u_a1" // what the computer answered
        #expect(Outbox.message(for: uploaded).attachments.map(\.upload) == ["u_a1", nil])
        #expect(message.attachments.map(\.path) == [nil, "src/a.ts"])

        // The outbox is full: the message stays in the composer and the sentence comes back.
        for index in 0..<49 { model.outbox.add(OutboxEntry(id: "x\(index)", computer: "c1", session: "codex:s1", text: "t", createdAt: DemoFixtures.now)) }
        feed.composer.text = "One too many"
        #expect(await feed.send() == "50 messages are waiting. Send or delete some first.")
        #expect(feed.composer.text == "One too many" && model.outbox.entries.count == 50)
        feed.composer.text = ""
        #expect(await feed.send() == nil && model.outbox.entries.count == 50) // nothing to send
    }

    @Test func takingAMessageBack() async throws {
        let files = MemoryFileStore()
        var env = DemoFixtures.environment()
        env.files = files
        let model = AppModel(env: env)
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        store.sessions = [SessionSummary(id: "codex:s1", agentID: "codex", title: "T", cwd: "/x", lastActivityAt: DemoFixtures.now)]
        let ref = SessionRef(computer: "c1", session: "codex:s1")
        let feed = try #require(model.feed(ref))

        // Edit: text and files go back into the composer, in front of what was typed since.
        feed.composer.text = "First thought"
        feed.composer.attachments = [DraftAttachment(id: "a1", kind: .file, name: "notes.txt", data: Data([7, 7]))]
        #expect(await feed.send() == nil)
        feed.composer.text = "typed later"
        await model.editWaiting("demo-id")
        #expect(model.outbox.entries.isEmpty && feed.composer.text == "First thought\n\ntyped later")
        #expect(feed.composer.attachments.map(\.data) == [Data([7, 7])])
        #expect(try await files.read(Storage.outboxFile("a1")) == nil)

        // Delete: the entry and its bytes go.
        #expect(await feed.send() == nil)
        #expect(try await files.read(Storage.outboxFile("a1")) != nil)
        await model.deleteWaiting("demo-id")
        #expect(model.outbox.entries.isEmpty && feed.rows.isEmpty)
        #expect(try await files.read(Storage.outboxFile("a1")) == nil)

        // A session that was never created: its plan passes to the next message; with no message left, New session reopens.
        let plan = NewSessionPlan(agent: "codex", cwd: "/x/atlas-api")
        let new = SessionRef(computer: "c1", session: "client-1")
        model.outbox.add(OutboxEntry(id: "m1", computer: "c1", session: "client-1", create: plan, text: "Start here", createdAt: DemoFixtures.now))
        model.outbox.add(OutboxEntry(id: "m2", computer: "c1", session: "client-1", text: "And then this", createdAt: DemoFixtures.now.addingTimeInterval(5)))
        model.router.open(new)
        await model.deleteWaiting("m1")
        #expect(model.outbox.entries.map(\.create) == [plan] && store.pending.map(\.title) == ["And then this"])
        #expect(model.router.selectedSession == new)
        await model.editWaiting("m2")
        #expect(model.outbox.entries.isEmpty && store.pending.isEmpty && model.router.selectedSession == nil)
        #expect(model.router.sheet == .newSession(computer: "c1", cwd: "/x/atlas-api", text: "And then this"))
    }

    @Test func theLargeDiffSceneIsAsLargeAsTheViewEverDraws() {
        let model = DemoScene.changesLarge.model()
        let store = model.changes(DemoFixtures.rateLimit, scope: .uncommitted)
        guard case .loaded(let hunks)? = store.files.first?.body else {
            Issue.record("the file is not loaded")
            return
        }
        let changed = hunks.flatMap(\.lines).count { $0.kind != .context }
        #expect(changed == ChangesRules.summaryAbove && hunks.count == 100 && store.files.first?.isFolded == false)
    }

    @Test func viewedMarksAskToBeSaved() {
        let store = ChangesStore(ref: SessionRef(computer: "c1", session: "s1"), scope: .uncommitted)
        store.files = [ChangesFileState(file: ChangedFile(path: "a.swift", change: .modify, additions: 2, deletions: 1))]
        var saves = 0
        store.viewedChanged = { saves += 1 }
        store.setViewed("a.swift", true)
        store.markAllViewed()
        #expect(saves == 2 && store.files[0].isFolded && store.viewedCount == 1)
    }

    @Test func aSessionShowsBeforeItExistsOnTheComputer() {
        let model = AppModel(env: DemoFixtures.environment())
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        let entry = OutboxEntry(id: "m1", computer: "c1", session: "client-1", create: NewSessionPlan(agent: "codex", cwd: "/x/atlas-api"),
                                text: "Add rate limiting\nto the upload API", createdAt: DemoFixtures.now)
        model.drafts.set("half a thought", for: DraftStore.key(entry.ref))
        #expect(model.outbox.add(entry) == nil) // the outbox tells the model, which gives the session its row
        #expect(store.pending.first?.title == "Add rate limiting" && store.pending.first?.projectName == "atlas-api")
        let feed = model.feed(entry.ref)
        #expect(feed?.composer.text == "half a thought") // the model gave the feed its draft
        feed?.composer.text = ""
        #expect(model.drafts.texts.isEmpty) // and saves what the person types
        #expect(feed?.rows.map(\.id) == ["m:m1"])
        #expect(model.home.sections.flatMap(\.rows).map(\.ref) == [entry.ref])
        let summary = SessionSummary(id: "codex:real", agentID: "codex", title: "Add rate limiting", cwd: "/x/atlas-api", lastActivityAt: DemoFixtures.now)
        store.adopt(SessionCreated(opening: FeedOpening(summary: summary)), replacing: "client-1")
        #expect(store.pending.isEmpty && store.session("client-1") == nil && store.session("codex:real") != nil)
        #expect(Outbox.placeholder(for: OutboxEntry(id: "m2", computer: "c1", session: "codex:real", text: "more", createdAt: DemoFixtures.now)) == nil)
    }

    @Test func aCreatedSessionJoinsTheIndex() {
        let model = AppModel(env: DemoFixtures.environment())
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        let summary = SessionSummary(id: "codex:real", agentID: "codex", title: "New work", cwd: "/x", lastActivityAt: DemoFixtures.now)
        let item = Item(id: "i1", text: "hello", content: .user(UserMessage(clientMessageID: "m1")))
        let ref = store.adopt(SessionCreated(opening: FeedOpening(summary: summary, items: [item])), replacing: "client-1")
        #expect(ref == SessionRef(computer: "c1", session: "codex:real"))
        #expect(store.sessions.first?.id == "codex:real")
        #expect(model.feed(ref)?.rows.map(\.id) == ["m:m1"])
        #expect(model.home.sections.flatMap(\.rows).map(\.ref) == [ref]) // the store told the model
    }

    @Test func aCopiedSessionJoinsTheIndexWithoutAFeed() {
        let model = AppModel(env: DemoFixtures.environment())
        let store = model.makeStore(Computer(id: "c1", name: "mac", endpoints: [], pairedAt: DemoFixtures.now))
        model.computers = [store]
        let summary = SessionSummary(id: "codex:copy", agentID: "codex", title: "Fix the test (copy)", cwd: "/x", lastActivityAt: DemoFixtures.now)
        let ref = store.adopt(SessionCopied(summary: summary))
        #expect(ref == SessionRef(computer: "c1", session: "codex:copy"))
        #expect(store.sessions.map(\.id) == ["codex:copy"])
        #expect(store.adopt(SessionCopied(summary: summary, duplicate: true)) == ref && store.sessions.count == 1)
        #expect(model.home.sections.flatMap(\.rows).map(\.ref) == [ref]) // the store told the model
    }

    @Test func dockTabs() {
        let router = Router()
        router.select(.computers, onlyComputer: "c1")
        #expect(router.tab == .computers && router.computersPath == [.computer("c1")]) // one computer: straight to it
        #expect(router.dockVisible) // the dock stays on the Computers and Settings tabs
        router.select(.computers, onlyComputer: "c1")
        #expect(router.computersPath.isEmpty) // a second tap goes to the tab's root
        router.select(.settings)
        router.select(.computers)
        #expect(router.computersPath.isEmpty) // several computers: the list
        router.open(SessionRef(computer: "c1", session: "s1"))
        #expect(router.tab == .sessions && !router.dockVisible) // a thread is full screen
        router.select(.sessions)
        #expect(router.sessionsPath.isEmpty && router.dockVisible)
    }

    @Test func routerKeepsChangesOnTopOfItsSession() {
        let router = Router()
        #expect(router.dockVisible)
        router.showChanges(DemoFixtures.dates, scope: .uncommitted)
        #expect(router.selectedSession == DemoFixtures.dates)
        #expect(router.changes != nil && !router.dockVisible)
        router.closeChanges()
        #expect(router.sessionsPath == [.session(DemoFixtures.dates)])
        router.open(DemoFixtures.checkout)
        #expect(router.sessionsPath == [.session(DemoFixtures.checkout)])
        router.popToRoot(.sessions)
        router.present(.pairing(.scan))
        #expect(!router.dockVisible)
    }

    @Test func pins() {
        let pins = PinStore()
        let a = SessionRef(computer: "c1", session: "codex:s1"), b = SessionRef(computer: "c2", session: "codex:s1")
        pins.toggle(a)
        pins.toggle(b)
        #expect(pins.keys == ["c2/codex:s1", "c1/codex:s1"]) // the newest pin first
        #expect(pins.isPinned(a) && pins.sessions(of: "c1") == ["codex:s1"])
        pins.toggle(a)
        #expect(!pins.isPinned(a) && pins.sessions(of: "c1").isEmpty && pins.isPinned(b))
    }

    @Test func draftsAndPrompts() {
        let drafts = DraftStore()
        drafts.set("  hello ", for: DraftStore.newSessionKey)
        #expect(drafts.text(for: DraftStore.newSessionKey) == "  hello ")
        drafts.set("   ", for: DraftStore.newSessionKey)
        #expect(drafts.texts.isEmpty)
        let prompts = PromptStore()
        prompts.save(SavedPrompt(id: "p1", title: "Mine", text: "Do it"))
        #expect(prompts.starters.first?.id == "p1")
        prompts.delete("p1")
        #expect(prompts.prompts == SavedPrompt.seeds)
    }

    @Test func voiceGoesIntoTheDraft() async {
        let composer = ComposerModel(text: "Fix")
        let recorder = FakeRecorder(seconds: 3)
        composer.recorder = recorder
        composer.transcribe = { audio in "the flaky test (\(Int(audio.seconds)) s)" }
        composer.now = { Date(timeIntervalSince1970: 50) }
        await composer.startVoice()
        #expect(composer.voice == .recording(since: Date(timeIntervalSince1970: 50)))
        await composer.finishVoice()
        #expect(composer.voice == .idle && composer.text == "Fix the flaky test (3 s)")
        // Too short, cancelled, and not set up on the computer.
        composer.recorder = FakeRecorder(seconds: 0.4)
        await composer.startVoice()
        await composer.finishVoice()
        #expect(composer.voice == .failed("That was too short. Tap, speak, tap again."))
        await composer.startVoice()
        await composer.cancelVoice()
        #expect(composer.voice == .idle && composer.text == "Fix the flaky test (3 s)")
        composer.recorder = recorder
        composer.transcribe = { _ in throw BridgeError(.transcriptionUnavailable) }
        await composer.startVoice()
        await composer.finishVoice()
        #expect(composer.voice == .failed("Voice typing is not set up on the computer."))
        composer.recorder = FakeRecorder(seconds: 3, startFailure: .permissionDenied)
        await composer.startVoice()
        #expect(composer.voice == .failed("Microphone access is off. Allow it in Settings."))
    }

    @Test func mentionsCommandsAndAttachments() async {
        let composer = ComposerModel()
        composer.sleep = { _ in }
        composer.searchFiles = { query in ["src/lib/dates.ts", "src/lib/dates.test.ts"].filter { $0.contains(query) } }
        composer.commands = { [SlashCommand(name: "review"), SlashCommand(name: "compact")] }
        composer.text = "/re"
        #expect(composer.suggestions == ["review"])
        composer.complete(with: "review")
        #expect(composer.text == "/review " && composer.suggestions.isEmpty)
        composer.text = "Look at @dates"
        #expect(composer.isSearching)
        for _ in 0..<50 where composer.isSearching { await Task.yield() }
        #expect(composer.suggestions == ["src/lib/dates.ts", "src/lib/dates.test.ts"])
        composer.complete(with: "src/lib/dates.ts")
        #expect(composer.text == "Look at @src/lib/dates.ts " && composer.attachments.map(\.kind) == [.mention])
        // A file from the phone, the limit of eight, and a file that is too large.
        for index in 0..<ComposerRules.maxAttachments { #expect(composer.attach(DraftAttachment(id: "f\(index)", kind: .file, name: "a.txt", data: Data([1]))) == nil) }
        #expect(composer.attach(DraftAttachment(id: "f9", kind: .file, name: "b.txt", data: Data([1]))) == "A message can carry 8 attachments.")
        composer.remove(attachment: "f0")
        #expect(composer.attach(DraftAttachment(id: "big", kind: .file, name: "big.bin", data: Data(count: Outbox.maxAttachmentBytes + 1))) == "big.bin is larger than 20 MB.")
        // A mention whose text was deleted is not sent.
        composer.text = "Never mind"
        let taken = composer.take()
        #expect(taken.text == "Never mind" && taken.attachments.allSatisfy { $0.kind == .file } && taken.attachments.count == 7)
        #expect(!composer.hasDraft)
    }

    @Test func composerModel() {
        let composer = ComposerModel()
        composer.text = "look at @da"
        #expect(composer.trigger == .mention(query: "da"))
        composer.complete(with: "src/lib/dates.ts")
        #expect(composer.text == "look at @src/lib/dates.ts ")
        #expect(composer.take().text == "look at @src/lib/dates.ts")
        #expect(!composer.hasDraft)
    }

    @Test func outboxStore() {
        let outbox = OutboxStore()
        #expect(outbox.add(OutboxEntry(id: "m1", computer: "c1", session: "s1", text: "hi", createdAt: Date(timeIntervalSince1970: 0))) == nil)
        #expect(outbox.counts(for: "c1") == ["s1": 1])
        #expect(outbox.remove("m1")?.text == "hi")
        #expect(outbox.entries.isEmpty)
    }
}

@Suite struct AttachmentAndReviewRules {
    @Test func whichImagesAreReencoded() {
        #expect(ImageRules.plan(mimeType: "image/png", width: 1179, height: 2048, bytes: 900_000) == .keep)
        #expect(ImageRules.plan(mimeType: "IMAGE/JPEG", width: 2048, height: 1536, bytes: 4 * 1024 * 1024) == .keep)
        #expect(ImageRules.plan(mimeType: "image/heic", width: 800, height: 600, bytes: 200_000) == .jpeg(maxPixel: 2048, quality: 0.85))
        #expect(ImageRules.plan(mimeType: "image/jpeg", width: 4032, height: 3024, bytes: 2_000_000) == .jpeg(maxPixel: 2048, quality: 0.85))
        #expect(ImageRules.plan(mimeType: "image/png", width: 1000, height: 1000, bytes: 4 * 1024 * 1024 + 1) == .jpeg(maxPixel: 2048, quality: 0.85))
    }

    @Test func theRatingPromptIsAskedOnce() {
        #expect(ReviewRules.isDue(foregroundSeconds: 600, askedAt: nil, runFinishedOnScreen: true))
        #expect(!ReviewRules.isDue(foregroundSeconds: 599, askedAt: nil, runFinishedOnScreen: true))
        #expect(!ReviewRules.isDue(foregroundSeconds: 9000, askedAt: nil, runFinishedOnScreen: false))
        #expect(!ReviewRules.isDue(foregroundSeconds: 9000, askedAt: Date(timeIntervalSince1970: 1), runFinishedOnScreen: true))
    }
}

@Suite struct DiskFileStoreTests {
    @Test func writesReadsListsAndRemoves() async throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("clawdex-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let store = DiskFileStore(support: root.appendingPathComponent("support"), cache: root.appendingPathComponent("cache"))
        let ref = SessionRef(computer: ComputerID("c1"), session: SessionID("codex:s 1"))
        #expect(try await store.read(Storage.settings) == nil)
        try await store.write(Data("one".utf8), to: Storage.feed(ref))
        try await store.write(Data("three".utf8), to: Storage.feed(ref))
        try await store.write(Data("{}".utf8), to: Storage.settings)
        #expect(try await store.read(Storage.feed(ref)) == Data("three".utf8))
        let listed = try await store.list(.cache, prefix: "feeds")
        #expect(listed.map(\.path) == ["feeds/c1/codex%3As%201.json"])
        #expect(listed.first?.bytes == 5)
        #expect(try await store.list(.support, prefix: "").map(\.path) == ["settings.json"])
        try await store.remove(Storage.feed(ref))
        try await store.remove(Storage.feed(ref))
        #expect(try await store.read(Storage.feed(ref)) == nil)
    }
}

/// A recorder that records nothing: it reports a length, or fails to start.
final class FakeRecorder: VoiceRecorder {
    let seconds: Double
    let startFailure: VoiceFailure?
    init(seconds: Double, startFailure: VoiceFailure? = nil) {
        self.seconds = seconds
        self.startFailure = startFailure
    }
    func start() async throws { if let startFailure { throw startFailure } }
    func stop() async throws -> RecordedAudio { RecordedAudio(data: Data([0]), seconds: seconds) }
    func cancel() async {}
}
