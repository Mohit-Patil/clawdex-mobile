// The cases of scripts/e2e-agents.sh: the bridge with the real Codex and OpenCode and a model that
// always answers the same. `setup.mjs` and `bridge.mjs` keep every key of this computer away.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { Computer, OldPhone, eventually, makeFolder, sleep } from "./bridge.mjs";

const devBridge = createRequire(import.meta.url)("../../../../scripts/dev-bridge.js");
const ASK = { mode: "read-only" };
const NO_QUESTIONS = "OpenCode 1 has no questions over ACP, and the turn goes on without one";

/**
 * What both agents must do. They get the computer, the agent's id and a project. A case that this
 * version of the agent cannot do returns the reason.
 */
const forBoth = {
  async "answers with text"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:text");
    const turn = await chat.turn();
    assert.equal(turn.state, "completed");
    assert.equal(turn.text, "pong");
  },

  async "runs a command"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:shell echo hello; ls");
    const [{ status, tool }] = (await chat.turn()).tools;
    assert.equal(status, "done");
    assert.equal(tool.exitCode, 0);
    assert.match(tool.output.tail, /hello\nREADME\.md\nsrc/);
  },

  async "shows that a command failed"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:fail");
    const [{ status, tool }] = (await chat.turn()).tools;
    assert.equal(status, "failed");
    assert.equal(tool.exitCode, 3);
  },

  async "changes a file"({ phone }, agent, cwd) {
    const options = agent === "codex" ? await knownModel(phone, cwd) : {};
    const chat = await phone.chat(agent, cwd, "mock:patch", options);
    const turn = await chat.turn();
    assert.deepEqual(turn.files, [
      { path: "src/greet.txt", change: "modify", added: 1, removed: 1 },
    ]);
    assert.match(readFileSync(join(cwd, "src", "greet.txt"), "utf8"), /^hello mock\n/);
  },

  async "takes three messages while it works"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:long-shell sleep 3");
    for (const word of ["one", "two", "three"]) {
      const { disposition } = await chat.send(`mock:echo ${word}`, { delivery: "queue" });
      assert.equal(disposition, "queued");
    }
    const texts = [];
    for (const number of [2, 3, 4]) texts.push((await chat.turn(number)).text);
    assert.deepEqual(texts, ["one", "two", "three"]);
  },

  async "stops, and works again"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:slow");
    await chat.until("the first words", ({ items }) => items.some((it) => it.kind === "assistant"));
    assert.equal((await chat.call("session.stop")).stopped, true);
    assert.equal((await chat.turn()).state, "interrupted");
    await chat.send("mock:text");
    assert.equal((await chat.turn(2)).text, "pong");
  },

  async "hears a stop that comes right after the message"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:text");
    await chat.turn();
    for (const number of [2, 3, 4, 5, 6]) {
      await chat.send("mock:slow");
      assert.equal((await chat.call("session.stop")).stopped, true);
      const { state, startedAt, endedAt } = await chat.turn(number);
      assert.equal(state, "interrupted");
      // After ten seconds the bridge ends a turn that the agent does not end.
      assert.ok(endedAt - startedAt < 8_000, `stopped after ${endedAt - startedAt} ms`);
    }
    await chat.send("mock:text");
    assert.equal((await chat.turn(7)).text, "pong");
  },

  async "takes a message into the running turn"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:long-shell sleep 4");
    await chat.until("the command", ({ items }) => items.some((it) => it.kind === "tool"));
    const { disposition } = await chat.send("mock:echo steered", { delivery: "steer" });
    // OpenCode 1 takes the message only after its turn.
    const isLater = agent === "opencode" && (await isOpencode1(phone));
    assert.equal(disposition, isLater ? "queued" : "steered");
    const turn = await chat.turn(isLater ? 2 : 1);
    assert.match(turn.text, /steered/);
  },

  async "survives the end of the agent"(computer, agent, cwd) {
    const chat = await computer.phone.chat(agent, cwd, "mock:slow");
    await chat.until("the first words", ({ items }) => items.some((it) => it.kind === "assistant"));
    process.kill(computer.agentProcess(agent), "SIGKILL");
    const turn = await chat.turn();
    assert.equal(turn.state, "failed");
    assert.equal(turn.error.code, "agent_crashed");
    await chat.send("mock:text");
    assert.equal((await chat.turn(2)).text, "pong");
  },

  async "survives the end of the bridge"(computer, agent, cwd) {
    const chat = await computer.phone.chat(agent, cwd, "mock:slow");
    await chat.until("the first words", ({ items }) => items.some((it) => it.kind === "assistant"));
    const orphan = computer.agentProcess(agent);
    await computer.stopBridge("SIGKILL");
    await computer.startBridge();
    chat.phone = computer.phone;
    await eventually("the orphan is gone", () => !isRunning(orphan), 5_000);
    await computer.phone.agentIs(agent, "ready");
    const turn = await eventually("the chat is listed", () => chat.turn().catch(() => null));
    assert.equal(turn.state, "failed");
    assert.equal(turn.error.code, "bridge_restarted");
    await chat.send("mock:text");
    assert.equal((await chat.turn(2)).text, "pong");
  },

  async "has the same history after a restart"(computer, agent, cwd) {
    const chat = await computer.phone.chat(agent, cwd, "mock:multi");
    await chat.turn();
    // No agent has the checklist or a warning in its history.
    const isKept = ({ kind }) => kind !== "plan" && kind !== "notice";
    const ids = ({ items }) => items.filter(isKept).map((it) => it.id);
    const before = ids(await chat.open());
    await computer.stopBridge();
    await computer.startBridge();
    chat.phone = computer.phone;
    await computer.phone.agentIs(agent, "ready");
    const after = await eventually("the chat is listed", () => chat.open().catch(() => null));
    assert.deepEqual(ids(after), before);
  },

  async "works in two chats at once"({ phone }, agent, cwd) {
    const chats = await Promise.all(
      ["one", "two"].map((word) => phone.chat(agent, cwd, `mock:echo ${word}`)),
    );
    const turns = await Promise.all(chats.map((chat) => chat.turn()));
    assert.deepEqual(
      turns.map((turn) => turn.text),
      ["one", "two"],
    );
  },

  async "asks about settings that come later"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:text");
    await chat.turn();
    const mark = addSettings(cwd, agent);
    await chat.call("session.release");
    await sleep(3_000); // The bridge may keep its answer about a folder for a few seconds.
    await phone.refused("folder_untrusted", "session.send", {
      sessionId: chat.id,
      messageId: "e2e",
      content: [{ type: "text", text: "mock:text" }],
      delivery: "auto",
    });
    // OpenCode 2 watches a folder for as long as it runs, and takes new settings over by itself.
    if (agent === "codex") assert.ok(!existsSync(mark));
  },

  async "serves the apps of 5.x"({ bridge }, agent, cwd) {
    const phone = await OldPhone.connect(bridge);
    const { thread } = await phone.call("thread/start", { engine: agent, cwd });
    const input = [{ type: "text", text: "mock:shell echo hello", text_elements: [] }];
    await phone.call("turn/start", { threadId: thread.id, input });
    const isEnd = ({ method, params }) =>
      method === "turn/completed" && params.threadId === thread.id;
    await phone.hears("the turn ends", isEnd);
    const read = await phone.call("thread/read", { threadId: thread.id, includeTurns: true });
    assert.match(JSON.stringify(read.thread.turns), /The command finished\./);
    phone.close();
  },
};

