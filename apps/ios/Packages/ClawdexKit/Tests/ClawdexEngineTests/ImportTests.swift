import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Synchronization
import Testing

/// What an earlier app left. Like the real source it can only be read.
final class OldPhone: LegacyDataSource {
    private let isLocked: Mutex<Bool>
    let item: Mutex<String?>
    let files: [String: String]
    init(item: String? = nil, files: [String: String] = [:], isLocked: Bool = false) {
        self.item = Mutex(item)
        self.files = files
        self.isLocked = Mutex(isLocked)
    }
    func unlock() { isLocked.withLock { $0 = false } }
    func secureItem(_ key: String) throws -> String? {
        if isLocked.withLock({ $0 }) { throw CocoaError(.fileReadNoPermission) }
        return key == LegacyImport.profilesKey ? item.withLock { $0 } : nil
    }
    func documentsFile(_ name: String) throws -> Data? { files[name].map { Data($0.utf8) } }
    func defaultsString(_ key: String) -> String? { nil }
    func installationID() -> String? { nil }

    static let profiles = #"{"activeProfileId":"b2","profiles":[{"id":"b1","name":"studio","bridgeUrl":"http://192.168.1.40:8787","bridgeToken":"t1","createdAt":"","updatedAt":""},{"id":"b2","name":"laptop","bridgeUrl":"http://100.101.102.103:8787","bridgeToken":"t2","createdAt":"","updatedAt":""}]}"#
    /// Every file, in the shape the last version writes.
    static let everything = [
        LegacyImport.settingsFile: #"{"version":10,"approvalMode":"normal","showToolCalls":true,"appearancePreference":"light","darkUiPalette":"grey","recentBrowserTargetUrls":[]}"#,
        LegacyImport.promptsFile: #"{"version":1,"prompts":[{"id":"p1","title":"Ship","body":"Ship it.","createdAt":"","updatedAt":""},{"id":"p2","title":"","body":"First line\nsecond"},{"id":"p3","title":"no body","body":" "},{"id":"p1","title":"double","body":"x"}]}"#,
        LegacyImport.pinnedChatsFile: #"{"ids":["s1"," s2 ","s1",7]}"#,
        LegacyImport.favouritesFile: #"{"version":1,"paths":["/code/a","/code/b"]}"#,
        LegacyImport.draftsFile: #"{"version":1,"entries":{"__new_chat__":"new\r\nidea","s1":"later","s2":null}}"#,
        LegacyImport.pushFile: #"{"version":1,"optedOut":false,"events":{"turnCompleted":false,"approvalRequested":true},"token":"ExponentPushToken[x]"}"#,
        LegacyImport.reviewFile: #"{"accumulatedForegroundMs":90500,"automaticRequestAt":"2026-01-02T03:04:05.678Z"}"#,
    ]
}

@MainActor struct ImportTests {
    @Test func readsEveryFileOfTheOldApp() throws {
        let found = try #require(try LegacyImport.read(OldPhone(item: OldPhone.profiles, files: OldPhone.everything)))
        #expect(found.profiles.map(\.id) == ["b1", "b2"] && found.activeProfileID == "b2" && found.approval == .normal && found.appearance == .light)
        #expect(found.prompts == [SavedPrompt(id: "p1", title: "Ship", text: "Ship it."), SavedPrompt(id: "p2", title: "First line", text: "First line\nsecond")])
        #expect(found.pinnedChats == ["s1", "s2"] && found.pinnedFolders == ["/code/a", "/code/b"])
        #expect(found.drafts == ["__new_chat__": "new\nidea", "s1": "later"])
        #expect(!found.pushOptedOut && found.notifyRequests && !found.notifyResults)
        #expect(found.foregroundSeconds == 90.5 && found.reviewAskedAt.map { Int($0.timeIntervalSince1970) } == 1_767_323_045)
    }

    @Test func toleratesTheOldShapes() throws {
        let bare = try #require(try LegacyImport.read(OldPhone(files: [LegacyImport.pinnedChatsFile: #"["s1"]"#, LegacyImport.favouritesFile: #"["/a"]"#])))
        #expect(bare.pinnedChats == ["s1"] && bare.pinnedFolders == ["/a"] && bare.prompts == nil && bare.notifyResults && bare.reviewAskedAt == nil)
        #expect(try LegacyImport.read(OldPhone(files: [LegacyImport.promptsFile: #"{"version":1,"prompts":[]}"#]))?.prompts == [])
        let broken = try #require(try LegacyImport.read(OldPhone(item: "no json", files: OldPhone.everything.mapValues { _ in "{no json" })))
        #expect(broken.profiles.isEmpty && broken.pinnedChats.isEmpty && broken.drafts.isEmpty && broken.approval == .yolo && broken.foregroundSeconds == 0)
        #expect(try LegacyImport.read(OldPhone()) == nil)
    }

