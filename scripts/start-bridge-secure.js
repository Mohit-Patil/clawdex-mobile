#!/usr/bin/env node
"use strict";

// Starts the bridge of the current folder with the settings in its .env.secure.
//
//   --background    Detaches it, with its output in .bridge.log, and returns when it answers.
//   --dev           Runs it with cargo.
//   --prepare-only  Only makes sure that the bridge program is there.

const { spawn, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const {
  builtBinaryPath,
  ensureExecutable,
  packagedBinaryPath,
  resolveRuntimeTarget,
} = require("./bridge-binary");
const {
  ENV_FILE,
  acceptSettings,
  askBridge,
  bridgeAddress,
  bridgeEnvironment,
  bridgePort,
  httpAddress,
  isBridgeHealthy,
  isUnspecifiedHost,
  workspaceDir,
} = require("./bridge-env");

const PACKAGE_ROOT = path.resolve(__dirname, "..");
const HEALTH_TIMEOUT_MS = 60_000;
let qrcodeTerminal = null;
let qrcodeTerminalLoaded = false;
let qrcodeTerminalLoadError = null;
let pairingQrRenderError = null;

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function readNonEmptyEnv(env, key) {
  const value = env[key];
  return typeof value === "string" && value.trim() ? value.trim() : "";
}

function normalizeBaseUrl(rawUrl) {
  const trimmed = String(rawUrl ?? "").trim();
  if (!trimmed) {
    return "";
  }

  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return "";
    }
    if (!parsed.hostname || parsed.username || parsed.password) {
      return "";
    }

    const normalizedPath = parsed.pathname.replace(/\/+$/, "");
    parsed.pathname = normalizedPath || "";
    parsed.search = "";
    parsed.hash = "";
    parsed.username = "";
    parsed.password = "";

    return parsed.toString().replace(/\/$/, "");
  } catch {
    return "";
  }
}

function resolveBridgeBuildProfile(env) {
  const explicitProfile = readNonEmptyEnv(env, "CLAWDEX_BRIDGE_BUILD_PROFILE").toLowerCase();
  if (explicitProfile === "debug" || explicitProfile === "release") {
    return explicitProfile;
  }

  return "release";
}

/** The address that the bridge listens on. */
function bindAddress(env) {
  return httpAddress(env.BRIDGE_HOST || "127.0.0.1", bridgePort(env));
}

/** The address that the phone uses, or "" when it is not known. */
function resolveBridgeAccessUrl(env) {
  const configured = normalizeBaseUrl(readNonEmptyEnv(env, "BRIDGE_CONNECT_URL"));
  if (configured) {
    return configured;
  }
  return isUnspecifiedHost(readNonEmptyEnv(env, "BRIDGE_HOST")) ? "" : bindAddress(env);
}

function buildPairingPayload(env) {
  const token = readNonEmptyEnv(env, "BRIDGE_AUTH_TOKEN");
  const bridgeUrl = resolveBridgeAccessUrl(env);
  if (!token || !bridgeUrl) {
    return null;
  }

  return JSON.stringify({
    type: "clawdex-bridge-pair",
    bridgeUrl,
    bridgeToken: token,
  });
}

function buildTokenOnlyPairingPayload(env) {
  const token = readNonEmptyEnv(env, "BRIDGE_AUTH_TOKEN");
  if (!token) {
    return null;
  }

  return JSON.stringify({
    type: "clawdex-bridge-token",
    bridgeToken: token,
  });
}

function loadQrcodeTerminal() {
  if (qrcodeTerminalLoaded) {
    return qrcodeTerminal;
  }

  qrcodeTerminalLoaded = true;
  try {
    qrcodeTerminal = require("qrcode-terminal");
  } catch (error) {
    qrcodeTerminal = null;
    qrcodeTerminalLoadError = error;
  }

  return qrcodeTerminal;
}

