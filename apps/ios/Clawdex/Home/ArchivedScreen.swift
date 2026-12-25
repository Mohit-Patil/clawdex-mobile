import ClawdexKit
import SwiftUI

/// The archived sessions of every computer, with Unarchive and Delete. UI spec: 6.20 Archived sessions.
struct ArchivedScreen: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        List(model.archived ?? []) { row in Text(row.summary.displayTitle) }
            .accessibilityIdentifier(AccessID.archivedList)
            .navigationTitle("Archived")
            .toolbarTitleDisplayMode(.inline)
            .task { await model.loadArchived() }
    }
}
