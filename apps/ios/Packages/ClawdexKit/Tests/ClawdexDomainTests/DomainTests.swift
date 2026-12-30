import ClawdexDomain
import Foundation
import Testing

struct PaletteTests {
    /// The contrast policy of the UI spec: primary and secondary text 7:1, other text 4.5:1, meaningful graphics 3:1.
    @Test(arguments: [false, true], [false, true]) func textContrastHolds(dark: Bool, increased: Bool) {
        let p = Palette.resolve(dark: dark, increasedContrast: increased)
        for surface in [p.bgScreen, p.bgCard, p.bgRaised] {
            #expect(p.textPrimary.contrast(on: surface) >= 7)
            #expect(p.textSecondary.contrast(on: surface) >= 7)
            #expect(p.textMuted.contrast(on: surface) >= 4.5)
            #expect(p.attention.contrast(on: surface) >= 4.5)
            #expect(p.done.contrast(on: surface) >= 4.5)
            #expect(p.failed.contrast(on: surface) >= 4.5)
        }
        #expect(p.onProminent.contrast(on: p.prominent) >= 7)
        #expect(p.textFaint.contrast(on: p.bgScreen) >= 3)
    }

    @Test func hexRoundTrip() {
        let navy = RGBA(0x102030)
        #expect(navy.red == 16.0 / 255 && navy.green == 32.0 / 255 && navy.blue == 48.0 / 255 && navy.alpha == 1)
        #expect(abs(RGBA(0xFFFFFF).contrast(on: RGBA(0x000000)) - 21) < 0.001)
        #expect(RGBA(0xFFFFFF, alpha: 0.5).over(RGBA(0x000000)).red == 0.5)
    }
}

struct ModelRuleTests {
    @Test func networkOfHost() {
        #expect(PairingOffer.network(ofHost: "100.101.102.103") == .tailscale)
        #expect(PairingOffer.network(ofHost: "100.63.0.1") == .other)
        #expect(PairingOffer.network(ofHost: "studio.tail1234.ts.net") == .tailscale)
        #expect(PairingOffer.network(ofHost: "192.168.1.40") == .local)
        #expect(PairingOffer.network(ofHost: "172.32.0.1") == .other)
        #expect(PairingOffer.network(ofHost: "studio-mac.local") == .local)
        #expect(PairingOffer.network(ofHost: "example.com") == .other)
    }

    func controls(_ tiers: [AccessTier?]) -> SessionControls {
        let choices = tiers.enumerated().map { index, tier in OptionChoice(value: "m\(index)", name: "Mode \(index)", access: tier) }
        return SessionControls(options: [SessionOption(id: "mode", name: "Approvals", category: .mode, value: .text("m0"), choices: choices)])
    }

    @Test func modeForTierFallsBackToStricter() {
        #expect(controls([.ask, .auto]).mode(for: .full)?.value == "m1")
        #expect(controls([.ask]).mode(for: .auto)?.value == "m0")
        #expect(controls([nil]).mode(for: .auto) == nil)
        #expect(SessionControls().mode(for: .auto) == nil)
    }

    @Test func theModeNewSessionPreselects() {
        var all = controls([.ask, .auto, .full])
        all.startMode = "m2"
        #expect(all.initialMode(phoneChoice: .ask)?.value == "m0") // the person's own setting wins
        #expect(all.initialMode(phoneChoice: nil)?.value == "m2") // then what the computer says a new session gets
        all.startMode = "gone"
        #expect(all.initialMode(phoneChoice: nil) == nil) // a mode that is not among the choices is never shown
        all.startMode = nil
        #expect(all.initialMode(phoneChoice: nil) == nil) // nobody knows: New session says that the agent chooses
        #expect(controls([.ask, .auto]).initialMode(phoneChoice: .full)?.value == "m1") // the next stricter tier
        var untiered = controls([nil])
        untiered.startMode = "m0"
        #expect(untiered.initialMode(phoneChoice: .full)?.value == "m0") // no such tier: what the computer says
        #expect(SessionControls().initialMode(phoneChoice: .ask) == nil) // no mode option at all
        #expect(all.options[0].current?.value == "m0") // the option's own value is not what a new session gets
    }

