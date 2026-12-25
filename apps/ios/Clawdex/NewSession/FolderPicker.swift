import ClawdexKit
import SwiftUI

/// The folder picker, pushed inside New session by "Other folder…". UI spec: 6.26 Folder picker and Clone.
struct FolderPickerScreen: View {
    let store: ComputerStore
    /// The folder the list opens in; nil: where the bridge starts.
    let start: String?
    /// "Use this folder", and the folder a clone made. The caller goes back to New session with it.
    let onChoose: (String) -> Void
    @Environment(\.cx) private var cx
    /// The folder asked for. Nil: `start`, until the person went somewhere.
    @State private var place: Place?
    @State private var listing: FolderListing?
    @State private var failure: String?
    @State private var search = ""
    @State private var isCloning = false

    /// `path` nil: where the bridge starts.
    private struct Place: Hashable { var path: String?, isOnline = true }

    var body: some View {
        let asked = place?.path ?? (place == nil ? start : nil)
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x12) {
                if !store.isOnline {
                    note("Reconnect to browse folders.")
                } else if let failure {
                    if asked != nil { GroupedCard { up(nil) } }
                    Text(verbatim: failure).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, 30)
                } else if let listing {
                    folders(listing)
                } else {
                    CxRing().frame(width: 20, height: 20).frame(maxWidth: .infinity).padding(.top, 60)
                }
            }
            .padding(.vertical, Space.x16)
        }
        .background(cx.bgSheet)
        .searchable(text: $search, prompt: "Search folders")
        .navigationTitle("Choose a folder")
        .navigationSubtitle(Text(verbatim: ThreadRules.shortPath(listing?.path ?? asked ?? "")).font(.system(.caption, design: .monospaced)))
        .toolbarTitleDisplayMode(.inline)
        .safeAreaBar(edge: .bottom) {
            VStack(spacing: 0) {
                Button("Use this folder") { if let listing { onChoose(listing.path) } }.buttonStyle(CxButtonStyle()).disabled(!isReady)
                Button("Clone a repository…") { isCloning = true }.buttonStyle(.plain).font(CxFont.row).foregroundStyle(isReady ? cx.accent : cx.textFaint)
                    .frame(maxWidth: .infinity, minHeight: 44).disabled(!isReady)
            }
            .padding(.horizontal, Space.page)
        }
        .navigationDestination(isPresented: $isCloning) { CloneScreen(store: store, parent: listing?.path, onCloned: onChoose) }
        .task(id: Place(path: asked, isOnline: store.isOnline)) {
            guard store.isOnline else { return }
            // A slow computer shows the ring; a quick one goes from list to list.
            let ring = Task {
                try? await Task.sleep(for: .seconds(0.3))
                if !Task.isCancelled { listing = nil }
            }
            defer { ring.cancel() }
            do {
                let found = try await store.folder(asked)
                guard !Task.isCancelled else { return }
                ring.cancel()
                (listing, failure) = (found, nil)
            } catch {
                guard !Task.isCancelled else { return }
                (listing, failure) = (nil, Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: store.computer.name).text)
            }
        }
    }

    private var isReady: Bool { store.isOnline && listing != nil }

    private func go(_ path: String?) {
        search = ""
        failure = nil
        place = Place(path: path)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity).padding(.top, Space.x24)
    }

    private func up(_ parent: String?) -> some View {
        Button { go(parent) } label: { FolderRow(symbol: "arrow.up", name: "Up") }.buttonStyle(.plain)
    }

    @ViewBuilder private func folders(_ listing: FolderListing) -> some View {
        let found = search.isEmpty ? listing.entries : listing.entries.filter { $0.name.localizedStandardContains(search) }
        if listing.parent != nil || !found.isEmpty {
            LazyVStack(spacing: 0) {
                if let parent = listing.parent { up(parent) }
                ForEach(found) { entry in
                    if listing.parent != nil || entry.id != found.first?.id { cx.separator.frame(height: 0.5).padding(.leading, 56) }
                    Button { go(entry.path) } label: { FolderRow(symbol: entry.isRepository ? "folder.fill" : "folder", name: entry.name, isRepository: entry.isRepository, leads: true) }
                        .buttonStyle(.plain)
                        .contextMenu { PinFolderButton(path: entry.path) }
                }
            }
            .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
            .padding(.horizontal, Space.page)
        }
        if found.isEmpty { note(search.isEmpty ? "No folders here." : "No folders match.") }
        if listing.isTruncated { note(NewSessionRules.cutFolders(listing.entries.count)) }
    }
}

