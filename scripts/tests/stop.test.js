"use strict";

// clawdex stop and npm run teardown: what ends, how, and what must not.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const { describe, test } = require("node:test");
const path = require("node:path");

const { Computer, findProgram, freePort, isRunning, waitFor } = require("./helpers");

/** Runs the bridge program in a folder, the way the launcher or another program does. */
async function startBridge(computer, { folder = computer.workspace, port, env = {}, through = [] }) {
  fs.mkdirSync(folder, { recursive: true });
  const known = computer.bridges().length;
  const [program, ...args] = [...through, computer.bridgeProgram];
  const child = computer.start(program, args, {
    cwd: folder,
    env: { BRIDGE_PORT: String(port), ...env },
    stdio: "ignore",
    detached: true,
  });
  computer.programs.push(child);
  await waitFor("the bridge runs", () => computer.bridges().length > known);
  return computer.bridges().at(-1);
}

/** Runs a program that has nothing to do with the bridge. */
function startProgram(computer, command, args, folder) {
  fs.mkdirSync(folder, { recursive: true });
  const child = computer.start(command, args, { cwd: folder, stdio: "ignore" });
  computer.programs.push(child);
  return child.pid;
}

async function createComputer(t, system = os.type()) {
  const computer = new Computer(t);
  if (system === "Linux") {
    // A small system has none, or one with other options.
    computer.removeProgram("ps");
  } else if (system !== os.type()) {
    computer.addProgram("uname", `echo ${system}`);
    // Linux prints the first 15 letters of a program's name, macOS its path.
    const names = `sed 's|codex-rust-brid$|${computer.bridgeProgram}|'`;
    computer.addProgram("ps", `lines="$(${findProgram("ps")} "$@")" || exit\nprintf '%s\\n' "$lines" | ${names}`);
  }
  computer.port = await freePort();
  computer.write(".env.secure", `BRIDGE_PORT=${computer.port}\nBRIDGE_AUTH_TOKEN=token\n`);
  return computer;
}

// The script asks /proc on Linux, and ps and lsof on macOS. Linux can have all of them.
const systems = os.type() === "Linux" ? ["Linux", "Darwin"] : [os.type()];

