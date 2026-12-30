import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation
import Testing

struct MadeTests {
    private func tool(_ id: ItemID, _ kind: ToolKind = .other, parent: ItemID? = nil, made: [Made]? = nil) -> Item {
        Item(id: id, turnID: "t1", status: .done, title: "Step", parent: parent, content: .tool(ToolCall(kind: kind, made: made)))
    }
    private func rows(_ items: [Item], files: [FileChange] = []) -> [TimelineRow] {
        var state = FeedState(summary: SessionSummary(id: "codex:s1", agentID: "codex", title: "T", cwd: "/x/app", lastActivityAt: Date(timeIntervalSince1970: 0)))
        state.turns = [Turn(id: "t1", state: .completed, files: files)]
        state.items = items
        return TimelineDeriver.rows(state)
    }
    private func things(_ row: TimelineRow?) -> [String] { if case .made(let made)? = row?.content { made.things.map(\.made.name) } else { [] } }
    private func answer(_ text: String) -> Item { Item(id: "a", turnID: "t1", status: .done, text: text, content: .assistant) }

    @Test func whatStepsMadeStaysOutsideTheFoldAndNeighboursAreOneRow() {
        let cat = Made(.image, name: "cat.png", path: "/x/cat.png"), dog = Made(.image, name: "dog.png", path: "/x/dog.png")
        let rows = rows([tool("1", made: [cat]), tool("2"), tool("3", made: [dog]), answer("Here they are.")])
        #expect(rows.map(\.id) == ["fold:t1", "made:1", "p:a:0", "foot:t1"])
        #expect(things(rows[1]) == ["cat.png", "dog.png"])
    }

    @Test func aFileThatIsMadeAgainIsShownOnceAndALookAtAPictureIsNotShown() {
        let page = Made(.page, name: "a.html", path: "/x/a.html")
        let rows = rows([tool("1", made: [page]), tool("2", .read, made: [Made(.image, name: "seen.png", path: "/x/seen.png")]), tool("3", made: [page]), answer("Done.")])
        #expect(rows.map(\.id) == ["fold:t1", "made:3", "p:a:0", "foot:t1"])
    }

    @Test func whatASubagentMadeIsShown() {
        let rows = rows([tool("1", .agent), tool("2", parent: "1", made: [Made(.page, name: "a.html", path: "/x/a.html")]), answer("Done.")])
        #expect(things(rows.first { $0.id == "made:1" }) == ["a.html"])
    }

