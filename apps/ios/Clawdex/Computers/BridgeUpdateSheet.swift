import ClawdexKit
import SwiftUI

/// Update or restart the bridge: the steps and their progress. For a bridge that cannot update itself: the command,
/// and "Check again" (`ComputerStore.retryNow`). UI spec: 6.13 Bridge update.
struct BridgeUpdateSheet: View {
    let store: ComputerStore
    @Environment(\.cx) private var cx
    @Environment(\.dismiss) private var dismiss
    @State private var start: BridgeUpdatePage.Start?
    @State private var tries = 0
    @State private var wasTooOld = false

    /// How long a bridge has to come back.
    private static let patience = 180.0

    var body: some View {
        let page = page
        SmallSheet(title: "Update the bridge", id: AccessID.bridgeUpdateSheet, canClose: !isWorking(page)) {
            VStack(alignment: .leading, spacing: Space.x16) { content(page) }.padding(.horizontal, Space.page).frame(maxWidth: 560)
        }
        .sensoryFeedback(.success, trigger: isDone(page)) { _, isDone in isDone }
        .onChange(of: store.link == .blocked(.bridgeTooOld), initial: true) { _, isTooOld in if isTooOld { wasTooOld = true } }
        .task(id: tries) {
            guard start != nil else { return }
            try? await Task.sleep(for: .seconds(Self.patience))
            if !Task.isCancelled { start?.isLate = true }
        }
    }

    private var page: BridgeUpdatePage {
        .resolve(computer: store.computer.name, link: store.link, bridge: store.bridge, status: store.status, legacy: store.legacyUpdate,
                 wasTooOld: wasTooOld || store.link == .blocked(.bridgeTooOld), start: start)
    }

    private func isWorking(_ page: BridgeUpdatePage) -> Bool { if case .working = page { true } else { false } }
    private func isDone(_ page: BridgeUpdatePage) -> Bool { if case .done = page { true } else { false } }

    private func run(_ action: BridgeAction) {
        if !wasTooOld { start = .init(action, instance: store.bridge?.instanceID) }
        tries += 1
        Task { await store.changeBridge(action) }
    }

    @ViewBuilder private func content(_ page: BridgeUpdatePage) -> some View {
        let computer = store.computer.name
        switch page {
        case .ready(let sentence, let canUpdate, let canRestart):
            let work = store.activeWork()
            text(sentence)
            if canUpdate || canRestart, let stops = Wording.stops(runs: work.runs, requests: work.requests, queued: work.queued, computer: computer) { warning(stops) }
            if canUpdate { Button(BridgeUpdatePage.button(.update, runs: work.runs)) { run(.update) }.buttonStyle(CxButtonStyle()) }
            if canRestart { Button(BridgeUpdatePage.button(.restart, runs: work.runs)) { run(.restart) }.buttonStyle(CxButtonStyle(kind: .secondary)) }
        case .tooOld:
            text(BridgeUpdatePage.tooOldText(computer))
            warning(Wording.stopsUncounted(computer: computer))
            Button(BridgeUpdatePage.button(.update, runs: 0)) { run(.update) }.buttonStyle(CxButtonStyle())
        case .working(let action, let step):
            VStack(alignment: .leading, spacing: Space.x14) {
                ForEach(action == .restart ? [.restarting] : BridgeUpdatePage.Step.allCases, id: \.self) { row($0, at: step) }
            }
            if let message = store.status?.jobMessage { Text(message).font(CxFont.label).foregroundStyle(cx.textMuted) }
        case .done(let sentence):
            VStack(spacing: Space.x12) {
                Image(systemName: "checkmark.circle.fill").font(.system(size: 34)).foregroundStyle(cx.done).accessibilityHidden(true)
                text(sentence).multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            Button("Done") { dismiss() }.buttonStyle(CxButtonStyle())
        case .failed(let words):
            Text(start?.action == .restart ? "The restart did not finish." : "The update did not finish.").font(CxFont.body).foregroundStyle(cx.failed)
            if !words.isEmpty { MonoBox(text: words) }
            Button("Try again") { run(start?.action ?? .update) }.buttonStyle(CxButtonStyle())
        case .manual:
            text("On \(computer), run")
            MonoBox(text: BridgeUpdatePage.command)
            Button("Copy command") { Clipboard.copy(BridgeUpdatePage.command) }.buttonStyle(CxButtonStyle())
            Button("Check again") { store.retryNow() }.buttonStyle(CxButtonStyle(kind: .secondary))
            Text("Then start the bridge again.").font(CxFont.label).foregroundStyle(cx.textMuted)
        case .offline:
            text("Reconnect to update the bridge.")
            Button("Check again") { store.retryNow() }.buttonStyle(CxButtonStyle(kind: .secondary))
        case .loading:
            CxRing().frame(width: 26, height: 26).frame(maxWidth: .infinity).padding(.vertical, Space.x16).accessibilityLabel("Loading")
        }
    }

    private func text(_ text: String) -> some View { Text(text).font(CxFont.body).foregroundStyle(cx.textPrimary) }
    private func warning(_ text: String) -> some View { Text(text).font(CxFont.label).foregroundStyle(cx.attention) }

    private func row(_ step: BridgeUpdatePage.Step, at current: BridgeUpdatePage.Step) -> some View {
        HStack(spacing: Space.x12) {
            if step.rawValue < current.rawValue {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(cx.done).frame(width: 22, height: 22).accessibilityLabel("Done")
            } else if step == current {
                CxRing().frame(width: 18, height: 18).frame(width: 22, height: 22).accessibilityLabel("In progress")
            } else {
                Image(systemName: "circle.dashed").foregroundStyle(cx.textFaint).frame(width: 22, height: 22).accessibilityLabel("Waiting")
            }
            Text(step.title).font(CxFont.row).foregroundStyle(step.rawValue > current.rawValue ? cx.textMuted : cx.textPrimary)
        }
        .accessibilityElement(children: .combine)
    }
}
