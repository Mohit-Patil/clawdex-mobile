"use strict";

const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const readline = require("node:readline");
const test = require("node:test");

const CLAWDEX = path.resolve(__dirname, "..", "..", "bin", "clawdex.js");

/** Answers like a bridge, and says on /status what it was started with. */
function beABridge() {
  const { BRIDGE_PORT, HOME } = process.env;
  const agents = require("node:fs").readFileSync(`${HOME}/.clawdex/agents.json`, "utf8");
  const started = { env: process.env, cwd: process.cwd(), agents: JSON.parse(agents).agents };
  const answer = (request, response) => response.end(request.url === "/status" ? JSON.stringify(started) : "{}");
  require("node:http").createServer(answer).listen(Number(BRIDGE_PORT), "127.0.0.1");
}

function writeProgram(file, source) {
  fs.writeFileSync(file, `#!${process.execPath}\n${source}\n`, { mode: 0o755 });
}

/** A folder with a cargo that has built this bridge. */
function fakeCargo(t) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "clawdex-cargo-"));
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }));
  const bridge = path.join(folder, "bridge");
  writeProgram(bridge, `(${beABridge})();`);
  const built = [["codex-rust-bridge", bridge], ["scripted_agent", path.join(folder, "agent")]];
  const messages = built.map(([name, executable]) => JSON.stringify({ target: { name }, executable }));
  writeProgram(path.join(folder, "cargo"), `console.log(${JSON.stringify(messages.join("\n"))});`);
  return folder;
}

test("dev-bridge runs until its input is closed, and leaves nothing", { skip: process.platform === "win32" }, async (t) => {
  const env = { ...process.env, PATH: `${fakeCargo(t)}${path.delimiter}${process.env.PATH}`, SOME_API_KEY: "secret" };
  const dev = spawn(process.execPath, [CLAWDEX, "dev-bridge"], { env, stdio: ["pipe", "pipe", "inherit"] });
  t.after(() => dev.kill());
  const ended = new Promise((resolve) => dev.once("exit", resolve));
  const line = await new Promise((resolve) => readline.createInterface(dev.stdout).once("line", resolve));

  const { url, token, pid } = JSON.parse(line);
  const { env: got, cwd, agents } = await (await fetch(`${url}/status`)).json();
  assert.equal(got.BRIDGE_AUTH_TOKEN, token);
  assert.equal(got.BRIDGE_ENABLED_ENGINES, "scripted");
  assert.equal(got.SOME_API_KEY, undefined, "nothing private reaches the bridge");
  assert.ok(![os.homedir(), undefined].includes(got.HOME));
  assert.ok(fs.existsSync(path.join(cwd, ".git")) && fs.existsSync(path.join(cwd, "src", "greet.txt")));
  assert.deepEqual(agents.map((agent) => agent.id), ["scripted"]);
  assert.ok(fs.existsSync(path.join(agents[0].args[0], "text.json")));

  dev.stdin.end();
  assert.equal(await ended, 0);
  assert.throws(() => process.kill(pid, 0), "the bridge is gone");
  assert.ok(!fs.existsSync(cwd));
});

test("dev-bridge names its scripts", () => {
  const args = [CLAWDEX, "dev-bridge", "--script", "nothing"];
  const { stderr, status } = spawnSync(process.execPath, args, { encoding: "utf8" });
  assert.equal(status, 1);
  assert.match(stderr, /'--script' takes one of these: approval, .*text/);
});
