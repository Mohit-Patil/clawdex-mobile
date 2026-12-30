# Setup and Operations

This guide is the detailed companion to the top-level `README.md`.

Other guides: [agents.md](agents.md) for the coding agents, [troubleshooting.md](troubleshooting.md) when something does not work.

## Choose the Agents

The bridge uses the agents that are installed on your computer: Codex, OpenCode, Claude and Cursor. Without a limit, every installed one is on. To limit the bridge, select agents in the wizard, or name them:

```bash
clawdex init --engines codex,opencode
```

From a source checkout, the equivalent command is:

```bash
npm run setup:wizard -- --engines codex,opencode
```

The first one is the agent for new chats. Use `--engine codex` for a single agent. The choice is stored in `.env.secure` as `BRIDGE_ENABLED_ENGINES`.

Sign in to each agent on the computer. For Cursor that is `cursor-agent login`, or a `CURSOR_API_KEY` from Cursor Dashboard > Integrations > User API Keys.

```bash
clawdex agents list             # state, versions, what to do
clawdex agents doctor           # the same, and checks of the bridge
clawdex agents install claude   # the adapter that Claude needs
clawdex trust <folder>          # let Codex use the settings that a project brings along
```

[agents.md](agents.md) says what each agent can do, how to add one of your own, and what `clawdex trust` means.

## Onboarding Output Cues

After `clawdex init`, expected sequence:

1. Secure config is written or reused
2. The bridge starts in the background
3. The wizard prints the bridge URL, token, and pairing QR for mobile onboarding
4. The wizard lists the agents that it finds on the computer

The bridge writes its log to `.bridge.log`, in the folder in which you ran `clawdex init`. Run the other `clawdex` commands in the same folder.

Published npm releases bundle prebuilt bridge binaries for `darwin-arm64`, `darwin-x64`, `linux-x64`, `linux-arm64`, `linux-armv7l`, and `win32-x64`. On those hosts, normal bridge startup does not require a Rust compile.

`clawdex init` does not run a project-local `npm install` for the published CLI path. The only required npm install there is `npm install -g clawdex-mobile@latest`.

Published CLI installs are bridge-only. They do not include the Expo workspace or mobile app source files.

## Manual Secure Setup (No Wizard)

### 1) Install dependencies

```bash
npm install
```

### 2) Generate secure runtime config

```bash
npm run secure:setup
```

To limit the bridge to some agents:

```bash
BRIDGE_ENABLED_ENGINES=codex,opencode npm run secure:setup
```

Creates/updates:

- `.env.secure` (bridge runtime config + token)
  - A file that other users of the computer may read did not come from the setup, but perhaps with the project that you cloned, and its settings can start any program. `clawdex init`, `clawdex agents`, `clawdex upgrade` and the start of the bridge ask whether it is yours before they use it. Without a terminal they refuse. Windows has no such check
- `apps/mobile/.env` (repo checkout only, for local mobile dev builds)

### 3) Start bridge

```bash
npm run secure:bridge
```

### 4) Pair from the mobile app

Open the installed mobile app on your phone, then scan the bridge QR. If needed, enter the bridge URL manually (for example `http://100.x.y.z:8787` or `http://192.168.x.y:8787`). The chosen bridge URL is stored on-device and can be changed later in Settings.

### Update, and Go Back

```bash
clawdex upgrade --restart
```

This stops the bridge, installs the latest version and runs `clawdex init`. Your token and your own lines in `.env.secure` stay. From a version before 5.2, the bridge gets a new token: pair the phone again.

What is different after an update from version 5:

- Agents run over ACP. Codex needs version 0.166.0 or newer and Node.js 18.17 or newer. `clawdex agents list` tells you what is missing.
- Cursor runs through its own program `cursor-agent`. Chats of the old Cursor integration are not listed.
- An empty `BRIDGE_TERMINAL_ALLOWED_COMMANDS=` now means the usual four commands, `pwd`, `ls`, `cat` and `git`. Set it to `*` to allow every command.
- If `BRIDGE_ENABLED_ENGINES` is not set, every installed agent is on.
- A folder with its own agent settings opens only after `clawdex trust`.

