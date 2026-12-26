import ClawdexKit
import SwiftUI

// The parts of the composer that a thread and New session share, and the two that come and go with what is being
// written. UI spec: 5.10 Composer ("Plus button", "Attachment strip", "Suggestions").

/// The plus menu of New session: Photo library, Camera, File, "Mention a file", "Saved prompts" and, when the microphone is
/// not drawn, "Record a voice message". What is picked goes into `composer`. A thread has `AttachSheet`.
struct AttachMenu<Label: View>: View {
    let composer: ComposerModel
    /// The session whose composer takes a saved prompt.
    var session: SessionRef?
    /// The agent takes pictures (`SessionAbilities.images`).
    var takesImages = true
    /// "Record a voice message". Nil leaves the entry out.
    var record: (() -> Void)?
    /// "Saved prompts" where there is no session yet. Nil: the prompts open over the thread.
    var openPrompts: (() -> Void)?
    /// An attachment was refused, with the sentence to show.
    var onRefusal: (String) -> Void = { _ in }
    @ViewBuilder var label: () -> Label
    @Environment(AppModel.self) private var model
    @State private var source: AttachmentSource?

    var body: some View {
        let isFull = composer.attachments.count(where: { $0.kind != .mention }) >= ComposerRules.maxAttachments
        Menu {
            if takesImages {
                Button("Photo library", systemImage: "photo.on.rectangle") { source = .photos }.disabled(isFull)
                Button("Camera", systemImage: "camera") { source = .camera }.disabled(isFull)
            }
            Button("File", systemImage: "folder") { source = .files }.disabled(isFull)
            Button("Mention a file", systemImage: "at") {
                composer.text += (composer.text.isEmpty || composer.text.last?.isWhitespace == true ? "" : " ") + "@"
            }
            Button("Saved prompts", systemImage: "bookmark") { if let openPrompts { openPrompts() } else { model.router.present(.prompts(insertInto: session)) } }
            if let record { Button("Record a voice message", systemImage: "mic", action: record) }
        } label: {
            label()
        }
        .menuOrder(.fixed)
        .attachmentPicker($source, onPick: { picked in
            for attachment in picked { if let refusal = composer.attach(attachment) { onRefusal(refusal) } }
        }, onFailure: onRefusal)
    }
}

/// What the plus button of a thread opens: the newest photos in a row, then Camera, Photo library, File, "Mention a file",
/// "Saved prompts" and, when the computer can turn speech into text, "Record a voice message".
struct AttachSheet: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    @State private var source: AttachmentSource?
    @State private var refusal: String?

    var body: some View {
        let composer = feed.composer, takesImages = feed.head.can.images
        let room = ComposerRules.maxAttachments - composer.attachments.count(where: { $0.kind != .mention })
        ScrollView {
            VStack(spacing: Space.x16) {
                if let refusal { Text(refusal).font(CxFont.label).foregroundStyle(cx.failed).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Space.x20) }
                #if canImport(PhotosUI) && canImport(UIKit)
                if takesImages, room > 0 { PhotoStrip(limit: room, onPick: attach, onFailure: { refusal = $0 }) }
                #endif
                VStack(spacing: 0) {
                    if takesImages {
                        entry("Camera", "camera", isOff: room <= 0) { source = .camera }
                        entry("Photo library", "photo.on.rectangle", isOff: room <= 0) { source = .photos }
                    }
                    entry("File", "folder", isOff: room <= 0) { source = .files }
                    entry("Mention a file", "at") {
                        composer.text += (composer.text.isEmpty || composer.text.last?.isWhitespace == true ? "" : " ") + "@"
                        dismiss()
                    }
                    entry("Saved prompts", "bookmark") { model.router.show(.prompts(insertInto: feed.ref)) }
                    if model.computer(feed.ref.computer)?.has(.voice) == true, feed.isOnline {
                        entry("Record a voice message", "mic") {
                            dismiss()
                            Task { await composer.startVoice() }
                        }
                    }
                }
            }
            .padding(.vertical, Space.x24)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(cx.bgSheet)
        .accessibilityIdentifier(AccessID.attachSheet)
        .attachmentPicker($source, onPick: attach, onFailure: { refusal = $0 })
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func entry(_ title: String, _ symbol: String, isOff: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.x14) {
                Image(systemName: symbol).font(.system(size: 19)).foregroundStyle(cx.textPrimary).frame(width: 40, height: 40).background(cx.bgRaised, in: .circle)
                Text(title).font(CxFont.body).foregroundStyle(cx.textPrimary)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, Space.x20)
            .frame(minHeight: 54)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(isOff)
        .opacity(isOff ? 0.4 : 1)
    }

    /// The sheet closes once something was taken. What cannot be taken is said here.
    private func attach(_ picked: [DraftAttachment]) {
        for attachment in picked { if let sentence = feed.composer.attach(attachment) { refusal = sentence } }
        if refusal == nil { dismiss() }
    }
}

/// The attachments of a draft, inside the pill above the text. Draws nothing without attachments. A mentioned file is in the text.
struct AttachmentStrip: View {
    let composer: ComposerModel

