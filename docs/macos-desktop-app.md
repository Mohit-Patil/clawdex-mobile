# macOS Desktop App

This is the Mac-only replacement path for asking users to operate the `clawdex` npm package directly.

The product shape is:

- a native SwiftUI menu-bar app named Clawdex
- a bundled `codex-rust-bridge` binary in `Clawdex.app/Contents/Resources`
- first-run setup for work folder, phone-reachable host, port, token, and mobile defaults
- a Settings window for connection, engines (Codex, OpenCode, Claude, Cursor), approval mode, transcript visibility, appearance, and advanced pairing options
- menu-bar status for bridge health, connected phone clients, and the pairing QR
- no public internet exposure; the bridge remains private-network software

## Runtime Model

The desktop app owns the bridge process. It launches the Rust bridge with the same environment contract used by the npm package today:

- `BRIDGE_HOST`
- `BRIDGE_PORT`
- `BRIDGE_CONNECT_URL`
- `BRIDGE_AUTH_TOKEN`
- `BRIDGE_ALLOW_QUERY_TOKEN_AUTH`
- `BRIDGE_WORKDIR`
- `BRIDGE_ACTIVE_ENGINE`
- `BRIDGE_ENABLED_ENGINES`
- `CLAWDEX_NODE_BIN`, only when a Node path is set under Engines

Codex is always on. A switch for each other engine is under Engines. Claude and Cursor are experimental; Claude also needs `clawdex agents install claude` once. The app does not install agents: [agents.md](agents.md) has the commands.

Codex and Claude run on Node.js. An app started from the Finder does not see what a shell start file adds to the PATH, so the bridge searches the usual places by itself. The Node path field is for the case where it finds nothing or the wrong version.

The Settings window persists the same connection details shown in the menu bar. Engine changes are passed to the bridge on the next start through `BRIDGE_ACTIVE_ENGINE` and `BRIDGE_ENABLED_ENGINES`; mobile-facing defaults are also included in the pairing QR payload so the phone can consume them during pairing.

The npm package stays useful for source checkout development and non-Mac operators, but Mac users should eventually install the desktop app and pair their phone from the menu bar.

## Status Contract

The bridge exposes an authenticated `GET /status` endpoint and matching `bridge/status/read` RPC. The response is intentionally small:

```json
{
  "status": "ok",
  "at": "2026-05-14T00:00:00Z",
  "uptimeSec": 12,
  "connectedClients": 1,
  "devices": [
    {
      "clientId": 1,
      "clientType": "unknown",
      "clientName": "Unknown device",
      "connectedAt": "2026-05-14T00:00:00Z",
      "lastSeenAt": "2026-05-14T00:00:01Z"
    }
  ],
  "agents": [
    { "id": "codex", "name": "Codex", "state": "ready", "message": null },
    {
      "id": "opencode",
      "name": "OpenCode",
      "state": "notInstalled",
      "message": "OpenCode was not found on this computer."
    }
  ]
}
```

`agents` lists the coding agents the bridge knows. `message` says why one cannot be used; the Engines settings show it under the agent's switch, for example "Node.js was not found on this computer."

The bridge stops its agents before it ends, which can take some seconds. The app shows "Stopping" until the process is gone, because the port is taken until then. A second click on Stop ends it at once.

Mobile can later pass `clientType=mobile&clientName=<device>` when opening `/rpc` so the menu bar shows friendly device names instead of generic clients.

## Build

Development run:

```sh
npm run desktop:mac
```

App bundle:

```sh
npm run desktop:mac:bundle
```

The bundle script builds the Rust bridge in release mode, builds the SwiftUI app, and writes `dist/macos/Clawdex.app`.

Sign the app bundle:

```sh
npm run desktop:mac:sign
```

The signing script signs the bundled Rust bridge first, then the Swift executable, then the outer `.app`. It prefers a `Developer ID Application` identity when one is installed and falls back to `Apple Development` for local testing. Public distribution needs a `Developer ID Application` certificate plus Apple notarization; an `Apple Development` signature validates locally but is not the final Gatekeeper-friendly release path.

Notarize and staple the app:

```sh
npm run desktop:mac:notarize
```

This expects a notary keychain profile named `clawdex-notary`. The script submits a ZIP to Apple, waits for acceptance, staples the ticket to `dist/macos/Clawdex.app`, verifies Gatekeeper acceptance, and writes `dist/macos/Clawdex-notarized.zip` for distribution.

## Next Slices

1. Add notarized `.dmg` distribution for the signed `.app`.
2. Add Launch at Login and a user-controlled auto-start switch.
3. Pass mobile device metadata during WebSocket connection.
4. Teach mobile onboarding to apply every optional pairing default.
5. Move network selection from raw host fields to Local Network and Tailscale choices.
6. Add update checks for both app and bundled bridge.
