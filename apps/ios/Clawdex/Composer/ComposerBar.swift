import ClawdexKit
import SwiftUI

/// The composer of a thread: the plus button and the glass pill with text, agent chip, mic and send. The plus menu,
/// the attachment strip and the suggestion list are the views of `ComposerParts.swift`.
/// UI spec: 5.10 Composer. Rules: `ComposerRules` in the package.
struct ComposerBar: View {
    let feed: SessionFeed
    /// Whether the field has the keyboard, for the screen around it.
    var focus: FocusState<Bool>.Binding?
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @Namespace private var glass
    /// The pill's width; 0 until it was measured.
    @State private var width: CGFloat = 0
    /// The send whose stop guard is over (`ComposerRules.stopGuard`).
    @State private var guarded: Date?
    /// A sentence under the pill that leaves after 4 s: a refusal or a voice failure.
    @State private var note: String?
    /// The suggestion that the arrow keys chose.
    @State private var chosen: Int?
    @State private var isListHidden = false
    @State private var stops = 0

    var body: some View {
        let composer = feed.composer, store = model.computer(feed.ref.computer)
        let accessory = ComposerRules.accessory(hasDraft: composer.hasDraft, turnRunning: feed.turnRunning, canStop: feed.head.can.stop,
                                                voiceOffered: offersVoice, isOnline: feed.isOnline, largeText: largeText)
        VStack(alignment: .leading, spacing: Space.x8) {
            if !isListHidden { SuggestionList(composer: composer, commands: feed.head.commands, chosen: chosen) }
            GlassEffectContainer(spacing: Space.x8) {
                HStack(alignment: .bottom, spacing: Space.x8) {
                    AttachMenu(composer: composer, session: feed.ref, takesImages: feed.head.can.images,
                               record: offersVoice && feed.isOnline && accessory != .mic && !isRecording ? { Task { await composer.startVoice() } } : nil,
                               onRefusal: { note = $0 }) {
                        Image(systemName: "plus").font(.system(size: 22)).foregroundStyle(cx.textPrimary).frame(width: 48, height: 48).contentShape(.circle)
                    }
                    .buttonStyle(.plain)
                    .cxGlass(in: Circle(), interactive: true)
                    .glassEffectID("plus", in: glass)
                    .accessibilityLabel("Add")
                    HStack(alignment: .bottom, spacing: 0) {
                        if isRecording || composer.voice == .transcribing {
                            VoiceLine(composer: composer)
                        } else {
                            field(composer, agent: store?.agent(feed.summary.agentID)?.name)
                            AgentChip(feed: feed, agent: store?.agent(feed.summary.agentID), width: width).padding(.leading, Space.x6)
                            accessoryButton(accessory)
                            sendButton
                        }
                    }
                    .padding(.leading, Space.x16)
                    .padding(.trailing, 2)
                    .frame(minHeight: 48)
                    .cxGlass(in: RoundedRectangle(cornerRadius: Radius.ask, style: .continuous))
                    .glassEffectID("pill", in: glass)
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
                }
            }
            if let sentence = composer.notice ?? note {
                Text(sentence).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, Space.x16)
            }
        }
        .sensoryFeedback(.impact(weight: .light), trigger: feed.sends)
        .sensoryFeedback(.impact(weight: .medium), trigger: stops)
        .onChange(of: composer.voice) { _, voice in if case .failed(let sentence) = voice { note = sentence } }
        .onChange(of: composer.text) {
            isListHidden = false
            chosen = nil
        }
        .task(id: note) {
            guard note != nil else { return }
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { note = nil }
        }
        .onDisappear { Task { await composer.left() } }
        .task(id: composer.sentAt) {
            await model.env.sleep(ComposerRules.stopGuard)
            if !Task.isCancelled { guarded = composer.sentAt }
        }
    }

    private var offersVoice: Bool { model.computer(feed.ref.computer)?.has(.voice) ?? false }
    private var isRecording: Bool { if case .recording = feed.composer.voice { true } else { false } }

    // MARK: - The text

    private func field(_ composer: ComposerModel, agent: String?) -> some View {
        @Bindable var composer = composer
        return VStack(alignment: .leading, spacing: 0) {
            AttachmentStrip(composer: composer).padding(.top, Space.x10)
            TextField(text: $composer.text, axis: .vertical) {
                Text(ComposerRules.placeholder(agentName: agent, requestOpen: !feed.openRequests.isEmpty)).foregroundStyle(cx.textMuted)
            }
            .lineLimit(1...(largeText ? ComposerRules.maxLinesLargeText : ComposerRules.maxLines))
            .font(CxFont.body)
            .foregroundStyle(cx.textPrimary)
            .autocorrectionDisabled(false)
            .textInputAutocapitalization(.sentences)
            .modifier(Focus(binding: focus))
            .onKeyPress(.downArrow) { move(1) }
            .onKeyPress(.upArrow) { move(-1) }
            .onKeyPress(.return) {
                guard let chosen, composer.suggestions.indices.contains(chosen) else { return .ignored }
                composer.complete(with: composer.suggestions[chosen])
                return .handled
            }
            .onKeyPress(.escape) {
                guard composer.trigger != nil, !isListHidden else { return .ignored }
                isListHidden = true
                return .handled
            }
            .padding(.vertical, 13)
            .accessibilityIdentifier(AccessID.composerField)
        }
        .frame(maxWidth: .infinity)
        // The chip and the buttons give way before the text does.
        .layoutPriority(1)
    }

    private func move(_ step: Int) -> KeyPress.Result {
        let count = feed.composer.suggestions.count
        guard feed.composer.trigger != nil, count > 0, !isListHidden else { return .ignored }
        chosen = chosen.map { min(count - 1, max(0, $0 + step)) } ?? (step > 0 ? 0 : count - 1)
        return .handled
    }

    // MARK: - The buttons

    @ViewBuilder private func accessoryButton(_ accessory: ComposerAccessory) -> some View {
        switch accessory {
        case .none: EmptyView()
        case .mic:
            Button { Task { await feed.composer.startVoice() } } label: { CircleGlyph(symbol: "mic", size: 21, fill: .clear, glyph: cx.textSecondary) }
                .buttonStyle(.plain)
                .accessibilityLabel("Record a voice message")
        case .stop:
            Button(action: stop) { CircleGlyph(symbol: "stop.fill", size: 15, fill: .clear, glyph: cx.textPrimary) }
                .buttonStyle(.plain)
                .keyboardShortcut(".", modifiers: .command)
                .accessibilityLabel("Stop")
        }
    }

    @ViewBuilder private var sendButton: some View {
        let composer = feed.composer
        let state = ComposerRules.button(hasDraft: composer.hasDraft, turnRunning: feed.turnRunning, isOnline: feed.isOnline,
                                         canSend: feed.head.can.send && composer.notice == nil, canStop: feed.head.can.stop,
                                         sinceSend: composer.sentAt == guarded ? nil : 0)
        let button = Button { if state == .stop { stop() } else { send(.auto) } } label: {
            switch state {
            case .disabled: CircleGlyph(symbol: "arrow.up", size: 17, fill: cx.bgRaised, glyph: cx.textFaint)
            case .send: CircleGlyph(symbol: "arrow.up", size: 17, fill: cx.prominent, glyph: cx.onProminent)
            case .queue: CircleGlyph(symbol: "clock", size: 17, fill: cx.bgRaised, glyph: cx.textPrimary)
            case .stop: CircleGlyph(symbol: "stop.fill", size: 15, fill: cx.bgRaised, glyph: cx.textPrimary).overlay { CxRing().frame(width: 40, height: 40) }
            }
        }
        .buttonStyle(.plain)
        .disabled(state == .disabled)
        .keyboardShortcut(state == .stop ? KeyEquivalent(".") : .return, modifiers: .command)
        .accessibilityLabel(state == .stop ? "Stop" : state == .queue ? "Queue message" : "Send")
        .accessibilityIdentifier(AccessID.composerSend)
        if state == .send, feed.turnRunning, feed.head.can.steer {
            button.contextMenu {
                Button("Send now", systemImage: "arrow.up") { send(.steer) }
                Button("Queue", systemImage: "clock") { send(.queue) }
            }
        } else {
            button
        }
    }

    private func send(_ intent: SendIntent) { Task { note = await feed.send(intent) } }

    private func stop() {
        stops += 1
        Task { note = await feed.stop() }
    }
}

