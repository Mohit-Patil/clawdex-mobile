import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

@MainActor struct KeptFilesTests {
    let bench = Bench()
    let link = ScriptedLink()

    init() {
        bench.store.sessions = [bench.summary]
        bench.store.liveLink = link
        bench.store.link = .online
    }

    private var fetches: [FetchFile] { link.calls.compactMap { $0 as? FetchFile } }

    @Test func aCopyComesBackWithWhatIsKnownAboutIt() async throws {
        let files = MemoryFileStore(), kept = KeptFiles(files)
        let facts = KeptFiles.Facts("a/b c.png", tag: "\"1\"", version: "v1", type: "image/png")
        await kept.keep(Data([10, 0, 10]), of: "c1", facts)
        let copy = try #require(await kept.read("a/b c.png", of: "c1"))
        #expect(copy.data == Data([10, 0, 10]) && copy.facts == facts)
        let other = await kept.read("a/b c.png", of: "c2")
        #expect(other == nil)
        // Another launch counts what lies there. Files that are not copies are not touched.
        try await files.write(Data([1]), to: StoredFile(.cache, "feeds/x.json"))
        let later = KeptFiles(files), size = await later.size()
        #expect(size > 3)
        await later.clear("c1")
        let left = await later.size()
        #expect(try await files.paths() == ["feeds/x.json"] && left == 0)
    }

    @Test func whatWasNotUsedLongestGoesFirst() async throws {
        let files = MemoryFileStore(), kept = KeptFiles(files, limit: 1000)
        for name in ["a", "b", "c"] { await kept.keep(Data(count: 250), of: "c1", KeptFiles.Facts(name)) }
        _ = await kept.read("a", of: "c1")
        await kept.keep(Data(count: 250), of: "c1", KeptFiles.Facts("d"))
        func names() async -> [String] {
            var found: [String] = []
            for name in ["a", "b", "c", "d", "e"] where await KeptFiles(files).read(name, of: "c1") != nil { found.append(name) }
            return found
        }
        #expect(await names() == ["a", "c", "d"])
        // One that is larger than everything together may take is alone.
        await kept.keep(Data(count: KeptFiles.largest + 1), of: "c1", KeptFiles.Facts("e"))
        #expect(await names() == ["a", "c", "d"])
    }

    @Test func aPictureIsAskedForOnceAndThenOnlyWhetherItChanged() async throws {
        link.on(FetchFile.self) { $0.tag == "t1" ? FetchedFile(data: nil, tag: "t1") : FetchedFile(data: Data([1]), tag: "t1") }
        #expect(await bench.store.file("/x/a.png", maxPixel: 1200, version: "v1") == Data([1]))
        #expect(await bench.store.file("/x/a.png", maxPixel: 1200, version: "v1") == Data([1]) && fetches.count == 1)
        // A new version, but the same file: the computer says so and sends nothing.
        #expect(await bench.store.file("/x/a.png", maxPixel: 1200, version: "v2") == Data([1]))
        #expect(fetches.map(\.tag) == [nil, "t1"])
        #expect(await bench.store.file("/x/a.png", maxPixel: 1200, version: "v2") == Data([1]) && fetches.count == 2)
        // The original is another copy. Without a version the computer is always asked.
        #expect(await bench.store.file("/x/a.png") == Data([1]))
        #expect(await bench.store.file("/x/a.png") == Data([1]))
        #expect(fetches.map(\.tag) == [nil, "t1", nil, "t1"] && fetches.map(\.maxPixel) == [1200, 1200, nil, nil])
        link.on(FetchFile.self) { _ in FetchedFile(data: Data([2]), tag: "t2") }
        #expect(await bench.store.file("/x/a.png") == Data([2]))
    }

    @Test func withoutTheComputerTheCopyIsShown() async throws {
        link.on(FetchFile.self) { _ in FetchedFile(data: Data([1]), tag: "t1") }
        _ = await bench.store.file("/x/a.png", version: "v1")
        link.fail("FetchFile", with: BridgeError(.offline))
        #expect(await bench.store.file("/x/a.png", version: "v2") == Data([1]))
        #expect(await bench.store.file("/x/b.png") == nil)
    }

