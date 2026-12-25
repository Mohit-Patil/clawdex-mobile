import ClawdexKit
import Foundation
#if canImport(Security)
import Security
#endif

/// The folders the system gives the app.
nonisolated enum SystemFolder {
    static var documents: URL { url(.documentDirectory) }
    static var support: URL { url(.applicationSupportDirectory) }
    static var caches: URL { url(.cachesDirectory) }
    private static func url(_ folder: FileManager.SearchPathDirectory) -> URL { FileManager.default.urls(for: folder, in: .userDomainMask)[0] }
}

/// Reads what versions up to 5 left on this phone: two Keychain items and files in Documents. Why not SwiftUI alone:
/// the Keychain. It never writes, changes or deletes any of it, so a return to an older version finds its data.
nonisolated struct LegacyDataReader: LegacyDataSource {
    var documents = SystemFolder.documents

    func secureItem(_ key: String) throws -> String? {
        for service in ["app:no-auth", "app"] {
            if let text = try read(service: service, key: key) { return text }
        }
        return nil
    }

    func documentsFile(_ name: String) throws -> Data? {
        let file = documents.appending(path: name)
        guard FileManager.default.fileExists(atPath: file.path(percentEncoded: false)) else { return nil }
        return try Data(contentsOf: file)
    }

    func defaultsString(_ key: String) -> String? { UserDefaults.standard.string(forKey: key) }

    func installationID() -> String? {
        let stored = (try? read(service: Bundle.main.bundleIdentifier ?? LegacyDataReader.bundleID, key: LegacyImport.installationKey)) ?? nil
        return stored ?? defaultsString(LegacyImport.installationKey)
    }

    private static let bundleID = "com.mohitpatil973.clawdexmobile"

    /// Both items name themselves by the UTF-8 bytes of their key, as account and as generic attribute.
    private func read(service: String, key: String) throws -> String? {
        #if canImport(Security)
        let name = Data(key.utf8)
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrGeneric: name, kSecAttrAccount: name,
                                      kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        return try Keychain.text(status, found as? Data)
        #else
        return nil
        #endif
    }
}
