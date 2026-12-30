# Changelog

All notable changes to this project are documented in this file.

## 6.0.0 - 2026-12-28

### Added
- A native app for iPhone and iPad with iOS 26 and newer (`apps/ios`). It shows the images, pages, diagrams and files that agents make, takes over computers, drafts, saved prompts and pins from the earlier app, and keeps recent chats, pictures and files on the phone. iPhones below iOS 26 and Android keep the earlier app, which works with this bridge.
- The bridge speaks the Agent Client Protocol (ACP) with every agent. New agents: Claude (experimental, not shown in the mobile app yet) and agents of your own in `~/.clawdex/agents.json`.
- `clawdex agents list`, `clawdex agents doctor` and `clawdex agents install claude`: which agents work, and what to do when one does not.
- `clawdex trust <folder>`: a folder that brings its own agent settings opens only after you agree, because such settings can start programs on your computer.
- `/v2/rpc`, a new protocol for clients (`docs/bridge-protocol.md`). The released apps keep `/rpc`.
- Notifications for questions, for plans that wait for review and for failed turns.
- `clawdex dev-bridge`, a bridge with a scripted agent for work on the apps.
- Sessions know whether they were started from Clawdex, so that the native app can show only those.

### Improved
- One agent that fails no longer empties the chat list, and the bridge answers before the agents are ready.
- Stop always ends a turn. Approvals disappear when the turn or the agent has ended.
- Questions that came while the app was closed appear when you open it. Events that the app missed also survive a restart of the bridge.
- Attachments of 20 MiB work.
- Less data for the native app: the bridge sends only what changed, packs it, makes small previews of pictures, and sends a file again only when it is different. In a test, one answer with 20 commands took 25 KB, before 285 KB.
- "Update bridge" in the app works on every installation from npm.

### Changed
- Codex needs version 0.166.0 or newer, and Node.js 18.17 or newer on the computer.
- Cursor runs through its own program `cursor-agent` and is experimental. The bundled `cursor-app-server` is gone. Chats that were made with it are not listed.
- Without `BRIDGE_ENABLED_ENGINES` every installed agent is on.
- An empty `BRIDGE_TERMINAL_ALLOWED_COMMANDS` means `pwd`, `ls`, `cat` and `git`. Use `*` to allow every command.
- A Codex chat that runs in a terminal shows finished messages and tools on the phone, not text while it is written. You can send to it about a minute after you have closed it in the terminal.
- "Normal" approvals use the mode `read-only` of Codex. The number of questions can differ from before.
- Denying a command of Codex ends the turn. "Session" for an approval of OpenCode allows it once.
- Sub-agents appear inside their chat, not as chats of their own. Checklists appear as a tool row, and there is no card for Codex goals any more.
- The account page shows the type of the account, without email and plan.

### Removed
- `BRIDGE_OPENCODE_*`, `OPENCODE_SERVER_USERNAME`, `OPENCODE_SERVER_PASSWORD`, `CODEX_CLI_TIMEOUT_MS`, `CURSOR_APP_SERVER_BIN`, `BRIDGE_CHATGPT_ACCOUNT_ID` and `BRIDGE_CHATGPT_PLAN_TYPE` have no effect.

## 5.2.3 - 2026-05-30

### Added
- Push notifications for agent turn completion and approval requests. Because the app's WebSocket closes when backgrounded, the always-on bridge is the sender: devices register an Expo push token (`bridge/push/register`/`unregister`/`list`) and the bridge POSTs a minimal payload to the Expo push service, which relays via APNs (iOS) and FCM (Android). Auto-enabled on first bridge connect; Settings → Notifications is the override (opt out + per-event toggles). Foreground banners are suppressed; tapping a notification deep-links to the thread.
- Reply preview on turn-completed notifications: the agent's last reply line, whitespace-collapsed and capped at 140 characters. A reply snippet therefore transits Expo/Apple/Google when notifications are enabled; disclosed in the privacy policy and store data-safety answers.
- Actionable Approve/Deny buttons on approval notifications, resolved over the authenticated bridge WebSocket without opening the conversation.
- Android push support (Firebase project + FCM v1 credentials).
- Prompt library in the composer: save and one-tap-insert reusable prompts, with search and inline add/edit/delete.

### Improved
- Push delivery hardened for scale: retry with exponential backoff on Expo 429/5xx and transport errors, plus delayed receipt polling that prunes unregistered device tokens.
- Version synced to 5.2.3 across the monorepo (CLI, mobile app, and Rust bridge).

## 5.2.0 - 2026-05-18

### Added
- Cursor support alongside Codex and OpenCode.
- Bundled `cursor-app-server` in the published `clawdex-mobile` package.
- Bridge-driven mobile UI payload support for richer runtime details.

### Improved
- `clawdex init` now gives clearer Cursor API key setup guidance.
- Published-package setup now avoids source-checkout workspace assumptions.
- Bridge onboarding waits longer for first-start readiness.

### Fixed
- Cursor setup now fails visibly when the API key or app-server path is missing instead of falling through silently.

## 5.1.2 - 2026-04-07

### Added
- Local preview browser workflow with desktop and overview shells for mobile web inspection.
- App-wide font preference support in the mobile client.

### Improved
- Chat transcript tool-call UX now supports grouped tool-call inspection, per-call output expansion, and file-change labels that include changed filenames.
- Drawer, sheet, and chat header interactions feel smoother and more consistent across open/close, reconnect, and navigation flows.
- Composer and transcript responsiveness were tightened with lower rerender churn, more stable activity indicators, and cleaner compaction presentation.
- Browser preview controls, address handling, and preview session stability were refined for everyday use.
- Manual npm release runs can now build every packaged bridge target without publishing to npm.

### Fixed
- Bridge restart cleanup and maintenance behavior are more reliable during repeated local development cycles.
- Queued thread messages now use guaranteed-unique bridge queue item IDs during blocked-turn queuing.
- Bridge self-update now reports shutdown failures cleanly while still preserving status updates and `.env.secure` backup cleanup.
- Browser preview and mobile UI regressions caught during review and CI were resolved before release.

## 1.1.0 - 2026-02-23

### Added
- Full Git diff experience in mobile Git screen with unified diff parsing and per-file tabs.
- Diff summary with file count plus added/removed line totals.
- Per-file stage/unstage actions and bulk `Stage all` / `Unstage all` controls.
- Improved diff coverage for staged, unstaged, and untracked files in rust bridge.

### Improved
- File selection flow in diff viewer with loading feedback while switching files.
- Long file path display in Git screen now wraps onto multiple lines instead of truncating.

### Changed
- Commit behavior now commits staged changes only (no implicit `git add -A` before commit).
