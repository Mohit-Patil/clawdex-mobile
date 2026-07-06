# Live Activity scaffold (NOT wired into the build)

These files are **reference groundwork** for the iOS Live Activity / Dynamic
Island feature. They are intentionally isolated here so that **nothing in this
directory is imported by the Expo/EAS build**:

- `app.json` does not reference this directory.
- No JS/TS in `apps/mobile/src` imports anything here.
- These `.swift` files are not part of any compiled Xcode target yet.

Adding any of this to the build prematurely (e.g. wiring it into `app.json`
plugins or creating the native target without the entitlements) could break the
next EAS build, so it stays out of the build until the full feature lands.

## Files

| File | Purpose |
|------|---------|
| `ClawdexTurnAttributes.swift` | The `ActivityAttributes` model: static turn identity (engine, project, threadId, startedAt) + pushable `ContentState` (status, summary, elapsed). |
| `ClawdexTurnActivity.swift` | The WidgetKit/ActivityKit `Widget`: lock-screen presentation + Dynamic Island (expanded / compact / minimal). |

These two files are what eventually get added to a native widget-extension
target. They compile only inside such a target (they `import ActivityKit`,
`WidgetKit`, `SwiftUI`), not inside the React Native app.

## How to actually ship it

This feature **cannot be created or verified in this environment** — it needs a
native ActivityKit widget-extension target plus an Xcode/EAS build. The full
step-by-step (Expo config plugin to add the target + entitlements, how to
start/update/end the Activity, and how the Rust bridge pushes updates from the
turn/approval events it already emits) lives in:

> `docs/live-activity-plan.md`

Start there.
