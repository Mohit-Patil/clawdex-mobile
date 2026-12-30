import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct StepDetailTests {
    let bench = Bench()
    let feed: SessionFeed

    init() throws {
        bench.store.sessions = [bench.summary]
        feed = try #require(bench.store.feed("codex:s1"))
    }

    func tool(_ id: ItemID, _ kind: ToolKind, title: String = "", status: ItemStatus = .done, parent: ItemID? = nil, command: String? = nil, paths: [String] = []) -> Item {
        Item(id: id, turnID: "t1", status: status, title: title, parent: parent,
             content: .tool(ToolCall(kind: kind, command: command, locations: paths.map { FileLocation(path: $0) }, files: kind == .edit ? paths.map { FileChange(path: $0) } : [])))
    }

    @Test func readsThatShareARowShareTheSheet() {
        feed.state.turns = [Turn(id: "t1", state: .running)]
        feed.state.items = [tool("i1", .read, paths: ["a", "b"]), tool("i2", .search, title: "TODO"), tool("i3", .execute, command: "make\nmake test")]
        feed.rederive()
        let group = feed.stepsTogether(with: "i1"), detail = feed.detail(of: group)
        #expect(group == ["i1", "i2"])
        #expect(detail?.title == "Read 2 files and searched once")
        #expect(detail?.places == ["a", "b", "TODO"])
        #expect(feed.detail(of: ["i3"])?.title == "Ran make" && feed.detail(of: ["gone"]) == nil)
    }

    @Test func anEditThatWaitsIsNotInChanges() {
        feed.state.items = [tool("i1", .edit, title: "Edit a.ts", status: .running, paths: ["a.ts"]), tool("i2", .edit, paths: ["b.ts"])]
        bench.store.openRequests = [Request(id: "r", sessionID: "codex:s1", agentID: "codex", aboutItem: "i1", title: "", body: .approval(ApprovalDetail(toolKind: .edit), options: []), createdAt: bench.clock.now)]
        #expect(feed.detail(of: ["i1"])?.isWaiting == true && feed.detail(of: ["i2"])?.isWaiting == false)
    }

    @Test func aSubagentShowsItsOwnSteps() {
        feed.state.turns = [Turn(id: "t1", state: .completed)]
        feed.state.items = [tool("a", .agent, title: "Look around")] + (0..<12).map { tool(ItemID("c\($0)"), .execute, parent: "a", command: "run \($0)") }
            + [Item(id: "end", turnID: "t1", text: "Found it.", parent: "a", content: .assistant), tool("other", .execute, command: "ls")]
        let detail = feed.detail(of: ["a"])
        #expect(detail?.title == "Look around" && detail?.rows.count == 13 && detail?.rows.last?.id == "p:end:0")
    }

    @Test func theWordsUnderACommand() {
        let start = bench.clock.now
        #expect(StepDetail.facts(ToolCall(kind: .execute, cwd: "/Users/sam/code/api", exitCode: 1, startedAt: start, endedAt: start.addingTimeInterval(1.94))) == "~/code/api · exit 1 · 1.9 s")
        #expect(StepDetail.facts(ToolCall(kind: .execute, startedAt: start, endedAt: start.addingTimeInterval(134))) == "2m 14s")
        #expect(StepDetail.pretty(#"{"b":[1],"a":"x/y"}"#).split(separator: "\n").count == 6 && StepDetail.pretty("{cut") == "{cut")
        #expect(StepDetail.pieces("1\n2\n3", lines: 2) == ["1\n2", "3"])
    }

    @Test func aZoomedImageNeverLeavesAGap() {
        #expect(ImageZoom.offset(500, scale: 2, image: 300, screen: 400) == 100 && ImageZoom.offset(-500, scale: 1, image: 300, screen: 400) == 0)
        #expect(ImageZoom.scale(9) == 5 && ImageZoom.scale(0.4) == 1)
    }
}
