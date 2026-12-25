import ClawdexDomain
import ClawdexEngine
import Foundation

enum HomeScenes {
    typealias F = DemoFixtures

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        switch scene {
        case .home:
            // A row that is tapped opens with content: these three hold the rows of their own thread scenes.
            ThreadScenes.open(F.checkout, in: model, show: false) { ThreadScenes.running($0, in: model) }
            ThreadScenes.open(F.dates, in: model, show: false) { ThreadScenes.done($0, in: model) }
            ThreadScenes.open(F.packages, in: model, show: false) { ThreadScenes.failed($0, in: model) }
        case .homeEmpty:
            model.computers[0].sessions = []
            model.computers[0].openRequests = []
        case .homeOffline:
            // Two computers, one unreachable, and a message that waits on this phone.
            model.computers.append(F.buildBoxStore())
            model.outbox.entries = [OutboxEntry(id: "demo-out-1", computer: F.buildBox, session: "codex:b-cache", text: "Use the lockfile hash as the cache key.", createdAt: F.ago(120))]
        case .homeNeedsUpdate:
            // The first screen after the app was updated: the paired computer runs an old bridge and nothing was loaded yet.
            let store = model.computers[0]
            ComputerScenes.tooOld(store)
            store.sessions = []
            store.openRequests = []
            store.savedAt = nil
        case .homeNoResults:
            model.home.search = "cache"
            model.computers[0].sessions = model.computers[0].sessions.filter { !$0.title.lowercased().contains("cache") }
        case .archived:
            model.archived = F.archivedSessions().map { ArchivedRow(ref: SessionRef(computer: F.studio, session: $0.id), summary: $0, computerName: "studio-mac") }
            model.router.sessionsPath = [.archived]
        case .firstRun:
            model.computers = []
            model.launch = .firstRun
        case .imported:
            model.launch = .imported(ImportReport(importedAt: F.now, computers: 1, prompts: 6, drafts: 2, pinnedFolders: [F.atlas],
                                                  approval: .yolo, needsAccessChoice: true))
        default: break
        }
    }
}