    var body: some View {
        let shown = composer.attachments.filter { $0.kind != .mention }
        if !shown.isEmpty {
            ScrollView(.horizontal) {
                HStack(spacing: Space.x8) {
                    ForEach(shown) { file in AttachmentChip(file: file) { composer.remove(attachment: file.id) } }
                }
            }
            .scrollIndicators(.hidden)
        }
    }
}

private struct AttachmentChip: View {
    let file: DraftAttachment
    let remove: () -> Void
    @Environment(\.cx) private var cx
    @State private var picture: Image?

    var body: some View {
        content
            .overlay(alignment: .topTrailing) {
                Button(action: remove) {
                    Image(systemName: "xmark.circle.fill").font(.system(size: 18)).foregroundStyle(cx.textSecondary).background(cx.bgCard, in: .circle)
                        .frame(width: 44, height: 44, alignment: .topTrailing).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Remove \(file.name)")
            }
            .task(id: file.id) {
                if file.kind == .image, let data = file.data { picture = await PlatformImage.decode(data, maxPixel: 168) }
            }
    }

    @ViewBuilder private var content: some View {
        if file.kind == .image {
            ZStack {
                if let picture { picture.resizable().scaledToFill() } else { Image(systemName: "photo").font(.system(size: 20)).foregroundStyle(cx.textMuted) }
            }
            .frame(width: 56, height: 56)
            .background(cx.bgRaised)
            .clipShape(.rect(cornerRadius: Radius.box - 2))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Image \(file.name)")
        } else {
            HStack(spacing: Space.x6) {
                Image(systemName: "doc.text").font(CxFont.label).accessibilityHidden(true)
                CappedWidth(limit: 160) { Text(file.name).font(CxFont.label).lineLimit(1).truncationMode(.middle) }
            }
            .foregroundStyle(cx.textSecondary)
            .padding(.leading, Space.x12)
            .padding(.trailing, Space.x24)
            .frame(minHeight: 32)
            .background(cx.bgRaised, in: .capsule)
            .frame(minHeight: 44)
        }
    }
}

/// One view at its own width, but never wider than `limit`, whatever the space around it is.
struct CappedWidth: Layout {
    let limit: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let width = min(limit, view.sizeThatFits(.unspecified).width)
        return CGSize(width: width, height: view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// The list that floats above the composer while a mention or a command is being typed. Draws nothing otherwise.
struct SuggestionList: View {
    let composer: ComposerModel
    /// The agent's commands, for the hint and the detail of a command row.
    var commands: [SlashCommand] = []
    /// The row that the arrow keys of a keyboard chose.
    var chosen: Int?
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .caption) private var row: CGFloat = 44

    var body: some View {
        // A command without a match shows nothing: "/" also starts a path.
        if let trigger = composer.trigger, isMention(trigger) || !composer.suggestions.isEmpty {
            ScrollViewReader { reader in
                ScrollView {
                    VStack(spacing: 0) {
                        if composer.suggestions.isEmpty {
                            HStack(spacing: Space.x8) {
                                if composer.isSearching { CxRing().frame(width: 14, height: 14) }
                                Text(composer.isSearching ? "Searching files…" : "No matching files.").font(CxFont.label).foregroundStyle(cx.textMuted)
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, Space.x14)
                            .frame(height: height)
                        }
                        ForEach(Array(composer.suggestions.enumerated()), id: \.element) { index, value in
                            Button { composer.complete(with: value) } label: { line(value, isMention: isMention(trigger)) }
                                .buttonStyle(.plain)
                                .background(index == chosen ? cx.bgRaised : .clear)
                                .accessibilityAddTraits(index == chosen ? .isSelected : [])
                                .id(value)
                        }
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
                .onChange(of: chosen) { if let chosen, composer.suggestions.indices.contains(chosen) { reader.scrollTo(composer.suggestions[chosen]) } }
            }
            .frame(height: height * CGFloat(min(5, max(1, composer.suggestions.count))))
            .background(cx.bgCard)
            .clipShape(.rect(cornerRadius: Radius.card))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).stroke(cx.border, lineWidth: 0.5))
            .onChange(of: composer.suggestions.count) { _, count in
                if count > 0 { Announce.say(Wording.count(count, "suggestion")) }
            }
        }
    }

    private var height: CGFloat { max(44, row) }
    private func isMention(_ trigger: ComposerTrigger) -> Bool { if case .mention = trigger { true } else { false } }

    private func line(_ value: String, isMention: Bool) -> some View {
        HStack(spacing: Space.x8) {
            if isMention {
                Image(systemName: value.hasSuffix("/") ? "folder" : "doc.text").font(CxFont.body).foregroundStyle(cx.textMuted).accessibilityHidden(true)
                Text(value).cxMonoSmall().foregroundStyle(cx.textPrimary).truncationMode(.head).accessibilityLabel(Text(verbatim: Wording.spokenPath(value)))
            } else {
                let command = commands.first { $0.name == value }
                Text("/\(value)").cxMonoSmall().foregroundStyle(cx.textPrimary).layoutPriority(1)
                Text([command?.hint, command?.detail].compactMap { $0 }.joined(separator: "  ")).font(CxFont.label).foregroundStyle(cx.textMuted)
            }
            Spacer(minLength: 0)
        }
        .lineLimit(1)
        .padding(.horizontal, Space.x14)
        .frame(height: height)
        .contentShape(.rect)
    }
}
