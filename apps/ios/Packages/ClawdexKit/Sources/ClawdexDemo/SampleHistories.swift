import ClawdexDomain
import Foundation

/// What the sample sessions hold before the person does anything: every one opens with a timeline.
struct SampleHistories {
    typealias F = DemoFixtures
    /// Seconds from the sample world's fixed clock to today.
    var shift: Double

    /// A step of a run, in the order the agent took it.
    private struct Step {
        var title: String
        var tool: ToolCall
        var status = ItemStatus.done
        static func read(_ path: String) -> Step { Step(title: "Read \(path)", tool: ToolCall(kind: .read, locations: [FileLocation(path: path)])) }
        static func search(_ text: String) -> Step { Step(title: "Search \(text)", tool: ToolCall(kind: .search, name: text)) }
        static func run(_ command: String, exit code: Int = 0, _ output: String = "") -> Step {
            Step(title: command, tool: ToolCall(kind: .execute, command: command, exitCode: code, outputTail: output, outputBytes: output.utf8.count), status: code == 0 ? .done : .failed)
        }
        static func edit(_ files: [FileChange]) -> Step { Step(title: "Edit \(files.first?.path ?? "")", tool: ToolCall(kind: .edit, files: files)) }
    }

    func session(_ row: SessionSummary) -> SampleWorld.Session {
        var summary = row
        summary.lastActivityAt += shift
        summary.phaseSince? += shift
        summary.lastTurn?.at? += shift
        var session = SampleWorld.Session(summary: summary, head: F.head())
        session.head.can.stop = summary.activeTurnID != nil
        switch row.id {
        case F.rateLimit.session:
            fill(&session, "Add rate limiting to the upload API: 30 uploads a minute per account.", seconds: 62,
                 [.read("src/routes/upload.ts"), .search("rateLimit"), .run("npm test -- uploads", "12 passed\n")], says: "The table comes first, then the limiter.")
            // The step the open request is about.
            _ = session.put(Item(id: "i5", turnID: "t1", status: .pending, at: summary.lastActivityAt, title: F.commandRequest.title,
                                 content: .tool(ToolCall(kind: .execute, command: F.commandRequest.title, cwd: F.atlas))))
        case F.schema.session:
            fill(&session, "Move the settings to the new schema.", seconds: 62, [.read("Settings/Store.swift"), .read("Settings/Schema.swift")],
                 says: "The new schema needs a cache for resolved values. Before I write it I need two decisions from you.")
        case F.checkout.session:
            fill(&session, "The checkout test fails about one run in five on CI. Find out why and make it deterministic.", seconds: 134,
                 [.read("src/checkout/total.ts"), .search("Date.now"), .run("npx vitest run checkout", exit: 1, "1 failed\n"),
                  .edit([FileChange(path: "src/checkout/useCheckout.test.ts", additions: 9, deletions: 3)]), .run("npx vitest run checkout --repeat 20", "20 passed\n")],
                 says: "The test reads the clock twice: once when the cart is created and once when the total is checked. When a second ticks over in between, the discount window closes and the total differs.")
            _ = session.put(Item(id: "plan1", turnID: "t1", at: summary.lastActivityAt, title: "Plan", content: .plan(ThreadScenes.checkoutPlan)))
        case "opencode:s-i18n":
            fill(&session, "Extract every string a person reads into the translation files.", seconds: 48, [.search("aria-label"), .read("src/i18n/en.json")], says: row.preview)
        case F.dates.session:
            fill(&session, "Dates like 2026-01-14T09:41:00+0530 fail to parse. Make the parser accept offsets with and without a colon.", seconds: 182,
                 [.read("src/lib/dates.ts"), .search("parseDate"), .edit(ThreadScenes.dateFiles), .run("npm test -- dates", "48 passed\n")], says: ThreadScenes.answer)
        case F.packages.session:
            fill(&session, "Upgrade the Swift packages to their latest minor versions and run the tests.", seconds: 72,
                 [.read("Package.swift"), .run("swift package update"), .edit([FileChange(path: "Package.resolved", additions: 38, deletions: 38), FileChange(path: "Package.swift", additions: 2)])],
                 says: nil, error: TurnError(code: .agentSignedOut, message: "OAuth token has expired"))
            session.head = F.head(mode: "read-only", can: SessionAbilities(), usage: nil)
        case F.readme.session:
            fill(&session, "How are uploads stored?", seconds: 40, [.read("src/routes/upload.ts")],
                 says: "Uploads go to object storage first, then a row is written to `uploads` with the key and the checksum.")
        default:
            fill(&session, "\(row.title).", seconds: 95, [.read("README.md"), .run("npm test", "48 passed\n")], says: row.preview)
        }
        return session
    }

    /// One run: the message, the steps, and the text. It ended unless the session has an active turn.
    private func fill(_ session: inout SampleWorld.Session, _ message: String, seconds: Double, _ steps: [Step], says text: String?, error: TurnError? = nil) {
        let end = session.summary.lastActivityAt, start = end - seconds, isRunning = session.summary.activeTurnID != nil
        _ = session.put(Item(id: "i1", turnID: "t1", at: start, title: message, text: message, content: .user(UserMessage(fromElsewhere: session.summary.origin == .elsewhere))))
        for (index, step) in steps.enumerated() {
            let at = start + seconds * Double(index + 1) / Double(steps.count + 2)
            var tool = step.tool
            tool.startedAt = at
            tool.endedAt = at + 1
            _ = session.put(Item(id: ItemID("s\(index + 1)"), turnID: "t1", status: step.status, at: at, title: step.title, content: .tool(tool)))
        }
        if let text { _ = session.put(Item(id: "a1", turnID: "t1", at: end, title: "Answer", text: text, content: .assistant)) }
        if isRunning { session.summary.turnSince = start }
        _ = session.put(Turn(id: "t1", state: isRunning ? .running : error == nil ? .completed : .failed, startedAt: start, endedAt: isRunning ? nil : end,
                             endReason: isRunning ? nil : error == nil ? .endTurn : .error, error: error, finalItem: isRunning || text == nil ? nil : "a1",
                             files: steps.flatMap(\.tool.files), steps: steps.count))
    }

    /// The patch of one file. Two are written out; the others hold as many made-up lines as the file's counts say.
    static func diff(_ path: String, in files: [ChangedFile]) -> FileDiff {
        if path == ChangesScenes.files[0].path { return FileDiff(text: ChangesScenes.uploadDiff) }
        let file = files.first { $0.path == path } ?? ChangedFile(path: path, additions: 1)
        if file.additions + file.deletions == 0 { return FileDiff(text: "Binary files a/\(path) and b/\(path) differ\n") }
        if path == "src/lib/dates.ts" { return FileDiff(text: RequestScenes.editDiff) }
        let removed = (0..<file.deletions).map { "-// Sample line \($0 + 1), as it was" }, added = (0..<file.additions).map { "+// Sample line \($0 + 1)" }
        let old = file.change == .add ? "/dev/null" : "a/\(file.oldPath ?? path)", new = file.change == .delete ? "/dev/null" : "b/\(path)"
        return FileDiff(text: (["--- \(old)", "+++ \(new)", "@@ -\(file.deletions == 0 ? 0 : 1),\(file.deletions) +\(file.additions == 0 ? 0 : 1),\(file.additions) @@"] + removed + added)
            .joined(separator: "\n"))
    }
}
