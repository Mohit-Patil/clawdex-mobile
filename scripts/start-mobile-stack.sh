#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -L)"
ROOT_DIR="${INIT_CWD:-$(cd "$SCRIPT_DIR/.." && pwd -L)}"
if [[ ! -f "$ROOT_DIR/package.json" ]]; then
  ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd -L)"
fi

NETWORK_MODE=""
EXPO_MODE="mobile"
SKIP_STOP="false"

info() { echo "info: $*"; }
fail() { echo "error: $*" >&2; }

usage() {
  cat <<'EOF'
Usage: ./scripts/start-mobile-stack.sh --network <tailscale|local> [options]

Starts the bridge and Expo in one flow for mobile development.

Options:
  --network <tailscale|local>  Required network mode for the bridge URL/Expo host.
  --expo <mobile|ios|android> Expo command to run after the bridge is ready.
  --no-stop                   Leave existing bridge/Expo processes alone before starting.
  -h, --help                  Show this help.

Notes:
  - Everything else in .env.secure stays as it is.
  - 'local' is the LAN/VLAN path.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --network)
      shift
      [[ $# -gt 0 ]] || { fail "--network requires a value"; usage; exit 1; }
      NETWORK_MODE="$1"
      ;;
    --network=*)
      NETWORK_MODE="${1#*=}"
      ;;
    --expo)
      shift
      [[ $# -gt 0 ]] || { fail "--expo requires a value"; usage; exit 1; }
      EXPO_MODE="$1"
      ;;
    --expo=*)
      EXPO_MODE="${1#*=}"
      ;;
    --no-stop)
      SKIP_STOP="true"
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      fail "unknown argument: $1"
      usage
      exit 1
      ;;
  esac
  shift
done

case "$NETWORK_MODE" in
  tailscale|local)
    ;;
  "")
    fail "--network is required"
    usage
    exit 1
    ;;
  *)
    fail "unsupported network mode '$NETWORK_MODE' (expected tailscale or local)"
    exit 1
    ;;
esac

case "$EXPO_MODE" in
  mobile|ios|android)
    ;;
  *)
    fail "unsupported Expo mode '$EXPO_MODE' (expected mobile, ios, or android)"
    exit 1
    ;;
esac

if [[ "$SKIP_STOP" != "true" ]]; then
  info "Stopping existing Clawdex services for a clean restart"
  (
    cd "$ROOT_DIR"
    npm run stop:services
  )
fi

info "Writing network mode '$NETWORK_MODE' to .env.secure"
(
  cd "$ROOT_DIR"
  BRIDGE_NETWORK_MODE="$NETWORK_MODE" npm run secure:setup
)

info "Starting secure bridge in background"
(
  cd "$ROOT_DIR"
  npm run secure:bridge -- --background
)

info "Starting Expo via 'npm run $EXPO_MODE'"
cd "$ROOT_DIR"
exec npm run "$EXPO_MODE"