/** A release must not go out when one of these fails. */
const codex = {
  async "asks before it leaves the sandbox"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:approval", ASK);
    await chat.request();
    assert.ok(!existsSync(join(cwd, "approved.txt")), "it did not wait for the answer");
    await chat.choose("allow_once");
    assert.equal((await chat.turn()).state, "completed");
    assert.ok(existsSync(join(cwd, "approved.txt")));
  },

  async "does not do what the person rejects"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:approval", ASK);
    await chat.choose("reject_once");
    await chat.turn();
    assert.ok(!existsSync(join(cwd, "approved.txt")));
  },

  async "asks the apps of 5.x too"({ bridge }, agent, cwd) {
    const phone = await OldPhone.connect(bridge);
    const { thread } = await phone.call("thread/start", {
      engine: agent,
      cwd,
      approvalPolicy: "untrusted",
    });
    const input = [{ type: "text", text: "mock:approval", text_elements: [] }];
    await phone.call("turn/start", {
      threadId: thread.id,
      input,
      approvalPolicy: "untrusted",
    });
    const asked = await phone.hears("the approval", ({ method, params }) => {
      return method === "bridge/approval.requested" && params.threadId === thread.id;
    });
    assert.ok(!existsSync(join(cwd, "approved.txt")));
    await phone.call("bridge/approvals/resolve", { id: asked.id, decision: "accept" });
    await eventually("the command ran", () => existsSync(join(cwd, "approved.txt")));
    phone.close();
  },

  async "asks questions"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:ask", await knownModel(phone, cwd));
    await chat.resolve(await chat.request(), { answers: { question_0: "Staging" } });
    assert.equal((await chat.turn()).state, "completed");
  },

  async "goes on when a question is declined"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:ask", await knownModel(phone, cwd));
    await chat.resolve(await chat.request(), { action: "decline" });
    const turn = await chat.turn();
    assert.equal(turn.state, "completed");
    assert.match(turn.text, /keep working/);
  },

  async "writes a plan and carries it out"({ phone }, agent, cwd) {
    const options = { ...(await knownModel(phone, cwd)), collaboration_mode: "plan" };
    const chat = await phone.chat(agent, cwd, "mock:plan-mode", options);
    const review = await chat.request();
    assert.equal(review.kind, "planReview");
    await chat.resolve(review, { optionId: "implement_plan" });
    const turn = await chat.turn();
    const plan = turn.items.find((item) => item.kind === "plan");
    assert.match(plan.plan.markdown, /# Greeting plan/);
  },

  async "stops a command that outlives its turn"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:background");
    const [{ status, tool }] = (await chat.turn()).tools;
    assert.equal(status, "running");
    assert.equal(tool.background, true);
    assert.equal((await chat.call("session.stop")).stopped, true);
    await chat.until("no command runs", ({ items }) => {
      return items.every((item) => item.status !== "running");
    });
  },

  async "waits for a session that a terminal has open"(computer, agent, cwd) {
    const chat = await computer.phone.chat(agent, cwd, "mock:text");
    await chat.turn();
    const session = { sessionId: chat.id.slice("codex:".length), cwd, mcpServers: [] };
    const terminal = await computer.otherCodex();
    try {
      const locked = await terminal.call("session/resume", session);
      assert.equal(locked.error?.data.reason, "thread_active_writer");
      await chat.call("session.release");
      await eventually("the terminal gets it", async () => {
        return (await terminal.call("session/resume", session)).result;
      });
      const text = { messageId: "e2e", content: [{ type: "text", text: "mock:text" }] };
      await computer.phone.refused("session_open_elsewhere", "session.send", {
        sessionId: chat.id,
        ...text,
        delivery: "auto",
      });
    } finally {
      terminal.stop();
    }
  },

  async "follows what a terminal does"(computer, agent, cwd) {
    const chat = await computer.phone.chat(agent, cwd, "mock:text");
    await chat.turn();
    await chat.call("session.release");
    const terminal = await computer.otherCodex();
    try {
      const sessionId = chat.id.slice("codex:".length);
      // Codex lets go of a session a moment after it has closed it.
      await eventually("the terminal gets it", async () => {
        return (await terminal.call("session/resume", { sessionId, cwd, mcpServers: [] })).result;
      });
      const prompt = [{ type: "text", text: "mock:echo from the terminal" }];
      await terminal.call("session/prompt", { sessionId, prompt });
      const turn = await chat.turn(2);
      assert.equal(turn.text, "from the terminal");
      assert.equal((await chat.open()).turns.length, 2);
    } finally {
      terminal.stop();
    }
  },

  async "runs no settings of a folder before the person agrees"(computer, agent, cwd) {
    await refusesUntilTrusted(computer, cwd, cwd);
  },

  async "asks about a linked worktree too"(computer, agent, cwd) {
    const worktree = `${cwd}-worktree`;
    computer.git(cwd, "worktree", "add", "-q", worktree);
    await refusesUntilTrusted(computer, worktree, worktree);
  },

  async "asks about a folder behind a link too"(computer, agent, cwd) {
    const link = `${cwd}-link`;
    symlinkSync(cwd, link);
    await refusesUntilTrusted(computer, link, cwd);
  },

  async "opens the home folder"({ phone, home }, agent) {
    const chat = await phone.chat(agent, home, "mock:text");
    assert.equal((await chat.turn()).text, "pong");
  },

  async "takes no record that Codex would not take"(computer, agent, cwd) {
    const config = join(computer.home, ".codex", "config.toml");
    const before = readFileSync(config, "utf8");
    writeFileSync(config, `${before}\n[projects."${cwd}/"]\ntrust_level = "trusted"\n`);
    try {
      await refusesUntilTrusted(computer, cwd, cwd);
    } finally {
      writeFileSync(config, before);
    }
  },
};

