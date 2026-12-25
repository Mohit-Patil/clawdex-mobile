import ClawdexKit
import Foundation
#if canImport(Security)
import Security
#endif

/// The app's secrets. Why not SwiftUI alone: pairing keys belong in the Keychain. Generic passwords that can be read after
/// the first unlock, stay on this device and are not synchronised. Without a Keychain they live in memory.
nonisolated struct KeychainSecretStore: SecretStore {
    #if canImport(Security)
    func read(_ key: SecretKey) throws -> String? {
        var query = KeychainSecretStore.item(key)
        query[kSecReturnData] = true
        query[kSecMatchLimit] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        return try Keychain.text(status, found as? Data)
    }

    func write(_ value: String?, for key: SecretKey) throws {
        let item = KeychainSecretStore.item(key)
        guard let value else {
            let status = SecItemDelete(item as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw KeychainFailure(status: status) }
            return
        }
        let content: [CFString: Any] = [kSecValueData: Data(value.utf8), kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
        var status = SecItemUpdate(item as CFDictionary, content as CFDictionary)
        if status == errSecItemNotFound { status = SecItemAdd(item.merging(content) { _, new in new } as CFDictionary, nil) }
        guard status == errSecSuccess else { throw KeychainFailure(status: status) }
    }

    private static func item(_ key: SecretKey) -> [CFString: Any] {
        let (service, account) = switch key {
        case .token(let computer, let endpoint): ("clawdex.bridge-token", "\(computer.rawValue)/\(endpoint)")
        case .deviceID: ("clawdex.device", "id")
        }
        return [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
    }
    #else
    private let memory = MemorySecretStore()
    func read(_ key: SecretKey) throws -> String? { try memory.read(key) }
    func write(_ value: String?, for key: SecretKey) throws { try memory.write(value, for: key) }
    #endif
}

/// The Keychain could not be read or written, for example because the phone was not unlocked since it started.
nonisolated struct KeychainFailure: Error, Equatable { var status: Int32 }

nonisolated enum Keychain {
    /// What a status of the Keychain means. Rule: only "not found" (-25300) is nil. Every other failure throws, so nobody
    /// takes a locked Keychain for an empty one.
    static func text(_ status: Int32, _ data: Data?) throws -> String? {
        switch status {
        case 0:
            guard let text = data.flatMap({ String(data: $0, encoding: .utf8) }) else { throw KeychainFailure(status: status) }
            return text
        case -25300: return nil
        default: throw KeychainFailure(status: status)
        }
    }
}
