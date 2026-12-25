import ClawdexDomain
import ClawdexEngine
import Foundation

/// The shared sample world: two computers, four agents, eleven sessions. Invented data; no real hosts, accounts or keys.
/// Frozen after step 0: scenes change copies, never this file.
public enum DemoFixtures {
    /// Wednesday 14 January 2026, 09:41:00 UTC. Every demo time is relative to it.
    public static let now = Date(timeIntervalSince1970: 1_768_383_660)
    /// A moment that many seconds before the demo's fixed clock.
    public static func ago(_ seconds: Double) -> Date { now.addingTimeInterval(-seconds) }

    public static let studio = ComputerID("demo-studio")
    public static let buildBox = ComputerID("demo-build")
    public static let codex = AgentID("codex")
    public static let claude = AgentID("claude")
    public static let opencode = AgentID("opencode")
    public static let gemini = AgentID("gemini")
    /// The device id of "this phone" in the sample world.
    public static let deviceID = "demo-device"

    public static let atlas = "/Users/dev/code/atlas-api"
    public static let storefront = "/Users/dev/code/storefront-web"
    public static let harbor = "/Users/dev/code/harbor-ios"

    public static let rateLimit = SessionRef(computer: studio, session: "codex:s-rate-limit")
    public static let schema = SessionRef(computer: studio, session: "opencode:s-schema")
    public static let checkout = SessionRef(computer: studio, session: "codex:s-checkout")
    public static let dates = SessionRef(computer: studio, session: "codex:s-dates")
    public static let packages = SessionRef(computer: studio, session: "claude:s-packages")
    public static let readme = SessionRef(computer: studio, session: "codex:s-readme")

