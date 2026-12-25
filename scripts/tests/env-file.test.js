"use strict";

// How .env.secure is read and changed: node bridge-env.js list and set.

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const { test } = require("node:test");
const path = require("node:path");

const { REPOSITORY } = require("./helpers");

function createFile(t, text) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "clawdex env "));
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }));
  const file = path.join(folder, ".env.secure");
  if (text !== undefined) {
    fs.writeFileSync(file, text);
  }
  return file;
}

function run(args, input = "") {
  const script = path.join(REPOSITORY, "scripts", "bridge-env.js");
  const { status, stdout, stderr } = spawnSync(process.execPath, [script, ...args], { input, encoding: "utf8" });
  return { status, stdout, stderr };
}

function change(file, input, ...options) {
  const { status, stderr } = run(["set", file, ...options], input);
  assert.equal(status, 0, stderr);
  return fs.readFileSync(file, "utf8");
}

test("the settings are read as a person means them", (t) => {
  const file = createFile(
    t,
    [
      "# comment=1",
      "PLAIN=a=b",
      "  export EXPORTED=1  ",
      "DOUBLE=\"two words\"",
      "SINGLE='it is # no comment'",
      "OPEN='half",
      "TWICE=first",
      "TWICE=second",
      "EMPTY=",
      "not a setting",
      "1NUMBER=1",
    ].join("\r\n"),
  );
  assert.equal(
    run(["list", file]).stdout,
    `PLAIN=a=b
EXPORTED=1
DOUBLE=two words
SINGLE=it is # no comment
OPEN='half
TWICE=second
EMPTY=
`,
  );
  assert.equal(run(["list", `${file}.missing`]).stdout, "");
});

test("a change touches its own line only", (t) => {
  const text = "# mine\r\nexport A=\"1\"   \r\n\r\nB=2\r\nC=3\r\nB=4\r\nLAST=x";
  assert.equal(
    change(createFile(t, text), "A=1\nB=5\n-C\nNEW=6\nLAST?=y\nOTHER?=z\n"),
    "# mine\r\nexport A=\"1\"   \r\n\r\nB=5\r\nLAST=x\r\nNEW=6\r\nOTHER=z\r\n",
  );
  assert.equal(change(createFile(t, "A=\n"), "A?=1\n"), "A=1\n", "an empty value counts as none");
  assert.equal(change(createFile(t, "A=1\nMINE=1\n"), "A?=2\n", "--fresh"), "A=2\n");
});

test("a shell and the scripts read the same from a value that was written", (t) => {
  const values = ["two words", "$HOME `date`", "a#b", "it's", "/a/path_1.2-3:4,5@6%7+8=9", "", "~/x", "a;b&c|d", "Ü"];
  const file = createFile(t);
  change(file, values.map((value, index) => `V${index}=${value}\n`).join(""));

  const listed = run(["list", file]).stdout.trimEnd().split("\n");
  assert.deepEqual(listed, values.map((value, index) => `V${index}=${value}`));
  const names = values.map((_, index) => `"$V${index}"`).join(" ");
  const shell = spawnSync("sh", ["-c", `. '${file}' && printf '%s\\n' ${names}`], { encoding: "utf8" });
  assert.deepEqual(shell.stdout.split("\n").slice(0, -1), values, shell.stderr);
});

test("a link to the file stays a link", (t) => {
  const file = createFile(t, "A=1\n");
  const link = path.join(path.dirname(file), "link");
  fs.symlinkSync(".env.secure", link);
  change(link, "A=2\n");
  assert.equal(fs.readlinkSync(link), ".env.secure");
  assert.equal(fs.readFileSync(file, "utf8"), "A=2\n");
  assert.deepEqual(fs.readdirSync(path.dirname(file)).sort(), [".env.secure", "link"]);
});

test("sudo does not take the file away from its owner", { skip: process.getuid?.() !== 0 }, (t) => {
  const file = createFile(t, "A=1\n");
  fs.chownSync(file, 1234, 1235);
  change(file, "A=2\n");
  const { uid, gid } = fs.statSync(file);
  assert.deepEqual([uid, gid], [1234, 1235]);
});

test("what cannot be done is an error and leaves the file as it was", (t) => {
  const file = createFile(t, "A=1\n");
  const { status, stderr } = run(["set", file], "A=2\nno change\n");
  assert.equal(status, 1);
  assert.equal(stderr, "error: a change must look like KEY=value, KEY?=value or -KEY\n");
  assert.equal(fs.readFileSync(file, "utf8"), "A=1\n");

  assert.match(run(["set", path.join(file, "x")], "A=2\n").stderr, /^error: ENOTDIR/);
  assert.match(run(["get", file]).stderr, /^error: usage/);
});
