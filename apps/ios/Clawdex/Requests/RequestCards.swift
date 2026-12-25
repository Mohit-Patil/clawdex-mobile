import ClawdexKit
import SwiftUI

/// The approval card above the composer. The choices are the agent's own options in the agent's own words.
/// UI spec: 5.11 Request cards and 6.3 Requests in the thread. Rules: `RequestRules` in the package.
struct ApprovalCard: View {
    let request: Request
    /// "1 of 2": shown when `total` is more than 1.
    let position: Int
    let total: Int
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let computer = model.computer(feed.ref.computer)
        VStack(alignment: .leading, spacing: Space.x10) {
            Label(RequestRules.eyebrow(request), systemImage: "exclamationmark.shield.fill").font(CxFont.micro).foregroundStyle(cx.attention)
            Text(RequestRules.title(request, agentName: computer?.agent(request.agentID)?.name ?? "The agent", computerName: computer?.computer.name ?? "the computer"))
                .font(CxFont.headline).foregroundStyle(cx.textPrimary)
            ForEach(RequestRules.ordered(request.options)) { option in
                Button(option.name) { Task { await feed.answer(request.id, .option(id: option.id)) } }
                    .buttonStyle(ChoiceButtonStyle(look: RequestRules.look(option.kind)))
                    .accessibilityIdentifier(AccessID.choice(option.id))
            }
        }
        .padding(Space.x14)
        .background(cx.bgCard, in: .rect(cornerRadius: Radius.ask))
        .overlay(RoundedRectangle(cornerRadius: Radius.ask, style: .continuous).stroke(cx.border, lineWidth: 0.5))
        .accessibilityElement(children: .contain) // or the card's identifier would replace those of its buttons
        .accessibilityIdentifier(AccessID.approvalCard)
    }
}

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
        .background(cx.bgCard, in: .rect(cornerRadius: Radius.ask))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AccessID.questionCard)
    }
}

/// A choice of an approval card: at least 46 high, radius 15, label left aligned, up to 4 lines.
struct ChoiceButtonStyle: ButtonStyle {
    let look: ChoiceLook
    @Environment(\.cx) private var cx

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(look == .prominent ? CxFont.choiceStrong : CxFont.choice)
            .multilineTextAlignment(.leading)
            .lineLimit(4)
            .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
            .padding(.vertical, 11)
            .padding(.horizontal, Space.x14)
            .foregroundStyle(look == .prominent ? cx.onProminent : look == .destructive ? cx.failed : cx.textPrimary)
            .background(look == .prominent ? cx.prominent : look == .destructive ? cx.failedFill : cx.bgRaised, in: .rect(cornerRadius: Radius.choice))
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}
