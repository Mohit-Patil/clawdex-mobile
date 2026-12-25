import ClawdexKit
import SwiftUI

/// The Computers tab: one card per computer and "Add a computer". With one computer it opens that computer.
/// UI spec: 6.9 Computers.
struct ComputersScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        List(model.computers) { store in
            Button(store.computer.name) { model.router.computersPath = [.computer(store.id)] }
        }
        .cxScreenList()
        .accessibilityIdentifier(AccessID.computersList)
        .overlay {
            if model.computers.isEmpty {
                EmptyState(title: "No computer paired", message: "Clawdex runs agents on your own computer.") {
                    Button("Scan QR code", systemImage: "qrcode.viewfinder") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
                    Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary))
                }
            }
        }
        .rootHeader("Computers")
        .dockBar()
    }
}
