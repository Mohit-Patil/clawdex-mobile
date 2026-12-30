"use strict";

// How the bridge is started: by clawdex init, by hand, and after a restart or update from the phone.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const { describe, test } = require("node:test");
const path = require("node:path");

const { Computer, DOWN, ENTER, freePort, isRunning, waitFor } = require("./helpers");

async function createComputer(t, moreSettings = "") {
  const computer = new Computer(t);
  computer.port = await freePort();
  computer.settings = `BRIDGE_NETWORK_MODE=local
BRIDGE_HOST=127.0.0.1
BRIDGE_PORT=${computer.port}
BRIDGE_AUTH_TOKEN=token
${moreSettings}`;
  computer.write(".env.secure", computer.settings);
  return computer;
}

function launcher(computer) {
  return path.join(computer.packageDir, "scripts", "start-bridge-secure.js");
}

function launch(computer, args = ["--background"], options = {}) {
  return computer.run(path.join(computer.bin, "node"), [launcher(computer), ...args], options);
}

describe("the launcher in the background", { concurrency: 4 }, () => {
  test("starts the bridge with the settings of the file and tells how to pair", async (t) => {
    const computer = await createComputer(t, "MY_OWN='two words'\n");

    const { status, output } = await launch(computer, ["--background"], {
      env: { MY_OWN: "from the shell", SHELL_ONLY: "stays" },
    });

    assert.equal(status, 0, output);
    assert.match(output, /Bridge is healthy\./);
    assert.match(output, new RegExp(`Bridge URL: http://127\\.0\\.0\\.1:${computer.port}\n`));
    const env = computer.bridgeEnv();
    assert.equal(env.MY_OWN, "two words");
    assert.equal(env.SHELL_ONLY, "stays");
    assert.equal(fs.realpathSync(env.CLAWDEX_NODE_BIN), fs.realpathSync(path.join(computer.bin, "node")));
    assert.equal(
      env.CLAWDEX_ENV_FILE_KEYS,
      "BRIDGE_NETWORK_MODE,BRIDGE_HOST,BRIDGE_PORT,BRIDGE_AUTH_TOKEN,MY_OWN",
    );
    assert.equal(env.CLAWDEX_WORKSPACE_ROOT, computer.workspace);
    assert.equal(computer.read(path.join(computer.bridgeDir, "cwd")), computer.workspace);
    assert.equal(computer.read(".bridge.pid"), `${computer.bridges()[0]}\n`);
    const log = fs.statSync(path.join(computer.workspace, ".bridge.log"));
    assert.equal(log.mode & 0o777, 0o600, "the pairing code in the log has the token");
  });

  test("keeps the token out of the repository that it works in", async (t) => {
    const computer = await createComputer(t);
    const git = (...args) => computer.run(path.join(computer.bin, "git"), args);
    await git("init");
    computer.write(".git/info/exclude", "notes.txt");
    computer.write("notes.txt", "");
    computer.write("main.rs", "");

    await launch(computer);
    await launch(computer, ["--prepare-only"]);
    await git("add", "--all");

    assert.equal((await git("ls-files")).output, "main.rs\n");
    assert.equal(computer.read(".git/info/exclude"), "notes.txt\n.env.secure\n.bridge.log\n.bridge.pid\n");
  });

  test("starts no second bridge", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);

    const { status, output } = await launch(computer);

    assert.equal(status, 0, output);
    assert.match(output, /Bridge already running\.\nChanged settings .* after 'clawdex stop' and 'clawdex init'\./);
    assert.equal(computer.bridges().length, 1);
  });

  test("does not take somebody else's bridge on this port for its own", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    const second = path.join(computer.root, "another bridge");
    computer.write(path.join(second, ".env.secure"), computer.settings.replace("=token", "=another-token"));

    const { status, output } = await launch(computer, ["--background"], { cwd: second });

    assert.equal(status, 1);
    assert.match(output, /error: a bridge with other settings already answers at http:\/\/127\.0\.0\.1:/);
    assert.equal(computer.bridges().length, 1);
  });

  test("says at once when the bridge ends, and where its log is", async (t) => {
    const computer = await createComputer(t);
    computer.write(".env.secure", computer.settings.replace("127.0.0.1", "192.0.2.1"));

    const { status, output } = await launch(computer);

    assert.equal(status, 1);
    assert.ok(output.includes(`error: the bridge ended with exit code 1. See ${computer.workspace}/.bridge.log`), output);
    assert.match(computer.read(".bridge.log"), /cannot listen on 192\.0\.2\.1/);
    assert.equal(fs.existsSync(path.join(computer.workspace, ".bridge.pid")), false);
  });

  test("does not use settings that came with a project", async (t) => {
    const computer = await createComputer(t);
    fs.chmodSync(path.join(computer.workspace, ".env.secure"), 0o644);

    const { status, output } = await launch(computer);

    assert.equal(status, 1);
    assert.match(output, /^error: .*\/\.env\.secure can have come with this folder .*'clawdex init'.*\n$/);
    assert.deepEqual(computer.bridges(), []);
  });

  test("needs a file with settings", async (t) => {
    const computer = await createComputer(t);

    const { status, output } = await launch(computer, ["--background"], { cwd: computer.home });

    assert.equal(status, 1);
    assert.match(output, /error: .*home\/\.env\.secure not found\. Run 'clawdex init'/);
  });

  test("a Node that the file names wins", async (t) => {
    const computer = await createComputer(t, "CLAWDEX_NODE_BIN=/opt/node/bin/node\n");
    await launch(computer);
    assert.equal(computer.bridgeEnv().CLAWDEX_NODE_BIN, "/opt/node/bin/node");
  });
});