for (const system of systems) {
  const skip = system === "Darwin" && !findProgram("lsof") && "needs lsof";
  describe(`clawdex stop as on ${system}`, { concurrency: 4, skip }, () => {
    test("ends the bridge of this folder with one signal and waits for it", async (t) => {
      const computer = await createComputer(t, system);
      const bridge = await startBridge(computer, { port: computer.port, env: { FAKE_BRIDGE_STOP: "2" } });

      const { status, output } = await computer.clawdex(["stop"]);

      assert.equal(status, 0, output);
      assert.match(output, new RegExp(`Stopping the bridge \\(${bridge}\\)\\.\\.\\.\nStopped\\.`));
      assert.equal(isRunning(bridge), false);
      assert.deepEqual(computer.signals(), ["INT"]);
    });

    test("a bridge that its parent does not collect has ended all the same", async (t) => {
      const computer = await createComputer(t, system);
      await startBridge(computer, { port: computer.port, through: ["sh", "-c", '"$0" & exec sleep 60'] });

      const { status, output } = await computer.clawdex(["stop"]);

      assert.equal(status, 0, output);
      assert.match(output, /\nStopped\.\n/);
      assert.deepEqual(computer.signals(), ["INT"]);
    });

    test("leaves bridges of other folders and other ports alone", async (t) => {
      const computer = await createComputer(t, system);
      const own = await startBridge(computer, { port: computer.port });
      const otherPort = await startBridge(computer, { port: await freePort() });
      const otherFolder = path.join(computer.root, "my bridge 2");
      const other = await startBridge(computer, { folder: otherFolder, port: await freePort() });
      const inside = await startBridge(computer, {
        folder: path.join(computer.workspace, "sub"),
        port: await freePort(),
      });

      const { status, output } = await computer.clawdex(["stop"]);

      assert.equal(status, 0, output);
      assert.equal(isRunning(own), false);
      assert.deepEqual([otherPort, other, inside].map(isRunning), [true, true, true]);
      assert.ok(output.includes(`  ${other} in ${otherFolder}\n`), output);
      assert.equal(computer.signals().length, 1);
    });

    test("finds the bridge that the launcher started when the port in the file has changed", async (t) => {
      const computer = await createComputer(t, system);
      const bridge = await startBridge(computer, { port: await freePort() });
      computer.write(".bridge.pid", `${bridge}\n`);

      await computer.clawdex(["stop"]);

      assert.equal(isRunning(bridge), false);
      assert.equal(fs.existsSync(path.join(computer.workspace, ".bridge.pid")), false);
    });

    test("does not trust an old pid file", async (t) => {
      const computer = await createComputer(t, system);
      const elsewhere = await startBridge(computer, { folder: path.join(computer.root, "b"), port: computer.port });
      computer.write(".bridge.pid", `${elsewhere}\n`);
      const { output } = await computer.clawdex(["stop"]);
      assert.match(output, /No bridge runs for this folder\./);
      assert.equal(isRunning(elsewhere), true);

      const program = startProgram(computer, path.join(computer.bin, "sleep"), ["60"], computer.workspace);
      computer.write(".bridge.pid", `${program}\n`);
      await computer.clawdex(["stop"]);
      assert.equal(isRunning(program), true);
    });

    test("a folder can have any name", async (t) => {
      const computer = await createComputer(t, system);
      const folder = path.join(computer.root, "Ümläut (a) $HOME 'b' \\n");
      const bridge = await startBridge(computer, { folder, port: computer.port });
      fs.copyFileSync(path.join(computer.workspace, ".env.secure"), path.join(folder, ".env.secure"));

      await computer.clawdex(["stop"], { cwd: folder });

      assert.equal(isRunning(bridge), false);
    });

    test("in a checkout it ends Expo and the old TypeScript bridge as well", async (t) => {
      const computer = await createComputer(t, system);
      const node = path.join(computer.bin, "node");
      const wait = "setInterval(() => {}, 1000)";
      const programs = {};
      for (const checkout of [computer.workspace, path.join(computer.root, "other checkout")]) {
        const expo = path.join(checkout, "node_modules", ".bin", "expo");
        const bridge = path.join(checkout, "services", "mac-bridge", "dist", "index.js");
        for (const file of [expo, bridge]) {
          computer.write(file, wait);
        }
        programs[checkout] = [
          startProgram(computer, node, [expo, "start", "--port", "8081"], path.join(checkout, "apps", "mobile")),
          startProgram(computer, node, ["dist/index.js"], path.join(checkout, "services", "mac-bridge")),
        ];
      }
      const own = programs[computer.workspace];
      const editor = startProgram(computer, node, ["-e", wait], path.join(computer.workspace, "apps", "mobile"));
      const looksLikeTwo = `${wait} /*\n${editor} node /node_modules/.bin/expo start\n*/`;
      startProgram(computer, node, ["-e", looksLikeTwo], computer.root);

      const { status, output } = await computer.clawdex(["stop"]);

      assert.equal(status, 0, output);
      assert.deepEqual(own.map(isRunning), [false, false], output);
      assert.equal(isRunning(editor), true);
      assert.deepEqual(programs[path.join(computer.root, "other checkout")].map(isRunning), [true, true]);
    });
  });
}

