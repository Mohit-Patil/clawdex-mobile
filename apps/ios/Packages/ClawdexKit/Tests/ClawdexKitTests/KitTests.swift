import ClawdexKit
import Foundation
import Testing

/// Tests that need every module. The engine-against-wire tests of the build live here.
struct KitTests {
    @Test func sampleAddressesGoToTheScriptedLink() async throws {
        let links = LiveLinks(client: WireClient(version: "6.0.0", deviceID: "test-device"))
        let opened = try await links.open(Endpoint(id: "e1", url: URL(string: "sample://studio")!), token: "", resume: nil)
        #expect(opened.hello.bridge.bridgeID == DemoFixtures.studioBridge.bridgeID)
        await opened.link.close()
    }

    @Test func theUmbrellaExportsEveryModule() {
        #expect(PairingPayload.parse("nothing") == nil) // ClawdexWire
        #expect(MarkdownParser.blocks(from: "x").count == 1) // ClawdexText
        #expect(Backoff.delay(attempt: 1, jitter: 0) == 1) // ClawdexEngine
        #expect(Radius.pane == 28) // ClawdexDomain
        #expect(DemoScene.allCases.count == 47) // ClawdexDemo
    }
}
