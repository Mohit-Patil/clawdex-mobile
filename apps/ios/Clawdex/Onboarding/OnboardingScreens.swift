import ClawdexKit
import SwiftUI

/// First run: what the app is, the two commands, and three ways in. UI spec: 6.18 First run.
struct FirstRunScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        OnboardingColumn(id: AccessID.firstRun) {
            ClawdexMark().fill(cx.textPrimary).frame(width: 76, height: 76).accessibilityHidden(true)
            Text("Your coding agents, from your phone.").cxHero().foregroundStyle(cx.textPrimary).multilineTextAlignment(.center).accessibilityAddTraits(.isHeader)
            Text("Clawdex connects to the agents on your own computer. Watch them work, approve what they ask and review what they changed.")
                .font(CxFont.body).foregroundStyle(cx.textMuted).multilineTextAlignment(.center)
            VStack(alignment: .leading, spacing: Space.x16) {
                step(1, "On your computer, run") { MonoBox(text: "npm i -g clawdex-mobile\nclawdex init", copyable: true) }
                step(2, "Scan the QR code it shows. Both devices need the same network or Tailscale.") {}
            }
            .padding(Space.x16)
            .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
        } actions: {
            if model.lostPairing { Text(LegacyImport.lostPairingNote).font(CxFont.label).foregroundStyle(cx.attention).multilineTextAlignment(.center) }
            Button("Scan QR code", systemImage: "qrcode.viewfinder") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
            Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary))
            Button("Look around with sample sessions") { model.useSamples() }.buttonStyle(TextButtonStyle())
            Text(legal).font(CxFont.caption).foregroundStyle(cx.textMuted).multilineTextAlignment(.center)
        }
    }

    private var legal: AttributedString {
        var text = AttributedString("By pairing you accept the Terms and the Privacy Policy.")
        for (name, page) in [("Terms", AppLink.terms), ("Privacy Policy", AppLink.privacy)] {
            if let range = text.range(of: name) { text[range].link = page }
        }
        return text
    }

    private func step<More: View>(_ number: Int, _ text: String, @ViewBuilder more: () -> More) -> some View {
        HStack(alignment: .top, spacing: Space.x10) {
            Text("\(number)").font(CxFont.labelStrong).foregroundStyle(cx.textSecondary).frame(minWidth: 22, minHeight: 22).background(cx.bgRaised, in: .circle)
            VStack(alignment: .leading, spacing: Space.x8) {
                Text(text).font(CxFont.body).foregroundStyle(cx.textPrimary)
                more()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .contain)
    }
}

/// Shown once after an update from the old app: what came over, and the one question about approvals. UI spec: 6.19 Import.
struct ImportScreen: View {
    let report: ImportReport
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// The answer to the approvals question. Nothing is preselected: keeping full access is an act, not an accident.
    @State private var access: AccessTier?

    var body: some View {
        OnboardingColumn(id: AccessID.importScreen) {
            Text("Welcome to the new Clawdex").cxHero().foregroundStyle(cx.textPrimary).multilineTextAlignment(.center).accessibilityAddTraits(.isHeader)
            if !report.lines.isEmpty {
                VStack(alignment: .leading, spacing: Space.x12) {
                    ForEach(report.lines, id: \.self) { line in
                        Label { Text(line).foregroundStyle(cx.textPrimary) } icon: { Image(systemName: "checkmark").foregroundStyle(cx.done) }.font(CxFont.row)
                    }
                }
                .padding(Space.x16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
            }
            if report.needsAccessChoice {
                VStack(alignment: .leading, spacing: Space.x8) {
                    Text("Approvals").font(CxFont.labelStrong).foregroundStyle(cx.textMuted).accessibilityAddTraits(.isHeader)
                    Text("Until now, agents you started from this phone never asked before they ran a command or changed a file. Choose how new sessions start.")
                        .font(CxFont.label).foregroundStyle(cx.textSecondary)
                    VStack(spacing: 0) {
                        choice(.ask, "Agents ask before edits and commands.")
                        RowLine(inset: 48)
                        choice(.auto, "Agents work inside the project and ask for the rest.")
                        RowLine(inset: 48)
                        choice(.full, "Agents never ask. This is what you had.")
                    }
                    .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
                    .sensoryFeedback(.selection, trigger: access)
                    Text("Where an agent has no such mode, its own setting on the computer applies. You can change this in Settings.")
                        .font(CxFont.label).foregroundStyle(cx.textMuted)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } actions: {
            Button("Continue") { model.finishImport(access: access) }.buttonStyle(CxButtonStyle()).disabled(report.needsAccessChoice && access == nil)
        }
    }

    private func choice(_ tier: AccessTier, _ text: String) -> some View {
        Button { access = tier } label: {
            HStack(spacing: Space.x12) {
                CheckCircle(isOn: access == tier)
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text(NewSessionRules.name(of: tier)).font(CxFont.rowStrong).foregroundStyle(cx.textPrimary)
                    Text(text).font(CxFont.label).foregroundStyle(cx.textMuted)
                }
                Spacer(minLength: 0)
            }
            .padding(Space.x14)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(access == tier ? .isSelected : [])
    }
}

/// A column without bars, at most 520 wide, centred when it is shorter than the screen.
private struct OnboardingColumn<Content: View, Actions: View>: View {
    let id: String
    @ViewBuilder var content: Content
    @ViewBuilder var actions: Actions
    @Environment(\.cx) private var cx

    var body: some View {
        GeometryReader { proxy in
            ScrollView {
                VStack(spacing: Space.x16) {
                    Spacer(minLength: 0)
                    content
                    Spacer(minLength: 0)
                    VStack(spacing: Space.x10) { actions }
                }
                .padding(.horizontal, Space.x24)
                .padding(.vertical, Space.x24)
                .frame(maxWidth: 520)
                .frame(maxWidth: .infinity, minHeight: proxy.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
            .accessibilityIdentifier(id)
        }
        .background(cx.bgScreen)
    }
}
