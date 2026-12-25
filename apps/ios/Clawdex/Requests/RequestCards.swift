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
        .cxCard()
        .accessibilityElement(children: .contain) // or the card's identifier would replace those of its buttons
        .accessibilityIdentifier(AccessID.approvalCard)
    }
}

/// Content at its own height up to `limit`; what is taller scrolls inside. A request card uses it so that the
/// thread never disappears behind the card (UI spec 5.11, "Height").
struct CappedScroll<Content: View>: View {
    /// Nil until the thread has measured its room: the content then keeps its own height.
    let limit: CGFloat?
    @ViewBuilder var content: Content
    @State private var natural: CGFloat = 0

    var body: some View {
        ScrollView {
            content.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { natural = $0 }
        }
        .frame(height: limit.map { min(natural, $0) } ?? natural)
        .scrollBounceBehavior(.basedOnSize)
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
