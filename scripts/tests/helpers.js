"use strict";

// A computer of its own for a test: home folder, PATH, npm prefix and an installed clawdex-mobile
// in a temporary folder, with stand-ins for the agents and for the bridge program. Nothing outside
// of that folder is started, stopped or changed.
//
// CLAWDEX_TEST_BASH=/path/to/bash runs the shell scripts with another bash.

const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");

const { packagedBinaryPath } = require("../bridge-binary");

const REPOSITORY = path.resolve(__dirname, "..", "..");
const TIME_LIMIT_MS = 60_000;

// The programs of the system that the scripts use. The rest of the real PATH stays out of reach, so
// that no test starts a real agent.
const SYSTEM_PROGRAMS = [
  ..."awk cat cp dirname env fold git grep head id ls lsof mkdir paste ps readlink rm sed sh sleep".split(" "),
  ..."tput tr uname which".split(" "),
];

const DOWN = "\u001b[B";
const ENTER = "\r";
const SPACE = " ";

/** Finds the system's own program before one that somebody has installed: on macOS these differ. */
function findProgram(name) {
  const folders = ["/usr/bin", "/bin", "/usr/sbin", "/sbin", ...process.env.PATH.split(path.delimiter)];
  const folder = folders.find((dir) => fs.existsSync(path.join(dir, name)));
  return folder && path.join(folder, name);
}

/** The files that the npm package of this repository would have. */
function packedFiles() {
  const { stdout } = spawnSync("npm", ["pack", "--dry-run", "--json", "--ignore-scripts"], {
    cwd: REPOSITORY,
    env: { ...process.env, npm_config_update_notifier: "false" },
    encoding: "utf8",
  });
  const [{ files }] = Object.values(JSON.parse(stdout)); // npm 12 names the package, npm 11 prints a list
  return files.map((file) => file.path);
}

let shared = null;

/** What all computers of a test file use: a Node without npm next to it and the bridge program. */
function sharedTools() {
  if (shared) {
    return shared;
  }
  const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "clawdex-tools-")));
  process.once("exit", () => fs.rmSync(folder, { recursive: true, force: true }));

  const node = path.join(folder, "node");
  try {
    fs.linkSync(process.execPath, node);
  } catch {
    fs.copyFileSync(process.execPath, node, fs.constants.COPYFILE_FICLONE);
  }

  const bridge = path.join(folder, "codex-rust-bridge");
  const compiled = spawnSync("cc", ["-o", bridge, path.join(__dirname, "fake-bridge.c")], { encoding: "utf8" });
  assert.equal(compiled.status, 0, `the tests need a C compiler: ${compiled.error || compiled.stderr}`);

  // The stand-in takes the place of the real bridge programs, which a release has there.
  const files = packedFiles().filter((file) => !file.startsWith("vendor/bridge-binaries/"));
  shared = { node, bridge, files };
  return shared;
}

