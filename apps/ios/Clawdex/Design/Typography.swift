import ClawdexKit
import SwiftUI

/// The type roles of the UI spec (2.2 Type). Every role scales with Dynamic Type; only the dock label is fixed.
enum CxFont {
    static let screenTitle = Font.system(.title2, design: .default, weight: .bold) // 22
    static let cardTitle = Font.system(.title3, design: .default, weight: .semibold) // 20
    static let headline = Font.system(.headline) // 17 semibold
    static let body = Font.system(.callout) // 16, with 2 pt line spacing in prose
    static let row = Font.system(.callout) // 16
    static let rowStrong = Font.system(.callout, design: .default, weight: .semibold)
    static let choice = Font.system(.subheadline, design: .default, weight: .medium) // 15
    static let choiceStrong = Font.system(.subheadline, design: .default, weight: .semibold)
    static let label = Font.system(.footnote) // 13
    static let labelStrong = Font.system(.footnote, design: .default, weight: .semibold)
    static let caption = Font.system(.caption) // 12
    static let micro = Font.system(.caption2, design: .default, weight: .semibold) // 11
    static let dock = Font.system(size: 10, weight: .semibold) // fixed
}

/// A size that is not an Apple text style, scaled relative to one.
private struct ScaledFont: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let weight: Font.Weight
    private let design: Font.Design

    init(size: CGFloat, relativeTo style: Font.TextStyle, weight: Font.Weight, design: Font.Design) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: style)
        self.weight = weight
        self.design = design
    }

    func body(content: Content) -> some View { content.font(.system(size: size, weight: weight, design: design)) }
}

/// The three mono roles. "Code size" in Settings moves them by -1, 0, +1 or +2 pt on top of Dynamic Type.
private struct MonoFont: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let weight: Font.Weight
    @Environment(AppModel.self) private var model

    init(size: CGFloat, relativeTo style: Font.TextStyle, weight: Font.Weight) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: style)
        self.weight = weight
    }

    func body(content: Content) -> some View {
        content.font(.system(size: size + model.settings.value.codeSize.pointOffset, weight: weight, design: .monospaced))
    }
}

extension View {
    /// Hero, 26 bold: the first-run headline.
    func cxHero() -> some View { modifier(ScaledFont(size: 26, relativeTo: .title, weight: .bold, design: .default)) }
    /// Detail, 14: step rows, fold header, small buttons, card explanations.
    func cxDetail(_ weight: Font.Weight = .regular) -> some View { modifier(ScaledFont(size: 14, relativeTo: .subheadline, weight: weight, design: .default)) }
    /// Code, 13 mono: code blocks, commands.
    func cxCode(_ weight: Font.Weight = .regular) -> some View { modifier(MonoFont(size: 13, relativeTo: .footnote, weight: weight)) }
    /// Mono small, 12: diff lines, paths, project names, counts, timers.
    func cxMonoSmall(_ weight: Font.Weight = .regular) -> some View { modifier(MonoFont(size: 12, relativeTo: .caption, weight: weight)) }
    /// Mono micro, 11: line numbers, hunk headers.
    func cxMonoMicro() -> some View { modifier(MonoFont(size: 11, relativeTo: .caption2, weight: .regular)) }
}

extension EnvironmentValues {
    /// True at the accessibility text sizes, where rows and cards change shape (UI spec 4 Accessibility).
    var isLargeText: Bool {
        // The Linux stub types this value as Any; on Apple's SDK it is a plain DynamicTypeSize.
        (dynamicTypeSize as? DynamicTypeSize)?.isAccessibilitySize ?? false
    }
}
