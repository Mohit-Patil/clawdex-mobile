import ClawdexDomain
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Reads a notification's payload. Bridges send through Expo's push service, which puts their `data` object under "body".
public enum PushPayload {
    /// The notification category of an approval that carries both option ids, and the ids of its two actions.
    public static let approvalCategory = "approval"
    public static let allowAction = "allow"
    public static let rejectAction = "reject"

    /// Accepted shapes, new first:
    ///   6.0 bridge: `{"v":2,"kind":"approval"|"planReview"|"question"|"finished"|"failed","bridgeId","sessionId","requestId"?,"allowOptionId"?,"rejectOptionId"?}`
    ///   5.x bridge: `{"type":"approval_requested"|"turn_completed","threadId","approvalId"?}`
    /// The object is looked for under `userInfo["body"]` and then at the top level. Returns nil when neither shape is there.
    /// `actionID` is the identifier of the action the person tapped: `allowAction` and `rejectAction` become `.allow` and
    /// `.reject` when the payload carries the matching option id; anything else is `.open`.
    public static func parse(_ userInfo: [AnyHashable: Any], actionID: String? = nil) -> PushEvent? {
        let data = (userInfo["body"] as? [String: Any]) ?? userInfo.reduce(into: [String: Any]()) { result, pair in
            if let key = pair.key as? String { result[key] = pair.value }
        }
        if let kind = data["kind"] as? String {
            let allow = data["allowOptionId"] as? String
            let reject = data["rejectOptionId"] as? String
            let action: PushEvent.Action = actionID == allowAction && allow != nil ? .allow : actionID == rejectAction && reject != nil ? .reject : .open
            return PushEvent(kind: PushEvent.Kind(rawValue: kind) ?? .other, bridgeID: data["bridgeId"] as? String,
                             session: (data["sessionId"] as? String).map { SessionID($0) }, request: (data["requestId"] as? String).map { RequestID($0) },
                             allowOptionID: allow, rejectOptionID: reject, action: action)
        }
        guard let type = data["type"] as? String else { return nil }
        let kind: PushEvent.Kind = switch type {
        case "approval_requested": .approval
        case "turn_completed": .finished
        default: .other
        }
        return PushEvent(kind: kind, session: (data["threadId"] as? String).map { SessionID($0) }, request: (data["approvalId"] as? String).map { RequestID($0) })
    }
}

/// Trades Apple's device token for the token bridges send to, at the same relay the old app used. No account, no key.
public struct ExpoPushRelay: PushRelay {
    public static let endpoint = "https://exp.host/--/api/v2/push/getExpoPushToken"
    private let appID: String
    private let projectID: String

    public init(appID: String, projectID: String) {
        self.appID = appID
        self.projectID = projectID
    }

    /// The JSON body of the exchange. `deviceToken` is lower-case hex; `deviceId` is lower case.
    public func body(deviceToken: Data, deviceID: String, sandbox: Bool) -> [String: Any] {
        ["type": "apns", "deviceId": deviceID.lowercased(), "development": sandbox, "appId": appID,
         "deviceToken": deviceToken.map { byte in String(byte, radix: 16).count == 1 ? "0" + String(byte, radix: 16) : String(byte, radix: 16) }.joined(),
         "projectId": projectID]
    }

    /// Trades Apple's device token for the relay's token.
    public func relayToken(deviceToken: Data, deviceID: String, sandbox: Bool) async throws -> String {
        guard let url = URL(string: ExpoPushRelay.endpoint) else { throw BridgeError(.other) }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.httpBody = try JSONSerialization.data(withJSONObject: body(deviceToken: deviceToken, deviceID: deviceID, sandbox: sandbox))
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200, let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let token = (root["data"] as? [String: Any])?["expoPushToken"] as? String, !token.isEmpty else {
            throw BridgeError(.other, message: "The notification relay refused this device.", retryable: true)
        }
        return token
    }
}
