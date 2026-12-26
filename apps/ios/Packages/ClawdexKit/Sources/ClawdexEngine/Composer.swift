import ClawdexDomain
import Foundation
import Observation

/// What the person is typing at the end of the text that opens a picker.
public enum ComposerTrigger: Equatable, Sendable {
    /// `@` and what follows: file search.
    case mention(query: String)
    /// `/` as the first character of the message: the agent's commands.
    case command(query: String)
}

/// What the send circle is.
public enum SendButton: Equatable, Sendable {
    /// Nothing to send and nothing to stop.
    case disabled
    case send
    /// A turn runs and the draft is empty: `stop.fill` inside the turning ring.
    case stop
    /// The computer cannot be reached: `clock`; a tap puts the message into the outbox.
    case queue
}

/// What sits left of the send circle.
public enum ComposerAccessory: Equatable, Sendable { case none, mic, stop }

/// The composer's pure rules and limits.
public enum ComposerRules {
    public static let maxLines = 6
    public static let maxLinesLargeText = 4
    /// Attachments from the phone per message. The plus menu's entries are disabled at this count.
    public static let maxAttachments = 8
    /// Seconds without typing before a file search for a mention is sent.
    public static let mentionDelay = 0.15
    public static let mentionResults = 8
    /// The shortest recording that is sent for transcription.
    public static let minimumVoiceSeconds = 1.0
    /// A draft over this many UTF-8 bytes cannot be sent: "This message is too long."
    public static let maxTextBytes = 200_000

    /// Rule: look only at the last whitespace-separated token of the text.
    /// - It starts with `@` -> `.mention` with the rest as the query (may be empty).
    /// - The whole text is that one token and it starts with `/` -> `.command`.
    /// - Otherwise nil. Text that ends in whitespace has no trigger.
    public static func trigger(in text: String) -> ComposerTrigger? {
        guard let last = text.last, !last.isWhitespace else { return nil }
        let token = text.split(whereSeparator: \.isWhitespace).last.map(String.init) ?? ""
        if token.hasPrefix("@") { return .mention(query: String(token.dropFirst())) }
        if token.hasPrefix("/"), token.count == text.count { return .command(query: String(token.dropFirst())) }
        return nil
    }

    /// Replaces the trigger token at the end of `text` with `insertion` and one space.
    public static func completing(_ text: String, with insertion: String) -> String {
        guard trigger(in: text) != nil else { return text }
        let start = text.lastIndex(where: \.isWhitespace).map { text.index(after: $0) } ?? text.startIndex
        return String(text[..<start]) + insertion + " "
    }

    /// For this long after a send the circle does not turn into Stop, so a double tap on Send never stops the run.
    public static let stopGuard = 0.6

    /// First match wins: no draft and a turn runs and stopping is allowed -> `.stop`, but `.disabled` while the last
    /// send is less than `stopGuard` seconds ago (`sinceSend`); no draft -> `.disabled`; sending not allowed (blocked
    /// session) -> `.disabled`; computer not online -> `.queue`; else `.send`.
    public static func button(hasDraft: Bool, turnRunning: Bool, isOnline: Bool, canSend: Bool, canStop: Bool, sinceSend: Double? = nil) -> SendButton {
        if !hasDraft {
            guard turnRunning, canStop, isOnline else { return .disabled }
            if let sinceSend, sinceSend < stopGuard { return .disabled }
            return .stop
        }
        if !canSend { return .disabled }
        return isOnline ? .send : .queue
    }