describe("the launcher in the foreground", { concurrency: 4 }, () => {
  async function start(t, env) {
    const computer = await createComputer(t);
    const child = computer.start(path.join(computer.bin, "node"), [launcher(computer)], { env, stdio: "ignore" });
    computer.programs.push(child);
    const ended = new Promise((resolve) => child.on("exit", (code, signal) => resolve({ code, signal })));
    return { computer, child, ended };
  }

  async function startAndWait(t, env) {
    const { computer, child, ended } = await start(t, env);
    await waitFor("the bridge runs", () => computer.bridges().length === 1);
    return { computer, child, ended, bridge: computer.bridges()[0] };
  }

  test("passes a signal on that only it got", async (t) => {
    const { computer, child, ended, bridge } = await startAndWait(t);

    child.kill("SIGTERM");

    assert.deepEqual(await ended, { code: 0, signal: null });
    assert.equal(isRunning(bridge), false);
    assert.deepEqual(computer.signals(), ["TERM"]);
  });

  test("a signal during the start ends the bridge as soon as it answers", async (t) => {
    const { computer, child, ended } = await start(t, { FAKE_BRIDGE_START: "1.5" });
    await waitFor("the bridge starts", () => fs.existsSync(path.join(computer.bridgeDir, "env")));

    child.kill("SIGTERM");

    assert.deepEqual(await ended, { code: 0, signal: null });
    assert.equal(isRunning(computer.bridges()[0]), false);
    assert.deepEqual(computer.signals(), ["TERM"]);
  });

  test("does not repeat a signal that the bridge got as well", async (t) => {
    const { computer, child, ended, bridge } = await startAndWait(t, { FAKE_BRIDGE_STOP: "1.5" });

    // What Ctrl-C does.
    child.kill("SIGINT");
    process.kill(bridge, "SIGINT");

    assert.deepEqual(await ended, { code: 0, signal: null });
    assert.deepEqual(computer.signals(), ["INT"]);
  });

  test("ends the way the bridge ends", async (t) => {
    const { ended, bridge } = await startAndWait(t);
    process.kill(bridge, "SIGKILL");
    assert.deepEqual(await ended, { code: null, signal: "SIGKILL" });
  });
});

describe("clawdex init", () => {
  test("starts the bridge, and the next one leaves it running", async (t) => {
    const computer = await createComputer(t);
    computer.addProgram("codex", "exit 1");
    const answers = [
      ["Continue?", DOWN + ENTER],
      ["Manual", ENTER],
      ["Reset + reconfigure", ENTER],
      ["same local network as this machine?", ENTER],
    ];

    const first = await computer.init([], answers);
    assert.equal(first.status, 0, first.output);
    assert.match(first.output, /Bridge is healthy\./);
    assert.match(first.output, /Bridge token: token/);

    const second = await computer.init([], answers);
    assert.equal(second.status, 0, second.output);
    assert.match(second.output, /Bridge already running\./);
    assert.equal(computer.bridges().length, 1);
    assert.equal(isRunning(computer.bridges()[0]), true);
  });
});

