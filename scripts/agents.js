"use strict";

// clawdex agents list | install claude | doctor

const { spawnSync } = require("node:child_process");
const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const { builtBinaryPath, packagedBinaryPath } = require("./bridge-binary");
const {
  ENV_FILE,
  askBridge,
  bridgeAddress,
  bridgeEnvironment,
  clawdexHome,
  isBridgeHealthy,
  readSettings,
  stateDir,
  workspaceDir,
} = require("./bridge-env");
const { PACKAGE_ROOT, runNpm } = require("./npm");

const ADAPTER_DIR = path.join(PACKAGE_ROOT, "services", "rust-bridge", "vendor", "acp");

const STATE_WORDS = {
  checking: "checking",
  notInstalled: "not installed",
  unsupportedVersion: "too old",
  adapterMissing: "adapter missing",
  disabled: "off",
  stopped: "installed",
  starting: "starting",
  ready: "ready",
  signedOut: "signed out",
  crashed: "crashed",
  unresponsive: "not responding",
};

/** What the commands know about the bridge of the current folder. */
function loadContext() {
  const workspace = workspaceDir();
  const envFile = path.join(workspace, ENV_FILE);
  return { envFile, settings: readSettings(envFile), env: bridgeEnvironment(workspace) };
}

/**
 * Asks the bridge program which agents it finds, and what it thinks of the settings. That starts no
 * bridge and no agent.
 */
function readAgents(env) {
  const binary = [
    env.CLAWDEX_BRIDGE_BINARY,
    packagedBinaryPath(PACKAGE_ROOT),
    builtBinaryPath(PACKAGE_ROOT, os.platform(), "release"),
    builtBinaryPath(PACKAGE_ROOT, os.platform(), "debug"),
  ].find((file) => file && fs.existsSync(file));
  if (!binary) {
    throw new Error("no bridge program was found for this computer. Reinstall clawdex-mobile.");
  }

  const result = spawnSync(binary, ["agents", "--json"], { env, encoding: "utf8", timeout: 60_000 });
  const notes = (result.stderr || "").trim();
  let agents = null;
  try {
    agents = JSON.parse(result.stdout).agents;
  } catch {
    // The reason is below.
  }
  if (!Array.isArray(agents)) {
    const reason = result.error?.message || notes || `exit code ${result.status}`;
    throw new Error(`${binary} did not list the agents: ${reason}`);
  }
  return { agents, notes };
}

function whatToDo({ id, name, version, state, problem }) {
  if (state === "disabled") {
    return ""; // the reason is the same for all of them and follows the table
  }
  if (problem) {
    const command = problem.action?.command;
    return command ? `${problem.message} Run: ${command}` : problem.message;
  }
  if (id === "opencode" && Number.parseInt(version, 10) < 2) {
    return `${name} ${version}: update to 2.x for all features.`;
  }
  return "";
}

function printList({ envFile, settings, env }) {
  const { agents, notes } = readAgents(env);
  const rows = agents.map((agent) => [
    agent.name,
    STATE_WORDS[agent.state] || agent.state,
    [agent.version, agent.adapterVersion && `adapter ${agent.adapterVersion}`].filter(Boolean).join(", "),
    whatToDo(agent),
  ]);
  const widths = [0, 1, 2].map((column) => Math.max(...rows.map((row) => row[column].length)));
  for (const row of rows) {
    console.log(row.map((cell, column) => cell.padEnd(widths[column] || 0)).join("  ").trimEnd());
  }

  if (notes) {
    console.log(`\n${notes}`);
  }
  if (agents.some((agent) => agent.state === "disabled")) {
    const place = settings.BRIDGE_ENABLED_ENGINES ? envFile : "the environment";
    console.log(`\nBRIDGE_ENABLED_ENGINES=${env.BRIDGE_ENABLED_ENGINES} in ${place} says which agents are on.`);
    console.log("To change that: clawdex stop, then clawdex init and 'Update values'.");
  }
  if (!fs.existsSync(envFile)) {
    console.log(`\nThere is no ${envFile}, so this shows the default settings.`);
    console.log("Run the command in the folder of your bridge to see what applies there.");
  }
  return agents;
}

