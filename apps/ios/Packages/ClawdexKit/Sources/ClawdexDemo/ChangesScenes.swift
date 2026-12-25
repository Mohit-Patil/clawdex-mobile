import ClawdexDomain
import ClawdexEngine
import ClawdexText
import Foundation

enum ChangesScenes {
    typealias F = DemoFixtures

    static let uploadDiff = """
    --- a/src/routes/upload.ts
    +++ b/src/routes/upload.ts
    @@ -14,9 +14,16 @@ export async function upload(req: Request, res: Response) {
       const account = await requireAccount(req)
    -  const file = await readFile(req)
    +  const limit = await rateLimits.check(account.id, 'upload')
    +  if (!limit.allowed) {
    +    res.setHeader('Retry-After', String(limit.retryAfterSeconds))
    +    return res.status(429).json({ error: 'rate_limited' })
    +  }
    +
    +  const file = await readFile(req, { maxBytes: MAX_UPLOAD_BYTES })
       const key = await storage.put(file)
    -  await db.uploads.insert({ account: account.id, key })
    +  await db.uploads.insert({ account: account.id, key, bytes: file.size })
       return res.status(201).json({ key })
     }
    @@ -58,6 +65,7 @@ export const MAX_UPLOAD_BYTES = 25 * 1024 * 1024
     export const uploadRouter = Router()
     uploadRouter.post('/', upload)
    +uploadRouter.get('/limits', limits)
    """

    static let files: [ChangedFile] = [
        ChangedFile(path: "src/routes/upload.ts", additions: 11, deletions: 2, isStaged: true, isUnstaged: false),
        ChangedFile(path: "src/lib/rateLimits.ts", change: .add, additions: 84, deletions: 0, isStaged: true, isUnstaged: false),
        ChangedFile(path: "src/lib/rateLimits.test.ts", change: .add, additions: 132, deletions: 0, isUntracked: true),
        ChangedFile(path: "migrations/0042_rate_limits.sql", change: .add, additions: 21, deletions: 0, isUntracked: true),
        ChangedFile(path: "src/lib/legacyThrottle.ts", change: .delete, additions: 0, deletions: 96),
        ChangedFile(path: "src/config/limits.ts", oldPath: "src/config/throttle.ts", change: .rename, additions: 4, deletions: 4),
        ChangedFile(path: "docs/api/uploads.md", additions: 18, deletions: 3),
        ChangedFile(path: "package-lock.json", additions: 190, deletions: 61),
        ChangedFile(path: "package.json", additions: 2, deletions: 1),
        ChangedFile(path: "assets/limits-diagram.png", change: .add, isUntracked: true),
        ChangedFile(path: "src/server.ts", additions: 3, deletions: 1),
        ChangedFile(path: "src/lib/errors.ts", additions: 21, deletions: 5),
    ]

    /// A patch with `changed` changed lines in hunks of 50 (20 removed, 30 added, 3 lines of context on each side).
    static func largeDiff(changed: Int) -> String {
        var lines = ["--- a/src/generated/routes.ts", "+++ b/src/generated/routes.ts"]
        var done = 0, old = 1, new = 1
        while done < changed {
            lines.append("@@ -\(old),26 +\(new),36 @@ export const routes = {")
            for index in 0..<3 { lines.append("   // context \(old + index)") }
            for index in 0..<20 { lines.append("-  '/v1/items/\(done + index)': legacyHandler(\(done + index)),") }
            for index in 0..<30 { lines.append("+  '/v2/items/\(done + index)': handler({ id: \(done + index), cache: true, retries: 3 }),") }
            for index in 0..<3 { lines.append("   // context \(old + 23 + index)") }
            done += 50
            old += 400
            new += 410
        }
        return lines.joined(separator: "\n")
    }

    static let branches = BranchList(current: "feature/rate-limits", branches: ["feature/rate-limits", "main", "fix/date-offsets", "release/2.4", "origin/experiment-queue"])

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        let shown = scene == .changesEmpty ? [] : files
        model.computers[0].git[F.atlas] = ChangeSet(cwd: F.atlas, branch: "feature/rate-limits", files: shown, ahead: scene == .changesEmpty ? 1 : 0)
        model.computers[0].openRequests = []
        ThreadScenes.open(F.rateLimit, in: model) { feed in
            feed.state.head = F.head(can: SessionAbilities(steer: true, fork: true))
            feed.state.summary.phase = .idle
            feed.state.summary.activeTurnID = nil
            feed.state.summary.openApprovals = 0
            feed.branches = branches
            feed.rows = [TimelineRow(id: "u:i1", .user(UserRow(text: "Add rate limiting to the upload API: 30 uploads a minute per account.", at: F.ago(900))))]
        }
        if let index = model.computers[0].sessions.firstIndex(where: { $0.id == F.rateLimit.session }), let feed = model.feed(F.rateLimit) {
            model.computers[0].sessions[index] = feed.summary
        }
        let store = model.changes(F.rateLimit, scope: .uncommitted)
        store.load = .loaded
        store.branch = "feature/rate-limits"
        store.ahead = scene == .changesEmpty ? 1 : 0
        store.files = shown.enumerated().map { index, file in
            let hunks = index == 0 ? UnifiedDiff.parse(uploadDiff).first?.hunks ?? [] : []
            let body: ChangesFileState.Body = file.path.hasSuffix(".png") ? .summaryOnly("Binary file") : index == 0 ? .loaded(hunks) : .notLoaded
            let tag = file.path.hasSuffix(".png") ? "Binary" : ChangesRules.tag(file)
            return ChangesFileState(file: file, body: body, isFolded: index != 0 && (index < 4 || ChangesRules.startsFolded(file)), isViewed: (1...3).contains(index), tag: tag)
        }
        if scene == .changesLarge {
            let changed = ChangesRules.summaryAbove
            let big = ChangedFile(path: "src/generated/routes.ts", additions: changed / 5 * 3, deletions: changed / 5 * 2)
            let hunks = UnifiedDiff.parse(largeDiff(changed: changed)).first?.hunks ?? []
            store.files = [ChangesFileState(file: big, body: .loaded(hunks), isFolded: false, tag: "Large")]
        }
        switch scene {
        case .branches:
            model.router.present(.branches(F.rateLimit))
        case .commit:
            model.router.showChanges(F.rateLimit, scope: .uncommitted)
            model.router.present(.commit(F.rateLimit))
        default:
            model.router.showChanges(F.rateLimit, scope: .uncommitted)
        }
    }
}
