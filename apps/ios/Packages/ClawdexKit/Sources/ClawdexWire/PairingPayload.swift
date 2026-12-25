import ClawdexDomain
import Foundation

/// Reads what `clawdex init` prints as a QR code, and `clawdex://` links.
public enum PairingPayload {
    /// Accepted forms (all found in shipped bridges):
    ///   1. JSON `{"type":"clawdex-bridge-pair","bridgeUrl":"…","bridgeToken":"…"}`; `type` may also be `clawdex/bridge-pair`;
    ///      the keys may be `url` and `token`; an optional `name` is the computer's name.
    ///   2. A link `clawdex://<anything>?bridgeUrl=…&bridgeToken=…` with the same alternative names.
    /// Anything else returns nil ("That code is not from Clawdex."). A link yields source `.link`, a QR payload `.qr`.
    public static func parse(_ text: String) -> PairingOffer? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("{") {
            guard let object = try? JSONSerialization.jsonObject(with: Data(trimmed.utf8)) as? [String: Any] else { return nil }
            let type = object["type"] as? String
            guard type == "clawdex-bridge-pair" || type == "clawdex/bridge-pair" else { return nil }
            return offer(url: (object["bridgeUrl"] ?? object["url"]) as? String, token: (object["bridgeToken"] ?? object["token"]) as? String,
                         name: object["name"] as? String, source: .qr)
        }
        guard let parts = URLComponents(string: trimmed), parts.scheme?.lowercased() == "clawdex" else { return nil }
        var values: [String: String] = [:]
        for item in parts.queryItems ?? [] { values[item.name] = item.value }
        return offer(url: values["bridgeUrl"] ?? values["url"], token: values["bridgeToken"] ?? values["token"], name: values["name"], source: .link)
    }

    /// What a person typed as an address. Rule: trim; add `http://` when there is no scheme; accept only http, https, ws, wss;
    /// require a host; drop path, query and fragment. `100.101.102.103:8787` becomes `http://100.101.102.103:8787`.
    public static func address(_ typed: String) -> URL? {
        var text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !text.contains(" ") else { return nil }
        if !text.contains("://") { text = "http://" + text }
        guard var parts = URLComponents(string: text), let scheme = parts.scheme?.lowercased(), ["http", "https", "ws", "wss"].contains(scheme),
              let host = parts.host, !host.isEmpty else { return nil }
        parts.scheme = scheme
        parts.path = ""
        parts.query = nil
        parts.fragment = nil
        return parts.url
    }

    private static func offer(url: String?, token: String?, name: String?, source: PairingOffer.Source) -> PairingOffer? {
        guard let url, let address = address(url), let token, !token.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        return PairingOffer(url: address, token: token.trimmingCharacters(in: .whitespaces), name: name, source: source)
    }
}
