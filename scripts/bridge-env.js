#!/usr/bin/env node
"use strict";

// `.env.secure` and what follows from it: the environment, the address and the state folder of the
// bridge. Every script reads and changes the file through this module, so that all of them see the
// same values. For the shell scripts:
//
//   node bridge-env.js list <file>
//       Prints the settings, one KEY=value per line, without quotes. Prints nothing when there is
//       no file.
//   node bridge-env.js accept <file>
//       Makes sure that the file belongs to this computer, see acceptSettings. Fails when not.
//   node bridge-env.js set <file> [--fresh]
//       Reads changes from standard input, one per line, and leaves every other line of the file as
//       it is. KEY=value sets, KEY?=value sets when the file has no value for KEY, -KEY removes.
//       With --fresh the file starts empty.

const crypto = require("node:crypto");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const readline = require("node:readline");

const ENV_FILE = ".env.secure";
const DEFAULT_PORT = 8787;

function parseSetting(line) {
  const match = /^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)=(.*?)\s*$/.exec(line);
  if (!match) {
    return null;
  }
  const [, name, raw] = match;
  const quoted = /^(["'])(.*)\1$/.exec(raw);
  return { name, value: quoted ? quoted[2] : raw };
}

/** The settings in the text of an env file. The last line wins when a name has several. */
function parseSettings(text) {
  const settings = {};
  for (const line of text.split("\n")) {
    const setting = parseSetting(line);
    if (setting) {
      settings[setting.name] = setting.value;
    }
  }
  return settings;
}

function readSettings(file) {
  return fs.existsSync(file) ? parseSettings(fs.readFileSync(file, "utf8")) : {};
}

/** Quotes a value that a shell would not read as it is: people run `source .env.secure`. */
function formatValue(value) {
  if (/^[\w@%+=:,./-]*$/.test(value)) {
    return value;
  }
  return value.includes("'") ? `"${value}"` : `'${value}'`;
}

/**
 * Applies changes, `{ NAME: value }` or `{ NAME: null }` to remove it. Lines without a change stay
 * as they are, with their comments, quotes and order.
 */
function changeSettings(text, changes) {
  const lineEnd = text.includes("\r\n") ? "\r\n" : "\n";
  let lines = text.match(/[^\n]*\n|[^\n]+$/g) || [];

  for (const [name, value] of Object.entries(changes)) {
    const has = (line) => parseSetting(line)?.name === name;
    const last = lines.map(has).lastIndexOf(true);
    if (value === null) {
      lines = lines.filter((line) => !has(line));
    } else if (last === -1) {
      if (lines.length > 0 && !lines[lines.length - 1].endsWith("\n")) {
        lines[lines.length - 1] += lineEnd;
      }
      lines.push(`${name}=${formatValue(value)}${lineEnd}`);
    } else if (parseSetting(lines[last]).value !== value) {
      const [start] = /^\s*(?:export\s+)?/.exec(lines[last]);
      const [end] = /(?:\r?\n)?$/.exec(lines[last]);
      lines[last] = `${start}${name}=${formatValue(value)}${end}`;
      lines = lines.filter((line, index) => index === last || !has(line));
    }
  }
  return lines.join("");
}

/**
 * Replaces a file that only its owner may read. A crash leaves the old or the new content, never a
 * part.
 */
function replaceFile(file, text) {
  const isNew = !fs.existsSync(file);
  const target = isNew ? file : fs.realpathSync(file);
  const temporary = `${target}.${process.pid}.tmp`;
  try {
    const handle = fs.openSync(temporary, "wx", 0o600);
    try {
      fs.writeFileSync(handle, text);
      fs.fsyncSync(handle);
      if (process.getuid?.() === 0) {
        // `sudo clawdex upgrade` must not take the file away from the person it belongs to.
        const owner = fs.statSync(isNew ? path.dirname(target) : target);
        fs.fchownSync(handle, owner.uid, owner.gid);
      }
    } finally {
      fs.closeSync(handle);
    }
    fs.renameSync(temporary, target);
  } catch (error) {
    fs.rmSync(temporary, { force: true });
    throw error;
  }
}

/** The folder whose `.env.secure` counts: the one in which `clawdex` was called. */
function workspaceDir(env = process.env) {
  return path.resolve(env.CLAWDEX_WORKSPACE_ROOT || env.INIT_CWD || process.cwd());
}

/**
 * The environment of the workspace's bridge: the caller's, with the settings of `.env.secure` on
 * top. After a restart from the phone the caller's is that of the previous bridge, so the names
 * that came from the file then are dropped first. A line that was removed from the file would stay
 * in force otherwise.
 */
function bridgeEnvironment(workspace, inherited = process.env) {
  const settings = readSettings(path.join(workspace, ENV_FILE));
  const env = { ...inherited };
  for (const name of (inherited.CLAWDEX_ENV_FILE_KEYS || "").split(",")) {
    // The value that the file replaced is lost, and nothing starts without these two.
    if (name !== "PATH" && name !== "HOME") {
      delete env[name];
    }
  }
  return {
    ...env,
    ...settings,
    CLAWDEX_WORKSPACE_ROOT: workspace,
    INIT_CWD: inherited.INIT_CWD || workspace,
    CLAWDEX_NODE_BIN: settings.CLAWDEX_NODE_BIN || process.execPath,
    CLAWDEX_ENV_FILE_KEYS: Object.keys(settings).join(","),
  };
}

function bridgePort(env) {
  const port = /^\d+$/.test(env.BRIDGE_PORT || "") ? Number(env.BRIDGE_PORT) : DEFAULT_PORT;
  return port > 0 && port <= 65535 ? port : DEFAULT_PORT;
}

/** True for an address that means "every network interface": good to listen on, not to call. */
function isUnspecifiedHost(host) {
  return ["0.0.0.0", "::", "[::]"].includes(host);
}

/** `http://host:port` */
function httpAddress(host, port) {
  return `http://${host.includes(":") && !host.startsWith("[") ? `[${host}]` : host}:${port}`;
}

/** Where this computer reaches the bridge. */
function bridgeAddress(env) {
  const host = env.BRIDGE_HOST || "127.0.0.1";
  const local = host.includes(":") ? "::1" : "127.0.0.1";
  return httpAddress(isUnspecifiedHost(host) ? local : host, bridgePort(env));
}

/** GET on the workspace's bridge: `{ status, body }`, or null when nothing answers. */
function askBridge(env, route, token) {
  const headers = token ? { authorization: `Bearer ${token}` } : {};
  return new Promise((resolve) => {
    const request = http.get(`${bridgeAddress(env)}${route}`, { headers, timeout: 3_000 }, (response) => {
      let body = "";
      response.setEncoding("utf8");
      response.on("data", (chunk) => (body += chunk));
      response.on("end", () => resolve({ status: response.statusCode, body }));
      response.on("error", () => resolve(null));
    });
    request.on("timeout", () => request.destroy());
    request.on("error", () => resolve(null));
  });
}

async function isBridgeHealthy(env) {
  return (await askBridge(env, "/health"))?.status === 200;
}

/** `~/.clawdex`, which all bridges of a person share. */
function clawdexHome(env) {
  const home = process.platform === "win32" ? env.USERPROFILE : env.HOME;
  return path.join(home || os.homedir(), ".clawdex");
}

/** Where the copy of a settings file lies while npm replaces the folder of that file. */
function savedCopy(file) {
  const folder = path.dirname(path.resolve(file));
  const place = fs.existsSync(folder) ? fs.realpathSync(folder) : folder;
  const name = crypto.createHash("sha256").update(place).digest("hex").slice(0, 16);
  return path.join(clawdexHome(process.env), `env-before-update-${name}`);
}

/** Keeps a copy that outlasts this process: npm can be killed together with it. */
function saveSettings(file) {
  const copy = savedCopy(file);
  fs.mkdirSync(path.dirname(copy), { recursive: true });
  replaceFile(copy, fs.readFileSync(file, "utf8"));
}

/** Puts the copy back when the file is gone, and removes it. */
function restoreSettings(file) {
  const copy = savedCopy(file);
  if (!fs.existsSync(copy)) {
    return;
  }
  if (!fs.existsSync(file)) {
    fs.mkdirSync(path.dirname(file), { recursive: true }); // npm can fail halfway
    replaceFile(file, fs.readFileSync(copy, "utf8"));
  }
  fs.rmSync(copy);
}

/**
 * Has to come before the settings are used: they can start any program and let a stranger in, and
 * the file can have come with a cloned project. Clawdex leaves it readable for its owner alone, Git
 * and unzip do not. A person at a terminal is asked, and the answer "yes" gives the file the rights
 * that say so from then on. Windows has no such rights.
 */
async function acceptSettings(file) {
  restoreSettings(file);
  const isForeign =
    process.platform !== "win32" && fs.existsSync(file) && (fs.statSync(file).mode & 0o077) !== 0;
  if (!isForeign) {
    return;
  }
  if (!process.stdin.isTTY) {
    throw new Error(
      `${file} can have come with this folder and is not used until you run 'clawdex init' there and say that it is yours.`,
    );
  }
  console.error(`Clawdex did not write ${file} like this. It can have come with this folder.`);
  console.error("The settings in such a file can start any program and let a stranger in.");
  const terminal = readline.createInterface({ input: process.stdin, output: process.stderr });
  const answer = await new Promise((resolve) => {
    terminal.on("close", () => resolve(""));
    terminal.question("Did you make this file yourself? [y/N] ", resolve);
  });
  terminal.close();
  if (!/^y(es)?$/i.test(answer.trim())) {
    throw new Error(`Delete ${file}, then run 'clawdex init'.`);
  }
  fs.chmodSync(file, 0o600);
}

/** The folder with the bridge's own files. */
function stateDir(env) {
  return env.BRIDGE_STATE_DIR || path.join(clawdexHome(env), `bridge-${bridgePort(env)}`);
}

function parseChanges(input, settings) {
  const changes = {};
  for (const line of input.split("\n").filter(Boolean)) {
    const match = /^(?:-([A-Za-z_]\w*)|([A-Za-z_]\w*)(\??)=(.*))$/.exec(line);
    if (!match) {
      throw new Error("a change must look like KEY=value, KEY?=value or -KEY");
    }
    const [, removed, name, onlyWhenMissing, value] = match;
    if (removed) {
      changes[removed] = null;
    } else if (!onlyWhenMissing || !settings[name]) {
      changes[name] = value;
    }
  }
  return changes;
}

async function main([command, file, ...options]) {
  if (command === "list" && file) {
    for (const [name, value] of Object.entries(readSettings(file))) {
      console.log(`${name}=${value}`);
    }
  } else if (command === "accept" && file) {
    await acceptSettings(file);
  } else if (command === "set" && file) {
    const isFresh = options.includes("--fresh") || !fs.existsSync(file);
    const text = isFresh ? "" : fs.readFileSync(file, "utf8");
    const changes = parseChanges(fs.readFileSync(0, "utf8"), parseSettings(text));
    const next = changeSettings(text, changes);
    if (isFresh || next !== text) {
      replaceFile(file, next);
    } else {
      fs.chmodSync(file, 0o600);
    }
  } else {
    throw new Error("usage: bridge-env.js list <file> | accept <file> | set <file> [--fresh]");
  }
}

module.exports = {
  ENV_FILE,
  acceptSettings,
  askBridge,
  bridgeAddress,
  bridgeEnvironment,
  bridgePort,
  clawdexHome,
  httpAddress,
  isBridgeHealthy,
  isUnspecifiedHost,
  readSettings,
  replaceFile,
  restoreSettings,
  saveSettings,
  stateDir,
  workspaceDir,
};

if (require.main === module) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`error: ${error.message}`);
    process.exitCode = 1;
  });
}
