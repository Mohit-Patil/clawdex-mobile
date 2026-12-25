import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct FeedPagesTests {
    let bench = Bench()
    let link = ScriptedLink()
    let feed: SessionFeed

    init() throws {
        bench.store.sessions = [bench.summary]
        bench.store.liveLink = link
        bench.store.link = .online
        feed = try #require(bench.store.feed("codex:s1"))
    }

    func items(_ range: Range<Int>) -> [Item] { range.map { Item(id: ItemID("i\($0)"), seq: $0, text: "\($0)", content: .assistant) } }
    func open(_ items: [Item], earlier: String?) async {
        link.on(OpenSession.self) { [summary = bench.summary] _ in FeedOpening(cursor: Cursor(["rev": "1"]), summary: summary, items: items, earlier: earlier) }
        await feed.appear()
    }

    @Test func rowsCutOnThePhoneComeBackWithoutACall() async {
        await open(items(0..<350), earlier: "p1")
        #expect(feed.rows.count == 301 && feed.rows[1].id == "p:i50:0")
        await feed.loadEarlier()
        #expect(feed.rows.count == 351 && feed.rows[1].id == "p:i0:0" && !link.received.contains("LoadEarlier"))
    }

    @Test func anOlderPageGoesInFront() async {
        await open(items(10..<12), earlier: "p1")
        link.on(LoadEarlier.self) { [feed, old = items(8..<11)] call in
            MainActor.assumeIsolated { #expect(feed.isLoadingEarlier && feed.rows.first?.content == .earlier(isLoading: true, failed: false)) }
            var page = old
            page[2].text = "older copy"
            return FeedPage(items: page, earlier: call.page == "p1" ? "p2" : nil)
        }
        await feed.loadEarlier()
        #expect(feed.rows.map(\.id) == ["earlier", "p:i8:0", "p:i9:0", "p:i10:0", "p:i11:0"] && feed.messageText("i10") == "10")
        #expect(!feed.isLoadingEarlier && feed.rows.first?.content == .earlier(isLoading: false, failed: false))
        await feed.loadEarlier()
        #expect(link.calls.compactMap { ($0 as? LoadEarlier)?.page } == ["p1", "p2"] && feed.rows.first?.id == "p:i8:0")
    }

    @Test func aFailedPageCanBeTriedAgain() async {
        await open(items(1..<2), earlier: "p1")
        link.fail("LoadEarlier", with: BridgeError(.timeout))
        await feed.loadEarlier()
        #expect(feed.earlierFailed && feed.rows.first?.content == .earlier(isLoading: false, failed: true))
        link.fail("LoadEarlier", with: nil)
        link.on(LoadEarlier.self) { [old = items(0..<1)] _ in FeedPage(items: old) }
        await feed.loadEarlier()
        #expect(!feed.earlierFailed && feed.rows.map(\.id) == ["p:i0:0", "p:i1:0"])
    }

    @Test func anExpiredPageOpensTheSessionAgain() async {
        await open(items(1..<2), earlier: "old")
        link.fail("LoadEarlier", with: BridgeError(.cursorExpired))
        link.on(OpenSession.self) { [summary = bench.summary, fresh = items(1..<3)] _ in FeedOpening(cursor: Cursor(["rev": "2"]), summary: summary, items: fresh, earlier: "new") }
        await feed.loadEarlier()
        #expect(link.calls.compactMap { $0 as? OpenSession }.map(\.have) == [nil, nil])
        #expect(!feed.earlierFailed && !feed.isLoadingEarlier && feed.state.earlier == "new" && feed.rows.map(\.id) == ["earlier", "p:i1:0", "p:i2:0"])
    }

    @Test func seenIsSentOnceInTwoSeconds() async {
        var sent: Int { link.received.count { $0 == "MarkSeen" } }
        feed.state.summary.unread = true
        await feed.markSeen() // not on screen
        bench.store.sessions[0].unread = true
        var closed: [SessionID] = []
        bench.store.onClosed = { closed += $1 }
        link.on(OpenSession.self) { [summary = bench.store.sessions[0]] _ in FeedOpening(summary: summary) }
        #expect(sent == 0)
        await feed.appear()
        await settle()
        #expect(sent == 1 && closed == ["codex:s1"])
        await feed.markSeen()
        await feed.markSeen()
        #expect(sent == 1)
        await bench.clock.advance(2)
        #expect(sent == 2) // still unread after two seconds
        feed.state.summary.unread = false
        await bench.clock.advance(2)
        await feed.markSeen()
        #expect(sent == 2)
    }
}
