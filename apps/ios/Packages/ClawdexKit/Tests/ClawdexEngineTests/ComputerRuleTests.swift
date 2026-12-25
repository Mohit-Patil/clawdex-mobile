import ClawdexDemo
import ClawdexDomain
import ClawdexEngine
import Foundation
import Testing

@MainActor struct ComputerRuleTests {
    private typealias F = DemoFixtures

    @Test func anAgentsRowNamesItsStateAndOneControl() {
        let lines = F.agents.map(ComputerRules.agent)
        #expect(lines.map { ([$0.lead].compactMap { $0 } + $0.rest).joined(separator: " · ") }
            == ["Signed in · Plus plan · 2.18.0", "Needs sign-in · 2.1.4", "Signed in · 1.4.2", "Stopped unexpectedly"])
        #expect(lines.map(\.control) == [.none, .signIn, .none, .details])
        #expect(ComputerRules.agent(Agent(id: "x", name: "X", state: .unsupportedVersion, version: "0.150.0")).control == .how)
        #expect(ComputerRules.quota(F.agents[0].quota[0], resets: "11:41") == "5-hour limit · 38% used · resets 11:41")
        let problem = ComputerRules.problem(F.agents[3].problem?.message ?? "")
        #expect(problem.sentence == "Error: Cannot find module 'node:sqlite'" && problem.output?.hasSuffix("exit code 1") == true)
    }

    @Test func aSignInFollowsItsRequest() {
        var agent = F.agents[1]
        #expect(SignInPage.resolve(agent, picked: nil, request: nil, isOnline: true, failure: nil) == .computer(command: "claude /login"))
        agent.signInMethods.append(SignInMethod(id: "web", name: "Web", kind: .browser, fromPhone: true))
        #expect(SignInPage.resolve(agent, picked: nil, request: nil, isOnline: true, failure: nil) == .choose([agent.signInMethods[1], agent.signInMethods[0]]))
        #expect(SignInPage.resolve(agent, picked: agent.signInMethods[1], request: nil, isOnline: true, failure: nil) == .starting)
        var request = Request(id: "r", agentID: agent.id, title: "", body: .signIn(url: nil, code: "AB", message: nil), createdAt: F.now)
        #expect(SignInPage.resolve(agent, picked: nil, request: request, isOnline: true, failure: nil) == .page(url: nil, code: "AB"))
        #expect(SignInPage.resolve(agent, picked: nil, request: request, isOnline: false, failure: nil) == .offline)
        request.state = .expired
        #expect(SignInPage.resolve(agent, picked: nil, request: request, isOnline: true, failure: nil) == .failed("The sign-in ended before Claude Code was signed in."))
        request.state = .answered
        #expect(SignInPage.resolve(agent, picked: nil, request: request, isOnline: true, failure: nil) == .done)
    }

    @Test func anUpdateIsDoneWhenAnotherBridgeAnswers() {
        var bridge = F.studioBridge, status = F.studioStatus, link = LinkState.online, start: BridgeUpdatePage.Start?
        func page() -> BridgeUpdatePage { .resolve(computer: "studio-mac", link: link, bridge: bridge, status: status, legacy: nil, wasTooOld: false, start: start) }
        #expect(page() == .ready("studio-mac runs 6.0.2. 6.0.3 is available.", canUpdate: true, canRestart: true))
        status.job = .failed // of an earlier day
        start = .init(.update, instance: bridge.instanceID, before: status)
        #expect(page() == .working(.update, .starting))
        status.job = .running
        #expect(page() == .working(.update, .installing))
        link = .waiting(retryAt: F.now, cause: .unreachable)
        #expect(page() == .working(.update, .restarting))
        link = .online
        #expect(page() != .done("studio-mac now runs 6.0.2.")) // the same bridge again: nothing was replaced
        bridge.instanceID = "i2"
        bridge.version = "6.0.3"
        #expect(page() == .done("studio-mac now runs 6.0.3."))
        bridge.instanceID = "i1"
        status.job = .failed
        status.jobMessage = "npm: no space left"
        #expect(page() == .failed("npm: no space left"))
        #expect(BridgeUpdatePage.button(.update, runs: 2) == "Update and stop 2 runs")
    }

    @Test func aBridgeThatIsTooOldShowsItsOwnUpdate() {
        func page(_ link: LinkState, _ step: BridgeUpdateStep?) -> BridgeUpdatePage {
            .resolve(computer: "studio-mac", link: link, bridge: link.isOnline ? F.studioBridge : nil, status: nil, legacy: step, wasTooOld: true, start: nil)
        }
        #expect(page(.blocked(.bridgeTooOld), nil) == .tooOld && page(.blocked(.bridgeTooOld), .manual) == .manual)
        #expect(page(.blocked(.bridgeTooOld), .done(version: "the newest version")) == .done("studio-mac now runs the newest version."))
        #expect(page(.online, .manual) == .done("studio-mac now runs 6.0.2.")) // the person ran the command
    }

    @Test(arguments: [("3000", "http://127.0.0.1:3000"), ("localhost:5173/app", "http://localhost:5173/app"), ("https://127.0.0.1:8443", "https://127.0.0.1:8443"),
                      ("0", nil), ("99999", nil), ("192.168.1.4:3000", nil), ("example.com", nil), ("", nil)] as [(String, String?)])
    func aPreviewOpensLocalAddressesOnly(typed: String, target: String?) { #expect(PreviewRules.target(typed) == target) }

    @Test func thePairingCardWarnsAboutLinksAndOpenAddresses() throws {
        func texts(_ url: String, _ source: PairingOffer.Source) throws -> Int { PairingRules.warnings(PairingOffer(url: try #require(URL(string: url)), token: "t", source: source)).count }
        #expect(try texts("http://100.101.102.103:8787", .qr) == 1)
        #expect(try texts("http://192.168.1.4:8787", .link) == 2)
        #expect(try texts("http://203.0.113.9:8787", .qr) == 2)
        #expect(try texts("https://203.0.113.9", .qr) == 1)
        let failed = PairingRules.lines(for: .unauthorized, address: try #require(URL(string: "http://100.101.102.103:8787")), computerName: "studio-mac")
        #expect(PairingRules.details(failed).contains("[failed] Pairing key accepted\nThe pairing key is wrong"))
    }

    @Test func aBridgeTooOldToPairIsKeptForItsUpdate() async throws {
        let bench = Bench(), offer = PairingOffer(url: try #require(URL(string: "http://100.101.1.2:8787")), token: "k2", name: "old-mac", source: .qr)
        bench.links.refuse(BridgeError(.bridgeTooOld))
        let flow = bench.model.pairing()
        flow.received(offer)
        await flow.confirm()
        guard case .failed(_, let lines) = flow.state else { Issue.record("not failed"); return }
        #expect(PairingRules.needsBridgeUpdate(lines))
        let id = try #require(bench.model.keep(offer)), store = try #require(bench.model.computer(id))
        #expect(await until { store.link == .blocked(.bridgeTooOld) })
        #expect(store.computer.name == "old-mac" && bench.model.keep(offer) == id && bench.model.computers.count == 2)
    }
}
