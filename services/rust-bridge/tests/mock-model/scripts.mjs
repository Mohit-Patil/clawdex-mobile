// Canned model output. script = array of steps (or a function returning one); step = array of parts.
// Step N is sent after the model has received N tool results since the prompt that selected the script.
//
// parts:
//   { text, phase?, chunk?, everyMs? }        assistant text ($ARG = text after the script name, $RESULT = last tool result)
//   { reasoning }                             reasoning summary
//   { shell, escalate?, justification?, prefixRule?, yieldMs? }   run a command with whatever shell tool the agent offers
//   { edit: { path, old, new } | { path, add } | { path, new: null } }   change / create / delete a file
//   { patch: '*** Begin Patch…' }             a raw patch with several files / hunks (needs an apply_patch or patch tool)
//   { plan: [{ step, status }], explanation? }   update_plan (codex) or todowrite (opencode)
//   { call, args, namespace? } / { custom, input }   a literal function / custom tool call
//   { delayMs }                               wait
//   { usage }                                 override the usage of the final event (Responses API)
//   { headers: { name: value } }              extra HTTP response headers (codex reads its rate limits from x-codex-* headers)
//   { httpError: { status, body?, headers? } }   fail the request with that HTTP status
//   { failed: { code, message } }             end the stream with response.failed
//   { drop: true }                            cut the connection mid stream
export const scripts = {
  text: [[{ text: "pong" }]],
  echo: [[{ text: "$ARG" }]],
  markdown: [
    [
      {
        text: '# Title\n\nSome *markdown* with `code`.\n\n```js\nconsole.log("hi");\n```\n\n- one\n- two\n',
      },
    ],
  ],
  reasoning: [
    [
      { reasoning: "**Thinking about it**\n\nThe user wants a short answer." },
      { text: "The answer is 42." },
    ],
  ],
  shell: ({ arg }) => [
    [{ shell: arg || "echo hello-from-shell; ls" }],
    [{ text: "The command finished." }],
  ],
  fail: [[{ shell: "echo to-stderr 1>&2; exit 3" }], [{ text: "The command failed." }]],
  write: ({ arg }) => [
    [{ shell: `echo written > ${arg || "out.txt"} && cat ${arg || "out.txt"}` }],
    [{ text: "Wrote the file." }],
  ],
  approval: ({ arg }) => [
    [
      {
        shell: arg || "touch approved.txt && echo approved",
        escalate: true,
        justification: "Do you want to allow creating approved.txt?",
      },
    ],
    [{ text: "Approval flow finished." }],
  ],
  "approval-prefix": [
    [
      {
        shell: "touch approved.txt",
        escalate: true,
        justification: "Allow touch?",
        prefixRule: ["touch"],
      },
    ],
    [{ text: "Approval flow finished." }],
  ],
  patch: ({ arg }) => [
    [{ edit: { path: arg || "src/greet.txt", old: "hello world", new: "hello mock" } }],
    [{ text: "Patched the file." }],
  ],
  "patch-add": ({ arg }) => [
    [{ edit: { path: arg || "src/new.txt", add: "line one\nline two\n" } }],
    [{ text: "Added the file." }],
  ],
  "patch-delete": ({ arg }) => [
    [{ edit: { path: arg || "src/greet.txt", old: "hello world", new: null } }],
    [{ text: "Deleted the file." }],
  ],
  plan: [
    [
      {
        plan: [
          { step: "Read the code", status: "in_progress" },
          { step: "Change the code", status: "pending" },
        ],
      },
    ],
    [
      {
        plan: [
          { step: "Read the code", status: "completed" },
          { step: "Change the code", status: "in_progress" },
        ],
      },
    ],
    [
      {
        plan: [
          { step: "Read the code", status: "completed" },
          { step: "Change the code", status: "completed" },
        ],
      },
    ],
    [{ text: "Plan complete." }],
  ],
  // ~20 s of slowly streamed text: cancel, steering and concurrent prompt tests
  slow: [
    [
      {
        text: Array.from({ length: 200 }, (_, i) => `tick ${i} `).join(""),
        chunk: 9,
        everyMs: 100,
      },
    ],
  ],
  // a command that keeps running while the turn is open
  "long-shell": ({ arg }) => [
    [
      {
        shell:
          arg || "for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do echo tick $i; sleep 1; done",
      },
    ],
    [{ text: "Long command done." }],
  ],
  background: ({ tools }) => [
    [
      tools.includes("shell") && tools.includes("subagent")
        ? {
            call: "shell",
            args: { command: "for i in 1 2 3 4; do echo bg $i; sleep 1; done", background: true },
          } // opencode 2
        : { shell: "for i in $(seq 1 30); do echo bg $i; sleep 1; done", yieldMs: 1000 },
    ],
    [{ text: "Started it in the background." }],
  ],
  multi: [
    [
      { reasoning: "**Planning**\n\nI will look, then edit." },
      { text: "Let me look at the repo.", phase: "commentary" },
      {
        plan: [
          { step: "Look", status: "in_progress" },
          { step: "Edit", status: "pending" },
        ],
      },
    ],
    [{ shell: "cat src/greet.txt" }],
    [{ edit: { path: "src/greet.txt", old: "hello world", new: "hello multi" } }],
    [
      {
        plan: [
          { step: "Look", status: "completed" },
          { step: "Edit", status: "completed" },
        ],
      },
    ],
    [{ text: "All done.", phase: "final_answer" }],
  ],
  parallel: [[{ shell: "echo one" }, { shell: "echo two" }], [{ text: "Both ran." }]],
  question: ({ tools }) =>
    tools.includes("question") // opencode 2
      ? [
          [
            {
              call: "question",
              args: {
                questions: [
                  {
                    question: "Which color?",
                    header: "Color",
                    options: [
                      { label: "Red", description: "Warm" },
                      { label: "Blue", description: "Cold" },
                    ],
                  },
                  {
                    question: "Which sizes?",
                    header: "Sizes",
                    multiple: true,
                    options: [
                      { label: "S", description: "Small" },
                      { label: "L", description: "Large" },
                    ],
                  },
                ],
              },
            },
          ],
          [{ text: "You answered: $RESULT" }],
        ]
      : [
          [
            {
              call: "request_user_input",
              args: {
                questions: [
                  {
                    id: "color",
                    header: "Color",
                    question: "Which color?",
                    options: [
                      { label: "Red", description: "Warm" },
                      { label: "Blue", description: "Cold" },
                    ],
                  },
                ],
              },
            },
          ],
          [{ text: "You answered: $RESULT" }],
        ],
  // codex account limits: a five hour window at 42 %, a weekly window at 7 %, credits
  limits: [
    [
      {
        headers: {
          "x-codex-primary-used-percent": "42",
          "x-codex-primary-window-minutes": "300",
          "x-codex-primary-reset-at": "1893456000",
          "x-codex-secondary-used-percent": "7",
          "x-codex-secondary-window-minutes": "10080",
          "x-codex-secondary-reset-at": "1893888000",
          "x-codex-credits-has-credits": "true",
          "x-codex-credits-unlimited": "false",
          "x-codex-credits-balance": "12.5",
        },
      },
      { text: "pong" },
    ],
  ],
  // codex collaboration tools: the parent spawns a child, waits for it and answers
  subagent: ({ arg, tools }) =>
    tools.includes("subagent") // opencode 2
      ? [
          [
            {
              call: "subagent",
              args: {
                agent: "general",
                description: "Look around",
                prompt: `mock:${arg || "shell echo from-the-child"}`,
              },
            },
          ],
          [{ text: "The subagent finished." }],
        ]
      : tools.includes("task") // opencode 1
        ? [
            [
              {
                call: "task",
                args: {
                  subagent_type: "general",
                  description: "Look around",
                  prompt: `mock:${arg || "shell echo from-the-child"}`,
                },
              },
            ],
            [{ text: "The subagent finished." }],
          ]
        : [
            [
              {
                call: "spawn_agent",
                namespace: "collaboration",
                args: {
                  task_name: `child_${(arg || "shell").split(" ")[0].replace(/[^a-z0-9]/g, "_")}`,
                  fork_turns: "none",
                  message: `mock:${arg || "shell echo from-the-child"}`,
                },
              },
            ],
            [{ call: "wait_agent", namespace: "collaboration", args: { timeout_ms: 10000 } }],
            [{ text: "The subagent finished." }],
          ],
  // codex async questions, and the blocking plan mode variant is `question` above
  ask: [
    [
      {
        call: "request_user_input_async",
        namespace: "functions",
        args: {
          questions: [
            { title: "Which environment?", options: ["Staging", "Production"] },
            { title: "Any notes?" },
          ],
        },
      },
    ],
    [{ text: "I asked, and keep working.", delayMs: 1500 }],
  ],
  // codex plan mode (collaboration_mode=plan): the plan block becomes a markdown plan and an "implement this plan?" request
  "plan-mode": [
    [
      {
        text: "Here is my plan.\n\n<proposed_plan>\n# Greeting plan\n\n1. Read src/greet.txt\n2. Change the greeting\n</proposed_plan>\n",
      },
    ],
  ],
  "http-401": [
    [
      {
        httpError: {
          status: 401,
          body: {
            error: {
              message: "Incorrect API key provided",
              type: "invalid_request_error",
              code: "invalid_api_key",
            },
          },
        },
      },
    ],
  ],
  "http-429": [
    [
      {
        httpError: {
          status: 429,
          body: {
            error: {
              message: "Rate limit reached for mock-model",
              type: "rate_limit_exceeded",
              code: "rate_limit_exceeded",
            },
          },
        },
      },
    ],
  ],
  "http-429-usage": [
    [
      {
        httpError: {
          status: 429,
          body: {
            error: {
              type: "usage_limit_reached",
              message: "The usage limit has been reached",
              plan_type: "plus",
              resets_at: 1893456000,
            },
          },
        },
      },
    ],
  ],
  "http-500": [[{ httpError: { status: 500 } }]],
  "http-400": [
    [
      {
        httpError: {
          status: 400,
          body: {
            error: { message: "mock bad request", type: "invalid_request_error", code: null },
          },
        },
      },
    ],
  ],
  "context-window": [
    [
      {
        failed: {
          code: "context_length_exceeded",
          message: "Your input exceeds the context window of this model.",
        },
      },
    ],
  ],
  failed: [
    [{ text: "partial " }, { failed: { code: "server_error", message: "mock stream failure" } }],
  ],
  drop: [[{ text: "partial " }, { drop: true }]],
};