    @Test func settingsDecodeToleratesMissingAndUnknownKeys() throws {
        let settings = try JSONDecoder().decode(AppSettings.self, from: Data(#"{"appearance":"dark","somethingNew":1}"#.utf8))
        #expect(settings.appearance == .dark)
        #expect(settings.newSessionAccess == nil) // nothing chosen: each agent starts the way it is set up on the computer
        #expect(settings.notifyShowsText)
        #expect(!settings.confirmAlwaysWithDeviceAuth)
        let chosen = try JSONDecoder().decode(AppSettings.self, from: Data(#"{"newSessionAccess":"full"}"#.utf8))
        #expect(chosen.newSessionAccess == .full)
        // A tier that cannot be chosen for new sessions is read as "not chosen".
        #expect(try JSONDecoder().decode(AppSettings.self, from: Data(#"{"newSessionAccess":"plan"}"#.utf8)).newSessionAccess == nil)
        #expect(try JSONDecoder().decode(AppSettings.self, from: JSONEncoder().encode(chosen)) == chosen)
        #expect(!chosen.onlyStartedHere)
        #expect(try JSONDecoder().decode(AppSettings.self, from: Data(#"{"onlyStartedHere":true}"#.utf8)).onlyStartedHere)
    }

    @Test func titlesAndRequests() {
        let summary = SessionSummary(id: "codex:s1", agentID: "codex", title: "  ", cwd: "/Users/dev/code/atlas-api", lastActivityAt: Date(timeIntervalSince1970: 0))
        #expect(summary.displayTitle == "New session")
        #expect(summary.projectName == "atlas-api")
        let options = [RequestOption(id: "y", name: "Yes", kind: .allowOnce)]
        let approval = Request(id: "r", agentID: "codex", title: "npm test", body: .approval(ApprovalDetail(toolKind: .execute, command: "npm test"), options: options),
                               createdAt: Date(timeIntervalSince1970: 0))
        #expect(approval.options == options && !approval.isQuestion && !approval.isSignIn)
        #expect(Request(id: "s", agentID: "codex", title: "Sign in", body: .signIn(url: nil, code: "AB-12", message: nil), createdAt: Date(timeIntervalSince1970: 0)).isSignIn)
        #expect(BridgeError(.bridgeTooOld).linkFailure == .bridgeTooOld)
        #expect(BridgeError(.tooLarge).linkFailure == nil)
        #expect(LinkFailure.allCases.filter(\.needsPerson) == [.notABridge, .unauthorized, .bridgeHasNoToken, .bridgeTooOld, .appTooOld])
        #expect(Agent(id: "x", name: "X", state: .stopped).isUsable && !Agent(id: "x", name: "X", state: .signedOut).isUsable)
    }

    @Test func generatedFilesAndMonograms() {
        #expect(ChangedFile(path: "web/package-lock.json").isGenerated)
        #expect(!ChangedFile(path: "src/lock.ts").isGenerated)
        #expect(Agent(id: "x", name: "OpenCode").badge.monogram == "Op")
        #expect(Agent(id: "x", name: "OpenCode").badge.mark == nil)
        #expect(Agent(id: "x", name: "Cursor", iconKey: "cursor").badge.mark == "cursor")
        #expect(Agent(id: "x", name: "42").badge.monogram == "?")
        #expect(Project.name(ofPath: "/Users/dev/code/atlas-api/") == "atlas-api")
        #expect(PairingOffer(url: URL(string: "http://h:1")!, token: "abcd4f2a", source: .qr).tokenEnding == "4f2a")
    }

    @Test func everyCallIsListed() {
        #expect(BridgeCalls.all.count == 36)
        #expect(Set(BridgeCalls.all.map { String(describing: $0) }).count == 36)
    }
}
