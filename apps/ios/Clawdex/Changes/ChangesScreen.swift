import ClawdexKit
import SwiftUI

/// Changes: every changed file as a section with its diff. Pushed on a phone, the inspector pane or a sheet in panes.
/// UI spec: 5.12 Diff and 6.4 Changes. Rules: `ChangesRules` in the package.
struct ChangesScreen: View {
    let store: ChangesStore
    /// The file to scroll to when the screen opens.
    let focus: String?
    @Environment(\.cx) private var cx

    var body: some View {
        // A List, because it recycles rows: a diff can have thousands of lines. Headers stick while their file scrolls.
        List {
            ForEach(store.files) { file in
                Section {
                    if !file.isFolded, case .loaded(let hunks) = file.body {
                        ForEach(Array(hunks.enumerated()), id: \.offset) { _, hunk in
                            ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                                Text(line.text).cxMonoSmall().foregroundStyle(cx.synPlain).frame(maxWidth: .infinity, alignment: .leading)
                                    .listRowInsets(EdgeInsets())
                                    .listRowSeparator(.hidden)
                                    .listRowBackground(line.kind == .added ? cx.diffAddBg : line.kind == .removed ? cx.diffDelBg : cx.bgScreen)
                            }
                        }
                    }
                } header: {
                    HStack(spacing: Space.x8) {
                        LetterBadge(change: file.file.change)
                        Text(file.file.path).cxMonoSmall(.medium).foregroundStyle(cx.textPrimary).lineLimit(1).truncationMode(.head)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, Space.page)
                    .frame(minHeight: 46)
                    .background(cx.bgScreen)
                    .listRowInsets(EdgeInsets())
                    .task { await store.loadFile(file.id) }
                }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 1)
        .accessibilityIdentifier(AccessID.changesList)
        .overlay { if store.files.isEmpty && store.load == .loaded { EmptyState(title: "No changes", message: "The working tree is clean.") {} } }
        .background(cx.bgScreen)
        .navigationTitle("Changes")
        .toolbarTitleDisplayMode(.inline)
        .task { await store.reload() }
    }
}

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
