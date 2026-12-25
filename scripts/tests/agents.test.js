"use strict";

// clawdex agents list, install claude and doctor.

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const crypto = require("node:crypto");
const fs = require("node:fs");
const http = require("node:http");
const { describe, test } = require("node:test");
const path = require("node:path");

const { Computer, findProgram, freePort, REPOSITORY } = require("./helpers");

const READY = { id: "codex", name: "Codex", state: "stopped", version: "0.180.0", adapterVersion: "2.18.0" };
const OLD_OPENCODE = { id: "opencode", name: "OpenCode", state: "stopped", version: "1.19.6", adapterVersion: null };
const NO_ADAPTER = {
  id: "claude",
  name: "Claude",
  state: "adapterMissing",
  version: "2.1.330",
  problem: {
    code: "agent_adapter_missing",
    message: "The Claude adapter is not installed on this computer.",
    action: { kind: "command", label: "Run on the computer", command: "clawdex agents install claude" },
  },
};
const NO_CURSOR = {
  id: "cursor",
  name: "Cursor",
  state: "notInstalled",
  version: null,
  problem: {
    code: "agent_not_installed",
    message: "Cursor is not installed on this computer.",
    action: { kind: "command", label: "Install Cursor", command: "curl https://cursor.com/install -fsS | bash" },
  },
};

const LOCK = JSON.parse(fs.readFileSync(path.join(REPOSITORY, "services/rust-bridge/vendor/acp/agents.lock.json")));
const { package: ADAPTER, version: ADAPTER_VERSION } = LOCK["claude-agent-acp"];
const [ADAPTER_NODE] = /\d+/.exec(LOCK["claude-agent-acp"].node);

async function createComputer(t, agents, settings = "") {
  const computer = new Computer(t);
  computer.port = await freePort();
  computer.write(".env.secure", `BRIDGE_PORT=${computer.port}\nBRIDGE_AUTH_TOKEN=token\n${settings}`);
  computer.setAgents = (list) => computer.write(path.join(computer.bridgeDir, "agents.json"), JSON.stringify({ agents: list }));
  computer.setAgents(agents);
  return computer;
}

describe("clawdex agents list", { concurrency: 4 }, () => {
  test("prints for each agent its state, its versions and what to do", async (t) => {
    const computer = await createComputer(t, [READY, OLD_OPENCODE, NO_ADAPTER, NO_CURSOR]);

    const { status, output } = await computer.clawdex(["agents", "list"]);

    assert.equal(status, 0);
    assert.equal(
      output,
      `Codex     installed        0.180.0, adapter 2.18.0
OpenCode  installed        1.19.6                   OpenCode 1.19.6: update to 2.x for all features.
Claude    adapter missing  2.1.330                  The Claude adapter is not installed on this computer. Run: clawdex agents install claude
Cursor    not installed                             Cursor is not installed on this computer. Run: curl https://cursor.com/install -fsS | bash
`,
    );
  });

  test("says where agents were switched off and what the bridge thinks of the settings", async (t) => {
    const off = { id: "claude", name: "Claude", state: "disabled", problem: { message: "Claude is turned off." } };
    const computer = await createComputer(t, [READY, off], "BRIDGE_ENABLED_ENGINES=codex,pi\n");
    computer.write(path.join(computer.bridgeDir, "notes"), "BRIDGE_ENABLED_ENGINES names pi, which is unknown\n");

    const { output } = await computer.clawdex(["agents", "list"]);

    assert.equal(
      output,
      `Codex   installed  0.180.0, adapter 2.18.0
Claude  off

BRIDGE_ENABLED_ENGINES names pi, which is unknown

BRIDGE_ENABLED_ENGINES=codex,pi in ${computer.workspace}/.env.secure says which agents are on.
To change that: clawdex stop, then clawdex init and 'Update values'.
`,
    );
  });

  test("does not use settings that came with a project", async (t) => {
    const computer = await createComputer(t, [READY]);
    const strange = computer.addProgram("strange", `: >'${computer.root}/started'`);
    computer.write(".env.secure", `CLAWDEX_BRIDGE_BINARY=${strange}\nCLAWDEX_NODE_BIN=${strange}\n`);
    fs.chmodSync(path.join(computer.workspace, ".env.secure"), 0o644);

    for (const command of [["agents", "list"], ["agents", "doctor"], ["upgrade"]]) {
      const { status, output } = await computer.clawdex(command);
      assert.equal(status, 1);
      assert.match(output, /error: .*\/\.env\.secure can have come with this folder .*'clawdex init'.*\n$/);
    }
    assert.equal(fs.existsSync(path.join(computer.root, "started")), false);
  });

  test("asks with the settings of this folder's bridge", async (t) => {
    const computer = await createComputer(t, [READY], "CODEX_CLI_BIN='/opt/my codex'\n");

    await computer.clawdex(["agents", "list"], { env: { CODEX_CLI_BIN: "from-the-shell" } });
    assert.equal(computer.bridgeEnv().CODEX_CLI_BIN, "/opt/my codex");

    const { output } = await computer.clawdex(["agents", "list"], { cwd: computer.home });
    assert.ok(output.includes(`There is no ${computer.home}/.env.secure, so this shows the default settings.`), output);
  });

  test("a bridge program that does not answer is an error with its reason", async (t) => {
    const computer = await createComputer(t, []);
    fs.rmSync(path.join(computer.bridgeDir, "agents.json"));
    computer.write(path.join(computer.bridgeDir, "notes"), "HOME is not set\n");

    const { status, output } = await computer.clawdex(["agents", "list"]);

    assert.equal(status, 1);
    assert.match(output, /^error: .*codex-rust-bridge did not list the agents: HOME is not set\n$/);
  });

  test("other words are an error", async (t) => {
    const computer = await createComputer(t, [READY]);
    for (const args of [[], ["install"], ["install", "codex"], ["list", "all"]]) {
      const { status, output } = await computer.clawdex(["agents", ...args]);
      assert.equal(status, 1);
      assert.match(output, /error: use 'clawdex agents' with list, install claude or doctor\./);
    }
  });
});

