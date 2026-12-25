# Agents

The bridge starts the coding agents that are installed on your computer and speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP) with them. It does not install them, except for one small adapter, and it uses the sign-in that each agent already has.

## Which agents there are

| Agent | Program | Install | Sign in | State |
|---|---|---|---|---|
| Codex | `codex`, 0.166.0 or newer | `npm i -g @openai/codex` | `codex login` | Supported |
| OpenCode | `opencode`, 2.x is best | `curl -fsSL https://opencode.ai/install \| bash`, on Windows `npm i -g @opencode/cli` | `opencode auth login` | Supported |
| Claude | `claude`, 2.1.327 or newer | `npm i -g @anthropic-ai/claude-code`, then `clawdex agents install claude` | `claude`, then `/login` | Experimental |
| Cursor | `cursor-agent` | `curl https://cursor.com/install -fsS \| bash` | `cursor-agent login`, or `CURSOR_API_KEY` in `.env.secure` | Experimental |

Experimental means: nobody has tested whole chats with a real account against this bridge.

The mobile app shows Codex and OpenCode. It shows Cursor only when `.env.secure` names it, for example after `clawdex init --engines codex,opencode,cursor`. It does not show Claude or agents of your own.

Codex and Claude run through an adapter that needs Node.js: for Codex 18.17 or newer in line 18, or 20.3 and newer; for Claude 22 or newer. The Codex adapter is part of the bridge.

## See what works

```bash
clawdex agents list      # each agent, its version and what to do
clawdex agents doctor    # the same, and checks of the bridge; exit code 1 when something is wrong
```

Run them in the folder in which you ran `clawdex init`. The bridge looks for agents again every minute while a phone is connected, so you do not have to restart it after you install one.

## Choose agents

Without a limit, every installed agent is on. To limit the bridge:

```bash
clawdex stop
clawdex init --engines codex,opencode
```

The first one is the agent for new chats. This writes `BRIDGE_ENABLED_ENGINES` and `BRIDGE_ACTIVE_ENGINE` to `.env.secure`. If you choose all four, the first line is removed, because that is the default. The mobile app then does not show Cursor.

If an agent is not on the PATH, name its program in `.env.secure`: `CODEX_CLI_BIN`, `OPENCODE_CLI_BIN`, `CLAUDE_CLI_BIN` or `CURSOR_CLI_BIN`. `CLAWDEX_NODE_BIN` names the Node.js for the adapters.

## Add an agent of your own

Any program that speaks ACP over its standard input and output can be added in `~/.clawdex/agents.json`:

```json
{
  "agents": [
    {
      "id": "my-agent",
      "name": "My Agent",
      "command": "/opt/my-agent",
      "args": ["acp"],
      "env": { "MY_FLAG": "1" }
    }
  ]
}
```

- `id` has 1 to 32 characters: small letters, digits and `-`. `args` and `env` can be left out.
- The file must belong to you, and nobody else may be able to write to it. Otherwise the bridge ignores it: `chmod 600 ~/.clawdex/agents.json`.
- The bridge reads it when it starts. `clawdex agents list` shows the result, and says why an agent was left out.
- If `BRIDGE_ENABLED_ENGINES` is set, it must name the agent too.

## Folders with their own agent settings

A project can bring settings for an agent: `.codex/`, `opencode.json`, `opencode.jsonc`, `.opencode/`, `.claude/settings.json`, `.claude/settings.local.json` or `.mcp.json`. Such settings can start programs on your computer as soon as a chat opens there. So the bridge refuses to open a folder that has some until you agree. Look at the files first, then run:

```bash
clawdex trust <folder>                      # for Codex
clawdex trust --agent opencode <folder>
clawdex trust --agent claude <folder>
clawdex trust --list                        # your decisions
clawdex trust --remove <folder>             # take one back
```

- A decision counts for one agent and the whole Git project. A running bridge uses it at once.
- Codex: a folder for which Codex itself already has a decision needs no other one.
- OpenCode: a project in which you have used OpenCode on the computer before passes by itself.
- Cursor checks folders itself. Open the folder once with `cursor-agent` on the computer.
- OpenCode 2 applies new settings in a folder that it already has open, without a new question. The bridge cannot prevent that. Be careful when you pull changes that you have not read.

## What differs

| | Codex | OpenCode 2 | OpenCode 1 |
|---|---|---|---|
| Add a message to a running turn | Yes | Yes | It waits until the turn ends |
| Questions from the agent | Yes | Yes | No. The turn goes on without the question |
| Delete a chat | Yes | Yes | No |
| Rename a chat | The bridge keeps the name | The bridge keeps the name. OpenCode's own program shows the old one | As OpenCode 2 |
| Only one program can write to a chat | Yes, see [realtime](realtime-streaming-limitations.md) | No | No |

- OpenCode 2 converts the chats of OpenCode 1 when it first starts. There is no way back.
- "Normal" approvals in the mobile app use the mode `read-only` of Codex: it asks before edits, network access and writes. "YOLO" gives Codex full access without questions. OpenCode and Cursor follow their own settings and ignore this switch.
- If you deny a command of Codex, the turn ends. Then write what it should do instead.
- Cursor chats that were made with a bridge before version 6 are not listed any more.
