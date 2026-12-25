@testable import Clawdex
import ClawdexKit
import Foundation
import Testing

struct KeychainTests {
    private let store = KeychainSecretStore()

    @Test func roundTrip() throws {
        let key = SecretKey.token(ComputerID("test-\(UUID().uuidString)"), endpoint: "e1")
        defer { try? store.write(nil, for: key) }
        try store.write("first", for: key)
        try store.write("second", for: key)
        #expect(try store.read(key) == "second")
        try store.write(nil, for: key)
        #expect(try store.read(key) == nil)
        try store.write(nil, for: key) // removing what is gone is no failure
    }

    @Test func aMissingItemIsNil() throws {
        #expect(try store.read(.token(ComputerID("nobody-\(UUID().uuidString)"), endpoint: "e1")) == nil)
    }
}