    /// What the composer's chip says about the session. Rules: `model` is the model option's current name and `effort`
    /// the effort option's, both shown only when there is room; `mode` is the mode's name when it is not the agent's
    /// most careful one (the first choice with access `.ask`; without tiers, the first choice), and always when its
    /// access is `.full`; `context` is the used share of the context window from `contextWarning` on, else nil.
    public static func chip(_ head: SessionHead) -> ComposerChip {
        let controls = head.controls
        var chip = ComposerChip(model: controls.option(.model).flatMap(modelName), effort: controls.option(.effort)?.current?.name)
        if let option = controls.option(.mode), let current = option.current {
            let careful = option.choices.first { $0.access == .ask } ?? option.choices.first
            chip.isFullAccess = current.access == .full
            if current.value != careful?.value || chip.isFullAccess { chip.mode = current.name }
        }
        if let usage = head.usage, usage.size > 0 {
            let share = min(1, Double(usage.used) / Double(usage.size))
            if share >= contextWarning { chip.context = share }
        }
        return chip
    }

    /// A model that the agent does not offer any more has no name but its value.
    private static func modelName(_ option: SessionOption) -> String? {
        if let current = option.current { return current.name }
        guard case .text(let value) = option.value, !value.isEmpty else { return nil }
        return value
    }

    /// The context ring appears on the chip from this share of the window.
    public static let contextWarning = 0.8

    /// First match wins: a draft while a turn runs -> `.stop` (send queues, this stops); voice offered by the bridge,
    /// the computer online and text size below the accessibility sizes -> `.mic`; else `.none` (at accessibility sizes
    /// Dictate is in the plus menu).
    public static func accessory(hasDraft: Bool, turnRunning: Bool, canStop: Bool, voiceOffered: Bool, isOnline: Bool, largeText: Bool) -> ComposerAccessory {
        if hasDraft, turnRunning, canStop, isOnline { return .stop }
        return voiceOffered && isOnline && !largeText ? .mic : .none
    }

    /// What the composer says when voice input fails.
    public static func voiceSentence(_ failure: VoiceFailure) -> String {
        switch failure {
        case .permissionDenied: "Microphone access is off. Allow it in Settings."
        case .unavailable: "The microphone is not available right now."
        case .tooShort: "That was too short. Tap, speak, tap again."
        }
    }

    /// "Message Codex"; "Message" when the name is longer than 18 characters. While a request of the session is open:
    /// "Answer above, or write what to do next".
    public static func placeholder(agentName: String?, requestOpen: Bool = false) -> String {
        if requestOpen { return "Answer above, or write what to do next" }
        guard let agentName, !agentName.isEmpty, agentName.count <= 18 else { return "Message" }
        return "Message \(agentName)"
    }
}

/// What the composer's chip shows beside the agent's mark.
public struct ComposerChip: Equatable, Sendable {
    /// The model's name as the agent gives it, and the effort. Drawn when the chip has room for them.
    public var model: String?
    public var effort: String?
    /// The mode's name. Set only when the session is not in the agent's most careful mode.
    public var mode: String?
    /// The mode gives full access: the chip shows the warning triangle at every width.
    public var isFullAccess = false
    /// The used share of the context window, 0.8 to 1. Nil below that: no ring.
    public var context: Double?
    public init(model: String? = nil, effort: String? = nil) {
        self.model = model
        self.effort = effort
    }
}

/// What happens to an image picked on the phone before it is uploaded.
public enum ImagePlan: Equatable, Sendable {
    /// Send the bytes as they are.
    case keep
    /// Re-encode as JPEG with the long side at most `maxPixel`. The name gets the extension `.jpg`.
    case jpeg(maxPixel: Int, quality: Double)
}

/// How an image from the phone is made ready to send.
public enum ImageRules {
    public static let maxPixel = 2048
    public static let maxKeptBytes = 4 * 1024 * 1024
    public static let quality = 0.85
    /// Types every agent takes as they are.
    public static let keptTypes: Set<String> = ["image/jpeg", "image/png", "image/gif", "image/webp"]

    /// Rule: a JPEG, PNG, GIF or WebP whose long side is at most 2,048 px and whose size is at most 4 MiB is sent as it
    /// is (a screenshot stays sharp). Every other image (HEIC, larger, heavier) is re-encoded as JPEG with its long side
    /// at 2,048 px and quality 0.85. The bridge does not scale images, so this is the only place it happens.
    public static func plan(mimeType: String, width: Int, height: Int, bytes: Int) -> ImagePlan {
        let fits = max(width, height) <= maxPixel && bytes <= maxKeptBytes
        return fits && keptTypes.contains(mimeType.lowercased()) ? .keep : .jpeg(maxPixel: maxPixel, quality: quality)
    }
}

