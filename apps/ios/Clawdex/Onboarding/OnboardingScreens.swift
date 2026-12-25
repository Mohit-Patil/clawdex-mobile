import ClawdexKit
import SwiftUI

/// First run: what the app is, the two commands, and three ways in. UI spec: 6.18 First run.
struct FirstRunScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(spacing: Space.x16) {
            ClawdexMark().fill(cx.textPrimary).frame(width: 76, height: 76).accessibilityHidden(true)
            Text("Your coding agents, from your phone.").cxHero().foregroundStyle(cx.textPrimary).multilineTextAlignment(.center)
            Button("Scan QR code", systemImage: "qrcode.viewfinder") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
            Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary))
            Button("Look around with sample sessions") { model.useSamples() }
        }
        .padding(.horizontal, Space.x24)
        .frame(maxWidth: 520)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.firstRun)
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
        VStack(spacing: Space.x16) {
            Text("Welcome to the new Clawdex").cxHero().foregroundStyle(cx.textPrimary).multilineTextAlignment(.center)
            Text("\(Wording.count(report.computers, "computer")) and \(Wording.count(report.prompts, "saved prompt")) came over from the old app.")
                .font(CxFont.body).foregroundStyle(cx.textSecondary).multilineTextAlignment(.center)
            Button("Continue") { model.finishImport(access: access) }.buttonStyle(CxButtonStyle()).disabled(report.needsAccessChoice && access == nil)
        }
        .padding(.horizontal, Space.x24)
        .frame(maxWidth: 520)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.importScreen)
    }
}