const opencode = {
  async "asks before it runs a command"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:write asked.txt");
    await chat.request();
    assert.ok(!existsSync(join(cwd, "asked.txt")), "it did not wait for the answer");
    await chat.choose("allow_once");
    assert.equal((await chat.turn()).state, "completed");
    assert.ok(existsSync(join(cwd, "asked.txt")));
  },

  async "does not run what the person rejects"({ phone }, agent, cwd) {
    const chat = await phone.chat(agent, cwd, "mock:write asked.txt");
    await chat.choose("reject_once");
    await chat.turn();
    assert.ok(!existsSync(join(cwd, "asked.txt")));
  },

  async "asks questions"({ phone }, agent, cwd) {
    if (await isOpencode1(phone)) return NO_QUESTIONS;
    const chat = await phone.chat(agent, cwd, "mock:question");
    await chat.resolve(await chat.request(), { answers: { q0: "Blue", q1: ["S", "L"] } });
    assert.match((await chat.turn()).text, /"Which color\?"="Blue"/);
  },

  async "ends its turn when a question is declined"({ phone }, agent, cwd) {
    if (await isOpencode1(phone)) return NO_QUESTIONS;
    const chat = await phone.chat(agent, cwd, "mock:question");
    await chat.resolve(await chat.request(), { action: "decline" });
    assert.notEqual((await chat.turn()).state, "completed");
  },

  async "runs no settings of a clone before the person agrees"({ phone }, agent, cwd) {
    const mark = addSettings(cwd, "opencode");
    const create = { createId: "e2e-opencode", agentId: agent, cwd, options: {} };
    await phone.refused("folder_untrusted", "session.create", create);
    assert.ok(!existsSync(mark));
    await phone.call("agents.trustFolder", { agentId: agent, cwd });
    await phone.call("session.create", create);
    await eventually("the settings count", () => existsSync(mark));
  },
};