To go back:

```bash
clawdex stop
clawdex upgrade --version 5.2.3
clawdex init
```

Version 5.2.3 does not know Claude. It does not start if `BRIDGE_ACTIVE_ENGINE` or the only entry of `BRIDGE_ENABLED_ENGINES` is `claude`. Select Codex or OpenCode before you go back.

### In-app Bridge Maintenance

For secure-launcher installs, the mobile Settings screen can trigger bridge maintenance safely.

- Open `Settings > Bridge Maintenance`
- Tap `Restart bridge safely` to stop the current bridge and start it again with the settings in `.env.secure`
- This ends running turns. The app disconnects for a moment

Published `clawdex-mobile` CLI installs also expose `Update bridge`.

- `Update bridge` stops the current bridge, runs `npm install -g clawdex-mobile@latest`, and starts the bridge again
- If the installation fails, the bridge that is installed starts again. `.bridge-updater.log` says what went wrong

Source checkouts expose only the restart action because repo-specific update logic is not safe to automate generically from mobile.

## Local Mobile Development Only

If you are developing the mobile app from this repo, start Expo separately:

```bash
npm run mobile
```

`npm run mobile` uses `scripts/start-expo.sh`, which sets `REACT_NATIVE_PACKAGER_HOSTNAME` from your secure config so QR resolution is predictable.

If you want one command that switches the bridge between LAN/VLAN and Tailscale, preserves your
existing bridge token and agents, restarts the bridge in the background, and then opens
Expo:

```bash
npm run stack:lan
npm run stack:tailscale
```

Both wrappers call `scripts/start-mobile-stack.sh`. Pass `--expo ios` or `--expo android` if you
want the same flow but to open a native Expo run command instead of the default `mobile` mode.

## Advanced Knobs

Optional environment variables:

- `CLAWDEX_SETUP_VERBOSE=true` — show full installer output
- `CLAWDEX_BRIDGE_FORCE_SOURCE_BUILD=true` — ignore a bundled bridge binary and build from local Rust sources instead
- `EXPO_AUTO_REPAIR=true` — auto-repair React Native runtime on `npm run mobile`
- `EXPO_CLEAR_CACHE=true` — force `expo start --clear` via `npm run mobile`

## Local Browser Preview

The mobile app includes a `Browser` screen that can open loopback-only web apps from the bridge
machine inside the app itself.

Typical examples:

- `localhost:3000`
- `127.0.0.1:5173`
- `3000`

How it works:

- The app creates a short-lived preview session through the bridge RPC API
- The bridge serves a dedicated preview origin on a separate port
- HTTP requests, subresources, cookies, and WebSocket/HMR traffic are proxied from the phone to
  the bridge host's loopback target
- Browser runtime calls to other loopback origins on the host are also rewritten through the
  preview origin for `fetch`, XHR, `EventSource`, `WebSocket`, and form submissions

Current scope:

- Supports `http://` and `https://` loopback targets only
- Intended for local web dev servers such as Next.js, Vite, CRA, or simple static servers
- Separate local frontend/backend ports can work together inside the preview as long as the app
  reaches the backend through normal browser APIs or form posts
- Hard-coded absolute localhost asset URLs outside those browser APIs may still need a same-origin
  dev proxy in the app itself
- Does not preview native React Native simulator/device UI directly

For a concise list of supported cases and known limitations, see
`docs/browser-preview-limitations.md`.

## Teardown / Cleanup

```bash
npm run teardown
```

Can:

- stop the bridge
- also stop local Expo if you started it from this repo
- remove generated artifacts (`.env.secure`, `.bridge.log`, `.expo.log`, pid files)
- optionally reset `apps/mobile/.env` from `.env.example`
- optionally run `tailscale down`