function printPairingQr(env) {
  pairingQrRenderError = null;
  const qr = loadQrcodeTerminal();
  if (!qr) {
    return false;
  }

  try {
    const payload = buildPairingPayload(env);
    if (payload) {
      console.log("");
      console.log("Bridge pairing QR (scan from mobile onboarding):");
      qr.generate(payload, { small: true });
      console.log("QR contains bridge URL + token for one-tap onboarding.");
      console.log("");
      return true;
    }

    const tokenPayload = buildTokenOnlyPairingPayload(env);
    if (!tokenPayload) {
      return false;
    }

    console.log("");
    console.log("Bridge token QR fallback (scan from mobile onboarding):");
    qr.generate(tokenPayload, { small: true });
    console.log("Full pairing QR unavailable because no phone-connectable bridge URL was resolved. Enter URL manually in onboarding.");
    console.log("");
    return true;
  } catch (error) {
    pairingQrRenderError = error;
    return false;
  }
}

function printPairingQrUnavailableMessage(env) {
  const token = readNonEmptyEnv(env, "BRIDGE_AUTH_TOKEN");
  if (!token) {
    console.log(
      "Pairing QR unavailable because BRIDGE_AUTH_TOKEN is not set. Bridge URL is above for manual onboarding."
    );
    return;
  }

  if (pairingQrRenderError) {
    console.log(
      `Pairing QR unavailable because terminal rendering failed: ${pairingQrRenderError.message}. Bridge URL/token are above for manual onboarding.`
    );
    return;
  }

  if (qrcodeTerminalLoaded && !qrcodeTerminal) {
    const detail =
      qrcodeTerminalLoadError && qrcodeTerminalLoadError.message
        ? ` (${qrcodeTerminalLoadError.message})`
        : "";
    console.log(
      `Pairing QR unavailable because the terminal QR renderer could not be loaded${detail}. Bridge URL/token are above for manual onboarding.`
    );
    return;
  }

  console.log(
    "Pairing QR unavailable due to an unexpected startup condition. Bridge URL/token are above for manual onboarding."
  );
}

function shouldShowPairingQr(env) {
  const raw = readNonEmptyEnv(env, "BRIDGE_SHOW_PAIRING_QR");
  return raw ? raw.toLowerCase() !== "false" : true;
}

/** What a person needs to connect the phone. */
function printPairing(env) {
  const bridgeUrl = resolveBridgeAccessUrl(env);
  console.log(`Bridge URL: ${bridgeUrl || "not resolved automatically"}`);
  const token = readNonEmptyEnv(env, "BRIDGE_AUTH_TOKEN");
  if (token) {
    console.log(`Bridge token: ${token}`);
  }
  if (bridgeUrl !== bindAddress(env)) {
    console.log(`Bridge bind: ${bindAddress(env)}`);
  }
  if (shouldShowPairingQr(env) && !printPairingQr(env)) {
    printPairingQrUnavailableMessage(env);
  }
}

function commandExists(command) {
  const checker = process.platform === "win32" ? "where" : "which";
  const result = spawnSync(checker, [command], { stdio: "ignore" });
  return result.status === 0;
}

function printMissingCompilerHint() {
  if (process.platform === "win32") {
    console.error("Install Visual Studio Build Tools (Desktop development with C++) and Rust, then retry.");
    return;
  }
  if (commandExists("apt-get")) {
    console.error("Install on Ubuntu/Debian: sudo apt-get update && sudo apt-get install -y build-essential");
    return;
  }
  if (commandExists("dnf")) {
    console.error("Install on Fedora/RHEL: sudo dnf install -y gcc gcc-c++ make");
    return;
  }
  if (commandExists("yum")) {
    console.error("Install on CentOS/RHEL: sudo yum install -y gcc gcc-c++ make");
    return;
  }
  if (commandExists("apk")) {
    console.error("Install on Alpine: sudo apk add build-base");
    return;
  }
  if (commandExists("xcode-select")) {
    console.error("Install on macOS: xcode-select --install");
  }
}