    @Test func aPictureThatOnlyTheAnswerNamesIsShownUnlessItIsAChangedFile() {
        let text = "I drew `out/chart.png`, see [the report](docs/report.html), and changed `index.html`. Run `python plot.py > x.png`."
        let rows = rows([answer(text)], files: [FileChange(path: "index.html", change: .modify)])
        let row = rows.first { $0.id == "made:t1:named" }
        #expect(things(row) == ["chart.png", "report.html"])
        if case .made(let made)? = row?.content { #expect(made.things.allSatisfy(\.isGuess) && made.things[0].made.path == "/x/app/out/chart.png") }
    }

    @Test func pathsAsAgentsWriteThem() {
        #expect(MadeRules.path("./out/../a.png", in: "/x/app/") == "/x/app/a.png")
        #expect(MadeRules.path("sandbox:/x/a%20b.png", in: nil) == "/x/a b.png")
        #expect(MadeRules.path("file:///x/a.png", in: nil) == "/x/a.png")
        #expect(MadeRules.path("https://example.com/a.png", in: "/x") == nil && MadeRules.path("a.png", in: nil) == nil)
        #expect(MadeRules.path(#"C:\out\a.png"#, in: "/x") == #"C:\out\a.png"#)
    }

    @Test func whatIsAlreadyInTheTextIsNotShownAgain() {
        let blocks = MarkdownParser.blocks(from: "![Chart](out/a.png)\n\nIt is in `out/a.png`.")
        #expect(MadeRules.named(in: blocks, folder: "/x", except: []).isEmpty)
    }

    @Test func onlyWholeDrawingsAreDrawn() {
        #expect(MadeRules.drawing(language: "mermaid", code: "graph TD") == .diagram("graph TD"))
        #expect(MadeRules.drawing(language: "html", code: "<div>") == nil)
        #expect(MadeRules.drawing(language: "HTML", code: "\n<!DOCTYPE html><p>") == .html("\n<!DOCTYPE html><p>"))
        #expect(MadeRules.drawing(language: "xml", code: "<svg></svg>") == .svg("<svg></svg>"))
        #expect(MadeRules.drawing(language: "swift", code: "let a = 1") == nil)
    }

    @Test func theLimitsOfAPageStandBeforeItsScripts() throws {
        let page = PageDocument.html("<!DOCTYPE html>\n<html><script>1</script></html>")
        #expect(page.hasPrefix("<!DOCTYPE html><meta http-equiv=\"Content-Security-Policy\""))
        #expect(PageDocument.html("<script>1</script>").hasPrefix("<!doctype html><meta http-equiv"))
        #expect(!PageDocument.html("<meta name=viewport content=x>").contains("initial-scale=1"))
        #expect(!PageDocument.svg("<svg onload=\"x()\"/>").contains("onload"))
    }

    /// The app keeps the libraries it is asked for. What a page checks or loads in parts comes from the web as before.
    @Test func aPageAsksTheAppForItsLibraries() throws {
        let page = PageDocument.html("""
        <script src="https://cdn.jsdelivr.net/npm/chart.js@4"></script><SCRIPT defer src='https://d3js.org/d3.v7.min.js'></SCRIPT>
        <script integrity="sha384-x" crossorigin="anonymous" src="https://unpkg.com/a.js"></script><script type="module" src="https://esm.sh/b"></script>
        <script src="https://example.com/c.js"></script><script>const far = "https://cdn.plot.ly/d.js"</script>
        """)
        #expect(page.contains(#"<script src="clawdex-page://cdn.jsdelivr.net/npm/chart.js@4"></script><SCRIPT defer src='clawdex-page://d3js.org/d3.v7.min.js'></SCRIPT>"#))
        for left in ["https://unpkg.com/a.js", "https://esm.sh/b", "https://example.com/c.js", "https://cdn.plot.ly/d.js"] { #expect(page.contains("\"\(left)\""), "\(left)") }
        func library(_ address: String) throws -> String? { PageDocument.library(try #require(URL(string: address)))?.absoluteString }
        #expect(try library("clawdex-page://cdn.jsdelivr.net/npm/chart.js@4?a=1") == "https://cdn.jsdelivr.net/npm/chart.js@4?a=1")
        for other in ["clawdex-page://page/chart.js", "clawdex-page://example.com/c.js", "https://cdn.jsdelivr.net/a.js"] { #expect(try library(other) == nil, "\(other)") }
        #expect(PageDocument.neighbour(try #require(URL(string: "clawdex-page://d3js.org/d3.v7.min.js")), of: "/x/a.html") == nil)
    }

    @Test func aPageReadsOnlyWhatPagesAreMadeOfInItsOwnFolder() throws {
        func path(_ address: String) throws -> String? { PageDocument.neighbour(try #require(URL(string: address)), of: "/x/app/index.html")?.path }
        #expect(try path("clawdex-page://page/js/chart.js") == "/x/app/js/chart.js")
        #expect(try path("clawdex-page://page/.env.json") == nil)
        #expect(try path("clawdex-page://page/a/%2E%2E/%2E%2E/b.json") == nil)
        #expect(try path("clawdex-page://page/notes.txt") == nil)
        #expect(try path("https://page/js/chart.js") == nil)
    }

    @Test func picturesOnScreenStayAndTheOldestOthersGo() {
        var shelf = PictureShelf<Int>(limit: 2)
        shelf.take(1)
        #expect(shelf.add(1).isEmpty && shelf.add(2).isEmpty)
        #expect(shelf.add(3) == [2])
        // Two views show it: it is free when both are gone.
        shelf.take(1)
        shelf.release(1)
        #expect(shelf.add(4) == [3])
        shelf.release(1)
        #expect(shelf.add(5) == [1])
    }
}
