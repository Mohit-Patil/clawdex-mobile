import ClawdexKit
import Foundation

/// The composition root of the real app: the one place that names concrete services. Each has another form where its
/// framework is missing, in its own file.
enum LiveEnvironment {
    static let bundleID = "com.mohitpatil973.clawdexmobile"
    static let relayProjectID = "07937be8-e2f7-4731-8ea4-cefae952df79"

    /// `support` and `cache`: where the app's own files are. Tests pass folders of their own.
    static func make(support: URL = SystemFolder.support.appending(path: "Clawdex"), cache: URL = SystemFolder.caches.appending(path: "Clawdex")) -> AppEnvironment {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "6.0.0"
        let secrets = KeychainSecretStore(), legacy = LegacyDataReader()
        // Before anything else: bridges and the push relay know this phone by the id the earlier app had.
        let deviceID = LegacyImport.deviceID(secrets: secrets, legacy: legacy, newID: { UUID().uuidString.lowercased() })
        let sockets = URLSessionSocketFactory()
        var env = AppEnvironment(
            links: LiveLinks(sockets: sockets, client: WireClient(version: version, deviceID: deviceID)),
            secrets: secrets,
            files: DiskFileStore(support: support, cache: cache),
            legacy: legacy,
            push: PushCenter.service,
            relay: ExpoPushRelay(appID: bundleID, projectID: relayProjectID),
            reachability: PathMonitor(),
            recorder: AudioRecorder.service,
            tips: StoreKitTips.service,
            deviceAuth: DeviceAuthenticator(),
            updater: LegacyUpdater(sockets: sockets),
            parsePairing: PairingPayload.parse,
            appVersion: version)
        env.deviceID = deviceID
        env.deviceName = PhoneTraits.deviceName
        env.twelveHourClock = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .current)?.contains("a") ?? false
        env.pushSandbox = isSignedForDevelopment(Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision").flatMap { try? Data(contentsOf: $0) })
        env.background = { await BackgroundWork.run($0) }
        return env
    }

    /// Whether Apple sends this build's notifications through its sandbox: what the profile inside the app says. Rule: a
    /// build without a profile (the App Store, the simulator) counts as development only in a debug build.
    static func isSignedForDevelopment(_ profile: Data?) -> Bool {
        guard let profile else {
            #if DEBUG
            return true
            #else
            return false
            #endif
        }
        // A signed envelope around a property list whose text is readable as it is.
        let text = String(decoding: profile, as: UTF8.self)
        guard let key = text.range(of: "<key>aps-environment</key>") else { return false }
        return text[key.upperBound...].drop { $0.isWhitespace }.hasPrefix("<string>development</string>")
    }
}
