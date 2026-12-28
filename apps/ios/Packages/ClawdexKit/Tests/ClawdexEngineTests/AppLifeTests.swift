import ClawdexDemo
import ClawdexDomain
@testable import ClawdexEngine
import Foundation
import Testing

@MainActor struct AppLifeTests {
    @Test func comingBackProvesEveryLink() async throws {
        let phone = Phone(), store = try await phone.startOnline(), link = try #require(phone.links.links.first)
        // It answers: the link stays.
        await phone.model.becameActive()
        #expect(await until { link.received.count(where: { $0 == "SetPresence" }) == 2 })
        await settle()
        #expect(store.linkNumber == 1 && store.isOnline)
        // It went silent: after 3 s the computer is connected again.
        let silent = SilentLink()
        store.liveLink = silent
        await phone.model.becameActive()
        #expect(await until { phone.clock.asked.contains(Backoff.returnAnswerSeconds) })
        await settle()
        #expect(store.machine.state == .online)
        await phone.clock.advance(3)
        #expect(await until { store.liveLink == nil })
        // A computer that waits is tried at once.
        await phone.model.becameActive()
        #expect(await until { store.machine.state == .online && phone.links.links.count == 2 })
    }

    @Test func leavingSaysSoSavesAndStops() async throws {
        let phone = Phone(), store = try await phone.startOnline(), link = try #require(phone.links.links.first)
        phone.model.drafts.set("half a sentence", for: DraftStore.newSessionKey)
        await phone.model.enteredBackground()
        #expect((link.calls.last as? SetPresence)?.active == false)
        #expect(try await phone.files.stored(Storage.drafts) == ["new": "half a sentence"])
        #expect(try await phone.files.read(Storage.index("c1")) != nil && store.machine.state == .idle)
        // The network coming back while the app is away connects nothing.
        phone.model.phoneChanged(PhoneNetwork(isUp: true))
        #expect(store.machine.state == .idle)
    }

    @Test func aSilentComputerDoesNotKeepTheAppFromSaving() async throws {
        let phone = Phone(), store = try await phone.startOnline()
        store.liveLink = SilentLink()
        phone.model.drafts.set("x", for: DraftStore.newSessionKey)
        let leaving = Task { await phone.model.enteredBackground() }
        #expect(await until { phone.clock.asked.contains(1) })
        await phone.clock.advance(1)
        await leaving.value
        #expect(phone.files.written.contains(Storage.drafts) && store.machine.state == .idle)
    }

    @Test func aShortTripDoesNotCloseTheLinksAfterTheReturn() async throws {
        let phone = Phone(), store = try await phone.startOnline()
        phone.model.phaseChanged(.background)
        phone.model.phaseChanged(.active)
        await phone.model.phaseWork?.value
        #expect(await until { store.isOnline && phone.links.links.count == 2 })
    }

    @Test func timeInFrontIsCounted() async throws {
        let phone = Phone()
        await phone.model.start()
        await phone.model.becameActive()
        await phone.clock.advance(90)
        await phone.model.enteredBackground()
        await phone.clock.advance(1000)
        await phone.model.becameActive()
        await phone.clock.advance(10)
        await phone.model.enteredBackground()
        #expect(phone.model.settings.value.foregroundSeconds == 100)
        #expect(try await phone.files.read(Storage.settings).map { try Storage.decoder().decode(AppSettings.self, from: $0).foregroundSeconds } == 100)
    }

    @Test func forgetRemovesEverythingOfAComputer() async throws {
        let phone = Phone(), store = try await phone.startOnline(), link = try #require(phone.links.links.first), model = phone.model
        let ref = SessionRef(computer: "c1", session: "codex:s1")
        model.drafts.set("draft", for: DraftStore.key(ref))
        model.drafts.set("mine", for: DraftStore.newSessionKey)
        model.pins.toggle(ref)
        try await phone.files.write(Data([1]), to: Storage.outboxFile("a1"))
        link.fail("SendMessage", with: BridgeError(.sessionActiveElsewhere))
        link.on(UploadFile.self) { _ in UploadedFile(id: "u1") }
        model.outbox.add(OutboxEntry(id: "m1", computer: "c1", session: "codex:s1", text: "hi", attachments: [OutboxAttachment(id: "a1", kind: .file, name: "a.txt", bytes: 1)], createdAt: phone.clock.now))
        #expect(await until { model.draining.isEmpty })
        await store.saveNow()
        await model.forget("c1")
        let goodbye = try #require(link.calls.last { $0 is RegisterPush } as? RegisterPush)
        #expect(goodbye.token == nil && goodbye.deviceID == "device")
        #expect(model.computers.isEmpty && model.outbox.entries.isEmpty && model.pins.keys.isEmpty && model.drafts.texts == ["new": "mine"])
        #expect(try phone.secrets.read(.token("c1", endpoint: "e1")) == nil)
        #expect(try await phone.files.read(Storage.index("c1")) == nil)
        #expect(try await phone.files.read(Storage.outboxFile("a1")) == nil)
        await model.saveNow()
        #expect(try await phone.files.stored(Storage.computers, as: [Computer].self) == [])
    }
}

/// A computer that takes every call and never answers.
final class SilentLink: BridgeLink {
    func events() -> AsyncStream<LinkEvent> { AsyncStream { _ in } }
    func call<C: BridgeCall>(_ call: C) async throws -> C.Reply {
        await withCheckedContinuation { (_: CheckedContinuation<Void, Never>) in }
        throw BridgeError(.timeout)
    }
    func close() async {}
}