/// When the app asks for a rating.
public enum ReviewRules {
    public static let secondsInFront: Double = 600

    /// The App Store rating prompt is due once in the life of an installation: when it was never asked, the app has been
    /// in front for 600 s in total, and a run just finished without failure while its thread was on screen.
    public static func isDue(foregroundSeconds: Double, askedAt: Date?, runFinishedOnScreen: Bool) -> Bool {
        askedAt == nil && foregroundSeconds >= secondsInFront && runFinishedOnScreen
    }
}

/// Where voice input is.
public enum VoiceState: Equatable, Sendable {
    case idle
    case recording(since: Date)
    case transcribing
    /// The sentence to show under the composer for 4 s.
    case failed(String)
}

/// A thing attached to the draft.
public struct DraftAttachment: Sendable, Equatable, Identifiable {
    public var id: String
    public var kind: AttachmentKind
    public var name: String
    public var mimeType: String
    /// The bytes, for images and files picked on the phone. Mentions have none.
    public var data: Data?
    public var path: String?
    public init(id: String, kind: AttachmentKind, name: String, mimeType: String = "application/octet-stream", data: Data? = nil, path: String? = nil) {
        self.id = id
        self.kind = kind
        self.name = name
        self.mimeType = mimeType
        self.data = data
        self.path = path
    }
}

