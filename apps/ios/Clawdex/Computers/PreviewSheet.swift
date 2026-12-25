import ClawdexKit
import SwiftUI

/// Web servers on the computer that can be opened in Safari, and a field for another local address.
/// UI spec: 6.21 Web preview.
struct PreviewSheet: View {
    let store: ComputerStore
    @Environment(\.cx) private var cx
    @Environment(\.openURL) private var openURL
    @State private var typed = ""
    @State private var isLooking = false
    @State private var isNotLocal = false
    @State private var failure: String?
    /// The address that is being opened.
    @State private var opening: String?

    var body: some View {
        SmallSheet(title: "Web preview", id: AccessID.previewSheet) {
            VStack(alignment: .leading, spacing: 0) {
                Text("Open a web server that runs on \(store.computer.name).").font(CxFont.label).foregroundStyle(cx.textMuted).padding(.horizontal, 30)
                if store.isOnline {
                    GroupTitle("Running now")
                    GroupedCard { servers }
                    field.padding(.horizontal, Space.page).padding(.top, Space.x20)
                } else {
                    Text("Reconnect to open a preview.").font(CxFont.body).foregroundStyle(cx.textPrimary).padding(.horizontal, 30).padding(.top, Space.x20)
                }
            }
        }
        .task(id: store.isOnline) {
            guard store.isOnline else { return }
            isLooking = true
            await store.findPreviews()
            isLooking = false
        }
    }

    @ViewBuilder private var servers: some View {
        ForEach(store.previews) { preview in
            if preview.id != store.previews.first?.id { RowLine() }
            Button { open(preview.targetURL) } label: { GroupedRow(symbol: "safari", title: preview.name, subtitle: preview.targetURL, subtitleIsCode: true, chevron: true) }
                .buttonStyle(.plain).disabled(opening != nil)
        }
        if store.previews.isEmpty {
            if isLooking {
                CxRing().frame(width: 20, height: 20).frame(maxWidth: .infinity, minHeight: 52).accessibilityLabel("Looking for web servers")
            } else {
                Text(PreviewRules.nothingFound).font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity, minHeight: 52)
            }
        }
    }

    private var field: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            Text("Port or local address").font(CxFont.labelStrong).foregroundStyle(cx.textMuted)
            HStack(alignment: .top, spacing: Space.x10) {
                CxTextField(placeholder: "3000", text: $typed, error: isNotLocal ? PreviewRules.notLocal : nil)
                    .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.go).onSubmit(openTyped)
                    .accessibilityLabel("Port or local address")
                Button(action: openTyped) { if opening == nil { Text("Open") } else { CxRing().frame(width: 16, height: 16) } }
                    .buttonStyle(CxButtonStyle(small: true)).frame(minHeight: 46).disabled(typed.isEmpty || opening != nil)
            }
            if let failure { Text(failure).font(CxFont.label).foregroundStyle(cx.failed) }
        }
        .onChange(of: typed) { isNotLocal = false }
    }

    private func openTyped() {
        guard let target = PreviewRules.target(typed) else {
            isNotLocal = true
            return
        }
        open(target)
    }

    private func open(_ target: String) {
        guard opening == nil else { return }
        opening = target
        failure = nil
        Task {
            do { openURL(try await store.openPreview(target).url) } catch {
                failure = Wording.failure(error as? BridgeError ?? BridgeError(.other), computer: store.computer.name).text
            }
            opening = nil
        }
    }
}
