#!/usr/bin/env bash
set -euo pipefail

# Undoes the setup of a checkout: stops its services and removes the files that setup has generated.
#
#   --yes  Does not ask. Leaves Tailscale up all the same: this computer may need it for more.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -L)"
ROOT_DIR="${INIT_CWD:-$(cd "$SCRIPT_DIR/.." && pwd -L)}"
if [[ ! -f "$ROOT_DIR/package.json" ]]; then
  ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd -L)"
fi

MOBILE_ENV_FILE="$ROOT_DIR/apps/mobile/.env"
MOBILE_ENV_EXAMPLE="$ROOT_DIR/apps/mobile/.env.example"

ask() {
  local answer=""
  if [[ ! -t 0 ]]; then
    return 1
  fi
  read -r -p "$1 [y/N] " answer
  [[ "$answer" =~ ^[Yy]$ ]]
}

AUTO_YES="false"
if [[ "${1:-}" == "--yes" || "${1:-}" == "-y" ]]; then
  AUTO_YES="true"
fi

confirm() {
  [[ "$AUTO_YES" == "true" ]] || ask "$1"
}

print_step() {
  echo ""
  echo "==> $1"
}

print_step "Teardown"
echo "Project root: $ROOT_DIR"

print_step "Stop running services"
if confirm "Stop running bridge and Expo processes for this project?"; then
  CLAWDEX_WORKSPACE_ROOT="$ROOT_DIR" "$SCRIPT_DIR/stop-services.sh"
else
  echo "Skipped process shutdown."
fi

print_step "Cleanup generated files"
if confirm "Remove generated secure artifacts (.env.secure, .bridge.log, .expo.log, pid files)?"; then
  for name in .env.secure .bridge.log .bridge.pid .expo.log .expo.pid; do
    if [[ -f "$ROOT_DIR/$name" ]]; then
      rm -f "$ROOT_DIR/$name"
      echo "Removed: $ROOT_DIR/$name"
    fi
  done
else
  echo "Skipped artifact cleanup."
fi

print_step "Mobile env"
if [[ -f "$MOBILE_ENV_FILE" ]] && confirm "Reset apps/mobile/.env back to .env.example values?"; then
  cp "$MOBILE_ENV_EXAMPLE" "$MOBILE_ENV_FILE"
  echo "Reset: $MOBILE_ENV_FILE"
else
  echo "Kept current mobile env."
fi

print_step "Tailscale"
if ! command -v tailscale >/dev/null 2>&1; then
  echo "tailscale CLI not found; skipping."
elif [[ "$AUTO_YES" == "false" ]] && ask "Bring Tailscale interface down on this host machine (tailscale down)?"; then
  tailscale down || true
  echo "Requested tailscale down."
else
  echo "Kept Tailscale active."
fi

echo ""
echo "Teardown complete."
