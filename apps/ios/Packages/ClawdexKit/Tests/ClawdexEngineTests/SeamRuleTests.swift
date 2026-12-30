import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Observation
import Synchronization
import Testing

@MainActor struct ObservationTests {
    @Test func aTextDeltaInvalidatesNoReaderOfTheFeed() {
        let summary = SessionSummary(id: "s", agentID: "a", title: "t", cwd: "/p", lastActivityAt: Date(timeIntervalSince1970: 0))
        let feed = SessionFeed(ref: SessionRef(computer: "c1", session: "s"), summary: summary)
        _ = feed.state.apply(.item(Item(id: "i1", status: .running, text: "a", content: .assistant)))
        let changed = Mutex(false)
        withObservationTracking {
            _ = (feed.summary, feed.head, feed.plan, feed.isStopping, feed.rows, feed.turnRunning, feed.controls)
        } onChange: {
            changed.withLock { $0 = true }
        }
        _ = feed.state.apply(.textDelta(item: "i1", output: false, offset: 1, text: "b"))
        #expect(feed.item("i1")?.text == "ab")
        #expect(!changed.withLock { $0 }) // 20 deltas a second redraw nothing but the row that shows the text
        var renamed = summary
        renamed.title = "new"
        _ = feed.state.apply(.session(renamed, SessionHead()))
        #expect(changed.withLock { $0 } && feed.summary.title == "new")
    }
}

struct NewSessionStartTests {
    @Test func aNewSessionNeverStartsInAModeThePhoneDidNotShow() {
        var plan = NewSessionPlan(agent: "codex", cwd: "/x", options: ["model": .text("m-large")])
        var controls = DemoFixtures.controls()
        func start(_ controls: SessionControls?, wanted: AccessTier? = nil) -> SessionStart {
            Outbox.start(plan, controls: controls, wanted: wanted, agent: "Codex", computer: "studio-mac")
        }
        plan.modeShown = true
        #expect(start(nil) == .go(options: plan.options)) // the sheet said how the session starts: sent as shown
        plan.modeShown = false
        #expect(start(nil) == .ask(FailureCopy(text: "Codex on studio-mac does not say which mode a new session gets.", action: .start), options: plan.options))
        // Nobody knows the mode before the session exists: the bubble says so, and Start sends no mode.
        let agentChooses = SessionStart.ask(FailureCopy(text: "Codex chooses the mode when this session starts on studio-mac.", action: .start), options: plan.options)
        controls.startMode = nil
        #expect(start(controls) == agentChooses && start(SessionControls()) == agentChooses)
        // The computer names the mode: the bubble names it, and Start creates the session with exactly that mode.
        controls.startMode = "full-access"
        #expect(start(controls) == .ask(FailureCopy(text: "This session starts in Full access on studio-mac.", action: .start),
                                        options: ["model": .text("m-large"), "mode": .text("full-access")]))
        // The access the person set for new sessions wins over what the computer would pick.
        #expect(start(controls, wanted: .ask) == .ask(FailureCopy(text: "This session starts in Read only on studio-mac.", action: .start),
                                                      options: ["model": .text("m-large"), "mode": .text("read-only")]))
        #expect(FailureAction.start.label == "Start")
    }

    @Test @MainActor func startCreatesTheSessionWithWhatTheBubbleSaid() {
        let model = AppModel(env: DemoFixtures.environment())
        let plan = NewSessionPlan(agent: "codex", cwd: "/x", options: ["mode": .text("read-only")])
        model.outbox.add(OutboxEntry(id: "m1", computer: "c1", session: "client-1", create: plan, text: "Go", createdAt: DemoFixtures.now,
                                     state: .failed(FailureCopy(text: "This session starts in Read only on studio-mac.", action: .start))))
        model.startHeld("m1")
        #expect(model.outbox.entries.first?.state == .waiting && model.outbox.entries.first?.create?.modeShown == true)
        #expect(model.outbox.entries.first?.create?.options == plan.options)
    }
}

struct HomeEmptyTests {
    let computer = Computer(id: "c1", name: "studio-mac", endpoints: [], pairedAt: DemoFixtures.now)

    func source(current: Bool, connecting: Bool = false, sessions: [SessionSummary] = []) -> HomeSource {
        HomeSource(computer: computer, isOnline: current, agents: [], sessions: sessions, isConnecting: connecting)
    }

