#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");
const path = require("node:path");

const agents = require("../scripts/agents");
const devBridge = require("../scripts/dev-bridge");
const { PACKAGE_ROOT, installClawdex, installedVersion } = require("../scripts/npm");
const trust = require("../scripts/trust");

const USAGE = `Usage: clawdex <command> [options]

Commands:
  init [--no-start] [--engine codex|opencode|claude|cursor] [--engines codex,opencode,claude,cursor]
      Run interactive bridge onboarding and secure setup.
      By default, this also starts the secure bridge in the background.
      Use --no-start to configure only.
      Use --engine or --engines to limit the bridge to these agents.

  stop
      Stop bridge services for this project.
      Also stops a local Expo dev process if one was started from this checkout.

  agents list
      Show the agents on this computer: state, versions, what to do.

  agents install claude
      Install the adapter that Claude needs.

  agents doctor
      Show the agents and check the bridge. The exit code is 1 when something is wrong.

  trust <folder> [--agent codex|opencode|claude]
      Let the agent use the settings that this project brings along. Default agent: codex.

  trust --list
      Show these decisions.

  trust --remove <folder> [--agent codex|opencode|claude]
      Take a decision back, for one agent or for all.

  dev-bridge [--port <number>] [--script <name>]
      For developers, in a checkout: a bridge with a scripted agent, until its input is closed.

  upgrade [--version <latest|x.y.z>] [--restart]
  update  [--version <latest|x.y.z>] [--restart]
      Upgrade clawdex-mobile globally.
      --restart stops running services first, upgrades, then runs 'clawdex init'.

  version
      Print current CLI package version.

  help
      Show this help.
`;

/** Runs a program in this terminal and returns its exit code. */
function run(command, args) {
  const { status, error } = spawnSync(command, args, { stdio: "inherit" });
  if (error) {
    throw new Error(`${command} could not be started: ${error.message}`);
  }
  return status ?? 1;
}

function runScript(name, args = []) {
  return run(path.join(PACKAGE_ROOT, "scripts", name), args);
}

function parseUpgradeArgs(args) {
  const options = { version: "latest", restart: false, stop: true };
  for (let i = 0; i < args.length; i += 1) {
    if (args[i] === "--version") {
      i += 1;
      options.version = args[i];
      if (!options.version || options.version.startsWith("-")) {
        throw new Error("--version requires a value (for example: latest, 1.1.2)");
      }
    } else if (args[i] === "--restart") {
      options.restart = true;
    } else if (args[i] === "--no-stop") {
      options.stop = false;
    } else {
      throw new Error(`unknown option '${args[i]}'`);
    }
  }
  return options;
}

async function upgrade(args) {
  const { version, restart, stop } = parseUpgradeArgs(args);
  console.log(`Current clawdex-mobile version: ${installedVersion()}`);
  const nodeProblem = await agents.codexNodeProblem();
  if (nodeProblem) {
    console.warn(`warning: ${nodeProblem}`);
  }
  if (stop) {
    console.log("Stopping running local services before upgrade...");
    if (runScript("stop-services.sh") !== 0) {
      throw new Error("failed to stop services before upgrade.");
    }
  }

  console.log(`Upgrading via npm: clawdex-mobile@${version}`);
  try {
    installClawdex(version);
  } catch (error) {
    const hint =
      process.platform === "win32"
        ? "Run terminal as Administrator and retry."
        : "If this is a permissions error, retry with sudo or fix npm global prefix.";
    throw new Error(`${error.message}. ${hint} Start the bridge again with 'clawdex init'.`);
  }

  console.log("Upgrade completed.");
  if (restart) {
    console.log("Restarting with updated setup: clawdex init");
    return run(process.execPath, [__filename, "init"]); // npm has put the new version here
  }
  console.log("Run 'clawdex init' to start services with the updated version.");
  return 0;
}

/** Returns the exit code. */
async function main([command, ...args]) {
  // The folder of the bridge that is meant: every script takes it from here.
  process.env.CLAWDEX_WORKSPACE_ROOT ||= process.cwd();
  process.env.INIT_CWD ||= process.env.CLAWDEX_WORKSPACE_ROOT;

  // The setup wizard has a help text of its own.
  const asksForHelp = command !== "init" && args.some((arg) => arg === "--help" || arg === "-h");
  if (!command || ["help", "--help", "-h"].includes(command) || asksForHelp) {
    console.log(USAGE);
    return 0;
  }

  switch (command) {
    case "init":
      return runScript("setup-wizard.sh", args);
    case "stop":
      return runScript("stop-services.sh", args);
    case "agents":
      return agents.main(args);
    case "trust":
      return trust.main(args);
    case "dev-bridge":
      return devBridge.main(args);
    case "upgrade":
    case "update":
      return upgrade(args);
    case "version":
    case "--version":
    case "-v":
      console.log(installedVersion());
      return 0;
    default:
      console.error(`error: unknown command '${command}'`);
      console.log(USAGE);
      return 1;
  }
}

main(process.argv.slice(2)).then(
  (code) => {
    process.exitCode = code;
  },
  (error) => {
    console.error(`error: ${error.message}`);
    process.exitCode = 1;
  },
);
