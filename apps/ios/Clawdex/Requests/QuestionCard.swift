import ClawdexKit
import SwiftUI

/// The question card. It takes the composer's place, because the answer is the next message. UI spec: 5.11 and 6.3.
struct QuestionCard: View {
    let request: Request
    let position: Int
    let total: Int
    let feed: SessionFeed
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            Label("QUESTION", systemImage: "questionmark.bubble.fill").font(CxFont.micro).foregroundStyle(cx.attention)
            Text(request.title).font(CxFont.headline).foregroundStyle(cx.textPrimary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.x14)
        .cxCard()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AccessID.questionCard)
    }
}
