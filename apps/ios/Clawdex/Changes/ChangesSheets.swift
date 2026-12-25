import ClawdexKit
import SwiftUI

/// The commit sheet: message, the files with check circles, Commit and Commit and push. UI spec: 6.5 Commit sheet.
struct CommitSheet: View {
    let store: ChangesStore
    var body: some View { Text("Commit \(Wording.count(store.files.count, "file"))").accessibilityIdentifier(AccessID.commitSheet) }
}

/// The branch list with search. UI spec: 6.6 Branch sheet.
struct BranchSheet: View {
    let feed: SessionFeed
    var body: some View {
        Text(feed.branches?.current ?? feed.git?.branch ?? "No branch")
            .accessibilityIdentifier(AccessID.branchesSheet)
            .task { await feed.loadBranches() }
    }
}
