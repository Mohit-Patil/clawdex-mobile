import ClawdexDomain
import ClawdexText
import Foundation

/// What the detail sheet of a step shows (UI spec 6.23), read from the feed whenever a row changes.
public struct StepDetail: Sendable {
    /// "Ran npx vitest run checkout": the words of the step's row.
    public var title: String
    /// The step. Reads and searches that share one row are all here.
    public var items: [Item]
    /// The step waits for an answer: its edit is not on the disk, so there is nothing of it to see in Changes.
    public var isWaiting: Bool
    /// What a sub-agent did, as rows.
    public var rows: [TimelineRow]

    public var item: Item { items[0] }
    public var tool: ToolCall? { if case .tool(let tool) = item.content { tool } else { nil } }

    /// The paths of a read, the words of a search, an address: one per line.
    public var places: [String] {
        items.flatMap { item -> [String] in
            guard case .tool(let tool) = item.content else { return [] }
            let paths = tool.locations.map { place in place.path + (place.line.map { ":\($0)" } ?? "") }
            return tool.kind == .read && !paths.isEmpty ? paths : [item.title] + paths.filter { $0 != item.title }
        }
    }

    /// The line under a command: "~/code/api · exit 1 · 1.9 s". A part nobody knows is left out.
    public static func facts(_ tool: ToolCall) -> String {
        let seconds = tool.startedAt.flatMap { start in tool.endedAt.map { max(0, $0.timeIntervalSince(start)) } }
        let time = seconds.map { $0 < 60 ? "\(Int(($0 * 10).rounded()) / 10).\(Int(($0 * 10).rounded()) % 10) s" : Wording.duration($0) }
        return [tool.cwd.map(ThreadRules.shortPath), tool.exitCode.map { "exit \($0)" }, time].compactMap { $0 }.joined(separator: " · ")
    }

    /// JSON with one value per line; any other text as it is.
    public static func pretty(_ json: String) -> String {
        guard let value = try? JSONSerialization.jsonObject(with: Data(json.utf8)),
              let data = try? JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]) else { return json }
        return String(decoding: data, as: UTF8.self)
    }

    /// Text in pieces of at most `lines` lines: one text of thousands of lines is taller than the system draws.
    public static func pieces(_ text: String, lines: Int = 100) -> [String] {
        let all = text.split(separator: "\n", omittingEmptySubsequences: false)
        return stride(from: 0, to: all.count, by: lines).map { all[$0..<min($0 + lines, all.count)].joined(separator: "\n") }
    }
}

extension SessionFeed {
    /// The steps that share the row of `item`, first the item itself.
    public func stepsTogether(with item: ItemID) -> [ItemID] {
        for row in rows { if case .step(let step) = row.content, step.items.first == item { return step.items } }
        return [item]
    }

    /// What the detail sheet of `items` shows. Nil when the phone holds none of them.
    public func detail(of items: [ItemID]) -> StepDetail? {
        _ = rows // The state itself is not observed: a step that changes changes its row.
        let steps = items.compactMap { item($0) }
        guard let first = steps.first else { return nil }
        let isWaiting = first.status == .pending || openRequests.contains { $0.aboutItem == first.id }
        var made: [Item] = [], parents: Set<ItemID> = [first.id]
        for var item in state.items {
            guard let parent = item.parent, parents.contains(parent) else { continue }
            parents.insert(item.id)
            if parent == first.id { item.parent = nil }
            made.append(item)
        }
        var title = first.title
        for row in derive(steps, isRunning: false) {
            if case .step(let step) = row.content { title = [step.verb, step.target].compactMap { $0 }.joined(separator: " ") }
        }
        return StepDetail(title: title.split(separator: "\n").first.map(String.init) ?? "Step", items: steps, isWaiting: isWaiting, rows: derive(made, isRunning: first.status == .running))
    }

    /// The rows of some items alone, as an open run draws them: nothing is folded away, and only what the items themselves
    /// put there is left. `isRunning`: a step without an end still runs; else it was cut off.
    private func derive(_ items: [Item], isRunning: Bool) -> [TimelineRow] {
        let turn: TurnID = "detail"
        var part = FeedState(summary: summary)
        part.turns = [Turn(id: turn, state: isRunning ? .running : .completed)]
        part.items = items.map { item in
            var item = item
            item.turnID = turn
            return item
        }
        var folds = FoldChoices(), context = rowContext()
        folds.open["fold:\(turn)"] = true
        folds.whole = ["fold:\(turn)"]
        context.rowLimit = .max
        context.showReasoning = true
        return TimelineDeriver.rows(part, folds: folds, context: context).filter { row in
            switch row.content {
            case .step, .subagent, .prose, .notice, .unknown: true
            default: false
            }
        }
    }

    /// One file of an edit step with its patch, as Changes would show it.
    public func patchedFile(_ file: FileChange, of item: ItemID) async -> ChangesFileState {
        var shown = ChangesFileState(file: ChangedFile(path: file.path, oldPath: file.oldPath, change: file.change, additions: file.additions, deletions: file.deletions))
        if file.noDiff {
            shown.body = .summaryOnly(ChangesRules.noDiff)
        } else if let patch = await patch(of: item, path: file.path) {
            shown.show(ChangesRules.content(of: [patch]))
        } else {
            shown.body = .failed("The diff could not be read.")
        }
        return shown
    }

    /// The plan somebody is asked to accept, as Markdown. Nil: the plan sheet shows the task list.
    public var proposedPlan: String? {
        guard let id = openRequests.first(where: { if case .planReview = $0.body { true } else { false } })?.aboutItem, let item = item(id) else { return nil }
        if case .plan(let plan) = item.content, let markdown = plan.markdown { return markdown }
        return item.text.isEmpty ? nil : item.text
    }
}

/// Zooming an image that fits its screen at scale 1.
public enum ImageZoom {
    public static let doubleTap = 2.5, limits = 1.0...5.0

    public static func scale(_ scale: Double) -> Double { min(limits.upperBound, max(limits.lowerBound, scale)) }

    /// How far the image may be moved along one side. Rule: never so far that a gap opens between it and the screen's edge.
    public static func offset(_ offset: Double, scale: Double, image: Double, screen: Double) -> Double {
        let room = max(0, (image * scale - screen) / 2)
        return min(room, max(-room, offset))
    }
}