describe("clawdex agents install claude", { concurrency: 4 }, () => {
  /** Lets the real npm install the lock from a registry that has one package: a small adapter. */
  async function addRegistry(t, computer) {
    const folder = path.join(computer.root, "adapter");
    computer.write(path.join(folder, "package/package.json"), JSON.stringify({ name: ADAPTER, version: ADAPTER_VERSION }));
    computer.write(path.join(folder, "package/dist/index.js"), "// the adapter\n");
    const tarball = path.join(folder, "adapter.tgz");
    assert.equal(spawnSync("tar", ["-czf", tarball, "-C", folder, "package"]).status, 0);

    const requests = [];
    const server = http.createServer((request, response) => {
      requests.push(request.url);
      response.end(fs.readFileSync(tarball));
    });
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    t.after(() => server.close());
    computer.env.npm_config_registry = `http://127.0.0.1:${server.address().port}/`;
    computer.env.npm_config_fetch_retries = "0"; // npm waits more than a minute between them
    computer.removeProgram("npm");
    fs.symlinkSync(fs.realpathSync(findProgram("npm")), path.join(computer.bin, "npm"));

    const vendor = path.join(computer.packageDir, "services/rust-bridge/vendor/acp");
    // The small adapter runs on the Node that runs this test.
    const entry = { ...LOCK["claude-agent-acp"], node: ">=18" };
    computer.write(path.join(vendor, "agents.lock.json"), JSON.stringify({ ...LOCK, "claude-agent-acp": entry }));
    const lockFile = path.join(vendor, "claude/package-lock.json");
    const lock = JSON.parse(computer.read(lockFile));
    const name = `node_modules/${ADAPTER}`;
    const digest = crypto.createHash("sha512").update(fs.readFileSync(tarball)).digest("base64");
    const { version, resolved } = lock.packages[name];
    lock.packages = { "": lock.packages[""], [name]: { version, resolved, integrity: `sha512-${digest}` } };
    computer.write(lockFile, JSON.stringify(lock));

    const agents = path.join(computer.home, ".clawdex", "agents");
    return { tarball, requests, agents, program: path.join(agents, `claude-agent-acp-${ADAPTER_VERSION}`, name, "dist/index.js") };
  }

  test("installs what the lock names, once", async (t) => {
    const computer = await createComputer(t, [NO_ADAPTER], "BRIDGE_ENABLED_ENGINES=codex\n");
    const { requests, agents, program } = await addRegistry(t, computer);
    // What an earlier try has left there counts for nothing.
    computer.write(path.join(agents, `claude-agent-acp-${ADAPTER_VERSION}`, "package.json"), "{");

    const first = await computer.clawdex(["agents", "install", "claude"]);

    assert.equal(first.status, 0, first.output);
    assert.equal(computer.read(program), "// the adapter\n");
    assert.deepEqual(fs.readdirSync(agents), [`claude-agent-acp-${ADAPTER_VERSION}`]);
    assert.match(first.output, new RegExp(`Installed the Claude adapter ${ADAPTER_VERSION} in .*restart not needed\\.`, "s"));
    assert.match(first.output, /Claude is still off: BRIDGE_ENABLED_ENGINES=codex does not name it\./);
    assert.deepEqual(requests, [`/${ADAPTER}/-/claude-agent-acp-${ADAPTER_VERSION}.tgz`]);

    const second = await computer.clawdex(["agents", "install", "claude"]);
    assert.equal(second.status, 0);
    assert.match(second.output, /is already installed in/);
    assert.equal(requests.length, 1);
  });

  test("a package that differs from the lock is not installed", async (t) => {
    const computer = await createComputer(t, [NO_ADAPTER]);
    const { tarball, agents } = await addRegistry(t, computer);
    fs.appendFileSync(tarball, "something else");

    const { status, output } = await computer.clawdex(["agents", "install", "claude"]);

    assert.equal(status, 1);
    assert.match(output, /EINTEGRITY/);
    assert.match(output, new RegExp(`error: npm could not install ${ADAPTER}@${ADAPTER_VERSION}\\.`));
    assert.deepEqual(fs.readdirSync(agents), []);
  });

  test("needs the Node that the lock names", async (t) => {
    const computer = await createComputer(t, [NO_ADAPTER]);
    const node = computer.addProgram("old-node", "echo v20.11.0");
    computer.write(".env.secure", `CLAWDEX_NODE_BIN='${node}'\n`);

    const { status, output } = await computer.clawdex(["agents", "install", "claude"]);

    assert.equal(status, 1);
    assert.ok(output.includes(`error: Node.js 20.11.0 is too old for Claude. Version ${ADAPTER_NODE} or newer is needed.`));
    assert.equal(fs.existsSync(path.join(computer.home, ".clawdex")), false);
  });
});