    @Test func whatHomeShowsInPlaceOfAnEmptyList() {
        let notice = HomeNotice(id: "c1", computerName: "studio-mac", failure: .bridgeTooOld)
        let none = HomeFilter()
        // A computer that cannot be asked and nothing saved: its own sentence, never "No sessions yet".
        #expect(HomeEmpty.resolve([source(current: false)], notices: [notice], filter: none, search: "") == .unreachable(notice))
        #expect(HomeEmpty.resolve([source(current: true, connecting: true)], notices: [], filter: none, search: "") == .connecting)
        #expect(HomeEmpty.resolve([source(current: true)], notices: [], filter: none, search: "") == .noSessions)
        #expect(HomeEmpty.resolve([source(current: true, sessions: DemoFixtures.studioSessions())], notices: [], filter: none, search: "zzz") == .noResults)
        // One computer answers: its empty list is the truth, whatever the other one does.
        #expect(HomeEmpty.resolve([source(current: true), source(current: false)], notices: [notice], filter: none, search: "") == .noSessions)
    }

    @Test @MainActor func theSceneAfterTheUpdateNamesTheOldBridge() {
        let model = DemoScene.homeNeedsUpdate.model()
        guard case .unreachable(let notice)? = model.home.empty else { Issue.record("home is not in its unreachable state"); return }
        #expect(notice.failure == .bridgeTooOld && model.home.sections.isEmpty)
        #expect(Wording.link(notice.failure, computer: notice.computerName, retryIn: nil).action == .updateBridge)
    }
}

struct ComposerChipTests {
    @Test func theChipSaysWhatIsNotTheCarefulDefault() {
        var old = DemoFixtures.head()
        if let place = old.options.firstIndex(where: { $0.category == .model }) { old.options[place].value = .text("vendor/gone") }
        #expect(ComposerRules.chip(old).model == "vendor/gone") // no longer offered: named by its value
        let careful = ComposerRules.chip(DemoFixtures.head(mode: "read-only"))
        #expect(careful.model == "Atlas Medium" && careful.effort == "Medium" && careful.mode == nil && !careful.isFullAccess && careful.context == nil)
        #expect(ComposerRules.chip(DemoFixtures.head()).mode == "Auto") // not the agent's most careful mode: named
        let full = ComposerRules.chip(DemoFixtures.head(mode: "full-access", usage: ContextUsage(used: 251_000, size: 272_000)))
        #expect(full.isFullAccess && full.mode == "Full access")
        #expect(full.context.map { $0 > 0.92 && $0 < 0.93 } == true)
        #expect(ComposerRules.placeholder(agentName: "Codex", requestOpen: true) == "Answer above, or write what to do next")
    }
}

@MainActor struct StoreRuleTests {
    @Test func aRunThatEndsWellOnScreenMakesTheReviewDue() throws {
        let bench = Bench()
        bench.store.sessions = [bench.summary]
        let feed = try #require(bench.model.feed(bench.ref))
        bench.model.settings.value.foregroundSeconds = 600
        feed.runEnded(true)
        #expect(!bench.model.reviewDue)
        feed.runEnded(false)
        #expect(bench.model.reviewDue)
        bench.model.reviewAsked()
        feed.runEnded(false)
        #expect(!bench.model.reviewDue && bench.model.settings.value.reviewAskedAt == bench.clock.now)
    }

    @Test func savedRowsStayCurrentThroughTheFirstAttempt() {
        let store = ComputerStore(Computer(id: "c1", name: "studio-mac", endpoints: [], pairedAt: DemoFixtures.now))
        store.link = .connecting(attempt: 1)
        #expect(store.rowsAreCurrent) // a return from the background does not flash every row as saved
        store.link = .connecting(attempt: 2)
        #expect(!store.rowsAreCurrent)
        store.link = .waiting(retryAt: DemoFixtures.now, cause: .unreachable)
        #expect(!store.rowsAreCurrent)
        store.link = .online
        #expect(store.rowsAreCurrent)
    }

    @Test func aFirstAttemptKeepsSavedRowsForTwoSeconds() async {
        let bench = Bench()
        bench.store.link = .connecting(attempt: 1)
        await settle()
        #expect(bench.store.rowsAreCurrent)
        await bench.clock.advance(2)
        #expect(!bench.store.rowsAreCurrent) // the computer does not answer: the rows are a saved copy
        bench.store.link = .online
        #expect(bench.store.rowsAreCurrent)
    }

