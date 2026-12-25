import ClawdexKit
import SwiftUI

/// Web servers on the computer that can be opened in Safari, and a field for another local address.
/// UI spec: 6.21 Web preview.
struct PreviewSheet: View {
    let store: ComputerStore
    var body: some View {
        List(store.previews) { preview in Text(preview.name) }
            .accessibilityIdentifier(AccessID.previewSheet)
            .task { await store.findPreviews() }
    }
}
