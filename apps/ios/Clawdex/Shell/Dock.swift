import ClawdexKit
import SwiftUI

/// The floating dock: a glass capsule with three labelled tabs and a separate glass circle for New session.
/// It does not scale with text size; every item offers the Large Content Viewer. VoiceOver reads it as a tab bar.
/// UI spec: 5.14 Dock.
struct Dock: View {
    /// The width of the window, for the width of a tab (`ShellLayout.dockTabWidth`).
    let width: CGFloat
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Namespace private var glass

    var body: some View {
        GlassEffectContainer(spacing: 12) {
            HStack(spacing: 12) {
                HStack(spacing: 0) {
                    item(.sessions, "Sessions", image: Image(systemName: model.router.tab == .sessions ? "text.bubble.fill" : "text.bubble"), dot: model.home.somethingNeedsYou, id: AccessID.dockSessions)
                    item(.computers, "Computers", image: Image(systemName: "desktopcomputer"), dot: model.home.computerTrouble, id: AccessID.dockComputers)
                    item(.settings, "Settings", image: Image(systemName: model.router.tab == .settings ? "gearshape.fill" : "gearshape"), dot: false, id: AccessID.dockSettings)
                }
                .padding(4)
                .cxGlass(in: Capsule())
                .glassEffectID("tabs", in: glass)
                .accessibilityElement(children: .contain)
                .accessibilityAddTraits(.isTabBar)

                Spacer(minLength: 0)

                Button { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) } label: {
                    Image(systemName: "plus").font(.system(size: 26, weight: .medium)).frame(width: 62, height: 62)
                }
                .buttonStyle(.plain)
                .foregroundStyle(cx.textPrimary)
                .cxGlass(in: Circle(), interactive: true)
                .glassEffectID("new", in: glass)
                .accessibilityLabel("New session")
                .accessibilityIdentifier(AccessID.dockNew)
                .accessibilityShowsLargeContentViewer { Label("New session", systemImage: "plus") }
            }
        }
        .padding(.horizontal, 21)
        .dynamicTypeSize(.large)
    }

    private func item(_ tab: RootTab, _ title: String, image: Image, dot: Bool, id: String) -> some View {
        let selected = model.router.tab == tab
        return Button { model.select(tab) } label: {
            VStack(spacing: 2) {
                image
                    .font(.system(size: 24))
                    .overlay(alignment: .topTrailing) {
                        if dot { Circle().fill(cx.attention).frame(width: 8, height: 8).offset(x: 5, y: -3) }
                    }
                Text(title).font(CxFont.dock)
            }
            .frame(width: ShellLayout.dockTabWidth(window: width), height: 54)
            .foregroundStyle(selected ? cx.textPrimary : cx.textMuted)
            .background(selected ? cx.textPrimary.opacity(0.11) : Color.clear, in: .capsule)
            .contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(title))
        .accessibilityValue(dot ? (tab == .sessions ? "Something needs you" : "Needs attention") : "")
        .accessibilityAddTraits(selected ? [.isSelected] : [])
        .accessibilityIdentifier(id)
        .accessibilityShowsLargeContentViewer { Label { Text(title) } icon: { image } }
    }
}

extension View {
    /// Puts the dock under a screen. Only in the phone arrangement; panes have the sidebar's foot bar instead.
    /// While home's search field has the keyboard the bar is empty, so the list keeps the keyboard's inset and its
    /// last rows can be scrolled above the keyboard.
    func dockBar() -> some View { modifier(DockBar()) }
}

private struct DockBar: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.shellLayout) private var layout
    @State private var width: CGFloat = 402

    func body(content: Content) -> some View {
        if layout == .phone {
            content
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
                .safeAreaBar(edge: .bottom) {
                    if !model.router.searchFocused { Dock(width: width).padding(.bottom, 4) }
                }
        } else {
            content
        }
    }
}

/// The foot of the sidebar in panes: Computers and Settings, which the dock holds on a phone. Same identifiers as the
/// dock's tabs, so a test reaches a tab the same way in every arrangement.
struct SidebarFoot: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x8) {
            item(.computers, "Computers", symbol: "desktopcomputer", dot: model.home.computerTrouble, id: AccessID.dockComputers)
            item(.settings, "Settings", symbol: "gearshape", dot: false, id: AccessID.dockSettings)
        }
        .padding(.horizontal, Space.x12)
        .padding(.vertical, Space.x8)
    }

    private func item(_ tab: RootTab, _ title: String, symbol: String, dot: Bool, id: String) -> some View {
        let selected = model.router.tab == tab
        return Button { model.select(tab) } label: {
            HStack(spacing: Space.x6) {
                Image(systemName: symbol)
                Text(title).font(CxFont.labelStrong)
                if dot { Circle().fill(cx.attention).frame(width: 8, height: 8) }
            }
            .frame(maxWidth: .infinity, minHeight: 44)
            .foregroundStyle(selected ? cx.textPrimary : cx.textSecondary)
            .background(selected ? cx.textPrimary.opacity(0.11) : Color.clear, in: .capsule)
            .contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .accessibilityValue(dot ? "Needs attention" : "")
        .accessibilityAddTraits(selected ? [.isSelected] : [])
        .accessibilityIdentifier(id)
    }
}
