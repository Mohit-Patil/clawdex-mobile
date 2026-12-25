import ClawdexDomain
import Foundation

/// One bridge profile of the old app.
public struct LegacyProfile: Sendable, Equatable {
    public var id: String
    public var name: String
    public var url: URL
    public var token: String
    public init(id: String, name: String, url: URL, token: String) {
        self.id = id
        self.name = name
        self.url = url
        self.token = token
    }
}

/// The old app's approval setting.
public enum LegacyApproval: String, Sendable, Codable {
    /// The old file said `normal`: the person chose to be asked.
    case normal
    /// The old file said `yolo`, or said nothing (the old default).
    case yolo
}

/// Everything the old app left that this app can use. Reading it changes nothing on the device.
public struct LegacySnapshot: Sendable, Equatable {
    public var profiles: [LegacyProfile] = []
    public var activeProfileID: String?
    public var approval = LegacyApproval.yolo
    public var appearance: Appearance?
    public var showToolCalls = true
    /// Nil: the old app had no prompt file, so the seeds apply.
    public var prompts: [SavedPrompt]?
    public var pinnedFolders: [String] = []
    public var pinnedChats: [String] = []
    /// Old thread id (or `__new_chat__`) to text.
    public var drafts: [String: String] = [:]
    public var pushOptedOut = false
    public var notifyRequests = true
    public var notifyResults = true
    public var foregroundSeconds: Double = 0
    public var reviewAskedAt: Date?
    public init() {}
}

/// `import-v1.json`. Its presence means the import ran; it is never run twice.
public struct ImportReport: Sendable, Codable, Equatable {
    public var version = 1
    public var importedAt: Date
    public var computers: Int
    public var prompts: Int
    public var drafts: Int
    public var pinnedFolders: [String]
    /// Session ids the old app had pinned. They are pinned on the first computer (the one that was active).
    public var pinnedChats: [String]
    public var approval: LegacyApproval
    /// True until the person has answered the question on the Import screen.
    public var needsAccessChoice: Bool
    public init(importedAt: Date, computers: Int = 0, prompts: Int = 0, drafts: Int = 0, pinnedFolders: [String] = [], pinnedChats: [String] = [],
                approval: LegacyApproval = .yolo, needsAccessChoice: Bool = false) {
        self.importedAt = importedAt
        self.computers = computers
        self.prompts = prompts
        self.drafts = drafts
        self.pinnedFolders = pinnedFolders
        self.pinnedChats = pinnedChats
        self.approval = approval
        self.needsAccessChoice = needsAccessChoice
    }
}

/// What the import writes into this app's own storage.
public struct ImportPlan: Sendable, Equatable {
    public var computers: [Computer]
    /// Token per computer id (each imported computer has one endpoint, id "e1").
    public var tokens: [ComputerID: String]
    public var settings: AppSettings
    public var prompts: [SavedPrompt]
    /// Draft key (`DraftStore.key` of the session on the computer that was active in the old app, or the new-session key) to text.
    /// Session ids did not change between the old and the new contract, so old thread ids are used as they are.
    public var drafts: [String: String]
    /// Pinned sessions as `PinStore` keys, in the old order (newest first).
    public var pins: [String]
    public var report: ImportReport
}

/// Reads the old app's data once and turns it into this app's. It never writes to the old data.
public enum LegacyImport {
    public static let profilesKey = "clawdex.bridge-profiles.v1"
    public static let installationKey = "EXDeviceInstallationUUIDKey"
    public static let settingsFile = "clawdex-app-settings.json"
    public static let promptsFile = "clawdex-prompt-library.json"
    public static let pinnedChatsFile = "clawdex-pinned-chats.json"
    public static let favouritesFile = "clawdex-workspace-favorites.json"
    public static let draftsFile = "chat-drafts.json"
    public static let pushFile = "clawdex-push-settings.json"
    public static let reviewFile = "clawdex-store-review.json"
    public static let newChatDraftKey = "__new_chat__"
    /// First run's extra line after an import that found the old app's settings but no pairing it could read.
    public static let lostPairingNote = "If you had paired a computer before: its saved pairing could not be read. Pair it again."

    /// The id this installation is known by to bridges and to the push relay. Rule: the id stored under `SecretKey.deviceID`;
    /// else the old app's installation id in lower case, so a push token the relay already holds stays valid; else a new id.
    /// The result is stored. When the Keychain cannot be read right now, a new id is used for this launch only and
    /// nothing is written, so the stored id is still there next time. Called once at launch, before any link is made.
    public static func deviceID(secrets: any SecretStore, legacy: (any LegacyDataSource)?, newID: () -> String) -> String {
        let stored: String?
        do { stored = try secrets.read(.deviceID) } catch { return newID() }
        if let stored, !stored.isEmpty { return stored }
        let id = legacy?.installationID()?.lowercased() ?? newID()
        try? secrets.write(id, for: .deviceID)
        return id
    }

