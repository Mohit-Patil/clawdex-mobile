import ClawdexKit
import SwiftUI

/// The floating dock: a glass capsule with three labelled tabs and a separate glass circle for New session.
/// It does not scale with text size; every item offers the Large Content Viewer. VoiceOver reads it as a tab bar.
struct Dock: View {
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
                .keyboardShortcut("n", modifiers: .command)
            }
        }
        .padding(.horizontal, 21)
        .dynamicTypeSize(.large)
        .sensoryFeedback(.selection, trigger: model.router.tab)
    }

    private func item(_ tab: RootTab, _ title: String, image: Image, dot: Bool, id: String) -> some View {
        let selected = model.router.tab == tab
        return Button {
            model.router.select(tab, onlyComputer: model.computers.count == 1 ? model.computers.first?.id : nil)
        } label: {
            VStack(spacing: 2) {
                image
                    .font(.system(size: 24))
                    .overlay(alignment: .topTrailing) {
                        if dot { Circle().fill(cx.attention).frame(width: 8, height: 8).offset(x: 5, y: -3) }
                    }
                Text(title).font(CxFont.dock)
            }
            .frame(minWidth: 84, maxWidth: 104, minHeight: 54)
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
    /// Puts the dock under a root screen. Only in the phone arrangement; panes have no dock. The keyboard hides it.
    func dockBar() -> some View { modifier(DockBar()) }
}

private struct DockBar: ViewModifier {
    @Environment(\.shellLayout) private var layout

    func body(content: Content) -> some View {
        if layout == .phone {
            content.safeAreaBar(edge: .bottom) { Dock().padding(.bottom, 4) }.ignoresSafeArea(.keyboard, edges: .bottom)
        } else {
            content
        }
    }
}
