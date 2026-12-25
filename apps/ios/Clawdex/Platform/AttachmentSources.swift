import ClawdexKit
import SwiftUI

/// Where an attachment from the phone comes from: the composer's plus menu offers one entry per case.
enum AttachmentSource: String, CaseIterable, Identifiable {
    case photos, camera, files
    var id: String { rawValue }
}

extension View {
    /// Presents the system's picker for `source` while it is not nil and sets it back to nil when the picker closes.
    /// What was picked arrives as `DraftAttachment`s with their bytes: files as they are; images through
    /// `ImageRules.plan` (kept, or re-encoded as JPEG). A pick that cannot be read calls `onFailure` with the sentence to show.
    /// Why not SwiftUI alone: camera capture exists only in UIKit, and the photo and file pickers are not in the Linux
    /// stub. The platform piece adds those branches in this file behind `#if canImport(PhotosUI)`; this body presents nothing.
    func attachmentPicker(_ source: Binding<AttachmentSource?>, onPick: @escaping ([DraftAttachment]) -> Void,
                          onFailure: @escaping (String) -> Void = { _ in }) -> some View {
        self
    }
}