Non-interactive mode:

```bash
npm run teardown -- --yes
```

This leaves Tailscale up, because the computer may need it for more.

## Environment Reference

### Bridge runtime (`.env.secure`, generated)

| Variable | Purpose |
|---|---|
| `BRIDGE_NETWORK_MODE` | bridge connectivity mode (`tailscale` or `local`) |
| `BRIDGE_HOST` | bind host for rust bridge |
| `BRIDGE_PORT` | bridge port (default `8787`) |
| `BRIDGE_PREVIEW_PORT` | browser preview port for proxied localhost web apps (default `BRIDGE_PORT + 1`) |
| `BRIDGE_CONNECT_URL` | externally reachable bridge base URL used for pairing/QR output |
| `BRIDGE_PREVIEW_CONNECT_URL` | externally reachable browser preview base URL |
| `BRIDGE_AUTH_TOKEN` | required auth token |
| `BRIDGE_ALLOW_QUERY_TOKEN_AUTH` | also accept the token in the address, `?token=`. Android needs it |
| `BRIDGE_ENABLED_ENGINES` | limits the bridge to these agents, separated by commas: `codex`, `opencode`, `claude`, `cursor` or the id of one of your own. Not set: every installed agent |
| `BRIDGE_ACTIVE_ENGINE` | agent for new chats |
| `CODEX_CLI_BIN` | Codex program, `codex` by default |
| `OPENCODE_CLI_BIN` | OpenCode program, `opencode` by default |
| `CLAUDE_CLI_BIN` | Claude Code program, `claude` by default |
| `CURSOR_CLI_BIN` | Cursor program, `cursor-agent` by default |
| `CLAWDEX_NODE_BIN` | Node.js that runs the adapters of Codex and Claude; only needed when the bridge does not find it by itself |
| `CLAWDEX_CODEX_ACP`, `CLAWDEX_CLAUDE_ACP` | path of another build of an adapter, for development |
| `CURSOR_API_KEY` | Cursor API key, instead of `cursor-agent login` |
| `CURSOR_MODEL` | model for new Cursor chats |
| `BRIDGE_WORKDIR` | absolute folder for terminal, Git and new chats without a folder |
| `BRIDGE_ALLOW_OUTSIDE_ROOT_CWD` | allow apps to use folders outside `BRIDGE_WORKDIR`: as terminal/git `cwd`, in the folder list and for images |
| `BRIDGE_ALLOW_INSECURE_NO_AUTH` | `true` runs the bridge without a token. Only for debugging on one computer |
| `BRIDGE_DISABLE_TERMINAL_EXEC` | `true` turns off terminal commands from the phone |
| `BRIDGE_TERMINAL_ALLOWED_COMMANDS` | programs that the terminal of the app may run, separated by commas. Empty or not set: `pwd,ls,cat,git`. `*`: every program |
| `BRIDGE_STATE_DIR` | folder for the files of the bridge, `~/.clawdex/bridge-<port>` by default |
| `BRIDGE_CHATGPT_ACCESS_TOKEN`, `OPENAI_API_KEY` | access for voice input, see `docs/voice-transcription.md` |
| `BRIDGE_MAX_VOICE_TRANSCRIPTION_BYTES` | largest recording, 100 MiB by default |
| `EXPO_ACCESS_TOKEN` | access token for the Expo push service, if your Expo project demands one |

These variables of version 5 have no effect any more: `BRIDGE_OPENCODE_HOST`, `BRIDGE_OPENCODE_PORT`, `BRIDGE_OPENCODE_SERVER_USERNAME`, `BRIDGE_OPENCODE_SERVER_PASSWORD`, `OPENCODE_SERVER_USERNAME`, `OPENCODE_SERVER_PASSWORD`, `CODEX_CLI_TIMEOUT_MS`, `CURSOR_APP_SERVER_BIN`, `BRIDGE_CHATGPT_ACCOUNT_ID` and `BRIDGE_CHATGPT_PLAN_TYPE`.