describe("clawdex stop", { concurrency: 4 }, () => {
  test("a bridge that does not end is killed after ten seconds", async (t) => {
    const computer = await createComputer(t);
    const bridge = await startBridge(computer, { port: computer.port, env: { FAKE_BRIDGE_STOP: "never" } });
    const start = Date.now();

    const { status, output } = await computer.clawdex(["stop"]);

    assert.equal(status, 0, output);
    assert.match(output, /It did not stop by itself and was killed\./);
    assert.equal(isRunning(bridge), false);
    assert.deepEqual(computer.signals(), ["INT", "TERM"]);
    assert.ok(Date.now() - start >= 10_000, "the bridge needs up to 8 s to stop its agents");
  });

  test("agents and editors in this folder keep running", async (t) => {
    const computer = await createComputer(t);
    const agent = path.join(computer.bin, "opencode");
    fs.symlinkSync(process.execPath, agent); // `sleep` under another name ends at once on Ubuntu 26.04
    const programs = [
      startProgram(computer, agent, ["-e", "setTimeout(() => {}, 60_000)"], computer.workspace),
      startProgram(computer, path.join(computer.bin, "sh"), ["-c", "sleep 60; : codex-rust-bridge"], computer.workspace),
    ];

    const { status, output } = await computer.clawdex(["stop"]);

    assert.equal(status, 0, output);
    assert.match(output, /No bridge runs for this folder\./);
    assert.deepEqual(programs.map(isRunning), [true, true]);
  });

  test("a job of launchd is ended by launchd", async (t) => {
    const computer = await createComputer(t);
    const bridge = await startBridge(computer, { port: computer.port });
    const job = `gui/${process.getuid()}/clawdex.bridge.${computer.port}`;
    computer.addProgram("launchctl", `[ "$2" = '${job}' ] || exit 113\n[ "$1" != bootout ] || kill -TERM ${bridge}`);

    const { output } = await computer.clawdex(["stop"]);

    assert.ok(output.includes(`Stopping launchd job: ${job}`), output);
    assert.equal(isRunning(bridge), false);
    assert.deepEqual(computer.signals(), ["TERM"]);
  });

  test("`clawdex stop --help` stops nothing", async (t) => {
    const computer = await createComputer(t);
    const bridge = await startBridge(computer, { port: computer.port });

    const { output } = await computer.clawdex(["stop", "--help"]);

    assert.match(output, /Usage: clawdex/);
    assert.equal(isRunning(bridge), true);
  });
});

describe("npm run teardown", () => {
  test("--yes stops the services and removes generated files, but leaves Tailscale up", async (t) => {
    const computer = await createComputer(t);
    computer.copyFromRepository("scripts/teardown.sh");
    fs.cpSync(path.join(computer.packageDir, "scripts"), path.join(computer.workspace, "scripts"), { recursive: true });
    computer.write("package.json", "{}");
    computer.write("apps/mobile/.env.example", "TOKEN=\n");
    computer.write("apps/mobile/.env", "TOKEN=secret\n");
    computer.write("my notes", "mine");
    computer.addProgram("tailscale", `echo "$@" >>'${computer.root}/tailscale-calls'`);
    const bridge = await startBridge(computer, { port: computer.port });

    const { status, output } = await computer.run(path.join(computer.workspace, "scripts", "teardown.sh"), ["--yes"]);

    assert.equal(status, 0, output);
    assert.equal(isRunning(bridge), false);
    assert.equal(fs.existsSync(path.join(computer.workspace, ".env.secure")), false);
    assert.equal(computer.read("apps/mobile/.env"), "TOKEN=\n");
    assert.equal(computer.read("my notes"), "mine");
    assert.equal(fs.existsSync(path.join(computer.root, "tailscale-calls")), false);
  });

  test("without --yes and without a terminal it changes nothing", async (t) => {
    const computer = await createComputer(t);
    computer.copyFromRepository("scripts/teardown.sh");
    computer.write(path.join(computer.packageDir, ".env.secure"), "MINE=1\n");

    const { status, output } = await computer.run(path.join(computer.packageDir, "scripts", "teardown.sh"), []);

    assert.equal(status, 0, output);
    assert.equal(computer.read(path.join(computer.packageDir, ".env.secure")), "MINE=1\n");
  });
});
