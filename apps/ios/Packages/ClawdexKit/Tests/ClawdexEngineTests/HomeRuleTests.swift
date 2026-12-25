import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct HomeRuleTests {
    private func row(_ ref: SessionRef, in scene: DemoScene = .home) throws -> HomeRow {
        try #require(scene.model().home.sections.flatMap(\.rows).first { $0.ref == ref })
    }

    @Test func aRowIsReadInOneOrderWithItsStatusInWords() throws {
        func spoken(_ row: HomeRow) -> String { HomeRules.spoken(row, now: DemoFixtures.now, calendar: DemoFixtures.calendar) }
        var approval = try row(DemoFixtures.rateLimit)
        approval.computerName = "studio-mac"
        #expect(spoken(approval) == "Add rate limiting to the upload API. Needs approval. Codex, atlas-api. npm run db:migrate -- --env staging. studio-mac.")
        #expect(spoken(try row(DemoFixtures.checkout)).contains(" Running, 2 minutes. Codex, storefront-web. The test reads"))
        #expect(spoken(try row(DemoFixtures.readme)).contains(" 5 hours ago. Codex"))
        approval.slot = .stale(at: DemoFixtures.ago(300))
        #expect(spoken(approval).contains(" Offline, 5 minutes ago."))
        approval.slot = .queued
        approval.context = "1 message waits"
        #expect(spoken(approval) == "Add rate limiting to the upload API. 1 message waits. Codex, atlas-api. studio-mac.")
    }

    @Test func archivedRowsHaveNoStatusAndTheirComputer() throws {
        let model = DemoScene.archived.model()
        let rows = HomeRules.archived(try #require(model.archived)) { model.computer($0.ref.computer)?.agent($0.summary.agentID) }
        #expect(!rows.isEmpty && rows.allSatisfy { $0.computerName == "studio-mac" && !$0.isEmphasised && $0.canDelete && $0.slot == .quiet(at: $0.lastActivityAt) })
    }

    @Test func theComputerChipCountsWhoIsOnline() {
        let waiting = LinkState.waiting(retryAt: DemoFixtures.now, cause: .unreachable)
        #expect(HomeRules.computers([("studio", .online)]) == ("studio", .all))
        #expect(HomeRules.computers([("studio", .online), ("box", waiting)]) == ("1 of 2 online", .some))
        #expect(HomeRules.computers([("studio", .connecting(attempt: 1))]).reach == .some)
        #expect(HomeRules.computers([("studio", waiting)]).reach == .none)
        #expect(HomeRules.state(waiting, savedAt: "9:36") == "Offline since 9:36" && HomeRules.state(.blocked(.unauthorized), savedAt: "9:36") == "Pair again")
    }

    @Test func foldersOfOneNameShowTheirParent() {
        #expect(HomeRules.projects(["/a/one/api", "/a/two/api", "/a/web"]).map(\.name) == ["one/api", "two/api", "web"])
    }

    @Test func aCardCountsDownAndAnOfflinePhoneHasOne() {
        let now = DemoFixtures.now
        let box = HomeNotice(id: "b", computerName: "box", failure: .unreachable, savedAt: now, retryAt: now.addingTimeInterval(7.4))
        #expect(HomeRules.card(box, now: now, savedAt: "9:36").detail == "Trying again in 8 s. Showing what was saved at 9:36.")
        let off = [HomeNotice(id: "a", computerName: "studio", failure: .phoneOffline, savedAt: now), HomeNotice(id: "b", computerName: "box", failure: .phoneOffline)]
        #expect(HomeRules.cards(off).count == 1 && HomeRules.card(off[0], now: now, savedAt: "9:36").detail == "Showing what was saved.")
        #expect(HomeRules.cards([box]) == [box])
    }
}