    public static var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC") ?? .gmt
        return calendar
    }

    /// The demo's services: no links, files and secrets in memory, a fixed clock and calendar, sleeps that return at once.
    public static func environment() -> AppEnvironment {
        AppEnvironment(links: NoLinks(), calendar: calendar, now: { now }, sleep: { _ in }, newID: { "demo-id" })
    }

    public static let agents: [Agent] = [
        Agent(id: codex, name: "Codex", iconKey: "codex", state: .ready, version: "2.18.0", account: "Plus plan",
              signInMethods: [SignInMethod(id: "chatgpt", name: "Sign in with ChatGPT", kind: .deviceCode, fromPhone: true)],
              canSteer: true, canFork: true, canSignOut: true, defaultModeID: "auto",
              quota: [AgentQuota(id: "5h", name: "5-hour limit", usedPercent: 38, resetsAt: now.addingTimeInterval(2 * 3600)),
                      AgentQuota(id: "week", name: "Weekly limit", usedPercent: 61, resetsAt: now.addingTimeInterval(3 * 86_400))]),
        Agent(id: claude, name: "Claude Code", iconKey: "claude", state: .signedOut,
              problem: AgentProblem(code: .agentSignedOut, message: "Sign-in expired.", fix: .signIn(label: "Sign in")), version: "2.1.4", auth: .signedOut,
              signInMethods: [SignInMethod(id: "login", name: "Sign in from a terminal", kind: .terminal, fromPhone: false, command: "claude /login")]),
        Agent(id: opencode, name: "OpenCode", iconKey: "opencode", state: .stopped, version: "1.4.2"),
        Agent(id: gemini, name: "Gemini CLI", state: .crashed,
              problem: AgentProblem(code: .agentCrashed, message: "Error: Cannot find module 'node:sqlite'\n    at node:internal/modules/cjs/loader:1228\nNode.js v20.11.0\nexit code 1",
                                    fix: .restart(label: "Restart")),
              isExperimental: true, auth: .unknown),
    ]

    public static let studioBridge = BridgeInfo(bridgeID: "demo-bridge-studio", instanceID: "i1", version: "6.0.2", name: "studio-mac", root: "/Users/dev/code",
                                                allowsOutsideRoot: false, features: [.git, .voice, .preview, .push, .update], defaultAgent: codex)
    public static let studioStatus = BridgeStatus(version: "6.0.2", latestVersion: "6.0.3", updateAvailable: true, canUpdate: true, canRestart: true)

    public static let projects: [Project] = [
        Project(path: atlas, sessionCount: 4, lastActivityAt: ago(62)),
        Project(path: storefront, sessionCount: 3, lastActivityAt: ago(2)),
        Project(path: harbor, sessionCount: 2, lastActivityAt: ago(240)),
        Project(path: "/Users/dev/code/pixel-tools", sessionCount: 1, lastActivityAt: ago(9 * 86_400)),
    ]

    // The agent's own settings. Names are invented.
    public static func modeOption(_ current: String = "auto") -> SessionOption {
        SessionOption(id: "mode", name: "Approvals", category: .mode, value: .text(current), choices: [
            OptionChoice(value: "read-only", name: "Read only", detail: "Asks before every edit and command.", access: .ask),
            OptionChoice(value: "auto", name: "Auto", detail: "Edits and runs inside the project. Asks for the rest.", access: .auto),
            OptionChoice(value: "full-access", name: "Full access", detail: "Never asks. Use it only where a mistake is cheap.", access: .full),
        ])
    }

    /// The sample agent's settings as `LoadControls` answers them.
    public static func controls(mode: String = "auto") -> SessionControls {
        SessionControls(options: [
            modeOption(mode),
            SessionOption(id: "model", name: "Model", category: .model, value: .text("m-medium"), choices: [
                OptionChoice(value: "m-large", name: "Atlas Large", detail: "Best for hard problems. Slower."),
                OptionChoice(value: "m-medium", name: "Atlas Medium", detail: "Balanced speed and depth."),
                OptionChoice(value: "m-small", name: "Atlas Small", detail: "Fast. Good for small edits."),
            ]),
            SessionOption(id: "reasoning", name: "Reasoning", category: .effort, value: .text("medium"),
                          choices: [OptionChoice(value: "low", name: "Low"), OptionChoice(value: "medium", name: "Medium"), OptionChoice(value: "high", name: "High")]),
            SessionOption(id: "fast", name: "Fast mode", detail: "Quicker answers at a higher cost.", isSwitch: true, value: .flag(false)),
        ], commands: [
            SlashCommand(name: "review", detail: "Review the current changes"),
            SlashCommand(name: "compact", detail: "Summarise the conversation so far"),
            SlashCommand(name: "init", detail: "Write an AGENTS.md for this project", hint: "[focus]"),
        ], startMode: mode)
    }

    /// The head of an open session: the agent's settings, what is possible, and how full the context is.
    public static func head(mode: String = "auto", can: SessionAbilities = SessionAbilities(steer: true, stop: true, fork: true), usage: ContextUsage? = ContextUsage(used: 41_200, size: 272_000),
                            queue: [QueueItem] = [], hold: QueueHold? = nil) -> SessionHead {
        let controls = controls(mode: mode)
        return SessionHead(options: controls.options, commands: controls.commands, can: can, usage: usage, queue: queue, queueHold: hold)
    }

    // The requests that are open in the sample world. The home rows and the request scenes use the same ones.
    public static let commandRequest = Request(
        id: "r-command", sessionID: rateLimit.session, agentID: codex, turnID: "t1", aboutItem: "i5", title: "npm run db:migrate -- --env staging",
        body: .approval(ApprovalDetail(toolKind: .execute, command: "npm run db:migrate -- --env staging", cwd: atlas), options: [
            RequestOption(id: "approved", name: "Yes, proceed", kind: .allowOnce),
            RequestOption(id: "approved-always", name: "Yes, and don't ask again for commands that start with `npm run db:migrate`", kind: .allowAlways),
            RequestOption(id: "abort", name: "No, and tell Codex what to do differently", kind: .rejectOnce, endsTurn: true),
        ]), createdAt: ago(62))

    public static let storageQuestion = Request(
        id: "q-storage", sessionID: schema.session, agentID: opencode, turnID: "t1", title: "Which storage should the cache use?",
        body: .question(fields: [
            QuestionField(id: "storage", title: "Which storage should the cache use?", kind: .choice, options: [
                QuestionOption(value: "sqlite", title: "SQLite", detail: "One file. Survives restarts and is easy to inspect."),
                QuestionOption(value: "memory", title: "In memory", detail: "Fastest. Lost when the app quits."),
                QuestionOption(value: "files", title: "Files in Caches", detail: "Simple, but slow to query."),
            ], otherFieldID: "storage-other"),
            QuestionField(id: "storage-other", title: "Something else", kind: .text, isRequired: false),
        ]), createdAt: ago(240))

    public static let migrateQuestion = Request(
        id: "q-migrate", sessionID: schema.session, agentID: opencode, turnID: "t1", title: "Should old settings be migrated?",
        body: .question(fields: [QuestionField(id: "migrate", title: "Should old settings be migrated?", kind: .choice, options: [
            QuestionOption(value: "yes", title: "Yes, on first launch"), QuestionOption(value: "no", title: "No, start fresh"),
        ])]), createdAt: ago(239))

    /// The sample sessions of the first sample computer.
    public static func studioSessions() -> [SessionSummary] {
        [
            SessionSummary(id: rateLimit.session, agentID: codex, title: "Add rate limiting to the upload API", cwd: atlas, phase: .needsApproval, phaseSince: ago(62),
                           lastActivityAt: ago(62), activeTurnID: "t1", openApprovals: 1, preview: "The table comes first, then the limiter."),
            SessionSummary(id: schema.session, agentID: opencode, title: "Move settings to the new schema", cwd: harbor, phase: .needsAnswer, phaseSince: ago(240),
                           lastActivityAt: ago(240), activeTurnID: "t1", openQuestions: 2, preview: "Before I write it I need two decisions from you."),
            SessionSummary(id: checkout.session, agentID: codex, title: "Fix flaky checkout test", cwd: storefront, phase: .working, phaseSince: ago(134),
                           lastActivityAt: ago(2), activeTurnID: "t1", preview: "The test reads the clock twice: once when the cart is created and once when the total is checked."),
            SessionSummary(id: "opencode:s-i18n", agentID: opencode, title: "Extract strings for translation", cwd: storefront, phase: .working, phaseSince: ago(48),
                           lastActivityAt: ago(5), activeTurnID: "t1", preview: "Found 212 strings in 38 files so far."),
            SessionSummary(id: dates.session, agentID: codex, title: "Make date parsing tolerant of offsets", cwd: atlas, lastActivityAt: ago(720),
                           lastTurn: TurnEnd(state: .completed, reason: .endTurn, at: ago(720)), unread: true,
                           preview: "All 48 tests pass. Nothing else in src/lib calls the old helpers, so I removed them."),
            SessionSummary(id: packages.session, agentID: claude, title: "Upgrade Swift packages", cwd: harbor, phase: .failed, lastActivityAt: ago(3 * 3600),
                           lastTurn: TurnEnd(state: .failed, reason: .error, at: ago(3 * 3600)), unread: true, preview: "Updating the packages now."),
            SessionSummary(id: readme.session, agentID: codex, title: "Explain how uploads are stored", cwd: atlas, lastActivityAt: ago(5 * 3600),
                           lastTurn: TurnEnd(state: .completed, reason: .endTurn, at: ago(5 * 3600)),
                           preview: "Uploads go to object storage first, then a row is written.", origin: .elsewhere),
            SessionSummary(id: "opencode:s-lint", agentID: opencode, title: "Turn on strict lint rules", cwd: storefront, lastActivityAt: ago(2 * 86_400),
                           preview: "Strict rules are on. 9 files needed changes."),
            SessionSummary(id: "codex:s-icons", agentID: codex, title: "Replace the icon font with symbols", cwd: "/Users/dev/code/pixel-tools", lastActivityAt: ago(9 * 86_400),
                           preview: "All 24 files now use symbols."),
        ]
    }

    /// The sample sessions of the second sample computer.
    public static func buildBoxSessions() -> [SessionSummary] {
        [
            SessionSummary(id: "codex:b-nightly", agentID: codex, title: "Find out why the nightly build is slow", cwd: "/home/ci/atlas-api", phase: .working, phaseSince: ago(900),
                           lastActivityAt: ago(300), activeTurnID: "t1", preview: "Building with timings to see which crates dominate."),
            SessionSummary(id: "codex:b-cache", agentID: codex, title: "Cache the dependency layer", cwd: "/home/ci/atlas-api", lastActivityAt: ago(26 * 3600),
                           preview: "The dependency layer is cached by the lockfile hash."),
        ]
    }

    /// Sessions the person archived, for the Archived list.
    public static func archivedSessions() -> [SessionSummary] {
        [
            SessionSummary(id: "codex:s-old-auth", agentID: codex, title: "Move auth to short-lived tokens", cwd: atlas, lastActivityAt: ago(20 * 86_400), archived: true,
                           preview: "Tokens now expire after 15 minutes."),
            SessionSummary(id: "opencode:s-old-ci", agentID: opencode, title: "Split the CI workflow", cwd: storefront, lastActivityAt: ago(31 * 86_400), archived: true,
                           preview: "Lint, test and build run as three jobs."),
        ]
    }

    /// studio-mac online with its sessions; no second computer. Scenes add to this.
    @MainActor public static func baseModel() -> AppModel {
        let model = AppModel(env: environment())
        model.computers = [studioStore()]
        model.launch = .ready
        model.pushAuthorization = .allowed
        model.settings.value.pinnedFolders = [atlas]
        return model
    }

    /// The store of the first sample computer, filled.
    @MainActor public static func studioStore() -> ComputerStore {
        let endpoint = Endpoint(id: "e1", url: URL(string: "http://100.101.102.103:8787") ?? URL(fileURLWithPath: "/"), network: .tailscale, lastConnectedAt: ago(4000))
        let store = ComputerStore(Computer(id: studio, name: "studio-mac", endpoints: [endpoint], bridgeID: studioBridge.bridgeID, pairedAt: ago(40 * 86_400)))
        store.link = .online
        store.bridge = studioBridge
        store.status = studioStatus
        store.agents = agents
        store.sessions = studioSessions()
        store.projects = projects
        store.openRequests = [commandRequest, storageQuestion, migrateQuestion]
        store.savedAt = now
        return store
    }

    /// The store of the second sample computer, filled.
    @MainActor public static func buildBoxStore() -> ComputerStore {
        let endpoint = Endpoint(id: "e1", url: URL(string: "http://192.168.1.40:8787") ?? URL(fileURLWithPath: "/"), network: .local, lastConnectedAt: ago(300))
        let store = ComputerStore(Computer(id: buildBox, name: "build-box", endpoints: [endpoint], bridgeID: "demo-bridge-build", pairedAt: ago(12 * 86_400)))
        store.link = .waiting(retryAt: now.addingTimeInterval(8), cause: .unreachable)
        store.bridge = BridgeInfo(bridgeID: "demo-bridge-build", instanceID: "i7", version: "6.0.2", name: "build-box", root: "/home/ci", features: [.git, .push])
        store.agents = [agents[0]]
        store.sessions = buildBoxSessions()
        store.savedAt = ago(300)
        return store
    }
}
