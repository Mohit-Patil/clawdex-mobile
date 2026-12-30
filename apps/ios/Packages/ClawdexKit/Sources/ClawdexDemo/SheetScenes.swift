import ClawdexDomain
import ClawdexEngine
import Foundation

enum SheetScenes {
    typealias F = DemoFixtures

    static let testOutput = """
     RUN  v3.2.4 /Users/dev/code/storefront-web

     ❯ src/checkout/useCheckout.test.ts (6 tests | 1 failed) 412ms
       ✓ checkout total > adds line items
       ✓ checkout total > applies a coupon
       × checkout total > applies the launch discount 31ms
         → expected 4250 to be 3825 // Object.is equality
       ✓ checkout total > rounds half up

     Test Files  1 failed (1)
          Tests  1 failed | 5 passed (6)
       Duration  1.94s
    """

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        switch scene {
        case .attach:
            ThreadScenes.open(F.dates, in: model) { ThreadScenes.done($0, in: model) }
            model.router.present(.attach(F.dates))
        case .options:
            ThreadScenes.open(F.dates, in: model) { ThreadScenes.done($0, in: model) }
            model.router.present(.options(F.dates))
        case .newSession:
            model.computers[0].controlsCache[ComputerStore.controlsKey(F.codex, F.atlas)] = F.controls()
            model.router.present(.newSession(computer: F.studio, cwd: F.atlas, text: nil))
        case .newSessionNeedsSignIn:
            model.settings.value.lastAgent = F.claude
            model.router.present(.newSession(computer: F.studio, cwd: F.harbor, text: "Upgrade the Swift packages."))
        case .newSessionOffline:
            // The computer cannot be reached and the agent's options were never loaded: the sheet cannot name the mode.
            let store = model.computers[0]
            store.link = .waiting(retryAt: F.now.addingTimeInterval(8), cause: .unreachable)
            store.savedAt = F.ago(300)
            store.controlsCache = [:]
            model.router.present(.newSession(computer: F.studio, cwd: F.atlas, text: "Add a health check endpoint."))
        case .signIn:
            // A sign-in that the phone can finish: the agent gave a page and a code.
            var agents = F.agents
            agents[0].state = .signedOut
            agents[0].auth = .signedOut
            agents[0].problem = AgentProblem(code: .agentSignedOut, message: "Codex is signed out.", fix: .signIn(label: "Sign in"))
            let store = model.computers[0]
            store.agents = agents
            store.openRequests.append(Request(id: "r-signin", agentID: F.codex, title: "Sign in to Codex",
                                              body: .signIn(url: URL(string: "https://example.com/device"), code: "QDKL-9WXP", message: "Open the sign-in page and enter this code."),
                                              createdAt: F.ago(8)))
            model.router.tab = .computers
            model.router.computersPath = [.computer(F.studio)]
            model.router.present(.signIn(F.studio, F.codex))
        case .plan:
            ThreadScenes.open(F.checkout, in: model) { ThreadScenes.running($0, in: model) }
            model.router.present(.plan(F.checkout))
        case .stepDetail:
            ThreadScenes.open(F.checkout, in: model) { feed in
                ThreadScenes.running(feed, in: model)
                feed.state.items.append(Item(id: "i5", turnID: "t1", status: .failed, at: F.ago(100), title: "npx vitest run checkout",
                                             content: .tool(ToolCall(kind: .execute, command: "npx vitest run checkout", cwd: F.storefront, exitCode: 1, startedAt: F.ago(102), endedAt: F.ago(100),
                                                                     outputTail: testOutput, outputBytes: testOutput.utf8.count))))
            }
            model.router.present(.stepDetail(F.checkout, "i5"))
        case .preview:
            model.computers[0].previews = [
                PreviewSuggestion(targetURL: "http://127.0.0.1:5173", name: "Vite · storefront-web"),
                PreviewSuggestion(targetURL: "http://127.0.0.1:3000", name: "Port 3000"),
            ]
            ThreadScenes.open(F.checkout, in: model) { ThreadScenes.running($0, in: model) }
            model.router.present(.preview(F.studio))
        default: break
        }
    }
}