    /// Reads what the old app left. Returns nil when there is nothing (a fresh install). Throws only when the Keychain
    /// cannot be read right now (device locked since restart): the caller then tries again on the next launch and
    /// writes no import record.
    public static func read(_ source: any LegacyDataSource) throws -> LegacySnapshot? {
        var snapshot = LegacySnapshot()
        var found = false
        if let json = try source.secureItem(profilesKey) {
            let parsed = profiles(fromJSON: json)
            snapshot.profiles = parsed.profiles
            snapshot.activeProfileID = parsed.active
            found = true
        }
        if let data = try source.documentsFile(settingsFile) {
            settings(from: data, into: &snapshot)
            found = true
        }
        if let data = try source.documentsFile(promptsFile) {
            snapshot.prompts = prompts(from: data)
            found = true
        }
        if let data = try source.documentsFile(pinnedChatsFile) {
            snapshot.pinnedChats = list("ids", in: data)
            found = true
        }
        if let data = try source.documentsFile(favouritesFile) {
            snapshot.pinnedFolders = list("paths", in: data)
            found = true
        }
        if let data = try source.documentsFile(draftsFile) {
            for case (let key, let text as String) in object(data)["entries"] as? [String: Any] ?? [:] {
                let key = key.trimmingCharacters(in: .whitespacesAndNewlines)
                snapshot.drafts[key.isEmpty ? newChatDraftKey : key] = text.replacingOccurrences(of: "\r\n", with: "\n")
            }
            found = true
        }
        if let data = try source.documentsFile(pushFile) {
            let root = object(data), events = root["events"] as? [String: Any]
            snapshot.pushOptedOut = root["optedOut"] as? Bool ?? false
            snapshot.notifyRequests = events?["approvalRequested"] as? Bool ?? true
            snapshot.notifyResults = events?["turnCompleted"] as? Bool ?? true
            found = true
        }
        if let data = try source.documentsFile(reviewFile) {
            let root = object(data)
            snapshot.foregroundSeconds = max(0, root["accumulatedForegroundMs"] as? Double ?? 0) / 1000
            if let asked = root["automaticRequestAt"] as? String, !asked.isEmpty {
                // Any text means "asked"; the date itself matters to nobody.
                snapshot.reviewAskedAt = (try? Date(asked, strategy: Date.ISO8601FormatStyle(includingFractionalSeconds: true)))
                    ?? (try? Date(asked, strategy: .iso8601)) ?? Date(timeIntervalSince1970: 0)
            }
            found = true
        }
        return found ? snapshot : nil
    }

    private static func object(_ data: Data) -> [String: Any] { (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:] }