    @Test func aTextIsOneRowPerBlock() async {
        let bench = Bench()
        guard let feed = bench.store.feed(bench.summary.id) else { return }
        feed.state.items = [Item(id: "i1", text: "# Title\n\nFirst.\n\n```ts\nlet a\n```", isTruncated: true, content: .assistant)]
        feed.rederive()
        #expect(feed.rows.map(\.id) == ["p:i1:0", "p:i1:1", "p:i1:2"])
        let rows = feed.rows.compactMap { row -> ProseRow? in if case .prose(let prose) = row.content { prose } else { nil } }
        #expect(rows.map(\.isTruncated) == [false, false, true] && rows.allSatisfy { !$0.isStreaming })
        #expect(feed.messageText("i1").hasPrefix("# Title")) // Copy takes the whole message from any block

        // While it streams only the open block follows the text; a new block is a new row, more text is not.
        feed.state.items = [Item(id: "i2", status: .running, text: "One.\n\nTwo", content: .assistant)]
        let live = LiveText("One.\n\nTwo")
        feed.live["i2"] = live
        feed.rederive()
        #expect(!live.append(" more"))
        guard case .prose(let first)? = feed.rows.first?.content, case .prose(let last)? = feed.rows.last?.content else { Issue.record("no rows"); return }
        #expect(first.isStreaming == false && last.isStreaming && last.isLast)
        #expect(feed.block(of: last).plainText == "Two more")
        #expect(live.append("\n\nThree\n"))
        feed.rederive()
        #expect(feed.rows.map(\.id) == ["p:i2:0", "p:i2:1", "p:i2:2"])
    }

    @Test func whatAPersonOpensInARowStaysInTheFeed() {
        let bench = Bench()
        guard let feed = bench.store.feed(bench.summary.id) else { return }
        feed.toggleOpen("m:1")
        #expect(feed.openRows == ["m:1"])
        feed.toggleOpen("m:1")
        #expect(feed.openRows.isEmpty)
    }

    @Test func activeWorkCountsWhatAnUpdateWouldStop() {
        let store = DemoFixtures.studioStore()
        let all = store.activeWork()
        #expect(all.runs == store.sessions.count { $0.activeTurnID != nil } && all.runs > 0)
        #expect(all.requests == store.sessions.reduce(0) { $0 + $1.openApprovals + $1.openQuestions })
        let codex = store.activeWork(agent: DemoFixtures.codex)
        #expect(codex.runs <= all.runs)
    }

    @Test func aSheetKeepsItsIdentityWhenItsSessionGetsItsRealID() {
        let old = SessionRef(computer: "c1", session: "client-1"), new = SessionRef(computer: "c1", session: "codex:real")
        #expect(SheetRoute.options(old).id == SheetRoute.options(new).id)
        #expect(SheetRoute.options(old).id != SheetRoute.plan(old).id)
    }

    @Test func aSheetLevelChangesInOneStep() {
        let router = Router()
        router.present(.pairing(.scan))
        router.present(.bridgeUpdate("c1"))
        router.show(.newSession(computer: "c1", cwd: nil, text: nil))
        #expect(router.sheets == [.newSession(computer: "c1", cwd: nil, text: nil)])
        #expect(SheetRoute.promptEditor(nil).id == SheetRoute.promptEditor("p1").id)
    }

    @Test func askingAboutALineQuotesIt() {
        #expect(ChangesRules.quote(path: "src/lib/dates.ts", line: 42, text: "  const a = 1") == "@src/lib/dates.ts:42\n> const a = 1\n")
        #expect(ChangesRules.quote(path: "README.md", line: nil, text: "x") == "@README.md\n> x\n")
        #expect(Wording.spokenPath("src/checkout/useCheckout.test.ts") == "useCheckout.test.ts, in src/checkout")
        #expect(Wording.spokenPath("README.md") == "README.md")
    }

    @Test func theDockFitsTheNarrowestWindow() {
        #expect(ShellLayout.dockTabWidth(window: 402) == 88)
        #expect(ShellLayout.dockTabWidth(window: 320) == 61)
        #expect(ShellLayout.dockTabWidth(window: 700) == 104)
        // Three tabs, the capsule's padding, the gap and the circle never exceed the window less its margins.
        for width in stride(from: 320.0, through: 440, by: 1) {
            #expect(3 * ShellLayout.dockTabWidth(window: width) + 8 + 24 + 62 <= width - 42)
        }
    }

    @Test func importMergesProfilesThatAreTheSameComputer() {
        let url = URL(string: "http://100.101.102.103:8787")!
        var snapshot = LegacySnapshot()
        snapshot.profiles = [LegacyProfile(id: "p1", name: "studio-mac", url: url, token: "k"), LegacyProfile(id: "p2", name: "studio-mac (2)", url: url, token: "k"),
                             LegacyProfile(id: "p3", name: "other key", url: url, token: "k2")]
        snapshot.activeProfileID = "p2"
        let ids = Mutex(0)
        let plan = LegacyImport.plan(snapshot, now: DemoFixtures.now, newID: { ids.withLock { $0 += 1; return "c\($0)" } })
        #expect(plan.computers.map(\.name) == ["studio-mac (2)", "other key"]) // the active one stays, its double goes
        #expect(plan.report.computers == 2 && plan.tokens.count == 2)
    }
}

