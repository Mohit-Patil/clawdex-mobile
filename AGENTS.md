# AGENTS

## Purpose

This repo is a monorepo for controlling the coding agents on a computer (Codex, OpenCode, Claude, Cursor) from a phone.

- Primary product path:
  - `apps/mobile`: Expo React Native client
  - `services/rust-bridge`: the bridge. It is a client of the Agent Client Protocol (ACP) and also serves terminal, Git, files, preview, voice and push
  - `bin/clawdex.js` + `scripts/*`: operator CLI and setup/runtime automation
  - `apps/ios`: native app for iPhone and iPad with iOS 26 and newer, uses `/v2/rpc`. From 6.0 on it is what the App Store gets
- Legacy/reference path:
  - `services/mac-bridge`: older TypeScript bridge with useful tests/reference code, but not the primary runtime

The bridge is intended for trusted/private networks only. Do not treat this repo as internet-safe by default.

## Read First

Use the existing docs as the source of truth instead of duplicating them in code comments or PR notes.

- Quick start and command map: `README.md`
- Agents, versions, sign-in, folder trust: `docs/agents.md`
- Wire contracts: `docs/bridge-protocol.md` (`/v2/rpc`) and `docs/legacy-contract.md` (`/rpc`, for the released apps), with their examples in `contracts/`
- Setup, secure env flow, verification, smoke tests, API summary: `docs/setup-and-operations.md`
- Troubleshooting and recovery commands: `docs/troubleshooting.md`
- Realtime/live-sync constraints: `docs/realtime-streaming-limitations.md`
- Voice transcription architecture: `docs/voice-transcription.md`
- Push notifications (bridge-sent turn/approval alerts): `docs/push-notifications.md`
- EAS and native build/release notes: `docs/eas-builds.md`
- Releasing the native iOS app: `docs/ios-release.md`
- Open-source and notice obligations: `docs/open-source-license-requirements.md`
- App review template: `docs/app-review-notes.md`
- Cards in the mobile app: `docs/bridge-ui-surfaces.md`
- Mac menu bar app: `docs/macos-desktop-app.md`

`docs/plans/*` are historical design/implementation plans, not current operating policy. `docs/plans/2026-12-25-acp-bridge-design.md` explains why the bridge is built as it is; comments in the code name its sections.

## Repo Map

### Active code

- `apps/mobile`
  - `App.tsx`: app shell, drawer navigation, persisted settings
  - `src/api/*`: bridge client, websocket transport, typed contracts
  - `src/screens/*`: main UI surfaces
  - `src/components/*`: chat UI pieces
  - `plugins/withAndroidCleartextTraffic.js`: Android manifest patch for local/insecure bridge access
- `services/rust-bridge`
  - `src/lib.rs`, `src/bridge.rs`: start, and how the parts are joined
  - `src/agents/*`: which agents there are, finding and starting them, folder trust
  - `src/acp/*`: the ACP connection; `profile.rs` holds what is special about each agent
  - `src/core/*`: sessions, turns, items, requests. It knows neither agents nor clients
  - `src/v2/*`, `src/legacy/*`: the two client contracts on top of the core
  - `src/server/*`: HTTP and WebSocket
  - `src/services/*`: Git, terminal, files, uploads, preview, voice, push, update
  - `src/testing/*`, `tests/scripted_agent`, `tests/mock-model`: fakes, a scripted agent, a stand-in for the model
  - `vendor/acp/*`: the Codex adapter and its lock. Only `scripts/update-acp-adapters.js` changes them
- `contracts/*`
  - example frames and recorded agent sessions that the bridge and the apps test against
- `apps/macos`: menu bar app for the Mac that runs the bridge
- `apps/ios`: native iOS app
- `scripts/*`
  - secure setup/start helpers, agents and trust commands, Expo bootstrap, service stop/cleanup, version sync
- `.github/workflows/*`
  - CI, nightly measurements and tests with real agents, npm release, iOS checks, and Pages publishing
- `site/*`
  - static support/privacy/terms site

### Legacy or easy-to-confuse paths

- `services/mac-bridge/*`: legacy TypeScript bridge; useful for reference and tests, not the default runtime
- `apps/mobile/ios`, `apps/mobile/android`: not checked in. Expo generates them for a native build; do not mix them up with `apps/ios`

### Generated/vendor paths to avoid editing by hand

- `node_modules/*`
- `.expo/*`
- `apps/mobile/ios/*`, `apps/mobile/android/*`
- `services/rust-bridge/vendor/acp/*`
- `contracts/acp/*.jsonl` (recordings)

## Current Architecture

### Mobile app

- The mobile app is a custom shell, not React Navigation based.
- `apps/mobile/App.tsx` creates exactly one `HostBridgeWsClient` and one `HostBridgeApiClient`, persists app settings, owns the custom drawer, and switches screens via local state.
- The primary screens are:
  - `src/screens/MainScreen.tsx`
  - `src/screens/GitScreen.tsx`
  - `src/screens/SettingsScreen.tsx`
  - `src/screens/OnboardingScreen.tsx`
  - `src/screens/PrivacyScreen.tsx`
  - `src/screens/TermsScreen.tsx`
