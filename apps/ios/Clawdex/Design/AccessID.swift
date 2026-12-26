/// Accessibility identifiers the UI tests look for. The UI test target repeats these strings; change both together.
enum AccessID {
    static let homeList = "home.list"
    static let homeFilter = "home.filter"
    static let dockSessions = "dock.sessions"
    static let dockComputers = "dock.computers"
    static let dockSettings = "dock.settings"
    static let dockNew = "dock.new"
    static let threadList = "thread.list"
    static let threadLatest = "thread.latest"
    static let composerField = "composer.field"
    static let composerSend = "composer.send"
    static let composerAdd = "composer.add"
    static let attachSheet = "attach.sheet"
    static let approvalCard = "request.approval"
    static let questionCard = "request.question"
    static let changesList = "changes.list"
    static let firstRun = "firstRun"
    static let importScreen = "import"
    static let pairingCard = "pairing.card"
    // One landmark per screen: the UI tests wait for it before they take the picture (UI spec, section 10).
    static let archivedList = "archived.list"
    static let commitSheet = "commit.sheet"
    static let branchesSheet = "branches.sheet"
    static let optionsSheet = "options.sheet"
    static let newSessionSheet = "newSession.sheet"
    static let signInSheet = "signIn.sheet"
    static let planSheet = "plan.sheet"
    static let stepDetailSheet = "stepDetail.sheet"
    static let agentProblemSheet = "agentProblem.sheet"
    static let previewSheet = "preview.sheet"
    static let pageSheet = "page.sheet"
    static let computersList = "computers.list"
    static let computerDetail = "computer.detail"
    static let bridgeUpdateSheet = "bridgeUpdate.sheet"
    static let settingsList = "settings.list"
    static let promptsList = "prompts.list"
    static let promptEditor = "prompts.editor"
    static let tipJarList = "tipJar.list"
    /// A choice button of a request card: `request.choice.<option id>`.
    static func choice(_ optionID: String) -> String { "request.choice.\(optionID)" }
    /// A session row: `session.<session id>`.
    static func session(_ id: String) -> String { "session.\(id)" }
}
