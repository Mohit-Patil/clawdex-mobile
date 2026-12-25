import ClawdexKit
import SwiftUI

/// A chip, 32 high in a target of 44 (UI spec 5.4).
struct Chip<Lead: View>: View {
    let text: String
    var isOn = false
    var isCode = false
    var isOutlined = false
    var opensMenu = false
    @ViewBuilder var lead: Lead
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x6) {
            lead
            if isCode { Text(verbatim: text).cxMonoSmall(.medium).lineLimit(1) } else { Text(verbatim: text).font(CxFont.label).fontWeight(.medium).lineLimit(1) }
            if opensMenu { Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).accessibilityHidden(true) }
        }
        .foregroundStyle(isOn ? cx.onProminent : cx.textSecondary)
        .padding(.horizontal, Space.x12)
        .frame(minHeight: 32)
        .background(isOn ? cx.prominent : isOutlined ? .clear : cx.bgRaised, in: .capsule)
        .overlay { if isOutlined { Capsule().stroke(cx.border, lineWidth: 1) } }
        .frame(minWidth: 44, minHeight: 44)
        .contentShape(.rect)
    }
}

extension Chip where Lead == EmptyView {
    init(text: String, isOn: Bool = false, isCode: Bool = false, isOutlined: Bool = false, opensMenu: Bool = false) {
        self.init(text: text, isOn: isOn, isCode: isCode, isOutlined: isOutlined, opensMenu: opensMenu) { EmptyView() }
    }
}

/// Views in a line that goes on in the next one when the width is used up.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let spots = spots(for: subviews, in: width)
        let end = spots.map { $0.maxY }.max() ?? 0
        return CGSize(width: width.isFinite ? width : spots.map { $0.maxX }.max() ?? 0, height: end)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, spot) in zip(subviews, spots(for: subviews, in: bounds.width)) {
            view.place(at: CGPoint(x: bounds.minX + spot.minX, y: bounds.minY + spot.minY), proposal: ProposedViewSize(spot.size))
        }
    }

    private func spots(for subviews: Subviews, in width: CGFloat) -> [CGRect] {
        var spots: [CGRect] = [], x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0
        for view in subviews {
            let wanted = view.sizeThatFits(.unspecified), size = CGSize(width: min(wanted.width, width), height: wanted.height)
            if x > 0, x + size.width > width {
                x = 0
                y += line
                line = 0
            }
            spots.append(CGRect(x: x, y: y, width: size.width, height: size.height))
            x += size.width + spacing
            line = max(line, size.height)
        }
        return spots
    }
}

/// A row that is one target across the list: `bgRaised` while pressed, `bgSelected` when its session is open beside it.
struct ListRowButtonStyle: ButtonStyle {
    var isSelected = false
    @Environment(\.cx) private var cx

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.background {
            if isSelected {
                RoundedRectangle(cornerRadius: Radius.field, style: .continuous).fill(cx.bgSelected).padding(.horizontal, Space.x8)
            } else if configuration.isPressed {
                cx.bgRaised.opacity(0.6)
            }
        }
    }
}

extension AppModel {
    /// A clock time as this phone shows it.
    func clock(_ date: Date) -> String { Wording.clock(date, now: env.now(), calendar: env.calendar, twelveHour: env.twelveHourClock) }
}
