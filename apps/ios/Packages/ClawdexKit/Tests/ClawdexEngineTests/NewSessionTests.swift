import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct NewSessionTests {
    private typealias F = DemoFixtures

    private func form(_ model: AppModel, _ choice: NewSessionChoice = NewSessionChoice(computer: DemoFixtures.studio, cwd: DemoFixtures.atlas), failure: FailureCopy? = nil) throws -> NewSessionForm {
        try #require(NewSessionForm(choice, in: model, failure: failure))
    }

    @Test func whatTheSheetShowsIsWhatIsSent() throws {
        let model = DemoScene.newSession.model()
        var shown = try form(model)
        #expect(shown.details == ["Atlas Medium", "Medium"] && shown.mode?.name == "Auto" && shown.modeNote == nil)
        #expect(shown.plan == NewSessionPlan(agent: F.codex, cwd: F.atlas, options: ["mode": .text("auto")], modeShown: true))

        shown.remember("model", .text("m-large"), in: &model.settings.value)
        shown.remember("mode", .text("full-access"), in: &model.settings.value)
        shown = try form(model)
        #expect(shown.details.first == "Atlas Large" && shown.mode?.name == "Auto")
        #expect(shown.plan?.options == ["mode": .text("auto"), "model": .text("m-large")])

        model.settings.value.lastOptions[AppSettings.optionsKey(F.studio, F.codex)] = ["model": .text("gone")]
        #expect(try form(model).details.first == "Atlas Medium")
        var choice = NewSessionChoice(computer: F.studio, cwd: F.atlas)
        choice.options["mode"] = .text("full-access")
        #expect(try form(model, choice).plan?.options["mode"] == .text("full-access"))
    }

    @Test func aSignedOutAgentCanBePickedToSignIn() throws {
        let model = DemoScene.newSession.model(), agents = model.computers[0].agents
        #expect(agents.filter(NewSessionRules.canPick).map(\.id) == [F.codex, F.claude, F.opencode])
        var choice = NewSessionChoice(computer: F.studio, cwd: F.atlas)
        choice.pick(F.claude)
        #expect(try form(model, choice).footer == .agent(button: "Sign in to Claude Code on studio-mac"))
    }

    @Test func aModeThatStandsInOrIsUnknownIsSaid() throws {
        let model = DemoScene.newSession.model(), store = model.computers[0]
        model.settings.value.newSessionAccess = .full
        store.controlsCache = store.controlsCache.mapValues { controls in
            var copy = controls
            copy.options[0].choices.removeLast()
            return copy
        }
        #expect(try form(model).modeNote?.text == "Codex has no Full access mode. This session starts in Auto.")
        model.settings.value.newSessionAccess = nil
        store.controlsCache = store.controlsCache.mapValues { SessionControls(options: $0.options) }
        #expect(try form(model).modeNote?.text == "Codex chooses the mode when the session starts.")
        #expect(try form(model).plan == NewSessionPlan(agent: F.codex, cwd: F.atlas, modeShown: true))
    }

    @Test func itStartsWithWhatWasUsedLast() throws {
        let model = DemoScene.homeOffline.model()
        #expect(try form(model, NewSessionChoice()).cwd == F.storefront && form(model, NewSessionChoice()).agent?.id == F.codex)
        model.settings.value.lastComputer = F.buildBox
        #expect(try form(model, NewSessionChoice()).store.id == F.buildBox)
        model.settings.value.lastComputer = "forgotten"
        #expect(try form(model, NewSessionChoice()).store.id == F.studio)
        var choice = NewSessionChoice(computer: F.studio, cwd: F.atlas)
        choice.pick(F.buildBox)
        #expect(choice == NewSessionChoice(computer: F.buildBox))
    }

    @Test func whatCannotStartOffersWhatHelps() throws {
        let signedOut = DemoScene.newSessionNeedsSignIn.model()
        let shown = try form(signedOut)
        #expect(shown.plan == nil && shown.footer == .agent(button: "Sign in to Claude Code on studio-mac"))

        let model = DemoScene.newSession.model()
        let untrusted = FailureCopy(text: "x", action: .trustFolder)
        #expect(try form(model, failure: untrusted).plan == nil && form(model, failure: untrusted).footer == .failure(untrusted))
        let dropped = FailureCopy(text: "x", action: .retry)
        #expect(try form(model, failure: dropped).plan != nil)
        model.computers[0].controlsCache = [:]
        #expect(try form(model, failure: dropped).plan == nil && form(model).isLoading && form(model).plan == nil)
        model.computers[0].agents = []
        #expect(try form(model).footer == .noAgent("No agent is ready on studio-mac."))
    }

    @Test func offlineItWaitsAndDoesNotClaimAMode() throws {
        let shown = try form(DemoScene.newSessionOffline.model())
        #expect(shown.plan == NewSessionPlan(agent: F.codex, cwd: F.atlas, modeShown: false))
        #expect(shown.laterNote == "Options load when studio-mac is back" && shown.offlineNote == "The session starts when studio-mac is back." && !shown.isLoading)
    }

    @Test func pinnedFoldersLeadAndTheChosenOneIsAlwaysThere() {
        let store = DemoScene.newSession.model().computers[0]
        #expect(NewSessionRules.recent(on: store, pinned: [F.harbor], chosen: F.atlas) == [F.harbor, F.storefront, F.atlas, "/Users/dev/code/pixel-tools"])
        let many = (1...9).map { "/p/\($0)" }
        #expect(NewSessionRules.recent(on: store, pinned: many, chosen: "/other") == ["/other"] + many.prefix(7))
        #expect(NewSessionRules.togglingPin("/p/9", in: Array(many.prefix(8))) == ["/p/9"] + many.prefix(7) && NewSessionRules.togglingPin("/p/1", in: many).count == 8)
    }

    @Test(arguments: [("git@github.com:org/repo.git", "repo"), ("https://example.com/org/tool/", "tool"), ("git@host:one.git", "one"), ("", "")])
    func aCloneIsNamedAsGitNamesIt(address: String, name: String) {
        #expect(NewSessionRules.folderName(ofRepository: address) == name)
        #expect(NewSessionRules.cloneTarget("/Users/dev/code", "repo") == "Will clone into ~/code/repo")
    }

    @Test func aPromptWithoutATitleTakesItsFirstLine() {
        #expect(PromptRules.prompt(id: "a", title: " ", text: "Review this.\nThen fix it.") == SavedPrompt(id: "a", title: "Review this.", text: "Review this.\nThen fix it."))
        #expect(PromptRules.prompt(id: "a", title: " ", text: "\n") == nil)
    }
}
