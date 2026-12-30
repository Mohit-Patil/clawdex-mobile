# shellcheck shell=bash
# What setup-wizard.sh and setup-secure-dev.sh have in common. They source this file.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -L)"
PACKAGE_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -L)"
ROOT_DIR="${CLAWDEX_WORKSPACE_ROOT:-${INIT_CWD:-$(pwd -L)}}"
if [[ ! -d "$ROOT_DIR" ]]; then
  ROOT_DIR="$PACKAGE_ROOT"
fi
SECURE_ENV_FILE="$ROOT_DIR/.env.secure"

# ---- Settings

# The settings in .env.secure, one KEY=value per line.
SETTINGS=""

load_settings() {
  node "$SCRIPT_DIR/bridge-env.js" accept "$SECURE_ENV_FILE" || exit 1
  SETTINGS="$(node "$SCRIPT_DIR/bridge-env.js" list "$SECURE_ENV_FILE")"
}

setting() {
  sed -n "s/^$1=//p" <<<"$SETTINGS"
}

# ---- Agents

is_built_in_agent() {
  case "$1" in
    codex | opencode | claude | cursor) return 0 ;;
    *) return 1 ;;
  esac
}

# Prints the names in a comma-separated list of agents, one per line, as the bridge reads them.
agent_names() {
  tr ',' '\n' <<<"$1" | tr '[:upper:]' '[:lower:]' | tr -d '[:blank:]' |
    sed -e 's/^claude-code$/claude/' -e '/^$/d' | awk '!seen[$0]++'
}

# ---- Addresses of this computer

is_ipv4() {
  local part=""
  local -a octets=()

  [[ "$1" =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}$ ]] || return 1
  IFS='.' read -r -a octets <<<"$1"
  for part in "${octets[@]}"; do
    if ((10#$part > 255)); then
      return 1
    fi
  done
}

is_non_loopback_ipv4() {
  is_ipv4 "$1" && [[ "$1" != 127.* ]]
}

# Prints the first line of the input that is an address other computers can reach.
first_address() {
  local candidate=""
  while read -r candidate; do
    if is_non_loopback_ipv4 "$candidate"; then
      printf '%s' "$candidate"
      return 0
    fi
  done
}

current_tailscale_ip() {
  tailscale ip -4 2>/dev/null | first_address || true
}

current_lan_ip() {
  {
    if [[ "$(uname -s)" == "Darwin" ]]; then
      ipconfig getifaddr en0
      ipconfig getifaddr en1
    fi
    # Not every system has each of these.
    hostname -I | tr ' ' '\n'
    ip route get 1.1.1.1 | awk '{ for (i = 1; i < NF; i++) if ($i == "src") print $(i + 1) }'
    ifconfig | awk '/inet / { print $2 }'
  } 2>/dev/null | first_address || true
}