function readAdapterLock() {
  return JSON.parse(fs.readFileSync(path.join(ADAPTER_DIR, "agents.lock.json"), "utf8"));
}

/** Says how the adapter file that is built into the bridge differs from its lock entry, or null. */
function embeddedAdapterProblem({ file, bytes, sha512 }) {
  const adapter = path.join(ADAPTER_DIR, file);
  if (!fs.existsSync(adapter)) {
    return `${file} is missing.`;
  }
  const content = fs.readFileSync(adapter);
  if (content.length !== bytes) {
    return `${file} has ${content.length} bytes, the lock says ${bytes}.`;
  }
  const digest = crypto.createHash("sha512").update(content).digest("base64");
  return digest === sha512 ? null : `${file} does not match the SHA-512 in the lock.`;
}

/** The version of the Node that the bridge starts adapters with, or null when it does not run. */
function adapterNodeVersion({ CLAWDEX_NODE_BIN: node }) {
  if (node === process.execPath) {
    return process.versions.node;
  }
  const { stdout } = spawnSync(node, ["--version"], { encoding: "utf8", timeout: 5_000 });
  return /\d+\.\d+\.\d+/.exec(stdout || "")?.[0] || null;
}

/** Says why this Node does not run the adapter of Codex or Claude, or null when it does. */
function nodeProblem(agent, version) {
  const [major, minor] = version.split(".").map(Number);
  let needed = null;
  if (agent === "Claude") {
    const [oldest] = /\d+/.exec(readAdapterLock()["claude-agent-acp"].node);
    needed = major < Number(oldest) ? oldest : null;
  } else if (major < 18 || (major === 18 && minor < 17)) {
    needed = "18.17"; // the first with AbortSignal.any, which the Codex adapter calls
  } else if (major === 19 || (major === 20 && minor < 3)) {
    needed = "20.3"; // Node 19 never got it
  }
  return needed && `Node.js ${version} is too old for ${agent}. Version ${needed} or newer is needed.`;
}

function installClaude() {
  const { env } = loadContext();
  const { package: name, version } = readAdapterLock()["claude-agent-acp"];
  const node = adapterNodeVersion(env);
  const problem = node ? nodeProblem("Claude", node) : `${env.CLAWDEX_NODE_BIN} does not run.`;
  if (problem) {
    throw new Error(problem);
  }

  const folder = path.join(clawdexHome(env), "agents", `claude-agent-acp-${version}`);
  const program = path.join("node_modules", name, "dist", "index.js");
  if (fs.existsSync(path.join(folder, program))) {
    console.log(`The Claude adapter ${version} is already installed in ${folder}.`);
    return;
  }

  // The bridge takes the folder as a sign that the adapter is there, so it gets its name only when
  // it is complete.
  fs.mkdirSync(path.dirname(folder), { recursive: true });
  const temporary = fs.mkdtempSync(`${folder}.`);
  process.once("SIGINT", () => {}); // Ctrl-C ends npm, and the folder is removed below.
  try {
    for (const file of ["package.json", "package-lock.json"]) {
      fs.copyFileSync(path.join(ADAPTER_DIR, "claude", file), path.join(temporary, file));
    }
    // The optional packages are whole copies of Claude Code. The bridge uses the person's own.
    const args = ["ci", "--omit=dev", "--omit=optional", "--no-audit", "--no-fund"];
    if (runNpm(args, { cwd: temporary }) !== 0) {
      throw new Error(`npm could not install ${name}@${version}.`);
    }
    if (!fs.existsSync(path.join(temporary, program))) {
      throw new Error(`${name}@${version} has no dist/index.js.`);
    }
    fs.rmSync(folder, { recursive: true, force: true });
    fs.renameSync(temporary, folder);
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true });
  }
  console.log(`Installed the Claude adapter ${version} in ${folder}.`);
  console.log("A running bridge finds it by itself, restart not needed.");
  const listed = env.BRIDGE_ENABLED_ENGINES || "";
  const names = listed.toLowerCase().split(",").map((word) => word.trim()).filter(Boolean);
  if (names.length > 0 && !names.includes("claude") && !names.includes("claude-code")) {
    console.log(`Claude is still off: BRIDGE_ENABLED_ENGINES=${listed} does not name it.`);
  }
}

