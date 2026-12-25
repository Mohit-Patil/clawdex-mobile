import ClawdexKit
import SwiftUI

/// New session: computer, project and agent, recent projects, saved prompts and the first message.
/// UI spec: 6.7 New session. The three arguments preselect a computer, a folder and a text; nil means "what was used last".
struct NewSessionSheet: View {
    let computer: ComputerID?
    let cwd: String?
    let text: String?
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List(model.computers) { store in Text(store.computer.name) }
                .accessibilityIdentifier(AccessID.newSessionSheet)
                .navigationTitle("New session")
                .toolbarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } } }
        }
    }
}