describe("a restart or update from the phone", { concurrency: 4 }, () => {
  /** Starts the updater the way the bridge does (services/update.rs): with the bridge's own environment. */
  async function runUpdater(computer, { action = "restart", version = "9.9.9", env = {} } = {}) {
    const statusFile = path.join(computer.packageDir, ".bridge-update-status.json");
    const result = await computer.run(
      "node",
      [
        path.join(computer.packageDir, "scripts", "bridge-self-update.js"),
        ...["--action", action, "--job-id", "job-1", "--version", version, "--status-path", statusFile],
        ...["--bridge-pid", String(computer.bridges().at(-1))],
        ...["--log-path", path.join(computer.packageDir, ".bridge-updater.log")],
        ...["--started-at", "2026-01-01T00:00:00Z"],
      ],
      { cwd: computer.packageDir, env: { ...computer.bridgeEnv(), ...env } },
    );
    return { ...result, report: JSON.parse(computer.read(statusFile)) };
  }

  /** Makes `npm install -g` put a new version in the place of the package, as npm does. */
  function addNewVersion(computer) {
    const newPackage = path.join(computer.root, "new version");
    fs.cpSync(computer.packageDir, newPackage, { recursive: true });
    const manifest = JSON.parse(computer.read(path.join(newPackage, "package.json")));
    computer.write(path.join(newPackage, "package.json"), JSON.stringify({ ...manifest, version: "9.9.9" }));
    computer.addProgram(
      "npm",
      `echo "$@" >'${computer.root}/npm-call'
folder="$npm_config_prefix/lib/node_modules/clawdex-mobile"
rm -r "$folder" && cp -R '${newPackage}' "$folder"`,
    );
  }

  test("a restart uses the file as it is now", async (t) => {
    const computer = await createComputer(t, "REMOVED=1\nCHANGED=old\n");
    await launch(computer, ["--background"], { env: { SHELL_ONLY: "stays" } });
    const [before] = computer.bridges();
    computer.write(".env.secure", `${computer.settings.replace(/REMOVED=1\nCHANGED=old/, "CHANGED=new")}ADDED=1\n`);

    const { status, output, report } = await runUpdater(computer);

    assert.equal(status, 0, output);
    assert.equal(report.state, "completed", report.message);
    assert.equal(report.jobId, "job-1");
    assert.equal(isRunning(before), false);
    assert.equal(computer.bridges().length, 2);
    assert.equal(isRunning(computer.bridges()[1]), true);
    const env = computer.bridgeEnv();
    assert.equal(env.REMOVED, undefined);
    assert.equal(env.CHANGED, "new");
    assert.equal(env.ADDED, "1");
    assert.equal(env.SHELL_ONLY, "stays");
    assert.equal(computer.read(path.join(computer.bridgeDir, "cwd")), computer.workspace);
  });

  test("a bridge that stops its agents gets the time for it", async (t) => {
    const computer = await createComputer(t);
    await launch(computer, ["--background"], { env: { FAKE_BRIDGE_STOP: "3" } });

    const { report } = await runUpdater(computer);

    assert.equal(report.state, "completed", report.message);
    assert.deepEqual(computer.signals(), ["TERM"]);
  });

  test("a bridge that does not end is killed", async (t) => {
    const computer = await createComputer(t);
    await launch(computer, ["--background"], { env: { FAKE_BRIDGE_STOP: "never" } });

    const { report } = await runUpdater(computer);

    assert.equal(report.state, "completed", report.message);
    assert.equal(isRunning(computer.bridges()[0]), false);
    assert.deepEqual(computer.signals(), ["TERM", "TERM"]);
  });

  const skip = os.type() !== "Linux" && "only a container has such a parent";
  test("a bridge that its parent does not collect has ended all the same", { skip }, async (t) => {
    const computer = await createComputer(t);
    const parent = computer.start("sh", ["-c", '"$0" & exec sleep 60', computer.bridgeProgram], {
      env: { BRIDGE_PORT: String(computer.port), CLAWDEX_WORKSPACE_ROOT: computer.workspace },
      stdio: "ignore",
    });
    computer.programs.push(parent);
    await waitFor("the bridge runs", () => computer.bridges().length === 1);

    const { report } = await runUpdater(computer);

    assert.equal(report.state, "completed", report.message);
    assert.deepEqual(computer.signals(), ["TERM"]);
  });

  test("an update installs the version and starts it", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    addNewVersion(computer);

    const { report } = await runUpdater(computer, { action: "update" });

    assert.equal(report.state, "completed", report.message);
    assert.equal(report.message, "Updated to 9.9.9.");
    assert.equal(computer.read(path.join(computer.root, "npm-call")), "install -g clawdex-mobile@9.9.9\n");
    assert.equal(isRunning(computer.bridges()[1]), true);
  });

  test("an update keeps the settings that lie in the package folder", async (t) => {
    const computer = await createComputer(t);
    computer.workspace = computer.packageDir;
    computer.write(".env.secure", computer.settings);
    await launch(computer);
    addNewVersion(computer);

    // A bridge of version 5 does not know the folder it was started for.
    const { report } = await runUpdater(computer, { action: "update", env: { CLAWDEX_WORKSPACE_ROOT: "" } });

    assert.equal(report.state, "completed", report.message);
    assert.equal(computer.read(".env.secure"), computer.settings);
    assert.equal(isRunning(computer.bridges()[1]), true);
  });

  test("when the update fails the bridge runs again as before", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    computer.addProgram("npm", "echo 'no network' >&2; exit 1");

    const { status, report } = await runUpdater(computer, { action: "update" });

    assert.equal(status, 0);
    assert.equal(report.state, "recovered");
    assert.match(report.message, /npm could not install clawdex-mobile@9\.9\.9/);
    assert.equal(isRunning(computer.bridges()[1]), true);
  });

  test("a bridge that was stopped starts again when nothing can be reported", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    // As on a disk that npm has filled up.
    const log = path.join(computer.packageDir, ".bridge-updater.log");
    computer.addProgram("npm", `rm '${log}'; mkdir '${log}'; exit 1`);

    await runUpdater(computer, { action: "update" });

    assert.equal(computer.bridges().length, 2);
    assert.equal(isRunning(computer.bridges()[1]), true);
  });

  test("settings in the package folder outlast an npm that fails halfway", async (t) => {
    const computer = await createComputer(t);
    computer.workspace = computer.packageDir;
    computer.write(".env.secure", computer.settings);
    await launch(computer);
    computer.addProgram("npm", 'rm -r "$npm_config_prefix/lib/node_modules/clawdex-mobile"; exit 1');

    const { status, report } = await runUpdater(computer, { action: "update" });

    assert.equal(status, 1);
    assert.equal(report.state, "failed");
    assert.match(report.message, /^The update failed: npm could not install clawdex-mobile@9\.9\.9\. /);
    assert.equal(computer.read(".env.secure"), computer.settings);
  });

  test("settings in the package folder outlast an update that is killed", async (t) => {
    const computer = await createComputer(t);
    computer.workspace = computer.packageDir;
    computer.write(".env.secure", computer.settings);
    await launch(computer);
    const copies = () =>
      fs.readdirSync(path.join(computer.home, ".clawdex")).filter((name) => name.startsWith("env-"));
    // It ends the process that started it as well, as a computer does that is switched off.
    const program = computer.addProgram("npm", `rm '${computer.packageDir}/.env.secure'; kill -9 $PPID; exit 1`);

    await runUpdater(computer, { action: "update" });
    assert.equal(fs.existsSync(path.join(computer.packageDir, ".env.secure")), false);
    const [copy] = copies();
    assert.equal(fs.statSync(path.join(computer.home, ".clawdex", copy)).mode & 0o777, 0o600);

    const { status, output } = await launch(computer);
    assert.equal(status, 0, output);
    assert.equal(computer.read(".env.secure"), computer.settings);
    assert.deepEqual(copies(), []);

    fs.rmSync(program);
    addNewVersion(computer);
    const { report } = await runUpdater(computer, { action: "update" });
    assert.equal(report.state, "completed", report.message);
    assert.deepEqual(copies(), []);
  });

  test("a restart does not stop the bridge when its settings would not be used", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    fs.chmodSync(path.join(computer.workspace, ".env.secure"), 0o644);

    const { report } = await runUpdater(computer);

    assert.equal(report.state, "failed");
    assert.match(report.message, /clawdex init/);
    assert.equal(isRunning(computer.bridges()[0]), true);
  });

  test("when the bridge does not start again the phone's next bridge can say why", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    computer.write(".env.secure", computer.settings.replace("127.0.0.1", "192.0.2.1"));

    const { status, report } = await runUpdater(computer);

    assert.equal(status, 1);
    assert.equal(report.state, "failed");
    assert.match(report.message, /The restart failed: the bridge ended with exit code 1\. See .*\.bridge\.log/);
  });

  test("without settings to start again it stops nothing", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    fs.renameSync(path.join(computer.workspace, ".env.secure"), path.join(computer.workspace, "moved"));

    const { status, report } = await runUpdater(computer);

    assert.equal(status, 1);
    assert.match(report.message, /there is no \.env\.secure/);
    assert.equal(isRunning(computer.bridges()[0]), true);
    assert.deepEqual(computer.signals(), []);
  });

  test("its log and its status have no token", async (t) => {
    const computer = await createComputer(t);
    computer.write(".env.secure", computer.settings.replace("=token", "=very-secret"));
    await launch(computer);

    const { output, report } = await runUpdater(computer);

    const log = computer.read(path.join(computer.packageDir, ".bridge-updater.log"));
    assert.match(log, /completed: Restarted\./);
    assert.doesNotMatch(log + output + JSON.stringify(report), /very-secret/);
  });
});

