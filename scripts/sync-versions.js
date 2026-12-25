#!/usr/bin/env node
"use strict";

// Gives the bridge the version of the root package.json. Run it with `npm run version:sync` after
// every change of that version.

const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const MANIFEST = path.join(ROOT, "services", "rust-bridge", "package.json");
const CARGO_MANIFEST = path.join(ROOT, "services", "rust-bridge", "Cargo.toml");
const CARGO_LOCK = path.join(ROOT, "services", "rust-bridge", "Cargo.lock");

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

const { version } = readJson(path.join(ROOT, "package.json"));
fs.writeFileSync(MANIFEST, `${JSON.stringify({ ...readJson(MANIFEST), version }, null, 2)}\n`);
const cargoManifest = fs.readFileSync(CARGO_MANIFEST, "utf8");
fs.writeFileSync(CARGO_MANIFEST, cargoManifest.replace(/^version = ".*"$/m, `version = "${version}"`));

// Cargo writes this file itself. The release is built with `cargo --locked`, which fails when it is
// out of date.
const cargoLock = fs.readFileSync(CARGO_LOCK, "utf8");
if (cargoLock.includes(`\nname = "codex-rust-bridge"\nversion = "${version}"\n`)) {
  console.log(`The bridge has version ${version}.`);
} else {
  console.error(
    `services/rust-bridge/Cargo.lock does not have version ${version} yet. Run 'cargo check' in services/rust-bridge.`,
  );
  process.exitCode = 1;
}
