#!/usr/bin/env bash
# Tests the bridge with the real Codex and OpenCode and a stand-in for the model. It needs no
# account: the agents get a home folder of their own, no key and no way to the network.
#
#   scripts/e2e-agents.sh                    every case
#   scripts/e2e-agents.sh codex asks         the cases whose names hold these words
#
# It takes `codex` and `opencode` from the PATH, or from CODEX_CLI_BIN and OPENCODE_CLI_BIN, and the
# Node for the Codex adapter from CLAWDEX_NODE_BIN. The script itself needs Node 22.15 and Rust.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec node "$root/services/rust-bridge/tests/mock-model/cases.mjs" "$@"
