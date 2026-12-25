import ClawdexKit
import SwiftUI

// The parts of the composer that a thread and New session share, and the two that come and go with what is being
// written. UI spec: 5.10 Composer ("Plus button", "Attachment strip", "Suggestions").

/// The composer's plus menu around the button that opens it: Photo library, Camera, File, "Mention a file", "Saved
/// prompts" and, whenever voice is offered and the microphone is not drawn in the pill, "Record a voice message". What
/// is picked goes into `composer`.
struct AttachMenu<Label: View>: View {
    let composer: ComposerModel
    @ViewBuilder var label: () -> Label

    var body: some View {
        // Seam body. The composer parts piece adds the other entries and the pickers (`attachmentPicker`).
        Menu {
            Button("Mention a file", systemImage: "at") { composer.text += "@" }
        } label: {
            label()
        }
    }
}

/// The attachments of a draft, inside the pill above the text. Draws nothing without attachments.
struct AttachmentStrip: View {
    let composer: ComposerModel

    var body: some View {
        // Seam body. The composer parts piece draws thumbnails, file capsules and their remove buttons.
        if !composer.attachments.isEmpty {
            Text(Wording.count(composer.attachments.count, "attachment")).cxDetail()
        }
    }
}

/// The list that floats above the composer while a mention or a command is being typed. Draws nothing otherwise.
struct SuggestionList: View {
    let composer: ComposerModel

    var body: some View {
        // Seam body. The composer parts piece draws the rows, the search in progress and "No matching files."
        EmptyView()
    }
}