/** Runs the bridge in the foreground and ends when it ends. */
function runInForeground({ command, args, cwd }, env) {
  // Ctrl-C reaches the bridge as well, `kill` and service managers may reach only this process. A
  // second signal makes the bridge kill its agents at once, so it gets one from here only when it
  // still answers after a moment, or when it does so for the first time.
  const passOn = async (signal) => {
    do {
      await sleep(500);
    } while (!(await isBridgeHealthy(env)));
    child.kill(signal);
  };
  process.on("SIGINT", passOn);
  process.on("SIGTERM", passOn);

  const child = spawn(command, args, { cwd, env, stdio: "inherit" });
  child.on("error", (error) => {
    console.error(`error: ${command} could not be started: ${error.message}`);
    process.exit(1);
  });
  child.on("exit", (code, signal) => {
    if (signal) {
      process.removeAllListeners(signal);
      process.kill(process.pid, signal);
      return;
    }
    process.exit(code);
  });
}

async function runInBackground({ command, args, cwd }, env, workspace) {
  const logPath = path.join(workspace, ".bridge.log");
  if (await isBridgeHealthy(env)) {
    // Only a bridge that was started with these settings accepts this token.
    if ((await askBridge(env, "/status", env.BRIDGE_AUTH_TOKEN))?.status !== 200) {
      throw new Error(
        `a bridge with other settings already answers at ${bridgeAddress(env)}. Stop it with 'clawdex stop' in the folder it was started in, or choose another BRIDGE_PORT.`
      );
    }
    console.log("Bridge already running.");
    console.log("Changed settings and a new version take effect after 'clawdex stop' and 'clawdex init'.");
    console.log(`Logs: ${logPath}`);
    printPairing(env);
    return;
  }

  // `clawdex stop` of version 5 finds the bridge only through this file.
  const pidFile = path.join(workspace, ".bridge.pid");
  // The bridge writes its pairing code there, and that holds the token.
  const log = fs.openSync(logPath, "a", 0o600);
  fs.fchmodSync(log, 0o600);
  const child = spawn(command, args, { cwd, env, detached: true, stdio: ["ignore", log, log] });
  child.unref();
  let failure = "";
  child.on("error", (error) => (failure = `${command} could not be started: ${error.message}`));
  child.on("exit", (code, signal) => {
    failure = `the bridge ended with ${signal || `exit code ${code}`}`;
    fs.rmSync(pidFile, { force: true });
  });
  if (child.pid) {
    fs.writeFileSync(pidFile, `${child.pid}\n`);
    console.log(`Bridge starting in background (pid ${child.pid}).`);
    console.log(`Logs: ${logPath}`);
  }

  const deadline = Date.now() + HEALTH_TIMEOUT_MS;
  let isHealthy = false;
  while (!isHealthy && !failure && Date.now() < deadline) {
    await sleep(250);
    isHealthy = await isBridgeHealthy(env);
  }
  if (failure || !isHealthy) {
    const reason = failure || `the bridge did not answer within ${HEALTH_TIMEOUT_MS / 1000} s`;
    throw new Error(`${reason}. See ${logPath}`);
  }
  console.log("Bridge is healthy.");
  printPairing(env);
}

function buildFromSource(env, profile) {
  if (!commandExists("cargo")) {
    throw new Error("CLAWDEX_BRIDGE_FORCE_SOURCE_BUILD=true was set, but cargo is not installed.");
  }
  if (process.platform !== "win32" && !commandExists("cc")) {
    printMissingCompilerHint();
    throw new Error("the C compiler 'cc' is missing. The bridge cannot be built without it.");
  }
  const result = spawnSync("cargo", ["build", "--locked", ...(profile === "release" ? ["--release"] : [])], {
    cwd: path.join(PACKAGE_ROOT, "services", "rust-bridge"),
    env,
    stdio: "inherit",
  });
  if (result.status !== 0) {
    throw new Error(`cargo build failed${result.error ? `: ${result.error.message}` : "."}`);
  }
}