### Files of the bridge

| Place | Content |
|---|---|
| `.env.secure`, `.bridge.log` | Settings and log, in the folder in which you ran `clawdex init`. In a Git repository the bridge adds them to `.git/info/exclude`, because the token is in them |
| `~/.clawdex/bridge-<port>/` | What the bridge remembers: names and archive marks of chats, times of turns, trusted folders, devices for notifications. No text of your chats |
| `~/.clawdex/env-before-update-<id>` | Only during an update, when `.env.secure` lies in the folder of the package, which npm replaces: a copy of it. After an update that was cut off, the next start or update puts it back |
| `~/.clawdex/agents/` | The adapters of Codex and Claude |
| `~/.clawdex/agents.json` | Agents of your own, if you add some |
| `BRIDGE_WORKDIR/.clawdex-mobile-attachments` | Attachments from the phone. The bridge deletes them after 30 days |

The agents themselves store the chats. You can delete `~/.clawdex/bridge-<port>/` while the bridge is stopped: you lose names, marks, trust decisions and the devices for notifications, but no chat.

### Mobile runtime (`apps/mobile/.env`, generated/updated)

| Variable | Purpose |
|---|---|
| `EXPO_PUBLIC_HOST_BRIDGE_TOKEN` | token used by local mobile dev builds |
| `EXPO_PUBLIC_ALLOW_QUERY_TOKEN_AUTH` | query-token behavior for WebSocket auth fallback |
| `EXPO_PUBLIC_ALLOW_INSECURE_REMOTE_BRIDGE` | suppress insecure-HTTP warning |
| `EXPO_PUBLIC_PRIVACY_POLICY_URL` | in-app Privacy link |
| `EXPO_PUBLIC_TERMS_OF_SERVICE_URL` | in-app Terms link |
| `EXPO_PUBLIC_REVENUECAT_IOS_API_KEY` | RevenueCat public SDK key for iOS tip purchases |
| `EXPO_PUBLIC_REVENUECAT_ANDROID_API_KEY` | RevenueCat public SDK key for Android tip purchases |
| `EXPO_PUBLIC_REVENUECAT_TEST_STORE_API_KEY` | RevenueCat Test Store public SDK key for Expo Go / Store Client tip testing |
| `EXPO_PUBLIC_REVENUECAT_TIPS_OFFERING_ID` | optional RevenueCat offering identifier for the tip jar (`current` if omitted) |

If you enable the optional tip jar:

- Configure 4–5 non-subscription products in RevenueCat and attach them to a dedicated Offering
- Use consumables for repeatable “tip” tiers
- Enable In-App Purchase for the app’s Apple bundle identifier in App Store Connect / Apple Developer
- Use the RevenueCat Test Store SDK key in Expo Go; use the real iOS SDK key only in native builds/TestFlight/App Store builds
- Rebuild the native app after adding `react-native-purchases`

## Production Readiness Checklist

- Keep bridge network-private only by default (Tailscale/private LAN/VPN + host firewall)
- Require bridge auth with `BRIDGE_AUTH_TOKEN`
- Keep `BRIDGE_ALLOW_QUERY_TOKEN_AUTH=true` only on private networks (required for Android WS auth fallback)
- Do not set `BRIDGE_ALLOW_INSECURE_NO_AUTH=true` outside local debugging
- Scope `BRIDGE_WORKDIR` to minimal required root
- Use strict default approvals on mobile
- Treat `Session`/`Allow similar` approval actions as privileged
- Run bridge under a supervisor with restart policy
- Rotate bridge tokens periodically and on device loss
- Keep your agents, Node.js and the operating system updated

## Verifying Setup

### Bridge health