    /// The texts of a file that is `{"<key>": [...]}` or, in older versions, the bare array. Blank and double entries go.
    private static func list(_ key: String, in data: Data) -> [String] {
        let root = try? JSONSerialization.jsonObject(with: data)
        var seen = Set<String>()
        return (root as? [Any] ?? (root as? [String: Any])?[key] as? [Any] ?? []).compactMap { entry in
            guard let text = (entry as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty, seen.insert(text).inserted else { return nil }
            return text
        }
    }

    /// The prompt file. A file that holds none, or cannot be understood, means none: the old app showed none either.
    private static func prompts(from data: Data) -> [SavedPrompt] {
        var seen = Set<String>()
        return (object(data)["prompts"] as? [Any] ?? []).compactMap { entry in
            guard let entry = entry as? [String: Any], let id = entry["id"] as? String, !id.isEmpty,
                  let text = (entry["body"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty, seen.insert(id).inserted else { return nil }
            let title = (entry["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return SavedPrompt(id: id, title: title.isEmpty ? String(text.prefix { $0 != "\n" }.prefix(80)) : title, text: text)
        }
    }

    /// The profiles item: `{"activeProfileId": String|null, "profiles":[{"id","name","bridgeUrl","bridgeToken",...}]}`.
    /// Rules: entries without id, a usable address or a token are dropped; the name falls back to the host, then "Bridge".
    public static func profiles(fromJSON json: String) -> (profiles: [LegacyProfile], active: String?) {
        guard let root = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return ([], nil) }
        var out: [LegacyProfile] = []
        for case let entry as [String: Any] in root["profiles"] as? [Any] ?? [] {
            guard let id = entry["id"] as? String, !id.isEmpty, let token = (entry["bridgeToken"] as? String)?.trimmingCharacters(in: .whitespaces),
                  !token.isEmpty, let address = entry["bridgeUrl"] as? String, let url = normalised(address) else { continue }
            let name = (entry["name"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? url.host ?? "Bridge"
            out.append(LegacyProfile(id: id, name: name, url: url, token: token))
        }
        return (out, root["activeProfileId"] as? String)
    }

    /// The settings file. Rules: versions 1 to 10 are read, anything else is ignored; `approvalMode` missing or `yolo`
    /// is `.yolo`, any other value `.normal`; a version 4 file without `appearancePreference` means dark; an old file with
    /// `bridgeUrl` and `bridgeToken` and no profiles yields one profile with id "legacy".
    static func settings(from data: Data, into snapshot: inout LegacySnapshot) {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let version = root["version"] as? Int, (1...10).contains(version) else { return }
        snapshot.approval = (root["approvalMode"] as? String).map { $0 == "yolo" ? .yolo : .normal } ?? .yolo
        snapshot.showToolCalls = root["showToolCalls"] as? Bool ?? true
        snapshot.appearance = (root["appearancePreference"] as? String).flatMap(Appearance.init(rawValue:)) ?? (version == 4 ? .dark : nil)
        if snapshot.profiles.isEmpty, let address = root["bridgeUrl"] as? String, let url = normalised(address), let token = root["bridgeToken"] as? String, !token.isEmpty {
            snapshot.profiles = [LegacyProfile(id: "legacy", name: url.host ?? "Bridge", url: url, token: token)]
        }
    }

    /// Turns a snapshot into what to store. Rules:
    /// - one computer per profile, the active one first, at most 8; computer ids are `newID()`; the endpoint id is "e1";
    ///   profiles with the same address and the same pairing key are one computer (the old app made such doubles
    ///   easily): the first in that order stays. Doubles with different addresses are merged after their first
    ///   handshake, when both report the same bridge id (`AppModel.mergeComputers`);
    /// - `approval == .normal` -> `newSessionAccess = .ask` (the person chose to be asked); `.yolo` -> nil, and the report
    ///   asks the one question on the Import screen, which nothing answers for the person (`AppModel.finishImport`);
    /// - `showToolCalls == false` -> steps stay folded (the default); appearance is copied when known;
    /// - prompts: the old list when there was a file (even empty), else the seeds;
    /// - notifications: both off when the person had opted out, else the two old switches;
    /// - drafts: the `__new_chat__` draft becomes the New session draft; every other draft is filed under the first computer
    ///   (the one that was active in the old app) with its old thread id, which is the session's id in the new contract too;
    /// - pinned chats: pinned on the first computer, same ids, at most 100; pinned folders: the first 4 as they were.
    public static func plan(_ snapshot: LegacySnapshot, now: Date, newID: () -> String) -> ImportPlan {
        var ordered = snapshot.profiles
        if let active = snapshot.activeProfileID, let index = ordered.firstIndex(where: { $0.id == active }) { ordered.insert(ordered.remove(at: index), at: 0) }
        var computers: [Computer] = []
        var tokens: [ComputerID: String] = [:]
        var seen = Set<String>()
        ordered = ordered.filter { seen.insert("\($0.url.absoluteString.lowercased())\n\($0.token)").inserted }
        for profile in ordered.prefix(PairingRules.maxComputers) {
            let id = ComputerID(newID())
            let endpoint = Endpoint(id: "e1", url: profile.url, network: PairingOffer.network(ofHost: profile.url.host ?? ""))
            computers.append(Computer(id: id, name: profile.name, endpoints: [endpoint], pairedAt: now))
            tokens[id] = profile.token
        }
        var settings = AppSettings()
        settings.newSessionAccess = snapshot.approval == .normal ? .ask : nil
        if let appearance = snapshot.appearance { settings.appearance = appearance }
        settings.notifyRequests = !snapshot.pushOptedOut && snapshot.notifyRequests
        settings.notifyResults = !snapshot.pushOptedOut && snapshot.notifyResults
        settings.foregroundSeconds = snapshot.foregroundSeconds
        settings.pinnedFolders = Array(snapshot.pinnedFolders.prefix(4))
        settings.reviewAskedAt = snapshot.reviewAskedAt
        var drafts: [String: String] = [:]
        for (key, text) in snapshot.drafts where !text.isEmpty {
            if key == newChatDraftKey {
                drafts[DraftStore.newSessionKey] = text
            } else if let first = computers.first {
                drafts[DraftStore.key(SessionRef(computer: first.id, session: SessionID(key)))] = text
            }
        }
        let prompts = snapshot.prompts ?? SavedPrompt.seeds
        let report = ImportReport(importedAt: now, computers: computers.count, prompts: prompts.count, drafts: drafts.count,
                                  pinnedFolders: Array(snapshot.pinnedFolders.prefix(4)), pinnedChats: snapshot.pinnedChats, approval: snapshot.approval,
                                  needsAccessChoice: snapshot.approval == .yolo && !computers.isEmpty)
        let pins = computers.first.map { first in
            snapshot.pinnedChats.prefix(PinStore.maxPins).map { DraftStore.key(SessionRef(computer: first.id, session: SessionID($0))) }
        } ?? []
        return ImportPlan(computers: computers, tokens: tokens, settings: settings, prompts: prompts, drafts: drafts, pins: pins, report: report)
    }

    /// Same rule as the by-hand form (`PairingPayload.address`): add `http://` when there is no scheme; keep scheme, host, port and
    /// a path, which is a prefix (a reverse proxy), without the slashes at its end.
    static func normalised(_ address: String) -> URL? {
        var text = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        if !text.contains("://") { text = "http://" + text }
        guard var parts = URLComponents(string: text), let scheme = parts.scheme?.lowercased(), ["http", "https", "ws", "wss"].contains(scheme),
              let host = parts.host, !host.isEmpty else { return nil }
        parts.scheme = scheme
        while parts.path.hasSuffix("/") { parts.path.removeLast() }
        parts.query = nil
        parts.fragment = nil
        return parts.url
    }
}
