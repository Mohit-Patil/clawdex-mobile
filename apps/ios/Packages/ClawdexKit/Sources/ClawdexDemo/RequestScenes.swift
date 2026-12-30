import ClawdexDomain
import ClawdexEngine
import Foundation

/// Approval and question cards. Option labels are the agents' own words.
enum RequestScenes {
    typealias F = DemoFixtures

    static let editDiff = """
    --- a/src/lib/dates.ts
    +++ b/src/lib/dates.ts
    @@ -18,10 +18,12 @@ export function parseDate(input: string): Date {
       const trimmed = input.trim()
    -  const match = /([+-]\\d{2}:\\d{2})$/.exec(trimmed)
    -  if (!match) {
    -    return asUTC(trimmed)
    -  }
    +  const match = OFFSET.exec(trimmed)
    +  if (!match) return asUTC(trimmed)
    +  if (match[1] === 'Z') {
    +    return asUTC(trimmed.slice(0, -1))
    +  }
    +  const offset = normaliseOffset(match[1])
       return withOffset(trimmed, offset)
     }
    """

    static let plan = """
    1. Add a `rate_limits` table with a migration.
    2. Count uploads per account in a sliding window of one minute.
    3. Return `429` with a `Retry-After` header when the limit is passed.
    4. Add tests for the window edge and for two accounts at once.
    """

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        switch scene {
        case .approvalCommand:
            waiting(F.rateLimit, in: model, requests: [F.commandRequest], since: 62, user: "Add rate limiting to the upload API: 30 uploads a minute per account.")
        case .approvalEdit:
            let options = [RequestOption(id: "once", name: "Allow once", kind: .allowOnce), RequestOption(id: "always", name: "Always allow", kind: .allowAlways),
                           RequestOption(id: "reject", name: "Reject", kind: .rejectOnce)]
            let first = Request(id: "r-edit-1", sessionID: F.schema.session, agentID: F.opencode, turnID: "t1", aboutItem: "i6", title: "Edit src/lib/dates.ts",
                                body: .approval(ApprovalDetail(toolKind: .edit, paths: ["src/lib/dates.ts"]), options: options), createdAt: F.ago(30))
            let second = Request(id: "r-edit-2", sessionID: F.schema.session, agentID: F.opencode, turnID: "t1", aboutItem: "i7", title: "Edit src/lib/dates.test.ts",
                                 body: .approval(ApprovalDetail(toolKind: .edit, paths: ["src/lib/dates.test.ts"]), options: options), createdAt: F.ago(29))
            waiting(F.schema, in: model, requests: [first, second], since: 30, user: "Make the parser accept offsets without a colon.") { feed in
                // The card reads the files and the patch of an edit from the step the request is about.
                feed.state.items = [
                    Item(id: "i6", turnID: "t1", status: .pending, at: F.ago(30), title: "Edit src/lib/dates.ts",
                         content: .tool(ToolCall(kind: .edit, files: [FileChange(path: "src/lib/dates.ts", additions: 6, deletions: 4)]))),
                    Item(id: "i7", turnID: "t1", status: .pending, at: F.ago(29), title: "Edit src/lib/dates.test.ts",
                         content: .tool(ToolCall(kind: .edit, files: [FileChange(path: "src/lib/dates.test.ts", additions: 41, deletions: 0)]))),
                ]
                feed.patches[SessionFeed.patchKey("i6", "src/lib/dates.ts")] = FileDiff(text: editDiff)
            }
        case .planReview:
            let request = Request(id: "r-plan", sessionID: F.rateLimit.session, agentID: F.codex, turnID: "t1", aboutItem: "plan1", title: "Ready to code?",
                                  body: .planReview(options: [
                                      RequestOption(id: "start", name: "Yes, start", kind: .allowOnce),
                                      RequestOption(id: "start-auto", name: "Yes, and accept edits without asking", kind: .allowAlways),
                                      RequestOption(id: "keep", name: "No, keep planning", kind: .rejectOnce),
                                  ]), createdAt: F.ago(15))
            waiting(F.rateLimit, in: model, requests: [request], since: 15, user: "Plan rate limiting for the upload API. Do not change code yet.") { feed in
                // The card reads the plan's text from the item the request is about.
                feed.state.items = [Item(id: "plan1", turnID: "t1", status: .pending, at: F.ago(15), title: "Plan", text: plan, content: .plan(Plan(markdown: plan)))]
            }
        case .question:
            waiting(F.schema, in: model, requests: [F.storageQuestion, F.migrateQuestion], since: 240, user: "Move the settings to the new schema.",
                    lead: "The new schema needs a cache for resolved values. Before I write it I need two decisions from you.")
        default: break
        }
    }

    /// A run that waits for the person. Three steps ran (i2 to i4); the step a request is about is pending, so it is
    /// neither a row nor counted.
    @MainActor static func waiting(_ ref: SessionRef, in model: AppModel, requests: [Request], since: Double, user: String, lead: String? = nil,
                                   more: (SessionFeed) -> Void = { _ in }) {
        let store = model.computers[0]
        store.openRequests = store.openRequests.filter { $0.sessionID != ref.session } + requests
        ThreadScenes.open(ref, in: model) { feed in
            feed.state.head = F.head(mode: "read-only")
            feed.state.turns = [Turn(id: "t1", state: .running, startedAt: F.ago(since + 62))]
            for request in requests { feed.arrivedAt[request.id] = F.ago(since) }
            var rows = [
                TimelineRow(id: "u:i1", .user(UserRow(text: user, at: F.ago(since + 70)))),
                TimelineRow(id: "fold:t1", .fold(FoldRow(turn: "t1", state: .waiting, startedAt: F.ago(since + 62), steps: 3, isExpanded: true))),
                TimelineRow(id: "s:i2", .step(StepRow(items: ["i2", "i3"], kind: .read, verb: "Read 6 files and searched once"))),
                TimelineRow(id: "s:i4", .step(StepRow(items: ["i4"], kind: .execute, verb: "Ran", target: "npm test -- uploads", result: .passed))),
            ]
            if let lead { rows += ThreadScenes.prose("i5", lead) }
            feed.rows = rows
            more(feed)
        }
    }
}