/// What the phone does with what the computer sends: the rules of the contract's "how a client gets to a correct screen".
struct ContractRuleTests {
    let t = Date(timeIntervalSince1970: 1_000)

    func row(_ id: SessionID, agent: AgentID = "codex", at offset: Double = 0) -> SessionSummary {
        SessionSummary(id: id, agentID: agent, title: id.rawValue, cwd: "/p", lastActivityAt: t.addingTimeInterval(offset))
    }

    @Test func anIndexAfterABridgeRestartKeepsRowsOfAgentsNotReadYet() {
        let bridge = DemoFixtures.studioBridge
        let held = [row("codex:1", at: 3), row("opencode:1", agent: "opencode", at: 2), row("codex:gone", at: 1)]
        let agents = [Agent(id: "codex", name: "Codex"), Agent(id: "opencode", name: "OpenCode", state: .checking, isListed: false)]
        // The bridge has read Codex and not yet OpenCode: Codex rows are replaced, OpenCode rows stay as not confirmed.
        let first = IndexRules.merge(Hello(bridge: bridge, agents: agents, sessions: [row("codex:1", at: 9)]), into: held)
        #expect(first.rows.map(\.id) == ["codex:1", "opencode:1"] && first.unconfirmed == ["opencode:1"])
        #expect(agents[1].isListing && !agents[0].isListing)
        #expect(!IndexRules.isGone(held[1], agents: agents) && IndexRules.isGone(held[0], agents: agents))
        // A row that arrives is confirmed.
        let changed = IndexRules.merge(Hello(bridge: bridge, agents: agents, replacesIndex: false, sessions: [row("opencode:1", agent: "opencode", at: 5)], removed: ["codex:1"]),
                                       into: first.rows, unconfirmed: first.unconfirmed)
        #expect(changed.rows.map(\.id) == ["opencode:1"] && changed.unconfirmed.isEmpty)
        // The agent's list was read and the row did not come: it does not exist any more.
        let listed = [Agent(id: "codex", name: "Codex"), Agent(id: "opencode", name: "OpenCode")]
        let settled = IndexRules.settle(first.rows, unconfirmed: first.unconfirmed, agents: listed)
        #expect(settled.rows.map(\.id) == ["codex:1"] && settled.unconfirmed.isEmpty)
        // While the list is not read, nothing is dropped.
        #expect(IndexRules.settle(first.rows, unconfirmed: first.unconfirmed, agents: agents).rows.count == 2)
    }

    @Test func anUnconfirmedRowIsDrawnAsASavedCopy() {
        var running = row("codex:1")
        running.phase = .working
        running.turnSince = t.addingTimeInterval(-600)
        running.phaseSince = t.addingTimeInterval(-5) // an approval was answered five seconds ago
        #expect(StatusSlot.resolve(running, waitingOnPhone: 0, isOnline: true) == .running(since: t.addingTimeInterval(-600)))
        let computer = Computer(id: "c1", name: "studio-mac", endpoints: [], pairedAt: t)
        let source = HomeSource(computer: computer, isOnline: true, agents: [], sessions: [running]).with(unconfirmed: ["codex:1"])
        let rows = HomeSections.build([source], filter: HomeFilter(), search: "", now: t).flatMap(\.rows)
        #expect(rows.map(\.slot) == [.stale(at: running.lastActivityAt)] && rows[0].isStale && rows[0].context == "Was running")
    }

    @Test func itemsKeepTheBridgesOrder() {
        var state = FeedState(summary: row("codex:1"))
        func item(_ id: ItemID, _ seq: Int, text: String = "") -> Item { Item(id: id, seq: seq, text: text, content: .assistant) }
        state.apply(FeedOpening(summary: row("codex:1"), items: [item("b", 20), item("d", 40)]))
        _ = state.apply(.item(item("e", 50)))
        _ = state.apply(.item(item("c", 30))) // the bridge never does this without a reset; the phone still orders by seq
        #expect(state.items.map(\.id) == ["b", "c", "d", "e"])
        // An item below everything the phone holds lies in a part that is not loaded: the page brings it.
        _ = state.apply(.item(item("a", 10)))
        #expect(state.items.map(\.id) == ["b", "c", "d", "e"])
        state.prepend(FeedPage(items: [item("a", 10, text: "from the page"), item("b", 20, text: "an older copy")]))
        #expect(state.items.map(\.id) == ["a", "b", "c", "d", "e"] && state.items[1].text.isEmpty) // a page never replaces what is held
        // Changes after a gap are stored the same way; a replaced item keeps its place.
        state.apply(FeedOpening(replaces: false, summary: row("codex:1"), items: [item("c", 30, text: "changed"), item("f", 60)]))
        #expect(state.items.map(\.id) == ["a", "b", "c", "d", "e", "f"] && state.items[2].text == "changed")
    }

