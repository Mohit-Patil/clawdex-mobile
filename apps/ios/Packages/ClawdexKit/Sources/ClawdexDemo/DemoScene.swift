import ClawdexDomain
import ClawdexEngine
import Foundation

/// Every screen state the app can be started in without a computer: `-ClawdexDemo YES -ClawdexScene <rawValue>`.
/// The CI screenshots, the UI tests and the people building screens all use these. The list is fixed; a new state is a new case.
public enum DemoScene: String, CaseIterable, Sendable {
    // Home
    case home, homeEmpty, homeOffline, homeNeedsUpdate, homeNoResults, archived, firstRun, imported
    // Thread
    case threadRunning, threadDone, threadFailed, threadOffline, threadLong, threadElsewhere, threadLoading, threadQueued, threadStreaming, threadMade, threadWriting
    // Requests
    case approvalCommand, approvalEdit, planReview, question
    // Changes. `changesLarge` is a probe, not a screenshot: one open file with as many changed lines as the view ever draws.
    case changes, changesEmpty, commit, branches, changesLarge
    // Sheets
    case options, newSession, newSessionNeedsSignIn, newSessionOffline, signIn, plan, stepDetail, preview, attach
    // Computers
    case computers, computer, computerOffline, computerNeedsUpdate, bridgeUpdate, pairingOffer, pairingFailed, pairingManual
    // Settings
    case settings, prompts, tipJar

    /// A model with this scene loaded: stores filled, router in place, nothing connected.
    @MainActor public func model() -> AppModel {
        let model = DemoFixtures.baseModel()
        switch self {
        case .home, .homeEmpty, .homeOffline, .homeNeedsUpdate, .homeNoResults, .archived, .firstRun, .imported: HomeScenes.apply(self, to: model)
        case .threadRunning, .threadDone, .threadFailed, .threadOffline, .threadLong, .threadElsewhere, .threadLoading, .threadQueued, .threadStreaming, .threadMade, .threadWriting: ThreadScenes.apply(self, to: model)
        case .approvalCommand, .approvalEdit, .planReview, .question: RequestScenes.apply(self, to: model)
        case .changes, .changesEmpty, .commit, .branches, .changesLarge: ChangesScenes.apply(self, to: model)
        case .options, .newSession, .newSessionNeedsSignIn, .newSessionOffline, .signIn, .plan, .stepDetail, .preview, .attach: SheetScenes.apply(self, to: model)
        case .computers, .computer, .computerOffline, .computerNeedsUpdate, .bridgeUpdate, .pairingOffer, .pairingFailed, .pairingManual: ComputerScenes.apply(self, to: model)
        case .settings, .prompts, .tipJar: SettingsScenes.apply(self, to: model)
        }
        model.refreshHome()
        return model
    }
}

/// Reads the launch arguments. `-ClawdexDemo YES` without a scene means `.home`.
public enum DemoLaunch {
    /// The scene a launch asks for. Rule: nil without `-ClawdexDemo YES`; `.home` without a scene name or with an unknown one.
    public static func scene(arguments: [String]) -> DemoScene? {
        guard let flag = arguments.firstIndex(of: "-ClawdexDemo"), arguments.indices.contains(flag + 1), arguments[flag + 1] == "YES" else { return nil }
        guard let name = arguments.firstIndex(of: "-ClawdexScene"), arguments.indices.contains(name + 1) else { return .home }
        return DemoScene(rawValue: arguments[name + 1]) ?? .home
    }

    /// The appearance a demo launch asks for with `-ClawdexAppearance dark|light`. Nil: follow the system.
    /// The text size needs no argument of its own: `-UIPreferredContentSizeCategoryName` sets it for the whole app.
    public static func appearance(arguments: [String]) -> Appearance? {
        guard let index = arguments.firstIndex(of: "-ClawdexAppearance"), arguments.indices.contains(index + 1) else { return nil }
        let appearance = Appearance(rawValue: arguments[index + 1])
        return appearance == .system ? nil : appearance
    }
}
