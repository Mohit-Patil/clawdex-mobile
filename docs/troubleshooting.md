# Troubleshooting

## Bridge startup seems slow

- An installation from npm brings the bridge for `darwin-arm64`, `darwin-x64`, `linux-x64`, `linux-arm64`, `linux-armv7l` and `win32-x64`. It compiles nothing and starts in seconds.
- If Rust compiles, you are in a source checkout, on another system, or in a package without the bridge program. The first build takes some minutes.
- If you want to skip the interactive wizard after initial setup, use `npm run secure:bridge`.

## Expo starts but QR/network is wrong

- This only applies when you are developing the mobile app locally from the repo.
- Re-run `npm run secure:setup`
- Confirm `.env.secure` has correct `BRIDGE_HOST`
- Restart `npm run mobile`

## Stop all running services quickly

Preferred:

```bash
clawdex stop
```

From repo checkout:

```bash
npm run stop:services
```

## Bridge auth errors (`401`, invalid token)

- For the shipped mobile app, rescan the bridge QR or update the stored token in Settings.
- For a local dev build, also ensure `BRIDGE_AUTH_TOKEN` in `.env.secure` matches `EXPO_PUBLIC_HOST_BRIDGE_TOKEN` in `apps/mobile/.env`.
- Restart the bridge after token changes.
- On secure-launcher installs, `Settings > Bridge Maintenance > Restart bridge safely` can do that from the phone.
- If you update from a version before 5.2, the bridge gets a new token. Pair the phone again.

## An update from the phone fails

- The bridge that is installed starts again by itself, and the app shows the reason.
- `.bridge-updater.log` and `.bridge-update-status.json` say more. They are in the folder of the package: `$(npm root -g)/clawdex-mobile`.
- Run `clawdex upgrade --restart` on the computer instead.

## The bridge does not start

- `.bridge.log` holds the reason, in the folder in which you ran `clawdex init`.
- If the port is taken, `clawdex stop` ends the other bridge of this folder. Or choose another `BRIDGE_PORT` in `.env.secure`.
- ".env.secure can have come with this folder" means that other users may read the file, as Git and unzip leave it. Run `clawdex init` in the folder and answer whether you made the file. On a disk without such rights (a Windows drive in WSL) the question comes each time: use a folder on another disk.
- "cannot write to ..." names a file in `~/.clawdex/bridge-<port>/`. The bridge works without it, but forgets names, trust decisions and devices at the next start. Give the folder back to your user.
- A file that ends with `.bad-<number>` there was broken. The bridge has put it aside and started with an empty one.

## Voice input: "Voice transcription is not set up on this computer."

- The bridge needs one of these: `OPENAI_API_KEY`, `BRIDGE_CHATGPT_ACCESS_TOKEN`, or a sign-in of Codex in `$CODEX_HOME/auth.json`.
- After `codex login` it works without a restart.
- "The transcription service does not accept the sign-in of this computer." means that the token is too old. Use Codex once, or run `codex login`.
- You can inspect whether Codex saved auth:

```bash
ls -la "${CODEX_HOME:-$HOME/.codex}/auth.json"
```

## Local browser preview does not open

- The in-app browser only supports loopback targets from the bridge host: `localhost`, `127.0.0.1`, or `::1`.
- Use entries like `localhost:3000`, `127.0.0.1:5173`, or just a port number.
- If a separate local API runs on another port, make sure the app reaches it through `fetch`, XHR, `EventSource`, `WebSocket`, or a normal form post so the preview runtime can rewrite it through the bridge.
- See `docs/browser-preview-limitations.md` for the current support boundaries and known caveats.
- If Browser reports preview is unavailable, check whether `BRIDGE_PREVIEW_PORT` is already in use on the host.
- By default the preview server binds to `BRIDGE_PORT + 1`.
- Restart the bridge after changing `BRIDGE_PREVIEW_PORT`.
- If the page shell loads but live reload does not, verify the target dev server is still serving its WebSocket/HMR endpoint locally.

## Tailscale issues

- Verify host and phone are on the same Tailscale network
- Check host IP (`tailscale ip -4`) and the bridge URL saved in the mobile app

## An agent does not work

Start here, in the folder in which you ran `clawdex init`:

```bash
clawdex agents doctor
```

It shows every agent with its state and what to do. The app shows the same sentences.

| What you see | What to do |
|---|---|
| "Codex is not installed on this computer." | Run the command that is named with it. If the program is installed in an unusual place, set `CODEX_CLI_BIN`, `OPENCODE_CLI_BIN`, `CLAUDE_CLI_BIN` or `CURSOR_CLI_BIN` in `.env.secure` |
| "Codex ... is too old. Version 0.166.0 or newer is needed." | `npm i -g @openai/codex@latest` |
| "Node.js was not found on this computer." | Install Node.js, or set `CLAWDEX_NODE_BIN` in `.env.secure` to the path of `node`. In the Mac app: `Settings > Engines > Node path` |
| "Node.js ... is too old for Codex." | Install the version that the sentence names, or a newer one |
| "The Claude adapter is not installed on this computer." | `clawdex agents install claude` |
| "Codex speaks a newer protocol than this bridge." | `clawdex upgrade --restart` |
| "Codex is signed out on this computer." | `codex login`; for Cursor `cursor-agent login`; for OpenCode `opencode auth login`. No restart is needed |
| "Codex stopped unexpectedly. Send again to restart it." | Send the message again. Other running turns of that agent have ended too |
| The agent stops at every start | The app shows the first line of its error. Run the agent once in a terminal to see more. Three starts in a minute are the limit; then wait a minute |
| "Codex did not answer in time." | Try again. After three calls without an answer the bridge starts the agent again |
| "Codex is turned off on this bridge." | `BRIDGE_ENABLED_ENGINES` in `.env.secure` does not name it. Run `clawdex stop`, then `clawdex init --engines` with all agents that you want |
| Cursor is not in the app | The app shows Cursor only when it is named: `clawdex stop`, then `clawdex init --engines codex,opencode,cursor` |

