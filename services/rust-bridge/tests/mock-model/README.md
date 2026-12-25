# The mock model

A stand-in for a model provider that answers the same way every time. With it the real Codex and
OpenCode run whole turns without an account, a model or a network. It needs Node 22.15 or newer and
no packages.

| File | What it holds |
|---|---|
| `server.mjs` | The server: OpenAI Responses and Chat Completions (both streamed), a list of models, and a sign-in page with account limits as ChatGPT has them |
| `scripts.mjs` | What the model answers |
| `setup.mjs` | For tests in Node: start the server, write the settings of Codex and OpenCode |
| `bridge.mjs` | Starts a bridge in a home folder of its own and talks to it like an app |
| `cases.mjs` | The cases of `scripts/e2e-agents.sh` |

## Choose an answer

Write `mock:<script> <argument>` into the prompt. The newest message with such a word counts; without
one the answer is `pong`. The server remembers nothing: the step of a script is the number of tool
results since that message. So turns can run side by side and in a new process.

| Script | Effect |
|---|---|
| `text`, `echo <text>`, `markdown`, `reasoning` | Plain answers, the last one with thoughts |
| `slow` | About 20 s of text |
| `shell [command]`, `fail`, `write [file]`, `parallel` | Commands: one, one that ends with 3, one that writes a file, two at once |
| `long-shell [command]`, `background` | A command of 15 s; one that goes on after the turn |
| `patch`, `patch-add`, `patch-delete` (each `[file]`) | Changes `src/greet.txt`, creates `src/new.txt`, deletes a file |
| `approval [command]`, `approval-prefix` | A command that wants to leave the sandbox of Codex |
| `plan`, `multi` | A checklist; a turn with thoughts, checklist, command, edit and text |
| `question`, `ask` | Questions that wait for the answer; questions of Codex that do not |
| `plan-mode` | A written plan of Codex in Plan mode |
| `subagent [script]` | Starts another agent, which gets `mock:<script>` |
| `limits` | The limits of a Codex account |
| `http-401`, `http-429`, `http-429-usage`, `http-500`, `http-400`, `context-window`, `failed`, `drop` | Failures of the provider |
| `inline [[...]]` | A script that is written in the prompt |

The scripts expect a Git repository with a file `src/greet.txt` whose first line is `hello world`.
`scripts.mjs` describes the parts of a script.

Agents also ask on their own, for a title or a summary. So one prompt makes several requests: do not
count them.

## Run it alone

```sh
node server.mjs --port 0 --exit-with-stdin
```

It prints one line when it is ready: `{"port":41234,"baseUrl":"http://127.0.0.1:41234/v1"}`.

| Option | Meaning |
|---|---|
| `--port <n>` | 0 takes any free port. Only this computer can reach it. |
| `--exit-with-stdin` | Ends when its input is closed, so that a test that dies leaves nothing behind |
| `--tls` | Also serves `https://localhost:<tlsPort>` with a certificate of its own (`caFile`). It needs `openssl`. Codex wants it after a sign-in with ChatGPT. |

`GET /requests` lists what the agents sent, `POST /reset` forgets it. `MOCK_DEVICE_POLLS` (2) says how
often Codex asks before the sign-in is done, `MOCK_GUARDIAN=deny` lets the reviewer of Codex say no,
`MOCK_GOAL` (`done`, `continue`, `blocked`) is the verdict about a goal of OpenCode, and
`MOCK_SUGGESTION` the next prompt that Codex suggests.
