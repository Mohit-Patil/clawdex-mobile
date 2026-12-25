# Live Updates and Their Limits

## Chats that you run from the phone

The bridge runs the agent and keeps the state of every open chat. Text, tools, approvals and questions reach the phone while they happen. The connection can break at any time: the turn goes on, and the app gets what it missed when it is back.

- `/rpc`, for the mobile app: events have numbers, and the app asks for the ones it missed (`bridge/events/replay`). It also reads the chat again. See [legacy-contract.md](legacy-contract.md).
- `/v2/rpc`: a client gets the state of a chat and then every change to it. After a break it says what it has. See [bridge-protocol.md](bridge-protocol.md).

The agents store the conversations, not the bridge. If the bridge itself restarts during a turn, that turn ends as failed and waiting messages are gone. Send again.

## Chats that run in a terminal

If you work with `codex` or `opencode` in a terminal, the phone can follow, with limits:

- It shows finished messages and finished tools, not text while it is written. The bridge reads an open chat every 2 seconds. The mobile app shows the change after about 5 seconds.
- It does not show that the agent works.
- It does not show an approval or a question that waits in the terminal. Answer it there.

If you want everything live, start the turn from the phone.

## Moving a Codex chat between terminal and phone

Only one program at a time can write to a Codex chat.

**From the terminal to the phone.** Close the chat in the terminal. Codex keeps its lock for about a minute after that. If you send earlier, the app says "This chat is open in another Codex client. Close it there, wait a minute, then send again." The message stays in the queue; nothing is lost.

**From the phone to the terminal.** When the turn has ended, the bridge gives the chat back after 2 minutes without use, and Codex can need one more minute. If you do not want to wait, stop the bridge with `clawdex stop`. That ends all running turns.

OpenCode has no lock. Do not write to the same chat from two places at once.

## If updates are missing

1. `clawdex agents doctor`, in the folder of the bridge. It says when an agent does not work.
2. The phone and the terminal must use the same user and the same agent data. For Codex that is `CODEX_HOME`, `~/.codex` when it is not set.
3. Look into `.bridge.log`.
