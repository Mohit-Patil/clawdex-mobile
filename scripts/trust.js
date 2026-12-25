"use strict";

// clawdex trust: which folders may use their own agent settings
//
// Such settings can start programs, so the bridge opens a folder that has some only after a person
// has agreed: in the app or here. It reads trust.json at every check.

const fs = require("node:fs");
const path = require("node:path");

const {
  ENV_FILE,
  bridgeEnvironment,
  clawdexHome,
  replaceFile,
  stateDir,
  workspaceDir,
} = require("./bridge-env");

/** The agents that would run a folder's settings without asking. */
const AGENTS = new Map([
  ["codex", "Codex"],
  ["opencode", "OpenCode"],
  ["claude", "Claude"],
]);

/** Where a decision comes from. `sessions`: the agent already had chats in the project. */
const PLACES = { cli: "clawdex trust", client: "in the app", sessions: "used before" };

function parseArgs(argv) {
  const options = { action: "add", folder: null, agent: null };
  const rest = [...argv];
  while (rest.length > 0) {
    const arg = rest.shift();
    if (arg === "--list" || arg === "--remove") {
      options.action = arg.slice(2);
    } else if (arg === "--agent") {
      options.agent = rest.shift();
      if (!AGENTS.has(options.agent)) {
        throw new Error("'clawdex trust --agent' takes codex, opencode or claude: other agents have no such check.");
      }
    } else if (arg.startsWith("-") || options.folder !== null) {
      throw new Error(`unknown argument '${arg}'. See 'clawdex help'.`);
    } else {
      options.folder = arg;
    }
  }
  if ((options.action === "list") !== (options.folder === null)) {
    throw new Error(options.action === "list" ? "'clawdex trust --list' takes no folder." : `name a folder: clawdex trust ${options.action === "remove" ? "--remove " : ""}<folder>.`);
  }
  return options;
}

/** The state folder of the bridge that is meant. */
function findStateDir() {
  const workspace = workspaceDir();
  const env = bridgeEnvironment(workspace);
  if (fs.existsSync(path.join(workspace, ENV_FILE)) || env.BRIDGE_PORT || env.BRIDGE_STATE_DIR) {
    return stateDir(env);
  }
  // Called in another folder than the bridge's. That is clear as long as there is one bridge.
  const home = clawdexHome(env);
  const names = fs.existsSync(home) ? fs.readdirSync(home).filter((name) => /^bridge-\d+$/.test(name)) : [];
  if (names.length > 1) {
    throw new Error(
      `this computer has several bridges (${names.join(", ")}). Run 'clawdex trust' in the folder that holds the ${ENV_FILE} of the right one.`,
    );
  }
  return names.length === 1 ? path.join(home, names[0]) : stateDir(env);
}

function readFolders(file) {
  if (!fs.existsSync(file)) {
    return {};
  }
  try {
    const { v, folders } = JSON.parse(fs.readFileSync(file, "utf8"));
    if (v === 1) {
      return { ...folders };
    }
  } catch {
    // Handled as the bridge does, below.
  }
  const aside = `${file}.bad-${Math.floor(Date.now() / 1000)}`;
  fs.renameSync(file, aside);
  console.error(`${file} cannot be read. It was renamed to ${aside} and starts empty.`);
  return {};
}

function isCheckout(folder) {
  const git = path.join(folder, ".git"); // a file in a worktree and in a submodule
  return fs.existsSync(path.join(git, "HEAD")) || fs.statSync(git, { throwIfNoEntry: false })?.isFile();
}

/** The nearest checkout upwards, or the folder itself. The bridge does the same. */
function projectRoot(folder) {
  if (!fs.statSync(folder, { throwIfNoEntry: false })?.isDirectory()) {
    throw new Error(`${folder} is not a folder.`);
  }
  const start = fs.realpathSync.native(folder);
  for (let current = start; ; current = path.dirname(current)) {
    if (isCheckout(current)) {
      return current;
    }
    if (current === path.dirname(current)) {
      return start;
    }
  }
}

/** Returns the exit code. */
async function main(argv) {
  const { action, folder, agent } = parseArgs(argv);
  const file = path.join(findStateDir(), "trust.json");
  const folders = readFolders(file);

  if (action === "list") {
    const decisions = Object.entries(folders).flatMap(([id, roots]) =>
      Object.entries(roots).map(([root, decision]) => {
        // The bridge accepts whatever somebody has written here by hand.
        const { at, by } = { ...decision };
        const day = Number.isInteger(at) ? new Date(at).toISOString().slice(0, 10) : "";
        return [id.padEnd(8), day.padEnd(10), (PLACES[by] || "").padEnd(13), root].join("  ");
      }),
    );
    console.log(decisions.join("\n") || `No folder is trusted (${file}).`);
    return 0;
  }

  let result;
  if (action === "add") {
    const root = projectRoot(folder);
    const id = agent || "codex";
    folders[id] = { ...folders[id], [root]: { at: Date.now(), by: "cli" } };
    result = `${AGENTS.get(id)} may use the settings in the project ${root}.`;
  } else {
    // A folder that is gone can still be in the file.
    const root = fs.existsSync(folder) ? projectRoot(folder) : path.resolve(folder);
    const ids = Object.keys(folders).filter((id) => (!agent || id === agent) && folders[id][root]);
    if (ids.length === 0) {
      throw new Error(`there is no decision for ${root} in ${file}.`);
    }
    ids.forEach((id) => delete folders[id][root]);
    result = `Took back the decision for the project ${root} (${ids.join(", ")}).`;
  }
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  replaceFile(file, JSON.stringify({ v: 1, folders }));
  console.log(result);
  console.log(`Saved in ${file}. A running bridge uses it at once.`);
  return 0;
}

module.exports = { main };
