import ClawdexKit
import Foundation

/// The composition root of the real app: the one place that names concrete services.
/// The live environment piece adds one line per service here (Keychain, files, push, reachability, recorder, tips, device auth).
enum LiveEnvironment {
    static let bundleID = "com.mohitpatil973.clawdexmobile"
    static let relayProjectID = "07937be8-e2f7-4731-8ea4-cefae952df79"

    static func make() -> AppEnvironment {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "6.0.0"
        let secrets: any SecretStore = MemorySecretStore()
        let legacy: (any LegacyDataSource)? = nil
        let deviceID = LegacyImport.deviceID(secrets: secrets, legacy: legacy, newID: { UUID().uuidString.lowercased() })
        let sockets = URLSessionSocketFactory()
        var env = AppEnvironment(
            links: LiveLinks(sockets: sockets, client: WireClient(version: version, deviceID: deviceID)),
            secrets: secrets,
            legacy: legacy,
            relay: ExpoPushRelay(appID: bundleID, projectID: relayProjectID),
            updater: LegacyUpdater(sockets: sockets),
            parsePairing: PairingPayload.parse,
            appVersion: version)
        env.deviceID = deviceID
        // The live environment piece also sets `twelveHourClock`, `pushSandbox` and `background` here.
        return env
    }
}
