@testable import Clawdex
import ClawdexKit
import Foundation
import Testing

/// The first launch over the earlier app, through the real services. The app's own files go to a folder of the test, so
/// the app that hosts the test keeps out of the way.
@MainActor @Suite(.serialized) struct UpgradeTests {
    private let folder = URL.temporaryDirectory.appending(path: "upgrade-\(UUID().uuidString)")

    private func launch() async -> AppModel {
        let model = AppModel(env: LiveEnvironment.make(support: folder.appending(path: "support"), cache: folder.appending(path: "cache")))
        await model.start()
        return model
    }

    private func leave(_ model: AppModel) async {
        for computer in model.computers { await model.forget(computer.id) }
        try? FileManager.default.removeItem(at: folder)
    }

    #if canImport(Security)
    @Test func theOldAppsDataIsImportedOnce() async throws {
        let files = [
            LegacyImport.settingsFile: #"{"version":10,"approvalMode":"normal","appearancePreference":"dark"}"#,
            LegacyImport.promptsFile: #"{"version":1,"prompts":[{"id":"p1","title":"Ship","body":"Ship it."}]}"#,
            LegacyImport.pinnedChatsFile: #"{"ids":["s1"]}"#,
        ]
        let profiles = #"{"activeProfileId":"b1","profiles":[{"id":"b1","name":"studio","bridgeUrl":"http://127.0.0.1:9","bridgeToken":"t1"}]}"#
        // On a phone with real data of the earlier app this test must not touch it.
        let reader = LegacyDataReader()
        try #require(try reader.secureItem(LegacyImport.profilesKey) == nil)
        for name in files.keys { try #require(try reader.documentsFile(name) == nil) }
        OldApp.save(profiles, key: LegacyImport.profilesKey)
        for (name, text) in files { try Data(text.utf8).write(to: SystemFolder.documents.appending(path: name)) }
        defer {
            OldApp.save(nil, key: LegacyImport.profilesKey)
            for name in files.keys { try? FileManager.default.removeItem(at: SystemFolder.documents.appending(path: name)) }
        }
        let first = await launch()
        guard case .imported(let report) = first.launch else { return #expect(Bool(false), "launch is \(first.launch)") }
        #expect(report.computers == 1 && first.computers.map(\.computer.name) == ["studio"] && first.prompts.prompts.map(\.id) == ["p1"])
        #expect(first.pins.keys.count == 1 && first.settings.value.newSessionAccess == .ask)
        // The next launch finds the same computer and imports nothing; the old data is as it was.
        let second = await launch()
        #expect(second.launch == .ready && second.computers.map(\.id) == first.computers.map(\.id))
        #expect(try LegacyDataReader().secureItem(LegacyImport.profilesKey) == profiles)
        for (name, text) in files { #expect(try LegacyDataReader().documentsFile(name) == Data(text.utf8)) }
        await leave(first)
        await leave(second)
    }
    #endif

    @Test func aFreshInstallIsFirstRun() async {
        let model = await launch()
        #expect(model.launch == .firstRun && !model.lostPairing)
        await leave(model)
    }

    @Test func theProfileNamesApplesSandbox() {
        func profile(_ value: String) -> Data { Data([0x30, 0x82, 0xFF]) + Data("<key>aps-environment</key>\n\t<string>\(value)</string>".utf8) }
        #expect(LiveEnvironment.isSignedForDevelopment(profile("development")) && !LiveEnvironment.isSignedForDevelopment(profile("production")))
    }
}