/// Attaches the field to the screen's focus when the screen asked for it.
private struct Focus: ViewModifier {
    let binding: FocusState<Bool>.Binding?
    func body(content: Content) -> some View {
        if let binding { content.focused(binding) } else { content }
    }
}

/// A glyph in a 34 circle, 44 × 48 to the finger.
private struct CircleGlyph: View {
    let symbol: String
    let size: CGFloat
    let fill: Color
    let glyph: Color
    var body: some View {
        Image(systemName: symbol).font(.system(size: size, weight: .semibold)).foregroundStyle(glyph)
            .frame(width: 34, height: 34).background(fill, in: .circle)
            .frame(width: 44, height: 48).contentShape(.rect)
    }
}

/// The agent's mark with what matters about the session's settings; opens the options.
private struct AgentChip: View {
    let feed: SessionFeed
    let agent: Agent?
    /// The width of the pill around it.
    let width: CGFloat
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        let chip = ComposerRules.chip(feed.head)
        let name = agent?.name ?? "The agent"
        let model = [chip.model, chip.effort].compactMap { $0 }.joined(separator: " · ")
        let isWide = width >= 480 && !largeText
        Button { self.model.router.present(.options(feed.ref)) } label: {
            HStack(spacing: Space.x4) {
                AgentMark(badge: AgentBadge(iconKey: agent?.iconKey ?? "generic", name: name), side: 16).foregroundStyle(cx.textPrimary).accessibilityIgnoresInvertColors()
                if chip.isFullAccess { Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 12)).foregroundStyle(cx.attention) }
                if let mode = chip.mode, !largeText, !chip.isFullAccess || width >= 340 {
                    CappedWidth(limit: isWide ? 96 : 72) { Text(mode).font(CxFont.caption).fontWeight(.medium).foregroundStyle(cx.textSecondary).lineLimit(1) }
                }
                // By the text and not by the field's height: the name takes width from the field, which would then wrap and hide the name again.
                if isWide, !model.isEmpty, feed.composer.text.count < 40, !feed.composer.text.contains("\n") {
                    CappedWidth(limit: 180) { Text(model).font(CxFont.caption).foregroundStyle(cx.textSecondary).lineLimit(1).truncationMode(.middle) }
                }
                if let share = chip.context {
                    ZStack {
                        Circle().stroke(cx.border, lineWidth: 2)
                        Circle().trim(from: 0, to: share).stroke(share >= 0.95 ? cx.failed : cx.attention, style: StrokeStyle(lineWidth: 2, lineCap: .round)).rotationEffect(.degrees(-90))
                    }
                    .frame(width: 12, height: 12).padding(1)
                }
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 12)).foregroundStyle(cx.textMuted)
            }
            .padding(.horizontal, Space.x8)
            .frame(height: 32)
            .background(cx.bgRaised.opacity(0.6), in: .capsule)
            .frame(minWidth: 44)
            // A frame with only a least width also takes that width when there is little room, and its content lies over the microphone.
            .fixedSize(horizontal: true, vertical: false)
            .frame(height: 48)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Options for \(name)")
        .accessibilityValue([chip.model, chip.effort, chip.mode, chip.context.map { "context \(Int($0 * 100))% used" }].compactMap { $0 }.joined(separator: ", "))
    }
}

