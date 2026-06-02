// ============================================================================
// SCAFFOLD ONLY — NOT WIRED INTO THE BUILD.
//
// Reference WidgetKit/ActivityKit Live Activity + Dynamic Island UI for a
// Clawdex agent turn. This file is NOT part of the Expo/EAS build and is NOT a
// compiled target. It lives under apps/mobile/live-activity/ as groundwork.
//
// To ship: a native widget-extension target (e.g. "ClawdexLiveActivity") must
// be created in Xcode/EAS and a copy of this file + ClawdexTurnAttributes.swift
// added to it, along with the `NSSupportsLiveActivities = YES` Info.plist key
// on the *main app* target. See docs/live-activity-plan.md.
//
// Requires: iOS 16.1+ (Live Activities), iOS 16.2+ for `ActivityConfiguration`
// remote push updates and `.contentMargins`.
// ============================================================================

import ActivityKit
import SwiftUI
import WidgetKit

@available(iOS 16.1, *)
struct ClawdexTurnActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: ClawdexTurnAttributes.self) { context in
            // ---- Lock Screen / banner presentation ----
            LockScreenTurnView(context: context)
                .activityBackgroundTint(Color.black.opacity(0.85))
                .activitySystemActionForegroundColor(Color.white)
        } dynamicIsland: { context in
            DynamicIsland {
                // ---- Expanded presentation (long-press / when prominent) ----
                DynamicIslandExpandedRegion(.leading) {
                    Label {
                        Text(context.attributes.engineLabel)
                            .font(.caption).fontWeight(.semibold)
                    } icon: {
                        Image(systemName: engineSymbol(context.attributes.engineKey))
                    }
                    .foregroundStyle(.white)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    statusBadge(context.state)
                }
                DynamicIslandExpandedRegion(.center) {
                    Text(context.attributes.project)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack {
                        elapsedView(context)
                        Spacer()
                        if let summary = context.state.summary, !summary.isEmpty {
                            Text(summary)
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                    }
                }
            } compactLeading: {
                Image(systemName: engineSymbol(context.attributes.engineKey))
            } compactTrailing: {
                // Compact trailing: live timer while running, glyph when blocked/done.
                if context.state.isRunning {
                    elapsedView(context).font(.caption2).monospacedDigit()
                } else {
                    Image(systemName: statusSymbol(context.state))
                }
            } minimal: {
                Image(systemName: statusSymbol(context.state))
            }
            // Deep link into the exact conversation when tapped.
            .widgetURL(URL(string: "clawdex://thread/\(context.attributes.threadId)"))
            .keylineTint(.white)
        }
    }
}

// MARK: - Lock screen view

@available(iOS 16.1, *)
private struct LockScreenTurnView: View {
    let context: ActivityViewContext<ClawdexTurnAttributes>

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: engineSymbol(context.attributes.engineKey))
                .font(.title3)
                .foregroundStyle(.white)
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(context.attributes.engineLabel)
                        .font(.subheadline).fontWeight(.semibold)
                        .foregroundStyle(.white)
                    Text("·").foregroundStyle(.secondary)
                    Text(context.attributes.project)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                if let summary = context.state.summary, !summary.isEmpty {
                    Text(summary)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
            }
            Spacer()
            VStack(alignment: .trailing, spacing: 4) {
                statusBadge(context.state)
                elapsedView(context)
                    .font(.caption2).monospacedDigit()
                    .foregroundStyle(.secondary)
            }
        }
        .padding()
    }
}

// MARK: - Shared helpers (free functions so both presentations can reuse them)

@available(iOS 16.1, *)
@ViewBuilder
private func elapsedView(_ context: ActivityViewContext<ClawdexTurnAttributes>) -> some View {
    if let frozen = context.state.elapsedSeconds, context.state.isTerminal {
        // Terminal state: show a frozen, final duration.
        Text(durationString(frozen))
    } else {
        // Running/blocked: let the OS animate the counter from startedAt with no
        // per-second push needed.
        Text(timerInterval: context.attributes.startedAt...Date.distantFuture,
             countsDown: false)
    }
}

@available(iOS 16.1, *)
@ViewBuilder
private func statusBadge(_ state: ClawdexTurnAttributes.TurnState) -> some View {
    let (text, color): (String, Color) = {
        switch state.status {
        case "running": return ("Running", .green)
        case "approval": return (state.pendingApprovals > 1 ? "\(state.pendingApprovals) approvals" : "Approval", .orange)
        case "input": return ("Needs input", .orange)
        case "done": return ("Done", .blue)
        case "error": return ("Error", .red)
        default: return (state.status.capitalized, .gray)
        }
    }()
    Text(text)
        .font(.caption2).fontWeight(.semibold)
        .padding(.horizontal, 8).padding(.vertical, 2)
        .background(color.opacity(0.25), in: Capsule())
        .foregroundStyle(color)
}

private func statusSymbol(_ state: ClawdexTurnAttributes.TurnState) -> String {
    switch state.status {
    case "running": return "circle.dotted"
    case "approval", "input": return "exclamationmark.circle.fill"
    case "done": return "checkmark.circle.fill"
    case "error": return "xmark.circle.fill"
    default: return "circle"
    }
}

/// Map the engine key (matches the engine-qualified id prefix) to an SF Symbol.
/// Replace with the brand glyphs already bundled in assets/brand once the target
/// has its own asset catalog.
private func engineSymbol(_ engineKey: String) -> String {
    switch engineKey {
    case "claude": return "sparkles"
    case "codex": return "chevron.left.forwardslash.chevron.right"
    case "pi": return "function"
    case "opencode": return "curlybraces"
    case "cursor": return "cursorarrow.rays"
    default: return "cpu"
    }
}

private func durationString(_ seconds: Int) -> String {
    let m = seconds / 60, s = seconds % 60
    return m > 0 ? String(format: "%d:%02d", m, s) : "\(s)s"
}