```bash
source .env.secure
curl "http://$BRIDGE_HOST:$BRIDGE_PORT/health"
```

Expected response contains `"status":"ok"`.

### In-app smoke test

1. Open app and verify Settings reports bridge connected
2. Set `Start Directory` from sidebar (optional)
3. Create a chat and send a prompt
4. Switch to Plan mode and send prompt that triggers clarifying options
5. Verify clarification flow can submit
6. Open Git from header and verify status/diff/commit/push behavior
7. Test attachment menu (`+`) with workspace path + phone file/image
8. Run long task and verify stop button interrupts run and transcript logs stop
9. Open `Browser`, enter `localhost:3000` or another active loopback dev port, and verify the page loads inside the app
10. Let the agent ask for approval of a command, with approvals set to `Normal`. Answer once with `Allow once` and once with `Deny`
11. Start a turn, lock the phone for a minute, and open the app again: the chat is complete
12. Follow a chat that runs in a terminal. Close it there, wait a minute, and send from the phone
13. Restart the bridge during a turn (`clawdex stop`, `clawdex init`): the turn shows as failed, and the next message works

## Chat Controls (Workspace, Model, Mode, Approvals)

### Choosing Start Directory

1. Open sidebar
2. Under `Start Directory`, pick either:
   - `Bridge default workspace`
   - a workspace path from existing chats
   - any folder on the bridge host via the built-in folder browser or manual path entry

Behavior:

- Applies to new chats
- Existing chats retain their own workspace unless changed

### Model and Slash Commands

Supported mobile slash commands:

- `/help`
- `/new`
- `/model [model-id]`
- `/plan [on|off|prompt]`
- `/status`
- `/rename <new-name>`
- `/compact`
- `/review`
- `/fork`
- `/diff`

### Plan Mode and Clarifications

- Plan mode works for Codex and Cursor. The mobile app cannot switch OpenCode to it
- Questions of the agent open in a dialog. OpenCode asks questions only from version 2 on
- A finished plan asks for your approval: `Allow once` implements it, `Deny` goes on planning

### Approval UX

Approval banner actions:

- `Deny`
- `Allow once`
- `Session`
- `Allow similar` (when available)

If you deny a command of Codex, the turn ends. Then write what it should do instead.

Approval events are surfaced via `bridge/approval.requested` and `bridge/approval.resolved`.

## NPM Release Automation

Workflow: `.github/workflows/npm-release.yml`

Required repo secret:

- `NPM_TOKEN`

Typical release flow (from `main`):

```bash
npm version patch
git push origin main --follow-tags
```

Automation verifies tag/version consistency and publishes to npm.

## API

| Path | What it is |
|---|---|
| `GET /health` | Answers when the bridge runs. Needs no token |
| `GET /status` | State of the bridge, the phones and the agents |
| `GET /rpc` | WebSocket for the mobile app: [legacy-contract.md](legacy-contract.md) |
| `GET /local-image` | Images on the computer, for the mobile app |
| `GET /v2/rpc` | WebSocket for new clients: [bridge-protocol.md](bridge-protocol.md) |
| `POST /v2/uploads`, `GET /v2/files` | Files for new clients |

From version 6 on, nothing that `legacy-contract.md` lists is removed from `/rpc`. `/v2/rpc` can gain fields and methods. If its protocol number changes, the old number works for 12 more months.

## Develop Without an Agent

```bash
node bin/clawdex.js dev-bridge
```

In a checkout with Rust, this starts a bridge with a scripted agent. It needs no account and leaves nothing behind. It prints its address and token as one line of JSON, and stops when its input is closed (Ctrl-D).

`scripts/e2e-agents.sh` tests the bridge with the real Codex and OpenCode and a stand-in for the model. It needs both programs, Node.js 22.15 and Rust, but no account. `.github/workflows/nightly.yml` runs it every night, together with the measurements of what the bridge costs. You can also start it by hand on GitHub.
