import ClawdexKit
import SwiftUI

// Shared parts. Every screen builds from these, so a metric is written once. Sizes are points at the Large text size.

/// An agent's mark in the current text colour, or its two letters.
struct AgentMark: View {
    let badge: AgentBadge
    var side: CGFloat

    var body: some View {
        if let mark = badge.mark {
            Image("Agents/\(mark)").resizable().scaledToFit().frame(width: side, height: side)
        } else {
            Text(badge.monogram).font(.system(size: side * 0.62, weight: .semibold, design: .monospaced))
        }
    }
}

/// The agent's tile in rows and headers.
struct AgentTile: View {
    let badge: AgentBadge
    var side: CGFloat = 32
    var stale = false
    @ScaledMetric(relativeTo: .callout) private var scale: CGFloat = 1
    @Environment(\.cx) private var cx

    var body: some View {
        let size = side * min(scale, 1.4)
        RoundedRectangle(cornerRadius: Radius.tile(side: size), style: .continuous)
            .fill(cx.bgRaised)
            .frame(width: size, height: size)
            .overlay { AgentMark(badge: badge, side: size * 0.58).foregroundStyle(cx.textSecondary) }
            .opacity(stale ? 0.5 : 1)
            .accessibilityHidden(true)
    }
}

/// The status slot at the right end of a session row: glyph and word, or the ring and a timer.
struct StatusLabel: View {
    let slot: StatusSlot
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .footnote) private var ring: CGFloat = 13

    var body: some View {
        HStack(spacing: 4) {
            switch slot {
            case .approve: Label("Approve", systemImage: "exclamationmark.shield.fill")
            case .answer: Label("Answer", systemImage: "questionmark.bubble.fill")
            case .running(let since):
                CxRing().frame(width: ring, height: ring)
                TimelineView(.periodic(from: since, by: 1)) { _ in
                    Text(Wording.duration(model.env.now().timeIntervalSince(since))).cxMonoSmall(.medium).monospacedDigit()
                }
            case .done: Label("Done", systemImage: "checkmark.circle.fill")
            case .failed: Label("Failed", systemImage: "exclamationmark.circle.fill")
            case .queued: Label("Queued", systemImage: "clock")
            case .quiet(let at):
                Text(Wording.age(of: at, now: model.env.now(), calendar: model.env.calendar)).fontWeight(.regular).monospacedDigit()
            case .stale(let at):
                // A saved row: the sign for "not checked" and the row's own age, never a status that may be out of date.
                Image(systemName: "wifi.slash").accessibilityLabel("Saved copy")
                Text(Wording.age(of: at, now: model.env.now(), calendar: model.env.calendar)).fontWeight(.regular).monospacedDigit()
            }
        }
        .labelStyle(.titleAndIcon)
        .font(CxFont.labelStrong)
        .imageScale(.small)
        .foregroundStyle(tint)
        // A status is one word and a glyph: it never breaks, whatever the text size.
        .lineLimit(1)
        .fixedSize()
    }

    private var tint: Color {
        switch slot {
        case .approve, .answer, .queued: cx.attention
        case .running: cx.running
        case .done: cx.done
        case .failed: cx.failed
        case .quiet, .stale: cx.textMuted
        }
    }
}

enum CxButtonKind { case primary, secondary, destructive }

/// The 50 pt capsule button. One primary per screen. `small` is the 34 pt version used inside cards.
struct CxButtonStyle: ButtonStyle {
    var kind = CxButtonKind.primary
    var small = false
    @Environment(\.cx) private var cx
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(small ? .system(.subheadline, design: .default, weight: .semibold) : CxFont.rowStrong)
            .padding(.horizontal, small ? 14 : 20)
            .frame(maxWidth: small ? nil : .infinity, minHeight: small ? 34 : 50)
            .foregroundStyle(enabled ? foreground : cx.textFaint)
            .background(enabled ? background : cx.bgRaised, in: .capsule)
            .contentShape(.rect)
            .opacity(configuration.isPressed ? 0.7 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: Motion.press), value: configuration.isPressed)
    }

    private var foreground: Color {
        switch kind {
        case .primary: cx.onProminent
        case .secondary: cx.textPrimary
        case .destructive: cx.failed
        }
    }

    private var background: Color {
        switch kind {
        case .primary: cx.prominent
        case .secondary: cx.bgRaised
        case .destructive: cx.failedFill
        }
    }
}