- `src/screens/TerminalScreen.tsx` exists but is not currently routed from `App.tsx`.
- `src/screens/MainScreen.tsx` is very large and is the main product surface. Treat edits there surgically.

### Bridge/runtime

- The supported backend is `services/rust-bridge`.
- The bridge exposes:
  - `GET /health`
  - `GET /status`: state of the bridge, the phones and the agents
  - `GET /rpc`: WebSocket JSON-RPC for the released apps. Frozen: nothing in `docs/legacy-contract.md` may be removed
  - `GET /v2/rpc`, `POST /v2/uploads`, `GET /v2/files`: the protocol for new clients
  - `GET /local-image` for mobile image rendering of local/absolute paths
- Each agent is one process that speaks ACP over stdio. OpenCode and Cursor speak it themselves; Codex and Claude run through a Node.js adapter.
- What only one agent does belongs in its profile (`src/acp/profile.rs`), not in `src/core`.
- The agents store the conversations. The bridge stores only marks, turn times, trust decisions and devices, in `~/.clawdex/bridge-<port>/`.

### Realtime model

- The core keeps the state of open sessions. `/v2/rpc` sends a snapshot and then numbered changes; `/rpc` translates the same changes into the events of the released apps, with replay through `bridge/events/replay`.
- A chat that runs in another program is read again every 2 seconds and shows finished items only.
- If work touches missing live updates, read `docs/realtime-streaming-limitations.md` before changing the bridge or mobile sync loop.

## Primary Workflows

### Preferred operator flow

- Published CLI:
  - `clawdex init`
  - `clawdex stop`
  - `clawdex agents list`, `clawdex agents doctor`
  - `clawdex trust <folder>`
- Monorepo equivalents:
  - `npm run setup:wizard`
  - `npm run stop:services`

### Root scripts

From repo root:

- `npm run mobile`
- `npm run ios`
- `npm run android`
- `npm run bridge`
- `npm run bridge:ts`
- `npm run secure:setup`
- `npm run secure:bridge`
- `npm run secure:bridge:dev`
- `npm run teardown`
- `npm run lint`
- `npm run typecheck`
- `npm run build`
- `npm run test`
- `npm run version:sync`

### Important operational details

- `scripts/start-expo.sh` bootstraps Expo, attempts runtime repair if needed, and sets `REACT_NATIVE_PACKAGER_HOSTNAME` from `.env.secure` or Tailscale/LAN discovery.
- `scripts/start-bridge-secure.sh` sources `.env.secure` and runs the Rust bridge in dev or release mode.
- `npm run bridge` is only a shorthand for local development and does not load `.env.secure`.
- Do not restart the running bridge automatically as part of debugging or verification unless the user explicitly asks for a restart.
- Work on the Expo app is run from `apps/mobile`, work on the native iOS app from Xcode with `apps/ios/Clawdex.xcodeproj`.
- `node bin/clawdex.js dev-bridge` starts a bridge with a scripted agent, without an account, for work on the apps.

## Environment and Config

### Bridge

Canonical examples:

- `services/rust-bridge/.env.example`
- `services/mac-bridge/.env.example`

Important Rust bridge env knobs:

- `BRIDGE_HOST`
- `BRIDGE_PORT`
- `BRIDGE_WORKDIR`
- `BRIDGE_AUTH_TOKEN`
- `BRIDGE_ALLOW_INSECURE_NO_AUTH`
- `BRIDGE_ALLOW_QUERY_TOKEN_AUTH`
- `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD`
- `BRIDGE_DISABLE_TERMINAL_EXEC`
- `BRIDGE_TERMINAL_ALLOWED_COMMANDS`
- `BRIDGE_ENABLED_ENGINES`, `BRIDGE_ACTIVE_ENGINE`
- `CODEX_CLI_BIN`, `OPENCODE_CLI_BIN`, `CLAUDE_CLI_BIN`, `CURSOR_CLI_BIN`
- `CLAWDEX_NODE_BIN`

`docs/setup-and-operations.md` explains all of them.

### Mobile

Canonical example:

- `apps/mobile/.env.example`

Important mobile env knobs:

- `EXPO_PUBLIC_HOST_BRIDGE_TOKEN`
- `EXPO_PUBLIC_ALLOW_QUERY_TOKEN_AUTH`
- `EXPO_PUBLIC_ALLOW_INSECURE_REMOTE_BRIDGE`
- `EXPO_PUBLIC_PRIVACY_POLICY_URL`
- `EXPO_PUBLIC_TERMS_OF_SERVICE_URL`

Current behavior:

- Bridge URL is primarily set in onboarding and persisted in app settings.
- `EXPO_PUBLIC_HOST_BRIDGE_URL` is legacy/fallback behavior, not the main source of truth.

## Editing Rules For This Repo