After a change of `.env.secure`, run `clawdex stop` and `clawdex init`.

## A folder is not opened: "This folder has its own ... settings"

The project brings settings for the agent, and these can start programs on your computer. Look at the files that the sentence names. If you trust them:

```bash
clawdex trust <folder>                    # Codex
clawdex trust --agent opencode <folder>   # OpenCode
```

Then try again. No restart is needed. [agents.md](agents.md) says more. If Cursor refuses a folder, open the folder once with `cursor-agent` on the computer.

## A turn fails or does not end

| What you see | What it means |
|---|---|
| "Turn failed" with a sentence about a limit | The usage limit of your account. Wait until it resets, then send again |
| "Turn failed" with another sentence | The model provider had an error. Send again |
| "The bridge restarted while this turn was running." | Waiting messages are gone too. Look at the chat first: the agent may have done a part of the work |
| "Note: Reconnecting... waiting for network" | The computer has no network. Codex goes on trying. Wait, or press Stop |
| The turn ends after Stop only some seconds later | The agent did not confirm. The bridge ends the turn after at most 20 seconds |
| Something goes on after Stop | OpenCode cannot stop a background command of a sub-agent. `clawdex stop` and `clawdex init` end it, and every other running turn |
| "Codex did not accept mode ... Nothing was sent." | The setup of your account or company does not allow this approval mode. Choose the other one in Settings |
| "Note: This request cannot be answered from this app. Press Stop to end the turn." | The agent offers no answer that the app knows. Press Stop |

## A chat cannot be opened or used

| What you see | What to do |
|---|---|
| "This chat is open in another Codex client. Close it there, wait a minute, then send again." | Close the chat in the terminal. Codex frees it about a minute later. Your message waits in the queue |
| "The agent no longer has this chat. You can still read what is cached here." | It was deleted in the agent. Start a new chat |
| "This chat is not on the computer any more." | The same, or it is a Cursor chat from a bridge before version 6 |
| A long chat opens slowly | The agent reads the whole history the first time |
| Chats of one agent are missing | The bridge cannot list them now. `clawdex agents doctor` says why |
| A chat in a terminal does not show live text on the phone | See [realtime-streaming-limitations.md](realtime-streaming-limitations.md) |

## Bridge build fails with `linker 'cc' not found`

This only applies when the bridge is building from Rust source instead of using a bundled binary.

Install C build tools:

```bash
sudo apt-get update && sudo apt-get install -y build-essential
```

Then retry `npm run secure:bridge`.

## iOS bundling error: `Unable to resolve "./BoundingDimensions"`

Manual recovery:

```bash
npm install --include=dev --force
npm install --include=dev --force -w apps/mobile
npm run -w apps/mobile start -- --clear
```

## Runtime errors: `[runtime not ready]` / `property is not writable`

Manual recovery:

```bash
rm -rf node_modules apps/mobile/node_modules
npm install --include=dev --force
npm install --include=dev --force -w apps/mobile
npm run -w apps/mobile start -- --clear
```

Also update Expo Go on your phone.

## Git operations fail

- Verify chat workspace is a valid git repo
- Verify remote auth/access for push

## Attachment upload issues

- Ensure mobile app has file/photo permissions
- File limit is `20 MB` per upload
- Uploads lie under `BRIDGE_WORKDIR/.clawdex-mobile-attachments`, one folder per month. The bridge deletes them after 30 days
- Ensure `BRIDGE_WORKDIR` is writable

## A folder or file on a Mac does not open

macOS asks before a program may open `Desktop`, `Documents` or `Downloads` for the first time. The question is on the screen of the Mac, and the app says that the computer did not open the file or folder.

- Allow it on the Mac, then try again
- To change the answer later: `System Settings > Privacy & Security > Files & Folders`

## Worklets/Reanimated mismatch

```bash
cd apps/mobile
npx expo install --fix
npm run start -- --clear
```

## No notifications

- Allow them in the settings of the phone and in the app under `Settings > Notifications`.
- The computer must reach `https://exp.host`. Only notifications are missing when it does not.
- No banner is shown while the app is open.

## A terminal command is refused

The terminal of the app runs `pwd`, `ls`, `cat` and `git`. To allow more, list them in `.env.secure`, for example `BRIDGE_TERMINAL_ALLOWED_COMMANDS=pwd,ls,cat,git,npm`, or set it to `*` for every command. Then run `clawdex stop` and `clawdex init`. No shell reads the command, so `;`, `|`, `&`, `<` and `>` do not work.
