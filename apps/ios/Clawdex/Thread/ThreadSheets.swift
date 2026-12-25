import ClawdexKit
import SwiftUI

/// The agent's task list as a sheet, from the task chip. UI spec: 6.22 Plan sheet.
struct PlanSheet: View {
    let feed: SessionFeed
    var body: some View {
        List(feed.plan?.entries ?? []) { entry in Text(entry.text) }
            .accessibilityIdentifier(AccessID.planSheet)
    }
}

/// A step's whole command and output, or a tool's input. UI spec: 6.23 Step detail.
struct StepDetailSheet: View {
    let feed: SessionFeed
    let item: ItemID
    var body: some View { Text(feed.item(item)?.title ?? "Step").accessibilityIdentifier(AccessID.stepDetailSheet) }
}

/// Read-only text with range selection, from "Select text". UI spec: 6.24 Select text.
struct SelectTextSheet: View {
    let text: String
    var body: some View {
        ScrollView { Text(text).textSelection(.enabled).padding() }
    }
}

/// A full-screen image with pinch to zoom. `path` is the image's path on the computer. UI spec: 6.25 Image viewer.
struct ImageViewer: View {
    let store: ComputerStore
    let path: String
    var body: some View { Color.black }
}