    @Test func aLibraryIsLoadedAgainAfterAMonth() async throws {
        let address = try #require(URL(string: "https://cdn.jsdelivr.net/npm/chart.js@4")), loads = Mutex(0)
        @Sendable func fetch(_ address: URL) async -> (data: Data, type: String)? {
            loads.withLock { $0 += 1 }
            return loads.withLock { $0 } == 3 ? nil : (Data([UInt8(loads.withLock { $0 })]), "text/javascript")
        }
        for expected in [1, 1] as [UInt8] { #expect(await bench.store.library(address, fetch: fetch)?.data == Data([expected])) }
        await bench.clock.advance(31 * 86_400)
        #expect(await bench.store.library(address, fetch: fetch)?.data == Data([2]))
        await bench.clock.advance(31 * 86_400)
        // The web does not answer: the old one is better than a page without its chart.
        let old = await bench.store.library(address, fetch: fetch)
        #expect(old?.data == Data([2]) && old?.type == "text/javascript" && loads.withLock { $0 } == 3)
    }

    @Test func aDiffThatWasOpenedIsNotReadAgain() async throws {
        link.on(LoadBody.self) { _ in BodyChunk(text: "+one\n", totalBytes: 5) }
        let feed = try #require(bench.store.feed("codex:s1"))
        func edit(_ status: ItemStatus) -> Item {
            Item(id: "e1", status: status, content: .tool(ToolCall(kind: .edit, files: [FileChange(path: "a.ts", additions: 1, deletions: 0)])))
        }
        feed.state.items = [edit(.running)]
        for _ in 0..<2 { #expect(await feed.fullText(of: "e1", part: .diff(path: "a.ts"))?.text == "+one\n") }
        #expect(link.received == ["LoadBody", "LoadBody"]) // it can still grow
        feed.state.items = [edit(.done)]
        for _ in 0..<2 { #expect(await feed.fullText(of: "e1", part: .diff(path: "a.ts"))?.text == "+one\n") }
        #expect(link.received.count == 3)
    }

    @Test func controlsForANewChatAreThereAtOnce() async throws {
        let saved = SessionControls(options: [SessionOption(id: "model", name: "Model", category: .model, value: .text("a"))])
        link.on(LoadControls.self) { _ in saved }
        #expect(await bench.store.loadControls(agent: "codex", cwd: "/x") == nil)
        await settle()
        let later = Bench(files: bench.files)
        #expect(later.store.controls(agent: "codex", cwd: "/x") == nil)
        later.store.liveLink = link
        link.fail("LoadControls", with: BridgeError(.offline))
        #expect(await later.store.loadControls(agent: "codex", cwd: "/x") != nil && later.store.controls(agent: "codex", cwd: "/x") == saved)
    }

    @Test func clearingLeavesNoCopy() async throws {
        await bench.store.keepOwn(Data([1]), at: "/up/a.png")
        try await bench.files.write(Data([1]), to: Storage.feed(bench.ref))
        try await bench.files.write(Data([1]), to: Storage.index("c1"))
        #expect(await bench.model.savedBytes() > 2)
        await bench.model.clearSaved()
        #expect(await bench.model.savedBytes() == 0)
        #expect(try await bench.files.paths() == [Storage.index("c1").path])
    }

    @Test func aRemovedComputerLeavesNoCopyAndGetsNone() async throws {
        await bench.store.keepOwn(Data([1]), at: "/up/a.png")
        await bench.store.removeSaved()
        #expect(await bench.model.env.kept.size() == 0)
        await bench.store.keepOwn(Data([1]), at: "/up/a.png")
        #expect(await bench.model.env.kept.size() == 0)
    }
}

private extension MemoryFileStore {
    /// Where files lie in the cache area.
    func paths() async throws -> [String] { try await list(.cache, prefix: "").map(\.path).sorted() }
}
