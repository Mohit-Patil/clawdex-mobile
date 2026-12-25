import ClawdexKit
import SwiftUI

/// The scrolling list of a thread. The only view that knows how rows are laid out, kept at the newest row and windowed.
/// UI spec: 6.2 "Scrolling". Design: decision I5 and 2.2. The rules are `TimelineColumn`, the list itself is
/// `TimelineCollection`.
struct TimelineList: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.shellLayout) private var layout
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var list = TimelineListState()

    var body: some View {
        let look = TimelineLook(model: model, cx: cx, layout: layout, textSize: textSize)
        GeometryReader { space in
            TimelineCollection(rows: feed.rows, feed: feed, insets: space.safeAreaInsets, look: look, list: list).ignoresSafeArea()
        }
        // A message that was sent brings the list back to its end, wherever the person had scrolled to.
        .onChange(of: feed.sends) { list.goToEnd() }
        .overlay(alignment: .bottom) {
            if !list.isPinned { LatestButton { list.goToEnd() }.padding(.bottom, Space.x8 - LatestButton.margin) }
        }
    }
}

/// "Scroll to latest". The whole 44 points are the button's label, and the glass is only drawn behind it: glass that reacts to touch
/// around a button takes part in who gets the tap.
private struct LatestButton: View {
    /// What the touch area is larger than the circle on each side.
    static let margin = 2.0
    let action: () -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        Button(action: action) {
            Image(systemName: "chevron.down").font(.system(size: 17, weight: .semibold)).foregroundStyle(cx.textPrimary)
                .frame(width: 40, height: 40)
                .background { Color.clear.cxGlass(in: Circle()).allowsHitTesting(false) }
                .padding(Self.margin)
                .contentShape(.rect)
        }
        .buttonStyle(LatestButtonStyle())
        .accessibilityLabel("Scroll to latest")
        .accessibilityIdentifier(AccessID.threadLatest)
    }
}

private struct LatestButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.7 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: Motion.press), value: configuration.isPressed)
    }
}