- Prefer changing active source files under `apps/mobile/src` and `services/rust-bridge/src`.
- A wire shape changes only together with its document (`docs/bridge-protocol.md` or `docs/legacy-contract.md`) and its example in `contracts/`, in one commit. For `/rpc`, `apps/mobile/src/api/*` is the reader.
- If you change secure setup/runtime behavior, check:
  - `scripts/setup-wizard.sh`
  - `scripts/setup-secure-dev.sh`
  - `scripts/start-bridge-secure.sh`
  - `scripts/start-expo.sh`
  - `docs/setup-and-operations.md`
  - `docs/troubleshooting.md`
- `npm run version:sync` copies the version of the root package to `services/rust-bridge/package.json`, `Cargo.toml` and `Cargo.lock`. The release workflow builds the bridge with `cargo --locked`, so a stale bridge package version in the lockfile will fail every binary job before publish.
- Do not edit vendored/generated files unless the change is deliberately maintained through a script or checked-in config.

## Testing Expectations

### Automated checks

From repo root:

- `npm run lint`
- `npm run typecheck`
- `npm run build`
- `npm run test`

Workspace-specific:

- `npm run -w apps/mobile lint`
- `npm run -w apps/mobile typecheck`
- `npm run -w apps/mobile test`
- `cargo fmt --check` / `cargo clippy --locked --all-targets -- -D warnings` / `cargo test --locked` in `services/rust-bridge`
- `node --test scripts/tests/*.test.js`
- `scripts/e2e-agents.sh`: the bridge with the real Codex and OpenCode and a stand-in for the model, without an account. It runs every night, not for every change

### Existing test coverage

- `apps/mobile` has Jest unit tests for API mapping, websocket logic, notification helpers, and small UI helpers
- `services/mac-bridge` has the densest unit-test coverage among service layers
- `services/rust-bridge` has unit tests beside the code, tests against `contracts/` in `tests/`, and tests of a whole running bridge in `tests/edges`
- `scripts/tests` covers the command line and the setup scripts

### Manual smoke tests

Use `docs/setup-and-operations.md` as the canonical smoke-test runbook. Minimum manual validation for meaningful product changes usually includes:

- onboarding / connection
- creating and running a chat
- approvals or plan-mode flow when relevant
- git actions if git-related code changed
- attachments or voice if those paths changed

## Security Guardrails

- Treat the bridge as private-network only.
- Never expose the current bridge directly to the public internet.
- `BRIDGE_ALLOW_INSECURE_NO_AUTH=true` disables auth and is for local debugging only.
- Bearer auth is preferred; query-token auth exists for mobile compatibility and Android WebSocket fallback.
- `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD` defaults to permissive behavior unless explicitly disabled. Be careful when changing terminal/git cwd logic.
- Agent settings in a project folder can start programs. No path to an agent may skip the trust check in `src/agents/trust.rs`.
- Terminal execution and git mutation are high-risk surfaces. Any new execution endpoint needs explicit auth and scope review first.

## Common Pitfalls

- Two iOS apps exist. `apps/ios` is the native one, for iOS 26 and newer. `apps/mobile` (Expo) makes the Android app and stays on iPhones below iOS 26.
- Real devices must use LAN/Tailscale bridge URLs, not localhost.
- `MainScreen.tsx` is very large; broad refactors there are risky.
- Internal release bumps can fail in GitHub Actions if `services/rust-bridge/Cargo.lock` still references the previous `codex-rust-bridge` version. When package versions change, verify `cargo check --locked` passes in `services/rust-bridge` before triggering the release workflow.
- Android cleartext bridge access is intentionally enabled by the Expo config plugin for local/private HTTP development.
- Worklets/Reanimated issues are usually cache/install problems, not missing config. `babel.config.js` already includes the required plugin.
- If setup, auth, Expo startup, QR/networking, or interrupt behavior breaks, use `docs/troubleshooting.md` instead of reinventing recovery steps.

## When To Update Docs

Update the relevant docs when changing these areas:

- Agents, their versions, or folder trust:
  - `docs/agents.md`
- What a notification contains:
  - `docs/push-notifications.md`, `docs/privacy-policy.md` and `site/privacy/index.html`
- Which addresses a page of an agent may load from (`PageDocument` in `apps/ios`):
  - `docs/privacy-policy.md` and `site/privacy/index.html`
- Setup, env flow, bridge start, or verification:
  - `docs/setup-and-operations.md`
- Runtime recovery steps:
  - `docs/troubleshooting.md`
- Realtime/live-sync behavior:
  - `docs/realtime-streaming-limitations.md`
- Voice recording/transcription behavior:
  - `docs/voice-transcription.md`
- EAS/native build or store release flow:
  - `docs/eas-builds.md`
- Legal/license obligations:
  - `docs/open-source-license-requirements.md`
  - `docs/privacy-policy.md`
  - `docs/terms-of-service.md`

Keep `AGENTS.md` as the repo-wide orientation layer. Keep detailed procedures in `docs/`.