private struct FolderRow: View {
    let symbol: String
    let name: String
    var isRepository = false
    var leads = false
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x12) {
            Image(systemName: symbol).font(.system(size: 18)).foregroundStyle(cx.textSecondary).frame(width: 30, height: 30).accessibilityHidden(true)
            Text(verbatim: name).font(CxFont.row).foregroundStyle(cx.textPrimary).lineLimit(2).multilineTextAlignment(.leading)
            if isRepository { Tag(text: "Git") }
            Spacer(minLength: 0)
            if leads { Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true) }
        }
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 48)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// Clone a repository into the folder the picker shows. Pushed after the folder picker. UI spec: 6.26.
struct CloneScreen: View {
    let store: ComputerStore
    /// The folder the repository is cloned into; nil: where the bridge starts.
    let parent: String?
    /// Called with the new folder's path when the clone worked.
    let onCloned: (String) -> Void
    @Environment(\.cx) private var cx
    @State private var address = ""
    /// The name the person typed. Nil: the address names the folder.
    @State private var typedName: String?
    @State private var isWorking = false
    @State private var failure: FailureCopy?
    @FocusState private var isWriting: Bool

    var body: some View {
        let folder = (typedName ?? NewSessionRules.folderName(ofRepository: address)).trimmingCharacters(in: .whitespaces)
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x8) {
                label("Repository")
                CxTextField(placeholder: "git@github.com:org/repo.git", text: $address).focused($isWriting).keyboardType(.URL)
                label("Folder name").padding(.top, Space.x12)
                CxTextField(placeholder: "", text: Binding(get: { typedName ?? NewSessionRules.folderName(ofRepository: address) }, set: { typedName = $0.isEmpty ? nil : $0 }))
                    .accessibilityLabel("Folder name")
                if !folder.isEmpty { Text(verbatim: NewSessionRules.cloneTarget(parent, folder)).font(CxFont.label).foregroundStyle(cx.textMuted).padding(.horizontal, Space.x14) }
                if let failure {
                    Text(verbatim: failure.text).font(CxFont.label).foregroundStyle(cx.failed).padding(.top, Space.x12).padding(.horizontal, Space.x14)
                    if let detail = failure.detail, !detail.isEmpty { MonoBox(text: detail, copyable: true) }
                }
            }
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .disabled(isWorking)
            .padding(Space.page)
        }
        .background(cx.bgSheet)
        .safeAreaBar(edge: .bottom) {
            Button { Task { await clone(as: folder) } } label: {
                if isWorking {
                    HStack(spacing: Space.x8) {
                        CxRing().frame(width: 20, height: 20)
                        Text("Cloning…")
                    }
                } else {
                    Text("Clone and use")
                }
            }
            .buttonStyle(CxButtonStyle())
            .disabled(isWorking || folder.isEmpty || address.trimmingCharacters(in: .whitespaces).isEmpty || !store.isOnline)
            .padding(.horizontal, Space.page)
            .padding(.bottom, Space.x8)
        }
        .navigationTitle("Clone a repository")
        .toolbarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(isWorking)
        .interactiveDismissDisabled(isWorking)
        .onAppear { isWriting = true }
    }

    private func label(_ text: String) -> some View { Text(text).font(CxFont.labelStrong).foregroundStyle(cx.textMuted).padding(.horizontal, Space.x14) }

    private func clone(as name: String) async {
        isWorking = true
        failure = nil
        let result = await store.clone(url: address.trimmingCharacters(in: .whitespaces), into: parent, name: name)
        isWorking = false
        failure = result.failure
        if let path = result.path { onCloned(path) }
    }
}