/// The composer of one session (or of New session). Text is saved as a draft 500 ms after the last change.
/// It reaches a computer only through the hooks below, which `ComputerStore.wire` sets.
@MainActor @Observable public final class ComposerModel {
    public var text = "" { didSet { textChanged() } }
    public package(set) var attachments: [DraftAttachment] = []
    public package(set) var trigger: ComposerTrigger?
    /// Results for the open picker: file paths for a mention, command names for a command.
    public package(set) var suggestions: [String] = []
    /// True while a file search for a mention is on its way.
    public package(set) var isSearching = false
    public package(set) var voice = VoiceState.idle
    /// A sentence under the composer, cleared on the next edit: "This message is too long."
    public package(set) var notice: String?
    package var onTextChange: @MainActor (String) -> Void = { _ in }
    /// File paths under the session's folder that match a query, for mentions.
    package var searchFiles: @MainActor (String) async -> [String] = { _ in [] }
    /// The commands the agent offers in this session.
    package var commands: @MainActor () -> [SlashCommand] = { [] }
    /// Sends a recording to the computer and returns its text.
    package var transcribe: @MainActor (RecordedAudio) async throws -> String = { _ in throw BridgeError(.transcriptionUnavailable) }
    package var recorder: (any VoiceRecorder)?
    package var now: @Sendable () -> Date = { Date() }
    package var sleep: @Sendable (Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) }
    /// When the outbox last took a message from this composer, for the send button's `stopGuard`.
    public package(set) var sentAt: Date?
    private var searchTask: Task<Void, Never>?

    public init(text: String = "") {
        self.text = text
        trigger = ComposerRules.trigger(in: text)
    }

    public var hasDraft: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty }

    /// The person picked a suggestion. A mention also records the file, so it is sent as a file reference.
    public func complete(with value: String) {
        guard let trigger else { return }
        if case .mention = trigger {
            if !attachments.contains(where: { $0.kind == .mention && $0.path == value }) {
                let name = value.split(separator: "/").last.map(String.init) ?? value
                attachments.append(DraftAttachment(id: "mention:\(value)", kind: .mention, name: name, path: value))
            }
            text = ComposerRules.completing(text, with: "@" + value)
        } else {
            text = ComposerRules.completing(text, with: "/" + value)
        }
    }

    /// Adds a photo or a file from the phone. Returns the sentence to show when it is refused. Rules: at most
    /// `ComposerRules.maxAttachments` from the phone per message; each at most `Outbox.maxAttachmentBytes`.
    @discardableResult public func attach(_ attachment: DraftAttachment) -> String? {
        if attachment.kind != .mention, attachments.count(where: { $0.kind != .mention }) >= ComposerRules.maxAttachments {
            return "A message can carry \(ComposerRules.maxAttachments) attachments."
        }
        if let data = attachment.data, data.count > Outbox.maxAttachmentBytes { return "\(attachment.name) is larger than 20 MB." }
        attachments.append(attachment)
        return nil
    }

    /// Removes one attachment from the draft.
    public func remove(attachment id: String) {
        attachments.removeAll { $0.id == id }
    }

    /// Empties the composer after a send and returns what was in it. A mention whose `@path` is no longer in the text is
    /// left out.
    public func take() -> (text: String, attachments: [DraftAttachment]) {
        let sent = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let kept = attachments.filter { $0.kind != .mention || sent.contains("@" + ($0.path ?? "")) }
        attachments = []
        text = ""
        return (sent, kept)
    }

    /// Puts a message back after the outbox refused it.
    public func restore(text: String, attachments: [DraftAttachment]) {
        self.attachments = attachments
        self.text = text
    }

    /// The microphone was tapped. Design 6.5.
    public func startVoice() async {
        if case .recording = voice { return }
        guard voice != .transcribing, let recorder else { return }
        do {
            try await recorder.start()
            voice = .recording(since: now())
        } catch let failure as VoiceFailure {
            voice = .failed(ComposerRules.voiceSentence(failure))
        } catch {
            voice = .failed(ComposerRules.voiceSentence(.unavailable))
        }
    }

    /// "Done" while recording: the recording goes to the computer and its text is appended to the draft after a space.
    public func finishVoice() async {
        guard case .recording = voice, let recorder else { return }
        do {
            let audio = try await recorder.stop()
            guard audio.seconds >= ComposerRules.minimumVoiceSeconds else {
                voice = .failed(ComposerRules.voiceSentence(.tooShort))
                return
            }
            voice = .transcribing
            let spoken = try await transcribe(audio).trimmingCharacters(in: .whitespacesAndNewlines)
            if !spoken.isEmpty { text += (text.isEmpty || text.last?.isWhitespace == true ? "" : " ") + spoken }
            voice = .idle
        } catch let failure as VoiceFailure {
            voice = .failed(ComposerRules.voiceSentence(failure))
        } catch let error as BridgeError {
            voice = .failed(Wording.failure(error).text)
        } catch {
            voice = .failed("The recording could not be turned into text.")
        }
    }

    /// "Cancel" while recording: nothing is sent anywhere.
    public func cancelVoice() async {
        await recorder?.cancel()
        voice = .idle
    }

    /// The composer left the screen: a recording that nobody can see or end stops, and nothing is sent.
    public func left() async { if case .recording = voice { await cancelVoice() } }

    private func textChanged() {
        trigger = ComposerRules.trigger(in: text)
        notice = text.utf8.count > ComposerRules.maxTextBytes ? "This message is too long." : nil
        searchTask?.cancel()
        isSearching = false
        switch trigger {
        case nil:
            suggestions = []
        case .command(let query)?:
            suggestions = commands().map(\.name).filter { $0.hasPrefix(query) }
        case .mention(let query)?:
            // The search goes out after a pause in typing; an answer for an older query is dropped.
            isSearching = true
            searchTask = Task { [weak self] in
                await self?.sleep(ComposerRules.mentionDelay)
                guard let self, !Task.isCancelled, self.trigger == .mention(query: query) else { return }
                let found = await self.searchFiles(query)
                guard !Task.isCancelled, self.trigger == .mention(query: query) else { return }
                self.suggestions = Array(found.prefix(ComposerRules.mentionResults))
                self.isSearching = false
            }
        }
        onTextChange(text)
    }
}
