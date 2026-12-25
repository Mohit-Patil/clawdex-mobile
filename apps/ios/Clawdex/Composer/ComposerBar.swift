import ClawdexKit
import SwiftUI

/// The composer of a thread: the plus button and the glass pill with text, agent chip, mic and send.
/// UI spec: 5.10 Composer. Rules: `ComposerRules` in the package.
struct ComposerBar: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @Namespace private var glass

    var body: some View {
        @Bindable var composer = feed.composer
        let agent = model.computer(feed.ref.computer)?.agent(feed.summary.agentID)
        let button = ComposerRules.button(hasDraft: composer.hasDraft, turnRunning: feed.turnRunning, isOnline: feed.isOnline,
                                          canSend: feed.head.can.send, canStop: feed.head.can.stop)
        GlassEffectContainer(spacing: Space.x8) {
            HStack(alignment: .bottom, spacing: Space.x8) {
                Button {} label: { Image(systemName: "plus").font(.system(size: 22)).frame(width: 48, height: 48) }
                    .buttonStyle(.plain)
                    .cxGlass(in: Circle(), interactive: true)
                    .glassEffectID("plus", in: glass)
                    .accessibilityLabel("Add")
                HStack(alignment: .bottom, spacing: Space.x8) {
                    TextField(ComposerRules.placeholder(agentName: agent?.name), text: $composer.text, axis: .vertical)
                        .lineLimit(1...(largeText ? ComposerRules.maxLinesLargeText : ComposerRules.maxLines))
                        .font(CxFont.body)
                        .padding(.vertical, 13)
                        .accessibilityIdentifier(AccessID.composerField)
                    Button { Task { if button == .stop { await feed.stop() } else { await feed.send() } } } label: {
                        Image(systemName: button == .stop ? "stop.fill" : button == .queue ? "clock" : "arrow.up")
                            .font(.system(size: 15, weight: .semibold))
                            .frame(width: 34, height: 34)
                            .foregroundStyle(button == .send ? cx.onProminent : button == .disabled ? cx.textFaint : cx.textPrimary)
                            .background(button == .send ? cx.prominent : cx.bgRaised, in: .circle)
                    }
                    .buttonStyle(.plain)
                    .disabled(button == .disabled)
                    .padding(.bottom, 7)
                    .accessibilityLabel(button == .stop ? "Stop" : button == .queue ? "Queue message" : "Send")
                    .accessibilityIdentifier(AccessID.composerSend)
                }
                .padding(.leading, Space.x16)
                .padding(.trailing, 7)
                .frame(minHeight: 48)
                .cxGlass(in: RoundedRectangle(cornerRadius: Radius.ask, style: .continuous))
                .glassEffectID("pill", in: glass)
            }
        }
    }
}

/// The options sheet: the agent's own settings for this session (approvals, model, effort and the rest), drawn from
/// `feed.controls`. UI spec: 6.8 Options sheet.
struct OptionsSheet: View {
    let feed: SessionFeed
    var body: some View {
        List(feed.controls.options) { option in Text(option.name) }.accessibilityIdentifier(AccessID.optionsSheet)
    }
}
