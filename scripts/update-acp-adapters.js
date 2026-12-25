#!/usr/bin/env node
"use strict";

// Keeps the ACP adapter that is embedded in the bridge binary.
//
//   node scripts/update-acp-adapters.js --check
//       Compares services/rust-bridge/vendor/acp with agents.lock.json. No network. CI runs this.
//   node scripts/update-acp-adapters.js codex-acp@<version>
//       Installs that exact version from npm into a temporary folder and replaces the vendored
//       bundle, its licence, the notices of the packages bundled in it, and the lock entry.
//
// Nothing else may change the vendored files. agents.lock.json also pins adapters that are not
// embedded (they are installed on request); their versions are edited by hand.

const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const VENDOR_DIR = path.join(__dirname, "..", "services", "rust-bridge", "vendor", "acp");
const LOCK_FILE = path.join(VENDOR_DIR, "agents.lock.json");
const NOTICES = "THIRD-PARTY-NOTICES.txt";

const EMBEDDED = {
  "codex-acp": { package: "@agentclientprotocol/codex-acp", bundle: "dist/index.js", file: "codex-acp.mjs" },
};

function readLock() {
  return fs.existsSync(LOCK_FILE) ? JSON.parse(fs.readFileSync(LOCK_FILE, "utf8")) : { v: 1 };
}

function digest(bytes) {
  return crypto.createHash("sha512").update(bytes).digest("base64");
}

/** Returns one sentence per difference between the vendored files and the lock. */
function findProblems() {
  const lock = readLock();
  const problems = [];
  for (const [name, spec] of Object.entries(EMBEDDED)) {
    const entry = lock[name];
    if (!entry) {
      problems.push(`agents.lock.json has no entry for ${name}.`);
      continue;
    }
    for (const required of [entry.file, "LICENSE", NOTICES]) {
      if (!fs.existsSync(path.join(VENDOR_DIR, required))) {
        problems.push(`${required} is missing.`);
      }
    }
    const file = path.join(VENDOR_DIR, spec.file);
    if (!fs.existsSync(file)) {
      continue;
    }
    const bytes = fs.readFileSync(file);
    if (bytes.length !== entry.bytes) {
      problems.push(`${spec.file} has ${bytes.length} bytes, the lock says ${entry.bytes}.`);
    } else if (digest(bytes) !== entry.sha512) {
      problems.push(`${spec.file} does not match the SHA-512 in the lock.`);
    }
  }
  return problems;
}

/** The names of the npm packages that esbuild put into the bundle, read from its module comments. */
function bundledPackages(source, ownName) {
  const names = new Set();
  for (const match of source.matchAll(/^\/\/ (?:\.\.\/)*node_modules\/((?:@[^/\s]+\/)?[^/\s]+)\//gm)) {
    names.add(match[1]);
  }
  names.delete(ownName);
  return [...names].sort();
}

function licenceOf(folder) {
  const file = fs.readdirSync(folder).find((name) => /^(licen[cs]e|copying)/i.test(name));
  return file ? fs.readFileSync(path.join(folder, file), "utf8").trim() : null;
}

function noticesFor(modules, names, title) {
  const parts = [
    `${title} is a single file that contains code of the packages below.`,
    "Versions are the ones npm resolved when this file was written by scripts/update-acp-adapters.js.",
  ];
  for (const name of names) {
    const folder = path.join(modules, name);
    const manifest = JSON.parse(fs.readFileSync(path.join(folder, "package.json"), "utf8"));
    const text = licenceOf(folder);
    if (!manifest.license && !text) {
      throw new Error(`${name} is bundled but names no licence. Check it by hand before vendoring.`);
    }
    parts.push(
      [
        "-".repeat(72),
        `${name} ${manifest.version} (${manifest.license || "see text"})`,
        "",
        text || "The package ships no licence text.",
      ].join("\n"),
    );
  }
  return `${parts.join("\n\n")}\n`;
}

function update(name, version) {
  const spec = EMBEDDED[name];
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "acp-adapter-"));
  try {
    fs.writeFileSync(path.join(temp, "package.json"), '{"private":true}\n');
    // npm checks the registry's integrity hash. Optional packages are the agents' own binaries.
    const install = spawnSync(
      process.platform === "win32" ? "npm.cmd" : "npm",
      ["install", "--ignore-scripts", "--omit=dev", "--omit=optional", "--no-audit", "--no-fund", "--save-exact", `${spec.package}@${version}`],
      { cwd: temp, stdio: ["ignore", "ignore", "inherit"], shell: process.platform === "win32" },
    );
    if (install.status !== 0) {
      throw new Error(`npm could not install ${spec.package}@${version}.`);
    }
    const modules = path.join(temp, "node_modules");
    const folder = path.join(modules, spec.package);
    const manifest = JSON.parse(fs.readFileSync(path.join(folder, "package.json"), "utf8"));
    const bundle = fs.readFileSync(path.join(folder, spec.bundle));
    const licence = licenceOf(folder);
    if (!licence) {
      throw new Error(`${spec.package}@${version} ships no licence text.`);
    }
    const names = bundledPackages(bundle.toString("utf8"), spec.package);
    if (names.length === 0) {
      throw new Error("The bundle has no module comments, so its notices cannot be written.");
    }

    fs.mkdirSync(VENDOR_DIR, { recursive: true });
    fs.writeFileSync(path.join(VENDOR_DIR, spec.file), bundle);
    fs.writeFileSync(path.join(VENDOR_DIR, "LICENSE"), `${licence}\n`);
    fs.writeFileSync(path.join(VENDOR_DIR, NOTICES), noticesFor(modules, names, `${name} ${manifest.version}`));
    const lock = readLock();
    lock[name] = {
      package: spec.package,
      version: manifest.version,
      file: spec.file,
      bytes: bundle.length,
      sha512: digest(bundle),
      license: manifest.license,
      minAgentVersion: manifest.minimumCodexVersion,
    };
    fs.writeFileSync(LOCK_FILE, `${JSON.stringify(lock, null, 2)}\n`);
    console.log(`${name} ${manifest.version}: ${bundle.length} bytes, ${names.length} bundled packages.`);
  } finally {
    fs.rmSync(temp, { recursive: true, force: true });
  }
}

function main(argv) {
  if (argv.length === 1 && argv[0] === "--check") {
    const problems = findProblems();
    problems.forEach((problem) => console.error(problem));
    if (problems.length === 0) {
      console.log("The vendored ACP adapters match agents.lock.json.");
    }
    return problems.length === 0 ? 0 : 1;
  }
  const match = argv.length === 1 && /^([a-z-]+)@(\d+\.\d+\.\d+(?:-[\w.]+)?)$/.exec(argv[0]);
  if (!match || !EMBEDDED[match[1]]) {
    console.error(`Usage: update-acp-adapters.js --check | <${Object.keys(EMBEDDED).join("|")}>@<version>`);
    return 2;
  }
  update(match[1], match[2]);
  return 0;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
