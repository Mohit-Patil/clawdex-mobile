# Clawdex Mobile

<p align="center">
  <img src="https://raw.githubusercontent.com/Mohit-Patil/clawdex-mobile/main/screenshots/social/clawdex-social-poster-1200x675.png" alt="Clawdex social banner" width="100%" />
</p>

Run the coding agents on your computer from your phone: Codex, OpenCode and, as an experiment, Cursor. `clawdex-mobile` installs a small program, the bridge, on your computer. The mobile app connects to it over Tailscale or your local network.

This project is for trusted/private networking by default. Keep the bridge on a private network, leave bridge auth enabled, and do not expose it directly to the public internet.

## What You Get

- Mobile chat for Codex, OpenCode and Cursor
- One bridge for all agents, which speaks the [Agent Client Protocol](https://agentclientprotocol.com) with them
- Live run updates over WebSocket
- Approval and clarification flows in-app
- Voice-to-text, attachments, terminal, and Git actions

## Quick Start

Before you start:

- Node.js 20+
- npm 10+
- `git`
- at least one agent, installed and signed in on the computer: `codex` 0.166.0 or newer, `opencode` or `cursor-agent`

Install the mobile app:

- Android APK: <https://www.getclawdex.com/android-beta/>
- iOS: <https://apple.co/4rNAHRF>. The native app of version 6 needs iOS 26 and a bridge of version 6; older iPhones keep the earlier app.

Install the CLI and start the bridge:

```bash
npm install -g clawdex-mobile@latest
clawdex init
```

Then open the mobile app and connect using the printed bridge URL/token or pairing QR.
`clawdex init` writes config, starts the bridge in the background, and returns you to the shell. Bridge logs go to `.bridge.log`. `clawdex stop` stops it.

The npm package is bridge-only. It does not install Expo or the mobile source tree. On supported macOS, Linux, and Windows hosts it uses bundled bridge binaries, so normal startup does not compile Rust.
`clawdex init` and `clawdex stop` need `bash`: on Windows use WSL.

## Agents

The bridge finds the agents that are installed. This shows them, with what to do when one does not work:

```bash
clawdex agents list
```

Use the wizard of `clawdex init` or `--engines` to limit the bridge to some of them. The mobile app shows Cursor only when you name it:

```bash
clawdex stop
clawdex init --engines codex,opencode,cursor
```

If a project brings its own agent settings, the bridge asks you to trust the folder first, because such settings can start programs: `clawdex trust <folder>`.

[docs/agents.md](https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/agents.md) has the install commands, what each agent can do, Claude, and how to add an agent of your own.

## Monorepo Development

If you are working from source:

```bash
npm install
npm run setup:wizard
npm run mobile
```

For one-step restarts that switch the bridge network mode, reuse the existing token, start the
bridge in the background, and then launch Expo:

```bash
npm run stack:lan
npm run stack:tailscale
```

`stack:lan` is the local network path, so it also covers the same-device LAN/VLAN case.

For a checkout that uses only OpenCode:

```bash
npm run setup:wizard -- --engine opencode
```

Use `npm run setup:wizard -- --no-start` if you only want to write config.

## Main Commands

- `clawdex init [--engine codex|opencode|claude|cursor] [--engines codex,opencode,claude,cursor] [--no-start]`
- `clawdex stop`
- `clawdex agents list` / `clawdex agents doctor` / `clawdex agents install claude`
- `clawdex trust <folder> [--agent codex|opencode|claude]` / `clawdex trust --list` / `clawdex trust --remove <folder>`
- `clawdex dev-bridge` (in a checkout: a bridge with a scripted agent)
- `clawdex upgrade` / `clawdex update`
- `clawdex version`
- `npm run setup:wizard`
- `npm run secure:bridge`
- `npm run mobile`
- `npm run stack:lan`
- `npm run stack:tailscale`
- `npm run ios`
- `npm run android`
- `npm run stop:services`
- `npm run teardown`

## Docs

- Setup + operations: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/setup-and-operations.md>
- Agents: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/agents.md>
- Troubleshooting: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/troubleshooting.md>
- Live updates and their limits: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/realtime-streaming-limitations.md>
- Push notifications: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/push-notifications.md>
- Voice transcription internals: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/voice-transcription.md>
- Bridge protocol: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/bridge-protocol.md>, and the one of the released apps: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/legacy-contract.md>
- EAS builds: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/eas-builds.md>
- Open-source/license notes: <https://github.com/Mohit-Patil/clawdex-mobile/blob/main/docs/open-source-license-requirements.md>
