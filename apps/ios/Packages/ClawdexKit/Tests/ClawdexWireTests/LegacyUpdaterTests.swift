import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

/// The frames are written by hand after the old contract: no `jsonrpc`, an answer has only `id` and `result` or `error`.
struct LegacyUpdaterTests {
    private let sockets = ScriptedSockets(), http = ScriptedHTTP(), clock = TestClock()

    private func steps() -> AsyncStream<BridgeUpdateStep> {
        LegacyUpdater(sockets: sockets, http: http, clock: clock.wire).update(Endpoint(id: "e1", url: URL(string: "http://10.0.0.1:8787/x")!), token: "tok")
    }

    /// An old bridge. It also pushes frames that nobody asked for.
    private func bridge(canUpdate: Bool = true, update: String = #""result":{"ok":true,"jobId":"j1","targetVersion":"latest","message":"Started."}"#) {
        sockets.prepare {
            $0.onSend { text in
                text.contains("bridge/runtime/read")
                    ? [#"{"method":"bridge/connection/state","eventId":1,"params":{}}"#,
                       #"{"id":1,"result":{"version":"5.2.3","selfUpdateSupported":\#(canUpdate),"latestVersion":"6.0.1"}}"#]
                    : [#"{"id":2,\#(update)}"#]
            }
        }
    }

    private func all() async -> [BridgeUpdateStep] {
        var seen: [BridgeUpdateStep] = []
        for await step in steps() { seen.append(step) }
        return seen
    }

    @Test func updatesAndWaitsForTheNewBridge() async throws {
        bridge()
        http.onRequest { [http] _ in
            switch http.requests.count {
            case 1: WireResponse(status: 200, body: Data(#"{"status":"ok"}"#.utf8))
            case 2: throw BridgeError(.offline)
            default: WireResponse(status: 200, body: Data(#"{"status":"ok","protocols":{"v2":{"min":1,"max":1}}}"#.utf8))
            }
        }
        async let seen = all()
        for asked in 0..<3 {
            await clock.waitForSleep(2)
            #expect(http.requests.count == asked)
            clock.advance(2)
        }
        #expect(await seen == [.starting, .installing, .restarting, .done(version: "6.0.1")])
        #expect(sockets.connects == [ScriptedSockets.Connect(url: URL(string: "ws://10.0.0.1:8787/x/rpc")!, token: "tok")])
        #expect(http.requests.allSatisfy { $0.url.absoluteString == "http://10.0.0.1:8787/x/health" })
        let sent = try #require(sockets.sockets.first).sent
        #expect(sent == [#"{"id":1,"method":"bridge/runtime/read","params":{}}"#, #"{"id":2,"method":"bridge/update/start","params":{"version":"latest"}}"#])
        #expect(sockets.sockets[0].isClosed)
    }

    @Test func aBridgeThatCannotUpdateItselfIsManual() async {
        bridge(canUpdate: false)
        #expect(await all() == [.starting, .manual])
        #expect(sockets.sockets[0].sent.count == 1 && sockets.sockets[0].isClosed)
    }

    @Test func aWrongKeyFails() async {
        sockets.refuse(BridgeError(.unauthorized))
        #expect(await all() == [.starting, .failed("The computer does not accept this phone's pairing key. Pair it again.")])
    }

    @Test func theBridgesOwnWordsSayWhyItRefused() async {
        bridge(update: #""error":{"code":-32000,"message":"An update is already running."}"#)
        #expect(await all() == [.starting, .installing, .failed("An update is already running.")])
    }

    @Test func givesUpAfterThreeMinutes() async {
        bridge()
        async let seen = all()
        for _ in 0..<90 {
            await clock.waitForSleep(2)
            clock.advance(2)
        }
        #expect(await seen.last == .failed("The bridge did not come back within three minutes. Look at it on the computer."))
        #expect(http.requests.count == 90)
    }
}
