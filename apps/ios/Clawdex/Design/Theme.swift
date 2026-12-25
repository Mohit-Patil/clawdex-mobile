import ClawdexKit
import SwiftUI

extension Color {
    init(_ value: RGBA) {
        self.init(red: value.red, green: value.green, blue: value.blue, opacity: value.alpha)
    }
}

/// The colour roles as SwiftUI colours: `cx.textPrimary`, `cx.bgCard`. Views name a role, never a hex value.
@dynamicMemberLookup struct Cx: Equatable {
    let palette: Palette
    subscript(dynamicMember keyPath: KeyPath<Palette, RGBA>) -> Color { Color(palette[keyPath: keyPath]) }
}

private struct CxKey: EnvironmentKey {
    static let defaultValue = Cx(palette: .resolve(dark: true))
}

extension EnvironmentValues {
    var cx: Cx {
        get { self[CxKey.self] }
        set { self[CxKey.self] = newValue }
    }
}

/// Resolves the palette from the system's appearance and Increase Contrast, and applies the person's choice.
private struct ThemeModifier: ViewModifier {
    let appearance: Appearance
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast

    func body(content: Content) -> some View {
        let dark = appearance == .system ? scheme == .dark : appearance == .dark
        let cx = Cx(palette: .resolve(dark: dark, increasedContrast: contrast == .increased))
        content
            .environment(\.cx, cx)
            .tint(cx.accent)
            .preferredColorScheme(appearance == .system ? nil : (dark ? .dark : .light))
    }
}

extension View {
    func cxTheme(_ appearance: Appearance) -> some View { modifier(ThemeModifier(appearance: appearance)) }

    /// Liquid Glass for things that float over content; a card with a hairline when Reduce Transparency is on.
    func cxGlass<S: Shape>(in shape: S, interactive: Bool = false) -> some View { modifier(GlassModifier(shape: shape, interactive: interactive)) }
}

private struct GlassModifier<S: Shape>: ViewModifier {
    let shape: S
    let interactive: Bool
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.cx) private var cx

    func body(content: Content) -> some View {
        if reduceTransparency {
            content.background(cx.bgCard, in: shape).overlay(shape.stroke(cx.border, lineWidth: 0.5))
        } else {
            content.glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        }
    }
}
