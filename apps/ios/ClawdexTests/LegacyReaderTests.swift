@testable import Clawdex
import ClawdexKit
import Foundation
import Testing
#if canImport(Security)
import Security
#endif

/// Puts things where versions up to 5 kept them. Only tests write there.
enum OldApp {
    /// The way its secure store wrote an item: service `app:no-auth`, the key's bytes as account and generic attribute.
    static func save(_ text: String?, key: String, service: String = "app:no-auth") {
        #if canImport(Security)
        let name = Data(key.utf8)
        let item: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrGeneric: name, kSecAttrAccount: name]
        SecItemDelete(item as CFDictionary)
        guard let text else { return }
        let content: [CFString: Any] = [kSecValueData: Data(text.utf8), kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
        SecItemAdd(item.merging(content) { _, new in new } as CFDictionary, nil)
        #endif
    }
}

struct LegacyReaderTests {
    #if canImport(Security)
    @Test func findsAnItemWrittenTheWayTheOldAppDid() throws {
        let key = "clawdex.test.\(UUID().uuidString)"
        defer { OldApp.save(nil, key: key) }
        #expect(try LegacyDataReader().secureItem(key) == nil)
        OldApp.save("{\"profiles\":[]}", key: key)
        #expect(try LegacyDataReader().secureItem(key) == "{\"profiles\":[]}")
        #expect(try LegacyDataReader().secureItem(key) != nil) // reading it does not take it away
    }
    #endif

    @Test func readsAFileInDocuments() throws {
        let name = "test-\(UUID().uuidString).json", file = SystemFolder.documents.appending(path: name)
        #expect(try LegacyDataReader().documentsFile(name) == nil)
        try FileManager.default.createDirectory(at: SystemFolder.documents, withIntermediateDirectories: true)
        try Data("[1]".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        #expect(try LegacyDataReader().documentsFile(name) == Data("[1]".utf8))
    }

    @Test func onlyNotFoundMeansNothing() throws {
        #expect(try Keychain.text(-25300, nil) == nil)
        #expect(throws: KeychainFailure(status: -25308)) { try Keychain.text(-25308, nil) } // the phone was not unlocked yet
        #expect(try Keychain.text(0, Data("x".utf8)) == "x")
    }
}
