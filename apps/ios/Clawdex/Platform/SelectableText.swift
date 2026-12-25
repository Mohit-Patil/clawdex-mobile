import ClawdexKit
import SwiftUI

/// Read-only text in which a range can be selected, for the "Select text" sheet. UI spec: 6.24 Select text.
/// Why not SwiftUI alone: `Text.textSelection(.enabled)` copies the whole text and offers no range handles.
/// The platform piece adds a read-only `UITextView` branch in this file behind `#if canImport(UIKit) && !LINUX_TYPECHECK`;
/// this body is the other branch.
struct SelectableText: View {
    let text: String
    /// True draws the text in the mono face (code, command output).
    var isCode = false

    var body: some View {
        ScrollView {
            Group {
                if isCode { Text(text).cxCode() } else { Text(text).font(CxFont.body) }
            }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.page)
        }
    }
}