describe("clawdex upgrade", { concurrency: 4 }, () => {
  test("stops the bridge, installs into the folder it runs from and sets up again", async (t) => {
    const computer = await createComputer(t);
    await launch(computer);
    computer.addProgram(
      "npm",
      `echo "$@" >'${computer.root}/npm-call'
echo "$npm_config_prefix" >'${computer.root}/npm-prefix'`,
    );

    const { status, output } = await computer.clawdex(["upgrade", "--restart"]);

    assert.equal(computer.read(path.join(computer.root, "npm-call")), "install -g clawdex-mobile@latest\n");
    assert.equal(computer.read(path.join(computer.root, "npm-prefix")), `${computer.prefix}\n`);
    assert.equal(isRunning(computer.bridges()[0]), false);
    assert.match(output, /Restarting with updated setup: clawdex init/);
    assert.match(output, /setup wizard is interactive/, "this test has no terminal");
    assert.equal(status, 1);
  });

  test("names a Node that cannot run Codex", async (t) => {
    const computer = await createComputer(t);
    const node = computer.addProgram("old-node", "echo v20.2.0");
    computer.write(".env.secure", `${computer.settings}CLAWDEX_NODE_BIN='${node}'\n`);

    const { status, output } = await computer.clawdex(["upgrade"]);

    assert.equal(status, 0, output);
    assert.match(output, /warning: Node\.js 20\.2\.0 is too old for Codex\. Version 20\.3 or newer is needed\./);
  });

  test("a failed installation is an error that says how to go on", async (t) => {
    const computer = await createComputer(t);
    computer.addProgram("npm", "exit 243");

    const { status, output } = await computer.clawdex(["upgrade", "--version", "9.9.9"]);

    assert.equal(status, 1);
    assert.match(output, /error: npm could not install clawdex-mobile@9\.9\.9\. .*'clawdex init'/);
  });

  for (const args of [["--version"], ["--version", "--restart"], ["--force"]]) {
    test(`${args.join(" ")} is refused before anything is stopped`, async (t) => {
      const computer = await createComputer(t);
      await launch(computer);

      const { status } = await computer.clawdex(["upgrade", ...args]);

      assert.equal(status, 1);
      assert.equal(isRunning(computer.bridges()[0]), true);
    });
  }
});
