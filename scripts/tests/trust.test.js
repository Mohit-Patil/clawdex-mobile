"use strict";

// clawdex trust: which projects may use their own agent settings.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const { describe, test } = require("node:test");
const path = require("node:path");

const { Computer } = require("./helpers");

function createComputer(t) {
  const computer = new Computer(t);
  computer.write(".env.secure", "BRIDGE_PORT=9000\n");
  computer.trustFile = path.join(computer.home, ".clawdex", "bridge-9000", "trust.json");
  computer.project = path.join(computer.root, "my project");
  computer.write(path.join(computer.project, ".git", "HEAD"), "ref: refs/heads/main\n");
  computer.write(path.join(computer.project, "packages", "app", "index.js"), "");
  return computer;
}

/** The decisions in trust.json: for each agent the folders. */
function decisions(computer) {
  const { v, folders } = JSON.parse(computer.read(computer.trustFile));
  assert.equal(v, 1);
  return Object.fromEntries(Object.entries(folders).map(([agent, roots]) => [agent, Object.keys(roots)]));
}

describe("clawdex trust", { concurrency: 4 }, () => {
  test("records the project that a folder belongs to, for Codex", async (t) => {
    const computer = createComputer(t);
    const before = Date.now();

    const { status, output } = await computer.clawdex(["trust", "../my project/packages/app"]);

    assert.equal(status, 0, output);
    assert.equal(
      output,
      `Codex may use the settings in the project ${computer.project}.
Saved in ${computer.trustFile}. A running bridge uses it at once.
`,
    );
    const { at } = JSON.parse(computer.read(computer.trustFile)).folders.codex[computer.project];
    assert.ok(at >= before && at <= Date.now());
    assert.equal(
      computer.read(computer.trustFile),
      JSON.stringify({ v: 1, folders: { codex: { [computer.project]: { at, by: "cli" } } } }),
    );
    assert.equal(fs.statSync(computer.trustFile).mode & 0o777, 0o600);
    assert.equal(fs.statSync(path.dirname(computer.trustFile)).mode & 0o777, 0o700);
    assert.deepEqual(fs.readdirSync(path.dirname(computer.trustFile)), ["trust.json"]);
  });

  test("records a project for OpenCode", async (t) => {
    const computer = createComputer(t);
    const { output } = await computer.clawdex(["trust", "--agent", "opencode", computer.project]);
    assert.match(output, /^OpenCode may use the settings in the project /);
    assert.deepEqual(decisions(computer), { opencode: [computer.project] });
  });

  test("the project is what the bridge takes for it", async (t) => {
    const computer = createComputer(t);
    const { project, root } = computer;
    const worktree = path.join(root, "worktree");
    computer.write(path.join(worktree, ".git"), "gitdir: elsewhere\n");
    computer.write(path.join(worktree, "src", "a"), "");
    computer.write(path.join(root, "no checkout", "src", "a"), "");
    computer.write(path.join(project, "packages", "app", ".git", "leftover"), "");
    fs.symlinkSync(path.join(project, "packages"), path.join(root, "link"));

    for (const [folder, expected] of [
      [project, project],
      [path.join(worktree, "src"), worktree],
      [path.join(root, "no checkout", "src"), path.join(root, "no checkout", "src")],
      [path.join(project, "packages", "app"), project],
      [path.join(root, "link"), project],
    ]) {
      fs.rmSync(path.dirname(computer.trustFile), { recursive: true, force: true });
      await computer.clawdex(["trust", folder]);
      assert.deepEqual(decisions(computer), { codex: [expected] });
    }
  });

  test("--list prints the decisions, also those made in the app", async (t) => {
    const computer = createComputer(t);
    const empty = await computer.clawdex(["trust", "--list"]);
    assert.equal(empty.output, `No folder is trusted (${computer.trustFile}).\n`);

    const at = Date.UTC(2026, 0, 31, 12);
    computer.write(
      computer.trustFile,
      JSON.stringify({ v: 1, folders: { codex: { "/a b": { at, by: "client" } }, claude: { "/c": { at, by: "cli" } }, opencode: { "/d": { at, by: "sessions" } } } }),
    );
    const { status, output } = await computer.clawdex(["trust", "--list"]);
    assert.equal(status, 0);
    assert.equal(output, `codex     2026-01-31  in the app     /a b
claude    2026-01-31  clawdex trust  /c
opencode  2026-01-31  used before    /d
`);
  });

  test("--list shows what somebody has written by hand as well", async (t) => {
    const computer = createComputer(t);
    computer.write(computer.trustFile, '{"v":1,"folders":{"codex":{"/a":{"at":"today"},"/b":true}}}');
    const { status, output } = await computer.clawdex(["trust", "--list"]);
    assert.equal(status, 0, output);
    assert.equal(output, `codex     ${" ".repeat(27)}/a\ncodex     ${" ".repeat(27)}/b\n`);
  });

  test("--remove takes back what was decided, for one agent or for all", async (t) => {
    const computer = createComputer(t);
    const { project } = computer;
    const other = path.join(computer.root, "other");
    computer.write(path.join(other, "a"), "");
    for (const args of [[project], [project, "--agent", "claude"], [other]]) {
      await computer.clawdex(["trust", ...args]);
    }

    const one = await computer.clawdex(["trust", "--remove", project, "--agent", "claude"]);
    assert.match(one.output, /Took back the decision for the project .*my project \(claude\)\./);
    assert.deepEqual(decisions(computer), { codex: [project, other], claude: [] });

    await computer.clawdex(["trust", project, "--agent", "claude"]);
    const all = await computer.clawdex(["trust", "--remove", path.join(project, "packages")]);
    assert.match(all.output, /\(codex, claude\)\./);
    assert.deepEqual(decisions(computer), { codex: [other], claude: [] });

    const again = await computer.clawdex(["trust", "--remove", project]);
    assert.equal(again.status, 1);
    assert.match(again.output, /error: there is no decision for .*my project in .*trust\.json\./);

    fs.rmSync(other, { recursive: true });
    const gone = await computer.clawdex(["trust", "--remove", other]);
    assert.equal(gone.status, 0, gone.output);
    assert.deepEqual(decisions(computer), { codex: [], claude: [] });
  });

  test("a file that cannot be read is set aside, as the bridge does it", async (t) => {
    for (const broken of ['{"v":1,"folders":', '{"v":2,"folders":{}}', "null"]) {
      const computer = createComputer(t);
      computer.write(computer.trustFile, broken);

      const { status, output } = await computer.clawdex(["trust", computer.project]);

      assert.equal(status, 0);
      assert.match(output, /trust\.json cannot be read\. It was renamed to .*trust\.json\.bad-\d+ and starts empty\./);
      assert.deepEqual(decisions(computer), { codex: [computer.project] });
      const [aside] = fs.readdirSync(path.dirname(computer.trustFile)).filter((name) => name.includes(".bad-"));
      assert.equal(computer.read(path.join(path.dirname(computer.trustFile), aside)), broken);
    }
  });

  test("works in any folder while there is one bridge, and asks which one is meant otherwise", async (t) => {
    const computer = createComputer(t);
    const elsewhere = { cwd: computer.home };
    fs.mkdirSync(path.dirname(computer.trustFile), { recursive: true });
    fs.mkdirSync(path.join(computer.home, ".clawdex", "agents"));

    await computer.clawdex(["trust", computer.project], elsewhere);
    assert.deepEqual(decisions(computer), { codex: [computer.project] });

    fs.mkdirSync(path.join(computer.home, ".clawdex", "bridge-9001"));
    const { status, output } = await computer.clawdex(["trust", "--list"], elsewhere);
    assert.equal(status, 1);
    assert.match(output, /error: this computer has several bridges \(bridge-9000, bridge-9001\)\. Run 'clawdex trust' in the folder/);
    assert.equal((await computer.clawdex(["trust", "--list"])).status, 0);
  });

  test("uses the state folder that the settings name", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", `BRIDGE_PORT=9000\nBRIDGE_STATE_DIR='${computer.root}/my state'\n`);
    await computer.clawdex(["trust", computer.project]);
    computer.trustFile = path.join(computer.root, "my state", "trust.json");
    assert.deepEqual(decisions(computer), { codex: [computer.project] });
  });

  test("wrong words change nothing", async (t) => {
    const computer = createComputer(t);
    for (const [args, message] of [
      [[], "name a folder"],
      [["--remove"], "name a folder: clawdex trust --remove <folder>"],
      [["--list", computer.project], "'clawdex trust --list' takes no folder"],
      [[computer.project, "another"], "unknown argument 'another'"],
      [["--force", computer.project], "unknown argument '--force'"],
      [[computer.project, "--agent"], "'clawdex trust --agent' takes codex, opencode or claude"],
      [[computer.project, "--agent", "cursor"], "'clawdex trust --agent' takes codex, opencode or claude"],
      [["no such folder"], "no such folder is not a folder"],
      [[".env.secure"], ".env.secure is not a folder"],
    ]) {
      const { status, output } = await computer.clawdex(["trust", ...args]);
      assert.equal(status, 1);
      assert.ok(output.startsWith("error: ") && output.includes(message), output);
    }
    assert.equal(fs.existsSync(path.join(computer.home, ".clawdex")), false);
  });
});