/// The pill while a voice message is recorded or turned into text.
private struct VoiceLine: View {
    let composer: ComposerModel
    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: 0) {
            if case .recording(let since) = composer.voice {
                HStack(spacing: Space.x8) {
                    TimelineView(.periodic(from: .now, by: 0.25)) { time in
                        HStack(spacing: Space.x8) {
                            // The bars fill one after the other, once a second.
                            let part = time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1)
                            Image(systemName: "waveform", variableValue: reduceMotion ? 1 : part + 0.25).font(.system(size: 18)).foregroundStyle(cx.accent).accessibilityHidden(true)
                            Text(Wording.recording(model.env.now().timeIntervalSince(since))).cxMonoSmall().monospacedDigit().foregroundStyle(cx.textPrimary)
                        }
                    }
                    Text("Listening…").font(CxFont.body).foregroundStyle(cx.textMuted).lineLimit(1)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: Space.x8)
                Button { Task { await composer.cancelVoice() } } label: { CircleGlyph(symbol: "xmark", size: 17, fill: .clear, glyph: cx.textSecondary) }
                    .accessibilityLabel("Cancel")
                Button { Task { await composer.finishVoice() } } label: { CircleGlyph(symbol: "checkmark", size: 17, fill: cx.prominent, glyph: cx.onProminent) }
                    .accessibilityLabel("Done")
            } else {
                HStack(spacing: Space.x8) {
                    CxRing().frame(width: 16, height: 16)
                    Text("Transcribing…").font(CxFont.body).foregroundStyle(cx.textMuted)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
            }
        }
        .buttonStyle(.plain)
        .frame(minHeight: 48)
    }
}