function freePort() {
  return new Promise((resolve) => {
    const server = net.createServer();
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** Waits until a condition holds, and fails when that takes too long. */
async function waitFor(what, condition) {
  for (const deadline = Date.now() + TIME_LIMIT_MS; Date.now() < deadline; ) {
    if (await condition()) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.fail(`waited in vain until ${what}`);
}

/** False also for a process that has ended while its parent does not collect it. */
function isRunning(pid) {
  const { stdout } = spawnSync("ps", ["-o", "stat=", "-p", String(pid)], { encoding: "utf8" });
  return stdout.trim() !== "" && !stdout.trim().startsWith("Z");
}

class Computer {
  constructor(t) {
    const tools = sharedTools();
    this.root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "clawdex test ")));
    this.home = path.join(this.root, "home");
    this.bin = path.join(this.root, "bin");
    this.prefix = path.join(this.root, "prefix");
    this.packageDir = path.join(this.prefix, "lib", "node_modules", "clawdex-mobile");
    /** The folder in which the person calls `clawdex`. */
    this.workspace = path.join(this.root, "my bridge");
    /** The folder with what the bridge program reports, see fake-bridge.c. */
    this.bridgeDir = path.join(this.root, "bridge");
    /** Child processes of the test that have to end with it. */
    this.programs = [];
    for (const folder of [this.home, this.bin, this.workspace, this.bridgeDir, path.join(this.prefix, "bin")]) {
      fs.mkdirSync(folder, { recursive: true });
    }
    this.env = {
      HOME: this.home,
      PATH: [path.join(this.prefix, "bin"), this.bin].join(path.delimiter),
      TMPDIR: this.root,
      TERM: "xterm",
      FAKE_BRIDGE_DIR: this.bridgeDir,
      npm_config_update_notifier: "false",
    };

    for (const file of tools.files) {
      this.copyFromRepository(file);
    }
    this.bridgeProgram = packagedBinaryPath(this.packageDir);
    fs.mkdirSync(path.dirname(this.bridgeProgram), { recursive: true });
    fs.copyFileSync(tools.bridge, this.bridgeProgram);
    fs.symlinkSync(path.join(this.packageDir, "bin", "clawdex.js"), path.join(this.prefix, "bin", "clawdex"));

    fs.symlinkSync(tools.node, path.join(this.bin, "node"));
    fs.symlinkSync(process.env.CLAWDEX_TEST_BASH || findProgram("bash"), path.join(this.bin, "bash"));
    for (const name of SYSTEM_PROGRAMS) {
      const program = findProgram(name);
      if (program) {
        fs.symlinkSync(program, path.join(this.bin, name));
      }
    }
    this.addProgram("npm", "echo 10.0.0");
    this.addProgram("hostname", "echo '127.0.0.1 192.168.7.20 172.17.0.1'");
    t.after(() => this.shutDown());
  }

  copyFromRepository(file) {
    const target = path.join(this.packageDir, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.copyFileSync(path.join(REPOSITORY, file), target);
  }

  /** Puts a shell script on the PATH. */
  addProgram(name, script) {
    const file = path.join(this.bin, name);
    fs.rmSync(file, { force: true });
    fs.writeFileSync(file, `#!/bin/sh\n${script}\n`, { mode: 0o755 });
    return file;
  }

  removeProgram(name) {
    fs.rmSync(path.join(this.bin, name));
  }

  read(file) {
    return fs.readFileSync(path.resolve(this.workspace, file), "utf8");
  }

  write(file, text) {
    const target = path.resolve(this.workspace, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, text, { mode: 0o600 }); // as the setup does
  }

  /** The environment of the bridge program when it was started last. */
  bridgeEnv() {
    return Object.fromEntries(
      this.read(path.join(this.bridgeDir, "env"))
        .split("\n")
        .filter((line) => line.includes("="))
        .map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]),
    );
  }

  /** The process ids of all bridges that were started. */
  bridges() {
    const file = path.join(this.bridgeDir, "starts");
    return fs.existsSync(file) ? this.read(file).trim().split("\n").map(Number) : [];
  }

  /** The signals that the bridges got. */
  signals() {
    const file = path.join(this.bridgeDir, "signals");
    return fs.existsSync(file) ? this.read(file).trim().split("\n") : [];
  }

  /** Starts a program. One that hangs is killed, so that the test fails instead of waiting. */
  start(command, args, { cwd = this.workspace, env = {}, ...options } = {}) {
    const limit = { timeout: TIME_LIMIT_MS, killSignal: "SIGKILL" };
    return spawn(command, args, { cwd, env: { ...this.env, ...env }, ...limit, ...options });
  }

  /** Runs a program and returns `{ status, output }` with everything that it printed. */
  run(command, args, options) {
    return new Promise((resolve, reject) => {
      const child = this.start(command, args, options);
      let output = "";
      for (const stream of [child.stdout, child.stderr]) {
        stream.setEncoding("utf8").on("data", (text) => (output += text));
      }
      child.on("error", reject);
      child.on("close", (status) => resolve({ status, output }));
      child.stdin.end(options?.input);
    });
  }

  clawdex(args, options) {
    return this.run(path.join(this.prefix, "bin", "clawdex"), args, options);
  }

  /**
   * Runs `clawdex init` in a terminal. The answers are pairs: a text on the screen, and the keys to
   * press when it appears.
   */
  init(args, answers) {
    return new Promise((resolve, reject) => {
      const command = [path.join(this.prefix, "bin", "clawdex"), "init", ...args];
      const child = this.start(findProgram("python3"), [path.join(__dirname, "terminal.py"), ...command]);
      const open = [...answers];
      let output = "";
      let position = 0;
      const giveUp = setTimeout(() => {
        child.kill("SIGKILL");
        reject(new Error(`the wizard waits, next is ${JSON.stringify(open[0])}:\n${output}`));
      }, TIME_LIMIT_MS);

      const read = (text) => {
        output += text.replace(/\u001b\[[0-9;?]*[A-Za-z]|\u001b\([A-Z]|\r/g, "");
        while (open.length > 0) {
          const [question, keys] = open[0];
          const found = output.indexOf(question, position);
          if (found === -1) {
            return;
          }
          position = found + question.length;
          open.shift();
          child.stdin.write(keys);
        }
      };
      child.stdout.setEncoding("utf8").on("data", read);
      child.stderr.setEncoding("utf8").on("data", read);
      child.on("close", (status) => {
        clearTimeout(giveUp);
        if (open.length > 0) {
          reject(new Error(`the wizard ended without asking ${JSON.stringify(open[0])}:\n${output}`));
        }
        resolve({ status, output });
      });
    });
  }

  shutDown() {
    for (const child of this.programs) {
      child.kill("SIGKILL");
    }
    for (const pid of this.bridges()) {
      const { stdout } = spawnSync("ps", ["-o", "comm=", "-p", String(pid)], { encoding: "utf8" });
      if (stdout.includes("codex-rust-brid")) {
        spawnSync("kill", ["-KILL", String(pid)]); // It can have ended by now.
      }
    }
    fs.rmSync(this.root, { recursive: true, force: true });
  }
}

module.exports = {
  Computer,
  DOWN,
  ENTER,
  REPOSITORY,
  SPACE,
  findProgram,
  freePort,
  isRunning,
  packedFiles,
  waitFor,
};