/// A 20 pt pill: "6.0.3 available", "Code read", "Sample".
struct Pill: View {
    enum Tone { case attention, done, failed, neutral }
    let text: String
    var tone = Tone.neutral
    @Environment(\.cx) private var cx

    var body: some View {
        Text(text)
            .font(CxFont.micro)
            .padding(.horizontal, 8)
            .frame(minHeight: 20)
            .foregroundStyle(foreground)
            .background(background, in: .capsule)
    }

    private var foreground: Color {
        switch tone {
        case .attention: cx.attention
        case .done: cx.done
        case .failed: cx.failed
        case .neutral: cx.textSecondary
        }
    }

    private var background: Color {
        switch tone {
        case .attention: cx.attentionFill
        case .done: cx.doneFill
        case .failed: cx.failedFill
        case .neutral: cx.bgRaised
        }
    }
}

/// The 16 pt letter badge of a changed file: M, A, D or R.
struct LetterBadge: View {
    let change: FileChangeKind
    @Environment(\.cx) private var cx

    var body: some View {
        Text(letter)
            .font(.system(size: 10, weight: .bold, design: .monospaced))
            .frame(width: 16, height: 16)
            .foregroundStyle(change == .add ? cx.done : change == .delete ? cx.failed : cx.textSecondary)
            .background(change == .add ? cx.doneFill : change == .delete ? cx.failedFill : cx.bgRaised, in: .rect(cornerRadius: Radius.badge))
            .accessibilityLabel(Text(word))
    }

    private var letter: String {
        switch change {
        case .modify: "M"
        case .add: "A"
        case .delete: "D"
        case .rename: "R"
        }
    }

    private var word: String {
        switch change {
        case .modify: "Modified"
        case .add: "Added"
        case .delete: "Deleted"
        case .rename: "Renamed"
        }
    }
}

/// The centred message of an empty or failed screen: the C mark, a title, one sentence and at most two buttons.
struct EmptyState<Actions: View>: View {
    let title: String
    let message: String
    @ViewBuilder var actions: Actions
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(spacing: Space.x12) {
            ClawdexMark().fill(cx.textFaint).frame(width: 48, height: 48).accessibilityHidden(true)
            Text(title).font(CxFont.headline).foregroundStyle(cx.textPrimary)
            Text(message).font(CxFont.label).foregroundStyle(cx.textMuted).multilineTextAlignment(.center)
            actions.padding(.top, Space.x4)
        }
        .padding(.horizontal, Space.x32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A banner: on home a card at the top of the list, in a thread a glass bar above the composer.
struct BannerView: View {
    let symbol: String
    var tone = Pill.Tone.attention
    let title: String
    let text: String
    var button: String?
    var action: () -> Void = {}
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(alignment: .top, spacing: Space.x10) {
            Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(tone == .done ? cx.done : tone == .failed ? cx.failed : cx.attention).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(title).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary)
                Text(text).font(CxFont.label).foregroundStyle(cx.textSecondary)
            }
            Spacer(minLength: 0)
            if let button { Button(button, action: action).buttonStyle(CxButtonStyle(kind: .secondary, small: true)) }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.x14)
        .accessibilityElement(children: .combine)
    }
}

/// A section header of a list: "Needs you 2".
struct SectionHeader: View {
    let title: String
    var count: Int?
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x6) {
            Text(title).font(CxFont.labelStrong)
            if let count { Text("\(count)").font(CxFont.label).monospacedDigit() }
            Spacer(minLength: 0)
        }
        .foregroundStyle(cx.textMuted)
        .padding(.top, Space.x16)
        .padding(.bottom, Space.x6)
        .padding(.horizontal, Space.page)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

