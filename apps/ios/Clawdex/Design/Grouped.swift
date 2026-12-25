import ClawdexKit
import SwiftUI

// The parts of grouped screens and of small sheets (UI spec 5.13).

/// The card of a grouped screen: rows on `bgCard`, radius 22, 16 from the sides (UI spec 5.13).
struct GroupedCard<Content: View>: View {
    @ViewBuilder var content: Content
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(spacing: 0) { content }
            .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
            .padding(.horizontal, Space.page)
    }
}

/// The words over a card of a grouped screen.
struct GroupTitle: View {
    let text: String
    @Environment(\.cx) private var cx
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(CxFont.labelStrong).foregroundStyle(cx.textMuted)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 30).padding(.top, 22).padding(.bottom, Space.x8)
            .accessibilityAddTraits(.isHeader)
    }
}

/// The explanation under a card of a grouped screen.
struct GroupFooter: View {
    let text: String
    @Environment(\.cx) private var cx
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(CxFont.label).foregroundStyle(cx.textMuted)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 30).padding(.top, Space.x8)
    }
}

/// The hairline between two rows of a card. It starts where the text of rows with a tile starts.
struct RowLine: View {
    var inset: CGFloat = 56
    @Environment(\.cx) private var cx
    var body: some View { cx.separator.frame(height: 0.5).padding(.leading, inset).accessibilityHidden(true) }
}

/// The 30 pt tile with a symbol at the start of a row.
struct SymbolTile: View {
    let symbol: String
    @Environment(\.cx) private var cx

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 18))
            .foregroundStyle(cx.textSecondary)
            .frame(width: 30, height: 30)
            .background(cx.bgRaised, in: .rect(cornerRadius: Radius.tile(side: 30)))
            .accessibilityHidden(true)
    }
}

/// A row with a tile, a label and any control at its end. At accessibility sizes the control moves under the label.
struct ControlRow<Control: View>: View {
    var symbol: String?
    let title: String
    @ViewBuilder var control: Control
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        HStack(spacing: Space.x12) {
            if let symbol { SymbolTile(symbol: symbol) }
            let layout = largeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x4)) : AnyLayout(HStackLayout(spacing: Space.x8))
            layout {
                Text(title).font(CxFont.row).foregroundStyle(cx.textPrimary).frame(maxWidth: .infinity, alignment: .leading).layoutPriority(1)
                control
            }
        }
        .padding(.vertical, Space.x8)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .contentShape(.rect)
    }
}

/// One row of a grouped card: icon tile, label, optional second line, optional value, optional chevron.
struct GroupedRow: View {
    var symbol: String?
    let title: String
    var subtitle: String?
    /// Draws the second line in mono on one line (a path).
    var subtitleIsCode = false
    var value: String?
    /// Draws the value in mono (addresses, versions).
    var valueIsCode = false
    var chevron = false
    /// The last known values of something that cannot be asked now.
    var muted = false
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        HStack(spacing: Space.x12) {
            if let symbol { SymbolTile(symbol: symbol) }
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(title).font(CxFont.row).foregroundStyle(muted ? cx.textMuted : cx.textPrimary)
                if let subtitle {
                    if subtitleIsCode {
                        Text(subtitle).cxMonoSmall().foregroundStyle(cx.textMuted).lineLimit(1).truncationMode(.middle)
                    } else {
                        Text(subtitle).font(CxFont.label).foregroundStyle(cx.textMuted)
                    }
                }
                if largeText { valueText }
            }
            Spacer(minLength: Space.x8)
            if !largeText { valueText.layoutPriority(1) }
            if chevron { Chevron() }
        }
        .padding(.vertical, Space.x8)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var valueText: some View {
        if let value {
            if valueIsCode { Text(value).cxMonoSmall().foregroundStyle(cx.textMuted) } else { Text(value).font(CxFont.row).foregroundStyle(cx.textMuted) }
        }
    }
}

/// The mark of a row that opens another screen.
struct Chevron: View {
    @Environment(\.cx) private var cx
    var body: some View { Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true) }
}

/// A line of text that is a button: 44 high, in the accent colour.
struct TextButtonStyle: ButtonStyle {
    @Environment(\.cx) private var cx
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(CxFont.row).foregroundStyle(enabled ? cx.accent : cx.textFaint)
            .frame(maxWidth: .infinity, minHeight: 44).contentShape(.rect).opacity(configuration.isPressed ? 0.7 : 1)
    }
}

/// The frame of a small sheet: a title, Close, and content that scrolls.
struct SmallSheet<Content: View>: View {
    let title: String
    let id: String
    /// False while something runs that must not be left alone.
    var canClose = true
    @ViewBuilder var content: Content
    @Environment(\.cx) private var cx
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: Space.x16) { content }.padding(.vertical, Space.x16)
            }
            .scrollBounceBehavior(.basedOnSize)
            .accessibilityIdentifier(id)
            .background(cx.bgSheet)
            .navigationTitle(title)
            .toolbarTitleDisplayMode(.inline)
            .toolbar { if canClose { ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } } } }
        }
        .interactiveDismissDisabled(!canClose)
        .presentationDetents([.medium, .large])
    }
}

/// The app's pages outside the app. `openURL` opens them.
enum AppLink {
    static let privacy = URL(string: "https://mohit-patil.github.io/clawdex-mobile/privacy/")
    static let terms = URL(string: "https://mohit-patil.github.io/clawdex-mobile/terms/")
    static let support = URL(string: "https://mohit-patil.github.io/clawdex-mobile/support/")
    /// Clawdex in the Settings app, and its notifications page there.
    static let settings = URL(string: "app-settings:")
    static let notificationSettings = URL(string: "app-settings:notifications")
}
