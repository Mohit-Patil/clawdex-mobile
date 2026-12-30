import ClawdexKit
import SwiftUI

extension View {
    /// The sign of work in progress on a word or a bar (UI spec 3 Motion): the view at 55% opacity, and a band of full
    /// opacity one third as wide crosses it from the leading to the trailing edge in 1.6 s, linear, for ever. With
    /// Reduce Motion, and when `isActive` is false, the view is drawn as it is.
    func cxShimmer(_ isActive: Bool = true) -> some View { modifier(Shimmer(isActive: isActive)) }
}

/// Draws `cxShimmer`.
struct Shimmer: ViewModifier {
    var isActive = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        if isActive, !reduceMotion {
            content.opacity(0.55).overlay {
                // Where the band is follows from the clock, so a row that is drawn again does not start over.
                TimelineView(.animation) { time in
                    let phase = time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: Motion.shimmer) / Motion.shimmer
                    content.mask {
                        GeometryReader { space in
                            Rectangle().frame(width: space.size.width / 3).offset(x: space.size.width * (phase * 4 - 1) / 3)
                        }
                    }
                }
                .accessibilityHidden(true)
            }
        } else {
            content
        }
    }
}
