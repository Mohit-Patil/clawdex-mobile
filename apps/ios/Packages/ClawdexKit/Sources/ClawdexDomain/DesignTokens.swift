import Foundation

// Design tokens as data, so the contrast rules can be tested on Linux. The app turns `RGBA` into `Color` in one place
// (Design/Theme.swift) and views name a role, never a hex value.

/// A colour as sRGB components from 0 to 1. Views turn it into a `Color`.
public struct RGBA: Sendable, Hashable {
    public var red: Double, green: Double, blue: Double, alpha: Double
    public init(_ hex: UInt32, alpha: Double = 1) {
        red = Double((hex >> 16) & 0xFF) / 255
        green = Double((hex >> 8) & 0xFF) / 255
        blue = Double(hex & 0xFF) / 255
        self.alpha = alpha
    }
    /// This colour drawn over an opaque background.
    public func over(_ background: RGBA) -> RGBA {
        var result = background
        result.red = red * alpha + background.red * (1 - alpha)
        result.green = green * alpha + background.green * (1 - alpha)
        result.blue = blue * alpha + background.blue * (1 - alpha)
        result.alpha = 1
        return result
    }
    /// WCAG relative luminance of an opaque colour.
    public var luminance: Double {
        func channel(_ value: Double) -> Double { value <= 0.03928 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4) }
        return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
    }
    /// WCAG contrast ratio, 1 to 21, of this colour as text on `background`.
    public func contrast(on background: RGBA) -> Double {
        let a = over(background).luminance, b = background.luminance
        return (max(a, b) + 0.05) / (min(a, b) + 0.05)
    }
}

/// Every colour role of the app. Text roles reach 4.5:1 on every surface they are used on; `textFaint` is for graphics only.
public struct Palette: Sendable, Equatable {
    // Surfaces
    public var bgScreen, bgGrouped, bgCard, bgRaised, bgSunken, bgSheet, bgSelected: RGBA
    public var separator, border, controlOutline, scrim: RGBA
    // Text and action
    public var textPrimary, textSecondary, textMuted, textFaint, accent, prominent, onProminent: RGBA
    // Status: the only hues. `running` is steel, not a hue.
    public var attention, attentionFill, running, done, doneFill, failed, failedFill: RGBA
    // Diff
    public var diffAddBg, diffAddBar, diffAddWord, diffDelBg, diffDelBar, diffDelWord: RGBA
    // Syntax
    public var synPlain, synComment, synKeyword, synString, synNumber, synType, synFunction, synPunct: RGBA

