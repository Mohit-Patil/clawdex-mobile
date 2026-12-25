import ClawdexDomain
import Foundation

/// Reads what `clawdex init` prints as a QR code, and `clawdex://` links.
public enum PairingPayload {
    /// Accepted forms (the contract, section 2.1):
    ///   1. JSON `{"type":"clawdex-bridge-pair","bridgeUrl":"…","bridgeToken":"…"}`; `type` may also be `clawdex/bridge-pair`
    ///      or missing, in any letter case; the keys may be `url` and `token`; an optional `name` is the computer's name.
    ///   2. JSON `{"type":"clawdex-bridge-token","bridgeToken":"…"}` (also `clawdex/bridge-token`): the code a bridge
    ///      prints when it has no address a phone can use. It yields `.keyOnly`, and so does form 1 without an address.
    ///   3. A link `clawdex://<anything>?bridgeUrl=…&bridgeToken=…` with the same alternative names.
    /// A payload without a token, and anything else, returns nil ("That code is not from Clawdex.").
    /// A link yields source `.link`, a QR payload `.qr`.
    public static func parse(_ text: String) -> PairingScan? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("{") {
            guard let object = try? JSONSerialization.jsonObject(with: Data(trimmed.utf8)) as? [String: Any] else { return nil }
            let type = (object["type"] as? String)?.lowercased()
            guard let token = ((object["bridgeToken"] ?? object["token"]) as? String)?.trimmingCharacters(in: .whitespaces), !token.isEmpty else { return nil }
            let address = (object["bridgeUrl"] ?? object["url"]) as? String
            switch type {
            case "clawdex-bridge-token", "clawdex/bridge-token": return .keyOnly(token: token)
            case nil, "clawdex-bridge-pair", "clawdex/bridge-pair":
                guard let address, !address.trimmingCharacters(in: .whitespaces).isEmpty else { return .keyOnly(token: token) }
                return offer(url: address, token: token, name: object["name"] as? String, source: .qr).map { .offer($0) }
            default: return nil
            }
        }
        guard let parts = URLComponents(string: trimmed), parts.scheme?.lowercased() == "clawdex" else { return nil }
        var values: [String: String] = [:]
        for item in parts.queryItems ?? [] { values[item.name] = item.value }
        return offer(url: values["bridgeUrl"] ?? values["url"], token: values["bridgeToken"] ?? values["token"], name: values["name"], source: .link)
            .map { .offer($0) }
    }

    /// A base address, typed or scanned. Rule: trim; add `http://` when there is no scheme; accept only http, https, ws,
    /// wss; require a host; refuse a user name or password; drop query, fragment and trailing slashes. A path that
    /// remains is kept: it is a prefix of every address the app asks (a bridge behind a proxy).
    /// `100.101.102.103:8787` becomes `http://100.101.102.103:8787`.
    public static func address(_ typed: String) -> URL? {
        var text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !text.contains(" ") else { return nil }
        if !text.contains("://") { text = "http://" + text }
        guard var parts = URLComponents(string: text), let scheme = parts.scheme?.lowercased(), ["http", "https", "ws", "wss"].contains(scheme),
              let host = parts.host, !host.isEmpty, parts.user == nil, parts.password == nil else { return nil }
        parts.scheme = scheme
        while parts.path.hasSuffix("/") { parts.path.removeLast() }
        parts.query = nil
        parts.fragment = nil
        return parts.url
    }

    private static func offer(url: String?, token: String?, name: String?, source: PairingOffer.Source) -> PairingOffer? {
        guard let url, let address = address(url), let token, !token.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        return PairingOffer(url: address, token: token.trimmingCharacters(in: .whitespaces), name: name, source: source)
    }
}