    @Test func theEndOfALongAnswerStaysWhenItIsComplete() {
        var state = FeedState(summary: row("codex:1"))
        _ = state.apply(.item(Item(id: "i", seq: 1, status: .running, text: "", content: .assistant)))
        _ = state.apply(.textDelta(item: "i", output: false, offset: 0, text: "0123456789"))
        // The finished item is cut by the bridge, and the phone holds all ten bytes: it keeps its own text.
        _ = state.apply(.item(Item(id: "i", seq: 1, status: .done, text: "0123", isTruncated: true, textBytes: 10, content: .assistant)))
        #expect(state.items[0].text == "0123456789" && !state.items[0].isTruncated && state.items[0].status == .done)
        // With a hole in what the phone holds, the bridge's copy wins and the rest is read on demand.
        _ = state.apply(.item(Item(id: "j", seq: 2, status: .running, content: .assistant)))
        _ = state.apply(.textDelta(item: "j", output: false, offset: 4, text: "456789"))
        #expect(state.incomplete == ["j"])
        _ = state.apply(.item(Item(id: "j", seq: 2, text: "0123", isTruncated: true, textBytes: 10, content: .assistant)))
        #expect(state.items[1].text == "0123" && state.items[1].isTruncated && state.incomplete.isEmpty)
    }

    @Test func aTimelineTheBridgeCouldNotReadKeepsTheSavedOne() {
        var state = FeedState(summary: row("codex:1"))
        state.apply(FeedOpening(summary: row("codex:1"), items: [Item(id: "a", seq: 1, text: "saved", content: .assistant)], earlier: "p1"))
        var head = SessionHead()
        head.history = .unavailable(message: "Codex is signed out.")
        state.apply(FeedOpening(summary: row("codex:1"), head: head))
        #expect(state.items.map(\.id) == ["a"] && state.earlier == "p1" && state.head.history == .unavailable(message: "Codex is signed out."))
        head.history = .loading
        state.apply(FeedOpening(summary: row("codex:1"), head: head))
        #expect(state.items.map(\.id) == ["a"])
        state.apply(FeedOpening(summary: row("codex:1"), items: []))
        #expect(state.items.isEmpty && state.earlier == nil) // a whole answer with a ready history is the truth
    }

    @Test func aQuestionSaysWhatDecliningDoes() {
        func question(_ ends: Bool?) -> Request {
            Request(id: "r", sessionID: "s", agentID: "codex", title: "Storage", body: .question(fields: []), createdAt: t, declineEndsTurn: ends)
        }
        #expect(RequestRules.decline(question(true)).label == "Decline" && RequestRules.decline(question(true)).caption == "Ends the run")
        #expect(RequestRules.decline(question(false)).label == "Skip" && RequestRules.decline(question(false)).caption == nil)
        #expect(RequestRules.decline(question(nil)).label == "Skip" && RequestRules.decline(question(nil)).caption == "May end the run")
        // Only what was answered goes to the computer: an own answer travels under the "other" field's id alone.
        let sent = RequestRules.payload(["storage": .text(""), "other": .text("a flat file"), "tags": .list([]), "count": .number(2), "note": .text("  ")])
        #expect(sent == ["other": .text("a flat file"), "count": .number(2)])
    }

    @Test func aFolderWithItsOwnSettingsAsksFirst() {
        let error = BridgeError(.folderUntrusted, message: "Trust this folder first.", untrusted: UntrustedFolder(root: "/x/app", files: [".codex/config.toml", ".mcp.json"]))
        let copy = Wording.failure(error, agent: "Codex", computer: "studio-mac")
        #expect(copy.text == "This folder has its own settings for Codex (.codex/config.toml, .mcp.json). They can start programs on studio-mac.")
        #expect(copy.action == .trustFolder && FailureAction.trustFolder.label == "Trust folder")
        #expect(Wording.failure(BridgeError(.folderUntrusted), agent: "Codex", computer: "studio-mac").text
            == "This folder has its own settings for Codex. They can start programs on studio-mac.")
    }
}