/**
 * The token is in these files, and the folder is often a repository, where "stage all" on the phone
 * or an agent would publish it. The list that this changes belongs to the computer: Git never
 * commits it.
 */
function keepOutOfGit(workspace) {
  const asked = spawnSync("git", ["rev-parse", "--git-path", "info/exclude"], {
    cwd: workspace,
    encoding: "utf8",
    timeout: 5_000,
  });
  if (asked.status !== 0) {
    return; // It is no repository, or there is no Git.
  }
  const list = path.resolve(workspace, asked.stdout.trim());
  try {
    const before = fs.existsSync(list) ? fs.readFileSync(list, "utf8") : "";
    const lines = before.split(/\r?\n/);
    const missing = [ENV_FILE, ".bridge.log", ".bridge.pid"].filter((name) => !lines.includes(name));
    if (missing.length > 0) {
      fs.mkdirSync(path.dirname(list), { recursive: true });
      const start = before && !before.endsWith("\n") ? "\n" : "";
      fs.appendFileSync(list, `${start}${missing.join("\n")}\n`);
    }
  } catch (error) {
    console.error(`warning: Git may commit ${ENV_FILE}, which has the token: ${error.message}`);
  }
}

/** The bridge program and the folder it runs in. */
function resolveLaunch(workspace, env, isDev) {
  if (isDev) {
    if (!commandExists("cargo")) {
      throw new Error("--dev needs Rust, and cargo is not installed.");
    }
    return { command: "cargo", args: ["run"], cwd: path.join(PACKAGE_ROOT, "services", "rust-bridge") };
  }

  let command = packagedBinaryPath(PACKAGE_ROOT, resolveRuntimeTarget());
  if (env.CLAWDEX_BRIDGE_BINARY) {
    command = path.resolve(env.CLAWDEX_BRIDGE_BINARY);
  } else if (env.CLAWDEX_BRIDGE_FORCE_SOURCE_BUILD === "true") {
    const profile = resolveBridgeBuildProfile(env);
    buildFromSource(env, profile);
    command = builtBinaryPath(PACKAGE_ROOT, os.platform(), profile);
  }
  if (!command || !fs.existsSync(command)) {
    throw new Error(
      env.CLAWDEX_BRIDGE_BINARY
        ? `CLAWDEX_BRIDGE_BINARY not found at ${command}`
        : "no packaged bridge binary was found for this computer. Reinstall clawdex-mobile, or run in a checkout with CLAWDEX_BRIDGE_FORCE_SOURCE_BUILD=true."
    );
  }
  try {
    fs.accessSync(command, fs.constants.X_OK);
  } catch {
    ensureExecutable(command);
  }
  return { command, args: [], cwd: workspace };
}

async function main(args) {
  const workspace = workspaceDir();
  const envFile = path.join(workspace, ENV_FILE);
  await acceptSettings(envFile);
  if (!fs.existsSync(envFile)) {
    throw new Error(`${envFile} not found. Run 'clawdex init', or 'npm run secure:setup' in a checkout.`);
  }

  keepOutOfGit(workspace);
  const env = bridgeEnvironment(workspace);
  const isDev = args.includes("--dev") || env.BRIDGE_RUN_MODE === "dev";
  const launch = resolveLaunch(workspace, env, isDev);

  if (args.includes("--prepare-only")) {
    console.log(`Bridge binary ready: ${launch.command}`);
  } else if (args.includes("--background")) {
    await runInBackground(launch, env, workspace);
  } else {
    runInForeground(launch, env);
  }
}

main(process.argv.slice(2)).catch((error) => {
  console.error(`error: ${error.message}`);
  process.exitCode = 1;
});
