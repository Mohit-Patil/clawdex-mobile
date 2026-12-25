#!/usr/bin/env node
"use strict";

// Updates or restarts the bridge. The bridge starts this script when the phone asks for it, and the
// script stops that bridge, so the result goes to a status file: the next bridge shows it.

const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const { ENV_FILE, acceptSettings, replaceFile } = require("./bridge-env");
const { PACKAGE_ROOT, installClawdex } = require("./npm");

const LAUNCHER = path.join(PACKAGE_ROOT, "scripts", "start-bridge-secure.js");

/** Reads `--name value` pairs. */
function parseArgs(argv) {
  const args = {};
  for (let index = 0; index < argv.length; index += 2) {
    args[argv[index].replace(/^--/, "")] = argv[index + 1];
  }
  const pid = Number(args["bridge-pid"]);
  const isComplete =
    ["update", "restart"].includes(args.action) &&
    Number.isInteger(pid) &&
    pid > 1 &&
    ["job-id", "version", "status-path", "log-path", "started-at"].every((name) => args[name]);
  if (!isComplete) {
    throw new Error("only the bridge starts this script");
  }
  return { ...args, pid };
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function sendSignal(pid, signal) {
  try {
    process.kill(pid, signal);
    return true;
  } catch {
    return false;
  }
}

/**
 * False also for a process that has ended and stays as a zombie (Z), because its parent does not
 * collect it. The first process of a container often does not.
 */
function isRunning(pid) {
  if (!sendSignal(pid, 0)) {
    return false;
  }
  try {
    return !/^State:\s*Z/m.test(fs.readFileSync(`/proc/${pid}/status`, "utf8"));
  } catch {
    return true; // macOS and Windows have no /proc and no such first process.
  }
}

/**
 * Ends the bridge. It needs up to 8 s to stop its agents, and a second signal makes it kill them at
 * once.
 */
async function stopBridge(pid) {
  for (const [signal, seconds] of [["SIGTERM", 9], ["SIGTERM", 1], ["SIGKILL", 5]]) {
    sendSignal(pid, signal);
    for (const deadline = Date.now() + seconds * 1000; Date.now() < deadline; await sleep(200)) {
      if (!isRunning(pid)) {
        return;
      }
    }
  }
  throw new Error("the running bridge could not be stopped");
}

/** Starts the bridge the way `clawdex init` does. Returns why it did not start, or null. */
function startBridge(workspace) {
  const result = spawnSync(process.execPath, [LAUNCHER, "--background"], {
    cwd: workspace,
    env: { ...process.env, CLAWDEX_WORKSPACE_ROOT: workspace },
    encoding: "utf8",
    // Its normal output has the token and the pairing code: that must not get into a log.
    stdio: ["ignore", "ignore", "pipe"],
  });
  return result.status === 0 ? null : result.stderr.trim().replace(/^error: /, "");
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const report = (state, message) => {
    const now = new Date().toISOString();
    const status = {
      jobId: args["job-id"],
      targetVersion: args.version,
      startedAt: args["started-at"],
      logPath: args["log-path"],
      state,
      message,
      updatedAt: now,
      completedAt: ["completed", "recovered", "failed"].includes(state) ? now : undefined,
    };
    try {
      replaceFile(args["status-path"], `${JSON.stringify(status, null, 2)}\n`);
      // Not standard output: that is the log of the folder that npm deletes.
      fs.appendFileSync(args["log-path"], `${now} ${state}: ${message}\n`);
    } catch (error) {
      // On a full disk too, the bridge that was stopped has to start again.
      console.error(`${now} ${state}: ${message} (not reported: ${error.message})`);
    }
  };

  try {
    // A bridge that somebody started by hand names no workspace.
    const workspace = [process.env.CLAWDEX_WORKSPACE_ROOT, PACKAGE_ROOT].find(
      (folder) => folder && fs.existsSync(path.join(folder, ENV_FILE)),
    );
    if (!workspace) {
      throw new Error(`there is no ${ENV_FILE}, so the bridge could not be started again`);
    }
    await acceptSettings(path.join(workspace, ENV_FILE)); // or the next bridge would not start

    report("scheduled", args.action === "update" ? `Updating to ${args.version}.` : "Restarting.");
    await sleep(800); // the bridge still has to answer the phone
    report("stopping", "Stopping the bridge.");
    await stopBridge(args.pid);

    let updateError = null;
    if (args.action === "update") {
      report("upgrading", `Installing clawdex-mobile@${args.version}.`);
      try {
        installClawdex(args.version);
      } catch (error) {
        updateError = error.message;
      }
    }

    report("starting", "Starting the bridge.");
    const startError = startBridge(workspace);
    if (startError) {
      throw new Error([updateError, startError].filter(Boolean).join(". "));
    }
    if (updateError) {
      report("recovered", `The update failed: ${updateError}. The bridge runs again as before.`);
    } else {
      report("completed", args.action === "update" ? `Updated to ${args.version}.` : "Restarted.");
    }
  } catch (error) {
    report("failed", `The ${args.action} failed: ${error.message}`);
    process.exitCode = 1;
  }
}

main().catch((error) => {
  console.error(`error: ${error.message}`);
  process.exitCode = 1;
});
