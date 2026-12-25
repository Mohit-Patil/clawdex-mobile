"use strict";

// Runs npm, for `clawdex agents install`, `clawdex upgrade` and the update from the phone.

const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const { ENV_FILE, replaceFile } = require("./bridge-env");

const PACKAGE_ROOT = path.resolve(__dirname, "..");
const IS_WINDOWS = process.platform === "win32";

/** Runs the npm that belongs to this Node. The PATH of a service often has none, or another one. */
function runNpm(args, { cwd, env = process.env }) {
  const pathName = Object.keys(env).find((name) => name.toUpperCase() === "PATH") || "PATH";
  const result = spawnSync(IS_WINDOWS ? "npm.cmd" : "npm", args, {
    cwd,
    env: {
      ...env,
      [pathName]: [path.dirname(process.execPath), env[pathName]].filter(Boolean).join(path.delimiter),
    },
    stdio: "inherit",
    shell: IS_WINDOWS, // Node starts .cmd files only through a shell
  });
  if (result.error) {
    throw new Error(`npm could not be started: ${result.error.message}`);
  }
  return result.status;
}

/** The global npm folder that holds this package, or null when it was not installed that way. */
function globalPrefix() {
  const modules = path.dirname(PACKAGE_ROOT);
  const parent = path.dirname(modules);
  if (path.basename(modules) !== "node_modules") {
    return null;
  }
  if (IS_WINDOWS) {
    return parent;
  }
  return path.basename(parent) === "lib" ? path.dirname(parent) : null;
}

function installedVersion() {
  return JSON.parse(fs.readFileSync(path.join(PACKAGE_ROOT, "package.json"), "utf8")).version;
}

/** Replaces this copy of clawdex-mobile by another version, a number or a tag like `latest`. */
function installClawdex(version) {
  // npm replaces the whole package folder, and `clawdex init` may have been run in it.
  const envFile = path.join(PACKAGE_ROOT, ENV_FILE);
  const settings = fs.existsSync(envFile) ? fs.readFileSync(envFile, "utf8") : null;
  const prefix = globalPrefix();
  const status = runNpm(["install", "-g", `clawdex-mobile@${version}`], {
    cwd: path.dirname(PACKAGE_ROOT), // npm deletes the package folder itself
    env: prefix ? { ...process.env, npm_config_prefix: prefix } : process.env,
  });
  if (settings !== null && !fs.existsSync(envFile)) {
    fs.mkdirSync(PACKAGE_ROOT, { recursive: true }); // npm can fail halfway
    replaceFile(envFile, settings);
  }
  if (status !== 0) {
    throw new Error(`npm could not install clawdex-mobile@${version}`);
  }
  if (/^\d/.test(version) && installedVersion() !== version) {
    throw new Error(`npm installed clawdex-mobile@${version}, but not into ${PACKAGE_ROOT}`);
  }
}

module.exports = { PACKAGE_ROOT, installClawdex, installedVersion, runNpm };