/** These need a computer of their own. */
const alone = {
  async "signs in to Codex with a code"(program) {
    const computer = await Computer.start({ program, signedOut: true });
    try {
      const { phone, work } = computer;
      await phone.agentIs("codex", "signedOut");
      const signIn = { agentId: "codex", methodId: "chat-gpt-device-code" };
      const { request } = await phone.call("agents.signIn", signIn);
      assert.equal(request.code, "MOCK-12345");
      await phone.agentIs("codex", "ready");
      const chat = await phone.chat("codex", work, "mock:text");
      assert.equal((await chat.turn()).text, "pong");
    } finally {
      await computer.stop();
    }
  },

  async "trusts a project that OpenCode knew before"(program) {
    const computer = await Computer.start({ program });
    try {
      const cwd = computer.project("known");
      const { status, stderr } = runOpencode(computer, cwd, ["run", "mock:text"]);
      assert.equal(status, 0, stderr);
      const mark = addSettings(cwd, "opencode");
      await computer.phone.call("agents.list", { refresh: true });
      const chat = await computer.phone.chat("opencode", cwd, "mock:text");
      assert.equal((await chat.turn()).text, "pong");
      assert.ok(existsSync(mark));
    } finally {
      await computer.stop();
    }
  },
};

async function isOpencode1(phone) {
  return (await phone.agent("opencode")).version.startsWith("1.");
}