    @Test func aLockedKeychainWritesNothing() async throws {
        let old = OldPhone(item: OldPhone.profiles, files: OldPhone.everything, isLocked: true), phone = Phone(legacy: old)
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && phone.files.written.isEmpty && phone.model.settings.value == AppSettings())
        old.unlock()
        #expect(await phone.model.importLegacyData()?.computers == 2)
    }

    @Test func noOldDataWritesTheRecordWithZeros() async throws {
        let phone = Phone(legacy: OldPhone())
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && !phone.model.lostPairing && phone.files.written == [Storage.importRecord])
        #expect(try await phone.files.stored(Storage.importRecord) == ImportReport(importedAt: phone.clock.now))
    }

    /// The person's prompts and their wish to be asked come over all the same, and a later launch finishes the import.
    @Test func settingsWithoutAPairingAreNotAFreshInstall() async throws {
        let old = OldPhone(files: OldPhone.everything), phone = Phone(legacy: old)
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && phone.model.lostPairing)
        #expect(try await phone.files.read(Storage.importRecord) == nil)
        #expect(phone.model.settings.value.newSessionAccess == .ask && phone.model.prompts.prompts.map(\.id) == ["p1", "p2"])
        phone.model.prompts.delete("p1")
        await phone.model.saveNow()
        old.item.withLock { $0 = OldPhone.profiles }
        #expect(await phone.model.importLegacyData()?.computers == 2)
        #expect(phone.model.prompts.prompts.map(\.id) == ["p2"]) // what changed since stays
    }

    @Test func aComputerPairedByHandEndsTheSearch() async throws {
        let old = OldPhone(item: OldPhone.profiles, files: OldPhone.everything), phone = Phone(legacy: old)
        try await phone.pair()
        await phone.model.start()
        #expect(phone.model.launch == .ready && phone.model.computers.map(\.id) == ["c1"])
        #expect(try await phone.files.stored(Storage.importRecord, as: ImportReport.self)?.computers == 0)
    }

    @Test func everythingIsWrittenAndTheRecordLast() async throws {
        let phone = Phone(legacy: OldPhone(item: OldPhone.profiles, files: OldPhone.everything))
        await phone.model.start()
        guard case .imported(let report) = phone.model.launch else { return #expect(Bool(false), "launch is \(phone.model.launch)") }
        #expect(report.computers == 2 && report.prompts == 2 && report.drafts == 2 && !report.needsAccessChoice)
        let computers = try #require(try await phone.files.stored(Storage.computers, as: [Computer].self)), first = try #require(computers.first)
        #expect(computers.map(\.name) == ["laptop", "studio"] && phone.model.computers.map(\.id) == computers.map(\.id))
        #expect(try computers.map { try phone.secrets.read(.token($0.id, endpoint: "e1")) } == ["t2", "t1"])
        #expect(try await phone.files.read(Storage.settings).map { try Storage.decoder().decode(AppSettings.self, from: $0) } == phone.model.settings.value)
        #expect(phone.model.settings.value.newSessionAccess == .ask && phone.model.settings.value.appearance == .light && !phone.model.settings.value.notifyResults)
        #expect(try await phone.files.stored(Storage.prompts, as: [SavedPrompt].self)?.map(\.id) == ["p1", "p2"])
        #expect(try await phone.files.stored(Storage.drafts) == ["new": "new\nidea", "\(first.id)/s1": "later"])
        #expect(try await phone.files.stored(Storage.pins) == ["\(first.id)/s1", "\(first.id)/s2"])
        #expect(phone.files.written.filter { $0.area == .support }.prefix(6).last == Storage.importRecord)
    }

    @Test func itNeverRunsTwice() async throws {
        let phone = Phone(legacy: OldPhone(item: OldPhone.profiles))
        await phone.model.start()
        await phone.model.forget(phone.model.computers[0].id)
        await phone.model.forget(phone.model.computers[0].id)
        #expect(await phone.model.importLegacyData() == nil && phone.model.computers.isEmpty)
    }

    /// The one question cannot be skipped by closing the app on the Import screen, and it is asked once.
    @Test func theQuestionStaysUntilItIsAnswered() async throws {
        let old = OldPhone(item: OldPhone.profiles), phone = Phone(legacy: old)
        await phone.model.start()
        await phone.model.saveNow()
        func again() -> AppModel { AppModel(env: phone.model.env) }
        let second = again()
        await second.start()
        guard case .imported(let report) = second.launch, report.needsAccessChoice else { return #expect(Bool(false), "launch is \(second.launch)") }
        #expect(second.computers.count == 2)
        second.finishImport(access: .auto)
        await second.saveNow()
        #expect(second.launch == .ready)
        _ = await second.launchWork.filing?.value
        #expect(await until { second.importWork.open == nil })
        for _ in 0..<1000 where try await phone.files.stored(Storage.importRecord, as: ImportReport.self)?.needsAccessChoice != false { await Task.yield() }
        // Later the person chooses "as the computer says" in Settings: that is no open question.
        second.settings.value.newSessionAccess = nil
        await second.saveNow()
        let third = again()
        await third.start()
        #expect(third.launch == .ready)
    }

    /// A Keychain that takes no key: nothing is half there, and the next launch tries again.
    @Test func keysThatCannotBeSavedLeaveNoComputers() async throws {
        let phone = Phone(legacy: OldPhone(item: OldPhone.profiles), secrets: FullKeychain())
        await phone.model.start()
        #expect(phone.model.launch == .firstRun && phone.model.lostPairing && phone.files.written.isEmpty)
    }
}

private struct FullKeychain: SecretStore {
    func read(_ key: SecretKey) throws -> String? { nil }
    func write(_ value: String?, for key: SecretKey) throws { if value != nil { throw CocoaError(.fileWriteOutOfSpace) } }
}
