// ============================================================================
// SCAFFOLD ONLY — NOT WIRED INTO THE BUILD.
//
// This file is reference groundwork for the Live Activity / Dynamic Island
// feature. It is intentionally placed under apps/mobile/live-activity/ and is
// NOT imported by the Expo/EAS build, NOT a widget-extension target yet, and
// NOT referenced from app.json. Do not `import` or compile it from the app.
//
// To actually ship it, a native ActivityKit widget-extension target must be
// added to the Xcode project (via the Expo config plugin described in
// docs/live-activity-plan.md), at which point a copy of this file lives inside
// that target. See the plan for the full step-by-step.
//
// Requires: iOS 16.1+ (ActivityKit), iOS 16.2+ for `.activitySystemActionForegroundColor`
// and for remote (APNs) Live Activity updates.
// ============================================================================

import ActivityKit
import Foundation

/// Shared attributes for a Clawdex agent-turn Live Activity.
///
/// `ActivityAttributes` is split into two parts:
///   - the static part (this struct's stored properties) is fixed for the
///     lifetime of the Activity and is set once at `Activity.request(...)`.
///   - the dynamic part (`ContentState`) is what the bridge pushes updates to:
///     status, elapsed time, and an optional short summary line.
///
/// The static part holds identity that never changes for a single turn:
/// which engine is running and in which project. The thread id is carried so a
/// tap on the Live Activity can deep-link into the exact conversation (the app
/// already routes on engine-qualified thread ids like `claude:<id>`).
struct ClawdexTurnAttributes: ActivityAttributes {
    public typealias ContentState = TurnState

    /// Engine display label, mirrors the bridge's
    /// `BridgeRuntimeEngine::display_label()` (main.rs:18713):
    /// "Codex" | "OpenCode" | "Cursor" | "pi" | "Claude Code".
    let engineLabel: String

    /// Lowercase engine key used for picking the engine glyph/tint, mirrors the
    /// engine-qualified id prefix: "codex" | "opencode" | "cursor" | "pi" |
    /// "claude" (see `parse_engine_qualified_id`, main.rs:18973).
    let engineKey: String

    /// Human-readable project name — the bridge's `project_label`
    /// (the working directory's folder name; main.rs:1343).
    let project: String

    /// Engine-qualified thread id (e.g. `claude:abc123`) for deep linking.
    let threadId: String

    /// When the turn started (set at request time). Used to drive the live
    /// elapsed timer locally via `Text(timerInterval:)` so the OS animates the
    /// counter without a push per second.
    let startedAt: Date

    /// The dynamic, pushable state of the turn.
    struct TurnState: Codable, Hashable {
        /// Coarse turn status. Kept as a String (not an enum) so the APNs JSON
        /// `content-state` produced by the bridge maps 1:1 without a custom
        /// decoder. Expected values:
        ///   "running"  — turn in progress
        ///   "approval" — paused waiting for the user to approve/deny a tool call
        ///   "input"    — paused waiting for user input
        ///   "done"     — turn completed (Activity should be ended shortly after)
        ///   "error"    — turn ended with an error
        var status: String

        /// Optional one-line summary (e.g. the reply preview the bridge already
        /// computes for turn-completed pushes, main.rs:1511 `take_reply_preview`).
        /// Capped short — Live Activities have tight layout budgets.
        var summary: String?

        /// Count of pending approvals (0 when not blocked). Lets the compact /
        /// minimal presentations show a badge without re-deriving from status.
        var pendingApprovals: Int

        /// Optional explicit elapsed seconds. Normally the UI prefers a local
        /// timer seeded from `startedAt`, but a terminal update can stamp the
        /// final elapsed value so the ended state shows a frozen duration.
        var elapsedSeconds: Int?

        // Convenience accessors used by the widget UI (see ClawdexTurnActivity.swift).
        var isRunning: Bool { status == "running" }
        var isBlocked: Bool { status == "approval" || status == "input" }
        var isTerminal: Bool { status == "done" || status == "error" }
    }
}
