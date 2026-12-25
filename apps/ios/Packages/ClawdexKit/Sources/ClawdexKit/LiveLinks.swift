import ClawdexDemo
import ClawdexDomain
import ClawdexWire
import Foundation

/// The link factory of the real app: sockets for paired computers, the scripted link for the sample computer.
public struct LiveLinks: BridgeLinkFactory {
    private let wire: WireLinkFactory
    private let samples: ScriptedLinkFactory

    public init(sockets: any BridgeSocketFactory = URLSessionSocketFactory(), http: any WireHTTP = URLSessionHTTP(), client: WireClient) {
        wire = WireLinkFactory(sockets: sockets, http: http, client: client)
        samples = ScriptedLinkFactory(deviceID: client.deviceID)
    }

    /// Opens a scripted link for the sample address and a real one for every other address.
    public func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello) {
        if endpoint.url.scheme == ScriptedLink.scheme { return try await samples.open(endpoint, token: token, resume: resume) }
        return try await wire.open(endpoint, token: token, resume: resume)
    }
}