/** Tries it, because a folder's permissions say little on Windows and on read-only disks. */
function canWriteTo(folder) {
  let existing = folder;
  while (!fs.existsSync(existing) && existing !== path.dirname(existing)) {
    existing = path.dirname(existing);
  }
  try {
    fs.rmdirSync(fs.mkdtempSync(path.join(existing, ".clawdex-")));
    return true;
  } catch {
    return false;
  }
}

async function checkRunningBridge(env, agents, report) {
  const address = bridgeAddress(env);
  if (!(await isBridgeHealthy(env))) {
    report(false, `No bridge answers at ${address}/health. Run: clawdex init`);
    return;
  }
  report(true, `The bridge answers at ${address}/health.`);

  const answer = await askBridge(env, "/status", env.BRIDGE_AUTH_TOKEN);
  if (answer?.status !== 200) {
    report(false, "The running bridge has another token. Run: clawdex stop, then clawdex init");
    return;
  }
  const status = JSON.parse(answer.body);
  for (const { id, state } of status.agents || []) {
    if (["signedOut", "crashed", "unresponsive"].includes(state)) {
      const { name } = agents.find((agent) => agent.id === id) || { name: id };
      report(false, `${name} is ${STATE_WORDS[state]} in the running bridge.`);
    }
  }
  if (status.staleFrames !== undefined) {
    report(true, `Frames dropped as stale: ${status.staleFrames}.`);
  }
}

/** Returns the exit code. */
async function doctor() {
  let exitCode = 0;
  const report = (isOk, text) => {
    exitCode = isOk ? exitCode : 1;
    console.log(`${isOk ? "ok     " : "problem"}  ${text}`);
  };

  const { envFile, settings, env } = loadContext();
  const agents = printList({ envFile, settings, env });
  console.log("");

  const node = adapterNodeVersion(env);
  if (!node) {
    report(false, `${env.CLAWDEX_NODE_BIN} does not run. Correct CLAWDEX_NODE_BIN in ${envFile}.`);
  }
  const inUse = agents.filter(({ state }) => state !== "notInstalled" && state !== "disabled");
  for (const agent of inUse) {
    if (agent.problem) {
      report(false, whatToDo(agent));
    }
    if (node && (agent.id === "codex" || agent.id === "claude")) {
      const problem = nodeProblem(agent.name, node);
      if (!problem) {
        report(true, `Node.js ${node} is new enough for ${agent.name}.`);
      } else if (problem !== agent.problem?.message) {
        report(false, problem);
      }
    }
  }
  if (inUse.length === 0) {
    report(false, "No agent is installed and on.");
  }

  const adapterProblem = embeddedAdapterProblem(readAdapterLock()["codex-acp"]);
  report(!adapterProblem, adapterProblem || "The Codex adapter matches agents.lock.json.");
  if (env.BRIDGE_AUTH_TOKEN) {
    report(true, "The bridge has a token.");
  } else {
    report(false, "BRIDGE_AUTH_TOKEN is not set. Run: clawdex init");
  }
  const folder = stateDir(env);
  const canWrite = canWriteTo(folder);
  report(canWrite, `The state folder ${folder} is ${canWrite ? "" : "not "}writable.`);
  await checkRunningBridge(env, agents, report);
  return exitCode;
}

/** Says why the Node of this folder's bridge does not run Codex, or null when it does. */
function codexNodeProblem() {
  const node = adapterNodeVersion(loadContext().env);
  return node && nodeProblem("Codex", node);
}

/** Returns the exit code. */
async function main(args) {
  switch (args.join(" ")) {
    case "list":
      printList(loadContext());
      return 0;
    case "install claude":
      installClaude();
      return 0;
    case "doctor":
      return doctor();
    default:
      throw new Error("use 'clawdex agents' with list, install claude or doctor.");
  }
}

module.exports = {
  ADAPTER_DIR,
  codexNodeProblem,
  embeddedAdapterProblem,
  main,
  nodeProblem,
  readAdapterLock,
};
