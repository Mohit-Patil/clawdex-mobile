"use strict";

// clawdex dev-bridge: a bridge to develop and test the apps with
//
// It has a home folder, a state folder, a small Git repository and a token of its own, and its only
// agent is the scripted agent of services/rust-bridge/tests/scripted_agent. So it needs no account,
// no network and no Node agent, and it leaves nothing behind. It works in a checkout with Rust.

const { spawn, spawnSync } = require("node:child_process");
const { randomBytes } = require("node:crypto");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");

const BRIDGE_SOURCE = path.resolve(__dirname, "..", "services", "rust-bridge");
const SCRIPTED_AGENT = path.join(BRIDGE_SOURCE, "tests", "scripted_agent");
const SCRIPTS = path.join(SCRIPTED_AGENT, "scripts");
const START_LIMIT_MS = 30_000;

/** What the programs get of this computer's environment: nothing that holds a key. */
const KEPT_VARIABLES = ["PATH", "Path", "PATHEXT", "SystemRoot", "ComSpec", "TEMP", "TMP", "TMPDIR", "LANG"];

function parseArgs(argv) {
  const options = { port: 0, script: null };
  const rest = [...argv];
  while (rest.length > 0) {
    const arg = rest.shift();
    if (arg === "--port") {
      options.port = Number(rest.shift());
      if (!Number.isInteger(options.port) || options.port < 0 || options.port > 65535) {
        throw new Error("'--port' takes a number from 0 to 65535. 0 takes any free port.");
      }
    } else if (arg === "--script") {
      const name = rest.shift();
      const names = fs.readdirSync(SCRIPTS).map((file) => path.basename(file, ".json")).sort();
      if (!names.includes(name)) {
        throw new Error(`'--script' takes one of these: ${names.join(", ")}.`);
      }
      options.script = path.join(SCRIPTS, `${name}.json`);
    } else {
      throw new Error(`unknown argument '${arg}'. See 'clawdex help'.`);
    }
  }
  return options;
}

/** Builds the bridge and the scripted agent. Returns their paths. */
function build() {
  if (!fs.existsSync(SCRIPTED_AGENT)) {
    throw new Error("'clawdex dev-bridge' works only in a checkout of the repository.");
  }
  const { stdout, status, error } = spawnSync(
    "cargo",
    ["build", "--locked", "--bins", "--features", "scripted-agent", "--message-format", "json-render-diagnostics"],
    { cwd: BRIDGE_SOURCE, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", maxBuffer: 1 << 28 },
  );
  if (error) {
    throw new Error(`cargo could not be started: ${error.message}. Rust is needed to build the bridge.`);
  }
  if (status !== 0) {
    throw new Error("the bridge could not be built.");
  }
  const built = stdout.split("\n").filter(Boolean).map((line) => JSON.parse(line));
  const program = (name) => built.find((it) => it.executable && it.target.name === name).executable;
  return { bridge: program("codex-rust-bridge"), agent: program("scripted_agent") };
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer().once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** A temporary folder with a home and a small Git repository in it. */
function makePlace() {
  const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "clawdex-dev-")));
  const home = path.join(folder, "home");
  const work = path.join(folder, "work");
  fs.mkdirSync(path.join(home, ".clawdex"), { recursive: true });
  fs.mkdirSync(path.join(work, "src"), { recursive: true });
  fs.writeFileSync(path.join(work, "README.md"), "# Demo\n\nThis is a tiny demo repository.\n");
  fs.writeFileSync(path.join(work, "src", "greet.txt"), "hello world\nsecond line\nthird line\n");
  fs.writeFileSync(path.join(home, ".gitconfig"), "[user]\n\tname = Dev\n\temail = dev@example.invalid\n");
  for (const args of [["init", "-q", "-b", "main"], ["add", "."], ["commit", "-q", "-m", "Say hello"]]) {
    const { status, stderr } = spawnSync("git", args, { cwd: work, env: environment(home), encoding: "utf8" });
    if (status !== 0) {
      throw new Error(`git ${args[0]} failed: ${stderr}`);
    }
  }
  return { folder, home, work, remove: () => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 5 }) };
}

function environment(home) {
  const kept = KEPT_VARIABLES.filter((name) => process.env[name]).map((name) => [name, process.env[name]]);
  return { ...Object.fromEntries(kept), HOME: home, USERPROFILE: home };
}

/**
 * Starts a bridge for this place and waits until it answers. Its output goes to stderr.
 * `ended` resolves with its exit code.
 */
async function startBridge(program, { folder, home, work }, port, variables) {
  const address = `127.0.0.1:${port || (await freePort())}`;
  const token = randomBytes(24).toString("hex");
  const child = spawn(program, [], {
    cwd: work,
    stdio: ["ignore", 2, 2],
    env: {
      ...environment(home),
      BRIDGE_HOST: "127.0.0.1",
      BRIDGE_PORT: address.split(":")[1],
      BRIDGE_PREVIEW_PORT: String(await freePort()),
      BRIDGE_AUTH_TOKEN: token,
      BRIDGE_WORKDIR: work,
      BRIDGE_STATE_DIR: path.join(folder, "state"),
      BRIDGE_SHOW_PAIRING_QR: "false",
      CLAWDEX_NEW_CORE: "1",
      ...variables,
    },
  });
  let code = null;
  const ended = new Promise((resolve) => {
    child.once("error", () => resolve((code = 1)));
    child.once("exit", (exitCode) => resolve((code = exitCode ?? 1)));
  });

  const url = `http://${address}`;
  const limit = Date.now() + START_LIMIT_MS;
  while (code === null && Date.now() < limit) {
    const health = await fetch(`${url}/health`).catch(() => null);
    if (health?.ok) {
      return { url, token, pid: child.pid, ended, kill: (signal) => child.kill(signal) };
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  child.kill("SIGKILL");
  throw new Error(code === null ? "the bridge does not answer." : `the bridge ended with code ${code}.`);
}

/** The one agent of this bridge. */
function addScriptedAgent({ folder, home }, program, script) {
  const args = script ? [script] : [SCRIPTS, path.join(folder, "sessions")];
  const agent = { id: "scripted", name: "Scripted", command: program, args };
  const file = path.join(home, ".clawdex", "agents.json");
  // The bridge reads this file only when nobody else can write to it.
  fs.writeFileSync(file, JSON.stringify({ agents: [agent] }), { mode: 0o600 });
}

/** Returns the exit code, when the bridge has ended. */
async function main(argv) {
  const options = parseArgs(argv);
  const programs = build();
  const place = makePlace();
  try {
    addScriptedAgent(place, programs.agent, options.script);
    const bridge = await startBridge(programs.bridge, place, options.port, {
      BRIDGE_ENABLED_ENGINES: "scripted",
      BRIDGE_ACTIVE_ENGINE: "scripted",
    });
    let isWanted = true;
    const stop = () => {
      isWanted = false;
      bridge.kill("SIGTERM");
    };
    process.stdin.on("error", stop).on("close", stop).resume();
    process.on("SIGINT", stop).on("SIGTERM", stop);

    console.log(JSON.stringify({ url: bridge.url, token: bridge.token, pid: bridge.pid }));
    const code = await bridge.ended;
    process.stdin.destroy();
    return isWanted ? code : 0;
  } finally {
    place.remove();
  }
}

module.exports = { build, main, makePlace, startBridge };
