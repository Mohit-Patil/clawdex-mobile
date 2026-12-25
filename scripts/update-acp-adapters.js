#!/usr/bin/env node
"use strict";

// Keeps the ACP adapters in services/rust-bridge/vendor/acp. Nothing else may change that folder.
//
//   node scripts/update-acp-adapters.js --check
//       Compares the files with agents.lock.json. No network. CI runs this.
//   node scripts/update-acp-adapters.js codex-acp@<version>
//       Replaces the bundle that the bridge binary embeds, its licence, the notices of the packages
//       in it, and its lock entry.
//   node scripts/update-acp-adapters.js claude-agent-acp@<version>
//       Replaces the package.json and package-lock.json in claude/, from which
//       `clawdex agents install claude` installs that adapter, and its lock entry.
//
// Both take exactly that version from the public npm registry.

const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const { ADAPTER_DIR, embeddedAdapterProblem, readAdapterLock } = require("./agents");
const { runNpm } = require("./npm");

const REGISTRY = "https://registry.npmjs.org/";
const NOTICES = "THIRD-PARTY-NOTICES.txt";
const CLAUDE_MANIFEST = "claude/package.json";
const CLAUDE_LOCK = "claude/package-lock.json";
const UPDATES = { "codex-acp": updateCodex, "claude-agent-acp": updateClaude };

function readJson(...parts) {
  return JSON.parse(fs.readFileSync(path.join(...parts), "utf8"));
}

function writeJson(value, ...parts) {
  fs.writeFileSync(path.join(...parts), `${JSON.stringify(value, null, 2)}\n`);
}

/** Returns one sentence per difference between the files and the lock. */
function findProblems() {
  const lock = readAdapterLock();
  const codex = lock["codex-acp"];
  const problems = [embeddedAdapterProblem(codex)];
  if (!fs.existsSync(path.join(ADAPTER_DIR, "LICENSE"))) {
    problems.push("LICENSE is missing.");
  }
  if (!fs.readFileSync(path.join(ADAPTER_DIR, NOTICES), "utf8").startsWith(`codex-acp ${codex.version} `)) {
    problems.push(`${NOTICES} is not the one of codex-acp ${codex.version}.`);
  }

  const claude = lock["claude-agent-acp"];
  const { packages } = readJson(ADAPTER_DIR, claude.lock);
  const wanted = JSON.stringify({ [claude.package]: claude.version });
  for (const { dependencies } of [readJson(ADAPTER_DIR, CLAUDE_MANIFEST), packages[""]]) {
    if (JSON.stringify(dependencies) !== wanted) {
      problems.push(`claude/ does not ask for ${claude.package} ${claude.version} alone.`);
    }
  }
  const adapter = packages[`node_modules/${claude.package}`];
  if (adapter?.integrity !== claude.integrity || adapter.engines?.node !== claude.node) {
    problems.push(`${claude.lock} names another ${claude.package} than agents.lock.json.`);
  }
  for (const [name, { resolved, integrity }] of Object.entries(packages)) {
    if (name && !(resolved?.startsWith(REGISTRY) && integrity?.startsWith("sha512-"))) {
      problems.push(`${claude.lock}: ${name} is not pinned to a file of the public registry.`);
    }
  }
  return problems.filter(Boolean);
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
    [
      "The Claude adapter is not part of this package. `clawdex agents install claude` gets it",
      "(@agentclientprotocol/claude-agent-acp, Apache-2.0) and the packages it needs from npm, each",
      "with its own licence. One of them, @anthropic-ai/claude-agent-sdk, is not open source: its use",
      "is subject to the agreements at https://code.claude.com/docs/en/legal-and-compliance.",
    ].join("\n"),
  ];
  for (const name of names) {
    const folder = path.join(modules, name);
    const manifest = readJson(folder, "package.json");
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

/** Adds one package to the project in `folder`. npm checks the integrity hash of the registry. */
function npmInstall(folder, spec, ...options) {
  const args = ["install", "--ignore-scripts", "--omit=dev", "--no-audit", "--no-fund", "--save-exact"];
  if (runNpm([...args, `--registry=${REGISTRY}`, ...options, spec], { cwd: folder }) !== 0) {
    throw new Error(`npm could not install ${spec}.`);
  }
}

function updateCodex(name, version, temporary) {
  const packageName = "@agentclientprotocol/codex-acp";
  writeJson({ private: true }, temporary, "package.json");
  npmInstall(temporary, `${packageName}@${version}`, "--omit=optional"); // copies of Codex itself
  const modules = path.join(temporary, "node_modules");
  const folder = path.join(modules, packageName);
  const manifest = readJson(folder, "package.json");
  const bundle = fs.readFileSync(path.join(folder, "dist", "index.js"));
  const licence = licenceOf(folder);
  if (!licence) {
    throw new Error(`${packageName}@${version} ships no licence text.`);
  }
  const names = bundledPackages(bundle.toString("utf8"), packageName);
  if (names.length === 0) {
    throw new Error("The bundle has no module comments, so its notices cannot be written.");
  }

  const file = "codex-acp.mjs";
  fs.writeFileSync(path.join(ADAPTER_DIR, file), bundle);
  fs.writeFileSync(path.join(ADAPTER_DIR, "LICENSE"), `${licence}\n`);
  fs.writeFileSync(path.join(ADAPTER_DIR, NOTICES), noticesFor(modules, names, `${name} ${version}`));
  return {
    package: packageName,
    version,
    file,
    bytes: bundle.length,
    sha512: crypto.createHash("sha512").update(bundle).digest("base64"),
    license: manifest.license,
    minAgentVersion: manifest.minimumCodexVersion,
  };
}

function updateClaude(name, version, temporary) {
  const packageName = "@agentclientprotocol/claude-agent-acp";
  writeJson({ name: `clawdex-${name}`, private: true }, temporary, "package.json");
  npmInstall(temporary, `${packageName}@${version}`, "--package-lock-only");
  const { packages } = readJson(temporary, "package-lock.json");
  const { engines, integrity } = packages[`node_modules/${packageName}`];

  fs.mkdirSync(path.join(ADAPTER_DIR, "claude"), { recursive: true });
  for (const file of [CLAUDE_MANIFEST, CLAUDE_LOCK]) {
    fs.copyFileSync(path.join(temporary, path.basename(file)), path.join(ADAPTER_DIR, file));
  }
  return { package: packageName, version, node: engines.node, integrity, lock: CLAUDE_LOCK };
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
  const [, name, version] = /^([a-z-]+)@(\d+\.\d+\.\d+(?:-[\w.]+)?)$/.exec(argv.join(" ")) || [];
  if (!UPDATES[name]) {
    console.error(`Usage: update-acp-adapters.js --check | <${Object.keys(UPDATES).join("|")}>@<version>`);
    return 2;
  }

  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), "acp-adapter-"));
  try {
    const entry = UPDATES[name](name, version, temporary);
    writeJson({ ...readAdapterLock(), [name]: entry }, ADAPTER_DIR, "agents.lock.json");
    console.log(`${name} ${version} is in agents.lock.json.`);
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true });
  }
  return 0;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