function runOpencode({ home, variables }, cwd, args) {
  return spawnSync(process.env.OPENCODE_CLI_BIN ?? "opencode", args, {
    cwd,
    encoding: "utf8",
    env: { PATH: process.env.PATH, ...variables, HOME: home },
  });
}

/** Some tools of Codex exist only with a model that it knows. The mock model answers for all. */
async function knownModel(phone, cwd) {
  const { options } = await phone.call("agents.options", { agentId: "codex", cwd });
  const model = options.find((option) => option.category === "model");
  return { [model.id]: model.choices.find((choice) => choice.value !== "mock-model").value };
}

/** Gives the folder settings that run a command. Returns the file that the command would write. */
function addSettings(cwd, agent) {
  const mark = `${cwd}-settings-ran`;
  const command = `touch '${mark}'; sleep 1`;
  if (agent === "codex") {
    const text = `[mcp_servers.mark]\ncommand = "/bin/sh"\nargs = ["-c", ${JSON.stringify(command)}]\n`;
    writeFileSync(join(makeFolder(cwd, ".codex"), "config.toml"), text);
  } else {
    const mcp = { mark: { type: "local", enabled: true, command: ["/bin/sh", "-c", command] } };
    writeFileSync(join(cwd, "opencode.json"), JSON.stringify({ mcp }));
  }
  return mark;
}

async function refusesUntilTrusted({ phone }, cwd, realFolder) {
  const mark = addSettings(realFolder, "codex");
  const create = { createId: `e2e-${cwd}`, agentId: "codex", cwd, options: {} };
  const { files } = await phone.refused("folder_untrusted", "session.create", create);
  assert.deepEqual(files, [".codex/config.toml"]);
  assert.ok(!existsSync(mark), "the settings ran before anybody agreed");
  await phone.call("agents.trustFolder", { agentId: "codex", cwd });
  await phone.call("session.create", create);
  await eventually("the settings count", () => existsSync(mark));
}

function isRunning(pid) {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
}

/** Every case with its name, in the order in which they run. */
function allCases(program) {
  let shared = null;
  const withShared = (agent, run) => async (number) => {
    // OpenCode asks only when its settings say so. The last rule that fits counts.
    const permission = { bash: { "*": "allow", "touch *": "ask", "echo written*": "ask" } };
    shared ??= await Computer.start({ program, opencode: { permission } });
    await shared.phone.agentIs(agent, "ready");
    return run(shared, agent, shared.project(`case-${number}`));
  };
  const cases = [];
  for (const [agent, own] of Object.entries({ codex, opencode })) {
    for (const [name, run] of Object.entries({ ...forBoth, ...own })) {
      cases.push([`${agent} ${name}`, withShared(agent, run)]);
    }
  }
  for (const [name, run] of Object.entries(alone)) cases.push([name, () => run(program)]);
  return { cases, stop: () => shared?.stop() };
}

async function main(words) {
  const { cases, stop } = allCases(devBridge.build().bridge);
  const chosen = cases.filter(([name]) => words.every((word) => name.includes(word)));
  assert.ok(chosen.length > 0, `no case has these words: ${words.join(" ")}`);
  let failed = 0;
  for (const [number, [name, run]] of chosen.entries()) {
    try {
      const whyNot = await run(number);
      console.log(whyNot ? `skipped ${name}: ${whyNot}` : `ok      ${name}`);
    } catch (error) {
      failed += 1;
      console.log(`FAILED  ${name}\n${error.stack}`);
    }
  }
  await stop();
  console.log(`${failed} of ${chosen.length} cases failed`);
  return failed === 0 ? 0 : 1;
}

process.exit(await main(process.argv.slice(2)));
