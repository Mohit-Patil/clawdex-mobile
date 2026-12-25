import ClawdexKit
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// Read-only text in which a range can be selected, for the "Select text" sheet. UI spec: 6.24 Select text.
/// Why not SwiftUI alone: `Text.textSelection(.enabled)` copies the whole text and offers no range handles.
struct SelectableText: View {
    let text: String
    /// True draws the text in the mono face (code, command output).
    var isCode = false
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        #if canImport(UIKit)
        TextPane(text: text, codeOffset: isCode ? model.settings.value.codeSize.pointOffset : nil, colour: cx.textPrimary, tint: cx.accent)
        #else
        ScrollView {
            Group {
                if isCode { Text(text).cxCode() } else { Text(text).font(CxFont.body) }
            }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.page)
        }
        #endif
    }
}

#if canImport(UIKit)
/// A text view that scrolls, wraps and selects, and never edits.
private struct TextPane: UIViewRepresentable {
    let text: String
    /// Nil: prose. Else the mono face, moved by the "Code size" setting.
    let codeOffset: Double?
    let colour: Color
    let tint: Color

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.isSelectable = true
        view.backgroundColor = .clear
        view.alwaysBounceVertical = true
        view.adjustsFontForContentSizeCategory = true
        view.textContainerInset = UIEdgeInsets(top: Space.page, left: Space.page, bottom: Space.page, right: Space.page)
        view.textContainer.lineFragmentPadding = 0
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        // Writing the text again would drop the selection.
        if view.text != text { view.text = text }
        let font = codeOffset.map { UIFontMetrics(forTextStyle: .footnote).scaledFont(for: .monospacedSystemFont(ofSize: 13 + $0, weight: .regular)) }
            ?? UIFont.preferredFont(forTextStyle: .callout)
        if view.font != font { view.font = font }
        view.textColor = UIColor(colour)
        view.tintColor = UIColor(tint)
    }
}
#endif