extension View {
    /// The surface of a card that floats over a screen: `bgCard` and a hairline, so it has an edge in light mode too.
    func cxCard(radius: CGFloat = Radius.ask) -> some View { modifier(CardSurface(radius: radius)) }
    /// The background of a list or a form that fills a screen: the screen's own colour, not the system's grouped grey.
    func cxScreenList() -> some View { modifier(ScreenList()) }
}

private struct CardSurface: ViewModifier {
    let radius: CGFloat
    @Environment(\.cx) private var cx

    func body(content: Content) -> some View {
        content
            .background(cx.bgCard, in: .rect(cornerRadius: radius))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).stroke(cx.border, lineWidth: 0.5))
    }
}

private struct ScreenList: ViewModifier {
    @Environment(\.cx) private var cx

    func body(content: Content) -> some View {
        content.scrollContentBackground(.hidden).background(cx.bgScreen)
    }
}

/// The header of a root screen: the C mark and the name at the leading edge, the screen's buttons at the trailing
/// edge, no glass behind it. It is a bar of the screen's own content: a leading item of the navigation bar is too
/// narrow for the name and draws the mark alone.
struct RootHeader<Buttons: View>: View {
    let title: String
    var sample = false
    @ViewBuilder var buttons: Buttons
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x10) {
            ClawdexMark().fill(cx.textPrimary).frame(width: 25, height: 25).accessibilityHidden(true)
            Text(title).font(CxFont.screenTitle).foregroundStyle(cx.textPrimary).lineLimit(1).accessibilityAddTraits(.isHeader)
            if sample { Pill(text: "Sample") }
            Spacer(minLength: Space.x8)
            buttons
        }
        .padding(.horizontal, Space.page)
        .frame(minHeight: 44)
    }
}

extension View {
    /// Puts the root header over a root screen and hides the navigation bar there. Pushed screens keep the system's bar.
    func rootHeader<Buttons: View>(_ title: String, sample: Bool = false, @ViewBuilder buttons: () -> Buttons = { EmptyView() }) -> some View {
        safeAreaBar(edge: .top) { RootHeader(title: title, sample: sample, buttons: buttons) }
            .toolbarVisibility(.hidden, for: .navigationBar)
    }
}

/// An 18 pt tag: "Generated", "Binary", "Renamed", "Large", "remote", "Start with".
struct Tag: View {
    let text: String
    @Environment(\.cx) private var cx

    var body: some View {
        Text(text)
            .font(.system(.caption2, design: .default, weight: .medium))
            .padding(.horizontal, Space.x6)
            .frame(minHeight: 18)
            .foregroundStyle(cx.textMuted)
            .background(cx.bgRaised, in: .rect(cornerRadius: Radius.inline))
    }
}

/// Added and removed line counts: `+24 −9`. A side that is zero is left out. Reads "24 added, 9 removed".
struct CountPair: View {
    let additions: Int
    let deletions: Int
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x6) {
            if additions > 0 { Text("+\(additions)").foregroundStyle(cx.done) }
            if deletions > 0 { Text("\u{2212}\(deletions)").foregroundStyle(cx.failed) }
        }
        .cxMonoSmall()
        .monospacedDigit()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(additions) added, \(deletions) removed"))
    }
}

/// A sunken box for a command, a raw message or output, with an optional copy button (UI spec 5.5).
struct MonoBox: View {
    let text: String
    var copyable = false
    /// Lines shown before the box scrolls; nil shows everything.
    var maxLines: Int?
    @Environment(\.cx) private var cx
    @State private var copied = false

