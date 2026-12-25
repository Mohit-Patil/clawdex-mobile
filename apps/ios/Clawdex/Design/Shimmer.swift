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

    func body(content: Content) -> some View {
        // Seam body. The rows piece draws the band; this leaves the view as it is.
        content
    }
}