    /// The one place colours are defined. Four variants: dark or light, each with an Increase Contrast version.
    public static func resolve(dark: Bool, increasedContrast: Bool = false) -> Palette {
        let white = { (alpha: Double) in RGBA(0xFFFFFF, alpha: alpha) }
        let navy = { (alpha: Double) in RGBA(0x102030, alpha: alpha) }
        var p = dark
            ? Palette(
                bgScreen: RGBA(0x000000), bgGrouped: RGBA(0x000000), bgCard: RGBA(0x15171C), bgRaised: RGBA(0x1F2228), bgSunken: RGBA(0x0B0C0F),
                bgSheet: RGBA(0x111317), bgSelected: RGBA(0x262A31), separator: white(0.09), border: white(0.13), controlOutline: RGBA(0x7A828F),
                scrim: RGBA(0x000000, alpha: 0.55),
                textPrimary: RGBA(0xF3F4F8), textSecondary: RGBA(0xC9CFDA), textMuted: RGBA(0x959CA9), textFaint: RGBA(0x666D79), accent: RGBA(0xB5BDCC),
                prominent: RGBA(0xF3F4F8), onProminent: RGBA(0x000000),
                attention: RGBA(0xF7D27E), attentionFill: RGBA(0xF7D27E, alpha: 0.14), running: RGBA(0xC2C9D8), done: RGBA(0x34C759),
                doneFill: RGBA(0x34C759, alpha: 0.15), failed: RGBA(0xFF6B63), failedFill: RGBA(0xFF6B63, alpha: 0.17),
                diffAddBg: RGBA(0x0C2616), diffAddBar: RGBA(0x34C759), diffAddWord: RGBA(0x34C759, alpha: 0.30),
                diffDelBg: RGBA(0x2E1315), diffDelBar: RGBA(0xFF6B63), diffDelWord: RGBA(0xFF6B63, alpha: 0.30),
                synPlain: RGBA(0xE4E8EF), synComment: RGBA(0x8891A0), synKeyword: RGBA(0xA9B8FF), synString: RGBA(0x8FDCA4), synNumber: RGBA(0xF7D27E),
                synType: RGBA(0x7FD6E8), synFunction: RGBA(0xF4AE96), synPunct: RGBA(0x959CA9))
            : Palette(
                bgScreen: RGBA(0xFBFCFE), bgGrouped: RGBA(0xEEF2F6), bgCard: RGBA(0xFFFFFF), bgRaised: RGBA(0xE9EEF4), bgSunken: RGBA(0xF2F5F9),
                bgSheet: RGBA(0xF6F8FB), bgSelected: RGBA(0xDDE7F0), separator: navy(0.10), border: navy(0.14), controlOutline: RGBA(0x71829A),
                scrim: navy(0.28),
                textPrimary: RGBA(0x102030), textSecondary: RGBA(0x33475E), textMuted: RGBA(0x54667C), textFaint: RGBA(0x7B8BA0), accent: RGBA(0x384F6A),
                prominent: RGBA(0x102030), onProminent: RGBA(0xFFFFFF),
                attention: RGBA(0x8A5000), attentionFill: RGBA(0x8A5000, alpha: 0.13), running: RGBA(0x384F6A), done: RGBA(0x0A6E43),
                doneFill: RGBA(0x0A6E43, alpha: 0.13), failed: RGBA(0xC4281C), failedFill: RGBA(0xC4281C, alpha: 0.10),
                diffAddBg: RGBA(0xE3F5E9), diffAddBar: RGBA(0x1E9E52), diffAddWord: RGBA(0x1E9E52, alpha: 0.24),
                diffDelBg: RGBA(0xFCE7E5), diffDelBar: RGBA(0xD5382B), diffDelWord: RGBA(0xD5382B, alpha: 0.22),
                synPlain: RGBA(0x102030), synComment: RGBA(0x586A80), synKeyword: RGBA(0x3B4BC2), synString: RGBA(0x17693C), synNumber: RGBA(0x8A5000),
                synType: RGBA(0x0A6C80), synFunction: RGBA(0xA8432A), synPunct: RGBA(0x54667C))
        if increasedContrast {
            p.textSecondary = RGBA(dark ? 0xE1E5EC : 0x1E3247)
            p.textMuted = RGBA(dark ? 0xB6BCC8 : 0x3A4C62)
            p.textFaint = RGBA(dark ? 0x8C93A0 : 0x5B6C82)
            p.controlOutline = RGBA(dark ? 0xA3ABB8 : 0x54667C)
            p.accent = RGBA(dark ? 0xD2D8E3 : 0x25384F)
            p.running = p.accent
            p.attention = RGBA(dark ? 0xF7D27E : 0x6E3F00)
            p.done = RGBA(dark ? 0x4BD86E : 0x075C37)
            p.failed = RGBA(dark ? 0xFF8F88 : 0xA01B12)
            p.separator = dark ? white(0.24) : navy(0.26)
            p.border = dark ? white(0.34) : navy(0.38)
        }
        return p
    }
}

/// The 4 pt grid. Use a named step; do not write other numbers for gaps and padding.
public enum Space {
    public static let x2: Double = 2, x4: Double = 4, x6: Double = 6, x8: Double = 8, x10: Double = 10, x12: Double = 12
    public static let x14: Double = 14, x16: Double = 16, x20: Double = 20, x24: Double = 24, x32: Double = 32
    /// Side margin of pages and lists.
    public static let page: Double = 16
    /// Side inset of floating bars: dock, composer, cards above the composer.
    public static let floating: Double = 12
}

/// Corner radii. All corners are continuous.
public enum Radius {
    public static let badge: Double = 4.5, inline: Double = 6, box: Double = 12, field: Double = 14, choice: Double = 15
    public static let card: Double = 18, bubble: Double = 19, errorCard: Double = 20, group: Double = 22, ask: Double = 24
    public static let pane: Double = 28, sheet: Double = 38, pairingCard: Double = 40
    /// Agent and icon tiles: 0.28 of the side.
    public static func tile(side: Double) -> Double { side * 0.28 }
}

/// Durations in seconds. No bounce anywhere; nothing moves unless state changed.
public enum Motion {
    public static let press = 0.12, swap = 0.2, fold = 0.2, cardIn = 0.25, cardOut = 0.15, bannerIn = 0.2, bannerOut = 0.15
    public static let sectionMove = 0.3, ringTurn = 1.1, shimmer = 1.6, copiedMark = 1.2
    /// Connection trouble is shown only after this long; recovery at once.
    public static let troubleDelay = 0.8
    /// An approval card ignores taps for this long after it arrives.
    public static let approvalGuard = 0.4
    /// The screen takes streamed text at most this often.
    public static let streamInterval = 1.0 / 30
}
