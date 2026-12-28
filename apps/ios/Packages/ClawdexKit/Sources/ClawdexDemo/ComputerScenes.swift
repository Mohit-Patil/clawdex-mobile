import ClawdexDomain
import ClawdexEngine
import Foundation

enum ComputerScenes {
    typealias F = DemoFixtures

    static let offer = PairingOffer(url: URL(string: "http://100.101.102.103:8787") ?? URL(fileURLWithPath: "/"), token: "demo-pairing-key-4f2a", name: "studio-mac", source: .qr)

    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        model.router.tab = .computers
        switch scene {
        case .computers:
            model.computers.append(F.buildBoxStore())
        case .computer:
            model.router.computersPath = [.computer(F.studio)]
        case .computerOffline:
            model.computers.append(F.buildBoxStore())
            model.router.computersPath = [.computer(F.buildBox)]
        case .computerNeedsUpdate:
            tooOld(model.computers[0])
            model.router.computersPath = [.computer(F.studio)]
        case .bridgeUpdate:
            // The bridge is too old to connect and is updating itself over the old contract.
            tooOld(model.computers[0])
            model.computers[0].legacyUpdate = .installing
            model.router.computersPath = [.computer(F.studio)]
            model.router.present(.bridgeUpdate(F.studio))
        case .pairingOffer:
            model.router.present(.pairing(.offer(offer)))
        case .pairingFailed:
            model.computers = []
            model.launch = .firstRun
            let wrong = PairingOffer(url: offer.url, token: "demo-wrong-key-0000", name: "studio-mac", source: .link)
            model.startPairing(in: .failed(wrong, PairingRules.lines(for: .unauthorized, address: wrong.url, computerName: "studio-mac")))
            model.router.present(.pairing(.offer(wrong)))
        case .pairingManual:
            model.computers = []
            model.launch = .firstRun
            model.router.present(.pairing(.manual))
        default: break
        }
    }

    @MainActor static func tooOld(_ store: ComputerStore) {
        store.link = .blocked(.bridgeTooOld)
        store.bridge = nil
        store.status = nil
        store.savedAt = F.ago(86_400)
    }
}

enum SettingsScenes {
    @MainActor static func apply(_ scene: DemoScene, to model: AppModel) {
        model.router.tab = .settings
        switch scene {
        case .prompts: model.router.settingsPath = [.prompts]
        case .tipJar:
            model.tips = [TipProduct(id: "tip.small", name: "Small tip", price: "$2.99"), TipProduct(id: "tip.medium", name: "Medium tip", price: "$7.99"),
                          TipProduct(id: "tip.large", name: "Large tip", price: "$19.99")]
            model.router.settingsPath = [.tipJar]
        default: break
        }
    }
}