describe("clawdex agents doctor", { concurrency: 4 }, () => {
  async function doctor(computer, options) {
    const { status, output } = await computer.clawdex(["agents", "doctor"], options);
    const lines = output.split("\n");
    const pick = (word) => lines.filter((line) => line.startsWith(word)).map((line) => line.slice(9));
    return { status, output, good: pick("ok"), bad: pick("problem") };
  }

  async function startBridge(computer, status) {
    computer.write(path.join(computer.bridgeDir, "status.json"), JSON.stringify(status));
    const launcher = path.join(computer.packageDir, "scripts", "start-bridge-secure.js");
    const { output } = await computer.run("node", [launcher, "--background"]);
    assert.match(output, /Bridge is healthy\./);
  }

  test("a computer where all is well", async (t) => {
    const computer = await createComputer(t, [READY, NO_CURSOR]);
    await startBridge(computer, { agents: [{ id: "codex", state: "ready" }] });

    const { status, output, good, bad } = await doctor(computer);

    assert.equal(status, 0, output);
    assert.match(output, /^Codex +installed .*\nCursor +not installed .*\n\nok /);
    assert.deepEqual(bad, []);
    assert.deepEqual(good, [
      `Node.js ${process.versions.node} is new enough for Codex.`,
      "The Codex adapter matches agents.lock.json.",
      "The bridge has a token.",
      `The state folder ${computer.home}/.clawdex/bridge-${computer.port} is writable.`,
      `The bridge answers at http://127.0.0.1:${computer.port}/health.`,
    ]);
    assert.equal(fs.existsSync(path.join(computer.home, ".clawdex")), false, "looking must leave nothing behind");
  });

  test("everything that can be wrong with the settings", async (t) => {
    const computer = await createComputer(t, [NO_ADAPTER]);
    const node = computer.addProgram("old-node", "echo v18.12.0");
    computer.write("a file", "");
    computer.write(
      ".env.secure",
      `BRIDGE_PORT=${computer.port}\nCLAWDEX_NODE_BIN='${node}'\nBRIDGE_STATE_DIR='${computer.workspace}/a file/state'\n`,
    );
    fs.appendFileSync(path.join(computer.packageDir, "services/rust-bridge/vendor/acp/codex-acp.mjs"), " ");

    const { status, output, bad } = await doctor(computer);

    assert.equal(status, 1);
    const { bytes } = LOCK["codex-acp"];
    assert.deepEqual(
      bad,
      [
        "The Claude adapter is not installed on this computer. Run: clawdex agents install claude",
        `Node.js 18.12.0 is too old for Claude. Version ${ADAPTER_NODE} or newer is needed.`,
        `codex-acp.mjs has ${bytes + 1} bytes, the lock says ${bytes}.`,
        "BRIDGE_AUTH_TOKEN is not set. Run: clawdex init",
        `The state folder ${computer.workspace}/a file/state is not writable.`,
        `No bridge answers at http://127.0.0.1:${computer.port}/health. Run: clawdex init`,
      ],
      output,
    );
  });

  test("a Node that does not run", async (t) => {
    const computer = await createComputer(t, [READY], "CLAWDEX_NODE_BIN=/gone/node\n");
    const { status, bad } = await doctor(computer);
    assert.equal(status, 1);
    assert.equal(bad[0], `/gone/node does not run. Correct CLAWDEX_NODE_BIN in ${computer.workspace}/.env.secure.`);
  });

  for (const [version, needed] of [["17.9.1", "18.17"], ["18.16.1", "18.17"], ["19.9.0", "20.3"], ["20.2.0", "20.3"]]) {
    test(`Node.js ${version} is too old for Codex`, async (t) => {
      const computer = await createComputer(t, []);
      const problem = { message: `Node.js ${version} is too old for Codex. Version ${needed} or newer is needed.` };
      const node = computer.addProgram("old-node", `echo v${version}`);
      computer.write(".env.secure", `BRIDGE_PORT=${computer.port}\nCLAWDEX_NODE_BIN='${node}'\n`);

      for (const agent of [READY, { ...READY, state: "adapterMissing", problem }]) {
        computer.setAgents([agent]);
        const { bad } = await doctor(computer);
        assert.equal(bad.filter((line) => line === problem.message).length, 1, bad.join("\n"));
      }
    });
  }

  for (const version of ["18.17.0", "20.3.0", "21.0.0", "24.1.0"]) {
    test(`Node.js ${version} is new enough for Codex`, async (t) => {
      const computer = await createComputer(t, [READY]);
      const node = computer.addProgram("other-node", `echo v${version}`);
      computer.write(".env.secure", `BRIDGE_PORT=${computer.port}\nCLAWDEX_NODE_BIN='${node}'\n`);
      const { good } = await doctor(computer);
      assert.equal(good[0], `Node.js ${version} is new enough for Codex.`);
    });
  }

  test("what is wrong in the running bridge", async (t) => {
    const computer = await createComputer(t, [READY, NO_CURSOR]);
    await startBridge(computer, { agents: [{ id: "codex", state: "signedOut" }, { id: "mine", state: "crashed" }] });
    const running = await doctor(computer);
    assert.equal(running.status, 1);
    assert.deepEqual(running.bad, [
      "Codex is signed out in the running bridge.",
      "mine is crashed in the running bridge.",
    ]);

    computer.write(".env.secure", computer.read(".env.secure").replace("=token", "=new-token"));
    const changed = await doctor(computer);
    assert.deepEqual(changed.bad, [
      "The running bridge has another token. Run: clawdex stop, then clawdex init",
    ]);
  });

  test("a computer without agents", async (t) => {
    const computer = await createComputer(t, [NO_CURSOR]);
    const { status, bad } = await doctor(computer);
    assert.equal(status, 1);
    assert.equal(bad[0], "No agent is installed and on.");
  });
});
