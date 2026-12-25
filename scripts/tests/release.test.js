"use strict";

// What a release is made of: the versions, the adapters and the files of the npm package.

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const { describe, test } = require("node:test");
const path = require("node:path");

const { REPOSITORY, packedFiles } = require("./helpers");

const BRIDGE = "services/rust-bridge";
const ADAPTERS = `${BRIDGE}/vendor/acp`;

/** A copy of the scripts and of some files of the repository. */
class Checkout {
  constructor(t, files) {
    this.root = fs.mkdtempSync(path.join(os.tmpdir(), "clawdex checkout "));
    t.after(() => fs.rmSync(this.root, { recursive: true, force: true }));
    for (const file of ["scripts", ...files]) {
      fs.cpSync(path.join(REPOSITORY, file), path.join(this.root, file), { recursive: true });
    }
  }

  read(file) {
    return fs.readFileSync(path.join(this.root, file), "utf8");
  }

  edit(file, from, to) {
    const text = this.read(file);
    assert.ok(text.includes(from), `${file} has no ${from}`);
    fs.writeFileSync(path.join(this.root, file), text.replace(from, to));
  }

  run(script, ...args) {
    const { status, stdout, stderr } = spawnSync(process.execPath, [`scripts/${script}`, ...args], {
      cwd: this.root,
      encoding: "utf8",
    });
    return { status, output: stdout + stderr };
  }
}

describe("npm run version:sync", () => {
  const files = ["package.json", `${BRIDGE}/package.json`, `${BRIDGE}/Cargo.toml`, `${BRIDGE}/Cargo.lock`];

  test("has nothing to do in this repository", (t) => {
    const checkout = new Checkout(t, files);
    const before = files.map((file) => checkout.read(file));
    const { status, output } = checkout.run("sync-versions.js");
    assert.equal(status, 0, output);
    assert.deepEqual(files.map((file) => checkout.read(file)), before);
  });

  test("gives the bridge a new version, and fails until Cargo's lock has it as well", (t) => {
    const checkout = new Checkout(t, files);
    const { version } = JSON.parse(checkout.read("package.json"));
    checkout.edit("package.json", `"version": "${version}"`, '"version": "99.0.0-next.1"');

    const { status, output } = checkout.run("sync-versions.js");
    assert.equal(status, 1);
    assert.match(output, /Cargo\.lock does not have version 99\.0\.0-next\.1 yet\. Run 'cargo check'/);
    assert.equal(JSON.parse(checkout.read(`${BRIDGE}/package.json`)).version, "99.0.0-next.1");
    assert.match(checkout.read(`${BRIDGE}/Cargo.toml`), /^\[package\]\nname = .*\nversion = "99\.0\.0-next\.1"\n/);

    const name = 'name = "codex-rust-bridge"\nversion = ';
    checkout.edit(`${BRIDGE}/Cargo.lock`, `${name}"${version}"`, `${name}"99.0.0-next.1"`);
    assert.equal(checkout.run("sync-versions.js").status, 0);
  });
});

describe("update-acp-adapters.js --check", () => {
  test("accepts the adapters of this repository", (t) => {
    const { status, output } = new Checkout(t, [ADAPTERS]).run("update-acp-adapters.js", "--check");
    assert.equal(status, 0, output);
  });

  const lock = JSON.parse(fs.readFileSync(path.join(REPOSITORY, ADAPTERS, "agents.lock.json")));
  const { "codex-acp": codex, "claude-agent-acp": claude } = lock;
  for (const [file, from, to, message] of [
    ["codex-acp.mjs", "const", "CONST", /codex-acp\.mjs does not match the SHA-512 in the lock\./],
    ["THIRD-PARTY-NOTICES.txt", codex.version, "0.0.1", /THIRD-PARTY-NOTICES\.txt is not the one of codex-acp/],
    ["claude/package.json", claude.version, "0.0.1", /claude\/ does not ask for .* alone\./],
    ["claude/package-lock.json", `"${claude.version}"`, '"0.0.1"', /claude\/ does not ask for .* alone\./],
    ["agents.lock.json", claude.node, ">=1", /names another @agentclientprotocol\/claude-agent-acp than agents\.lock\.json\./],
    ["claude/package-lock.json", "registry.npmjs.org", "example.com", /is not pinned to a file of the public registry\./],
  ]) {
    test(`finds ${JSON.stringify(to)} in ${file}`, (t) => {
      const checkout = new Checkout(t, [ADAPTERS]);
      checkout.edit(`${ADAPTERS}/${file}`, from, to);
      const { status, output } = checkout.run("update-acp-adapters.js", "--check");
      assert.equal(status, 1);
      assert.match(output, message);
    });
  }
});

test("the npm package has the adapters and no tools of the repository", () => {
  const files = packedFiles();
  for (const file of ["agents.lock.json", "codex-acp.mjs", "LICENSE", "THIRD-PARTY-NOTICES.txt"]) {
    assert.ok(files.includes(`${ADAPTERS}/${file}`), file);
  }
  for (const file of ["package.json", "package-lock.json"]) {
    assert.ok(files.includes(`${ADAPTERS}/claude/${file}`), file);
  }
  const tools = /^scripts\/(tests\/|update-acp-adapters|sync-versions|teardown)/;
  assert.deepEqual(files.filter((file) => tools.test(file)), []);
});