    var body: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            Text(text).cxCode().foregroundStyle(cx.textPrimary).lineLimit(maxLines).frame(maxWidth: .infinity, alignment: .leading)
            if copyable {
                Button {
                    Clipboard.copy(text)
                    copied = true
                } label: {
                    Image(systemName: copied ? "checkmark" : "doc.on.doc").font(.system(size: 15)).frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
                .foregroundStyle(cx.textMuted)
                .accessibilityLabel(copied ? "Copied" : "Copy")
                .sensoryFeedback(.impact(weight: .light), trigger: copied)
                .task(id: copied) {
                    guard copied else { return }
                    try? await Task.sleep(for: .seconds(Motion.copiedMark))
                    copied = false
                }
            }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.x12)
        .background(cx.bgSunken, in: .rect(cornerRadius: Radius.box))
        .overlay(RoundedRectangle(cornerRadius: Radius.box, style: .continuous).stroke(cx.border, lineWidth: 0.5))
    }
}

/// A bar that stands for text that has not arrived (UI spec 5.15). `fraction` is its share of the width.
struct Skeleton: View {
    var fraction: CGFloat = 0.6
    var height: CGFloat = 14
    @Environment(\.cx) private var cx

    var body: some View {
        GeometryReader { proxy in
            Capsule().fill(cx.bgRaised).frame(width: proxy.size.width * fraction, height: height)
        }
        .frame(height: height)
        .accessibilityHidden(true)
    }
}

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

/// One row of a grouped card: icon tile, label, optional second line, optional value, optional chevron.
struct GroupedRow: View {
    var symbol: String?
    let title: String
    var subtitle: String?
    var value: String?
    /// Draws the value in mono (addresses, versions).
    var valueIsCode = false
    var chevron = false
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x12) {
            if let symbol {
                Image(systemName: symbol)
                    .font(.system(size: 18))
                    .foregroundStyle(cx.textSecondary)
                    .frame(width: 30, height: 30)
                    .background(cx.bgRaised, in: .rect(cornerRadius: Radius.tile(side: 30)))
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(title).font(CxFont.row).foregroundStyle(cx.textPrimary)
                if let subtitle { Text(subtitle).font(CxFont.label).foregroundStyle(cx.textMuted) }
            }
            Spacer(minLength: Space.x8)
            if let value {
                if valueIsCode { Text(value).cxMonoSmall().foregroundStyle(cx.textMuted) } else { Text(value).font(CxFont.row).foregroundStyle(cx.textMuted) }
            }
            if chevron { Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true) }
        }
        .padding(.vertical, Space.x8)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// A text field: 46 high, radius 14, `bgRaised`; an error shows as a red outline and a line under it (UI spec 5.5).
struct CxTextField: View {
    let placeholder: String
    @Binding var text: String
    var secure = false
    var error: String?
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            Group {
                if secure { SecureField(placeholder, text: $text) } else { TextField(placeholder, text: $text) }
            }
            .font(CxFont.body)
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 46)
            .background(cx.bgRaised, in: .rect(cornerRadius: Radius.field))
            .overlay(RoundedRectangle(cornerRadius: Radius.field, style: .continuous).stroke(error == nil ? Color.clear : cx.failed, lineWidth: 1.5))
            if let error { Text(error).font(CxFont.label).foregroundStyle(cx.failed) }
        }
    }
}

/// A radio or check mark, 22 pt: a circle (one answer, "viewed") or a rounded square (several answers).
struct CheckCircle: View {
    let isOn: Bool
    var square = false
    /// The "viewed" mark fills with `done`; a chosen answer with `prominent`.
    var done = false
    @Environment(\.cx) private var cx

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: square ? Radius.inline : 11, style: .continuous)
        ZStack {
            if isOn {
                shape.fill(done ? cx.done : cx.prominent)
                Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).foregroundStyle(done ? Color.white : cx.onProminent)
            } else {
                shape.stroke(cx.controlOutline, lineWidth: 1.5)
            }
        }
        .frame(width: 22, height: 22)
        .accessibilityHidden(true)
    }
}
