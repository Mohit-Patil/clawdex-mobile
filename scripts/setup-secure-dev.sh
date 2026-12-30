#!/usr/bin/env bash
set -euo pipefail

# Writes the bridge's settings to .env.secure in the current folder. In an existing file it changes
# only the settings below and keeps every other line.
#
#   --fresh  Starts with an empty file, so the bridge gets a new token as well.
#
# These variables say what to write. What is not given stays as it is in the file.
#   BRIDGE_NETWORK_MODE               local or tailscale (the default): the network of the phone
#   BRIDGE_HOST_OVERRIDE              address to listen on, instead of this computer's in that network
#   BRIDGE_PORT_OVERRIDE, BRIDGE_PREVIEW_PORT_OVERRIDE, BRIDGE_AUTH_TOKEN
#   BRIDGE_ENABLED_ENGINES            agents to limit the bridge to; all of them means no limit
#   BRIDGE_ACTIVE_ENGINE              agent for new chats
#   CODEX_CLI_BIN, OPENCODE_CLI_BIN   programs other than codex and opencode
#   CURSOR_API_KEY, CURSOR_MODEL

# shellcheck source=scripts/setup-common.sh
source "$(dirname "${BASH_SOURCE[0]}")/setup-common.sh"
MOBILE_ENV_FILE="$ROOT_DIR/apps/mobile/.env"
MOBILE_ENV_EXAMPLE="$ROOT_DIR/apps/mobile/.env.example"

FRESH=""
if [[ "${1:-}" == "--fresh" ]]; then
  FRESH="true"
else
  load_settings
fi

fail() {
  echo "error: $*" >&2
  exit 1
}

# What to write, in the form that `bridge-env.js set` reads.
CHANGES=""
change() {
  CHANGES="$CHANGES$1"$'\n'
}

confirm_prompt() {
  local prompt="$1"
  local answer

  if [[ ! -t 0 ]]; then
    return 1
  fi

  read -r -p "$prompt [y/N] " answer
  [[ "$answer" =~ ^[Yy]$ ]]
}

ensure_tailscale_cli() {
  if command -v tailscale >/dev/null 2>&1; then
    return 0
  fi

  echo "tailscale CLI is not installed."
  if ! confirm_prompt "Install Tailscale now using Homebrew?"; then
    echo "error: Tailscale is required for secure setup." >&2
    echo "Install manually: https://tailscale.com/download" >&2
    return 1
  fi

  if ! command -v brew >/dev/null 2>&1; then
    echo "error: Homebrew is not installed, cannot auto-install Tailscale." >&2
    echo "Install manually: https://tailscale.com/download" >&2
    return 1
  fi

  brew install --cask tailscale

  if ! command -v tailscale >/dev/null 2>&1; then
    echo "error: tailscale install did not complete successfully." >&2
    return 1
  fi

  return 0
}

resolve_tailscale_ipv4() {
  local ip
  ip="$(current_tailscale_ip)"

  if [[ -n "$ip" ]]; then
    printf '%s' "$ip"
    return 0
  fi

  echo "No active Tailscale IPv4 found." >&2
  if confirm_prompt "Run 'tailscale up' now?"; then
    tailscale up >&2 || true
    ip="$(current_tailscale_ip)"
  fi

  if [[ -z "$ip" ]]; then
    echo "error: unable to resolve Tailscale IPv4. Connect Tailscale and retry." >&2
    return 1
  fi

  printf '%s' "$ip"
}

resolve_local_ipv4() {
  local ip=""
  ip="$(current_lan_ip)"

  if [[ -n "$ip" ]]; then
    printf '%s' "$ip"
    return 0
  fi

  echo "No active local/LAN IPv4 found automatically." >&2
  if ! confirm_prompt "Enter bridge host IP manually?"; then
    echo "error: unable to resolve LAN IPv4. Connect to LAN and retry." >&2
    return 1
  fi

  read -r -p "Bridge host IP: " ip
  ip="$(printf '%s' "$ip" | tr -d '[:space:]')"
  if ! is_non_loopback_ipv4 "$ip"; then
    echo "error: invalid IPv4 '$ip'." >&2
    return 1
  fi

  printf '%s' "$ip"
}

# ---- Network

NETWORK_MODE="${BRIDGE_NETWORK_MODE:-$(setting BRIDGE_NETWORK_MODE)}"
NETWORK_MODE="${NETWORK_MODE:-tailscale}"
HOST="${BRIDGE_HOST_OVERRIDE:-}"
case "$NETWORK_MODE" in
  tailscale)
    if [[ -z "$HOST" ]]; then
      ensure_tailscale_cli
      HOST="$(resolve_tailscale_ipv4)"
    fi
    ;;
  local)
    if [[ -z "$HOST" ]]; then
      HOST="$(resolve_local_ipv4)"
    fi
    ;;
  *)
    fail "BRIDGE_NETWORK_MODE must be 'tailscale' or 'local'."
    ;;
esac

is_port() {
  [[ "$1" =~ ^[0-9]{1,5}$ ]] && ((10#$1 > 0 && 10#$1 < 65536))
}

# The ports so far. The bridge uses the same defaults.
OLD_PORT="$(setting BRIDGE_PORT)"
is_port "$OLD_PORT" || OLD_PORT=8787
OLD_PREVIEW_PORT="$(setting BRIDGE_PREVIEW_PORT)"
is_port "$OLD_PREVIEW_PORT" || OLD_PREVIEW_PORT=$((10#$OLD_PORT + 1))

PORT="${BRIDGE_PORT_OVERRIDE:-$OLD_PORT}"
if ! is_port "$PORT"; then
  fail "BRIDGE_PORT must be a number from 1 to 65535, not '$PORT'."
fi
if [[ "$PORT" != "$OLD_PORT" ]]; then
  PREVIEW_PORT="${BRIDGE_PREVIEW_PORT_OVERRIDE:-$((10#$PORT + 1))}"
else
  PREVIEW_PORT="${BRIDGE_PREVIEW_PORT_OVERRIDE:-$OLD_PREVIEW_PORT}"
fi
if ! is_port "$PREVIEW_PORT" || [[ "$PREVIEW_PORT" == "$PORT" ]]; then
  fail "BRIDGE_PREVIEW_PORT must be another number from 1 to 65535, not '$PREVIEW_PORT'."
fi

# Writes an address for the phone, except when nothing that it depends on has changed: somebody can
# have set another one by hand, the one of a proxy for example.
change_address() {
  local key="$1" port="$2" old_port="$3"
  if [[ "$HOST $port" == "$(setting BRIDGE_HOST) $old_port" ]]; then
    key="$key?"
  fi
  change "$key=http://$HOST:$port"
}

change "BRIDGE_NETWORK_MODE=$NETWORK_MODE"
change "BRIDGE_HOST=$HOST"
change "BRIDGE_PORT=$PORT"
change "BRIDGE_PREVIEW_PORT=$PREVIEW_PORT"
if [[ "$HOST" != "0.0.0.0" && "$HOST" != *:* ]]; then
  change_address BRIDGE_CONNECT_URL "$PORT" "$OLD_PORT"
  change_address BRIDGE_PREVIEW_CONNECT_URL "$PREVIEW_PORT" "$OLD_PREVIEW_PORT"
fi

TOKEN="${BRIDGE_AUTH_TOKEN:-$(setting BRIDGE_AUTH_TOKEN)}"
if [[ -z "$TOKEN" ]]; then
  TOKEN="$(node -p 'require("node:crypto").randomBytes(24).toString("hex")')"
fi
change "BRIDGE_AUTH_TOKEN=$TOKEN"
change "BRIDGE_ALLOW_QUERY_TOKEN_AUTH?=true"

# ---- Agents

# Without BRIDGE_ENABLED_ENGINES every agent is on, also one that a later version brings.
ENABLED="$(agent_names "$(setting BRIDGE_ENABLED_ENGINES)")"

is_enabled() {
  [[ -z "$ENABLED" ]] || grep -qxF "$1" <<<"$ENABLED"
}

if [[ -n "${BRIDGE_ENABLED_ENGINES:-}" ]]; then
  WANTED="$(agent_names "$BRIDGE_ENABLED_ENGINES")"
  while read -r name; do
    # The file can also name agents that somebody has added to agents.json.
    if ! is_built_in_agent "$name" && { [[ -z "$name" ]] || ! grep -qxF "$name" <<<"$ENABLED"; }; then
      fail "unknown agent '$name' in BRIDGE_ENABLED_ENGINES. Use codex, opencode, claude and cursor."
    fi
  done <<<"$WANTED"
  ENABLED="$WANTED"
  if is_enabled codex && is_enabled opencode && is_enabled claude && is_enabled cursor; then
    ENABLED=""
    change "-BRIDGE_ENABLED_ENGINES"
  else
    change "BRIDGE_ENABLED_ENGINES=$(paste -sd, - <<<"$ENABLED")"
  fi
fi

if [[ -n "${BRIDGE_ACTIVE_ENGINE:-}" ]] && ! is_built_in_agent "$BRIDGE_ACTIVE_ENGINE"; then
  fail "BRIDGE_ACTIVE_ENGINE must be codex, opencode, claude or cursor."
fi
ACTIVE="${BRIDGE_ACTIVE_ENGINE:-$(agent_names "$(setting BRIDGE_ACTIVE_ENGINE)")}"
if [[ -n "$ACTIVE" ]] && is_enabled "$ACTIVE"; then
  change "BRIDGE_ACTIVE_ENGINE=$ACTIVE"
else
  change "-BRIDGE_ACTIVE_ENGINE"
fi

# The bridge looks for `codex` and `opencode` by itself, so only another program is worth a line.
for name in codex opencode; do
  key="$(tr '[:lower:]' '[:upper:]' <<<"$name")_CLI_BIN"
  program="${!key:-$(setting "$key")}"
  if [[ -z "$program" || "$program" == "$name" ]]; then
    change "-$key"
  else
    change "$key=$program"
  fi
done
for key in CURSOR_API_KEY CURSOR_MODEL; do
  if [[ -n "${!key:-}" ]]; then
    change "$key=${!key}"
  fi
done
change "-CURSOR_APP_SERVER_BIN"

WORKDIR="$(setting BRIDGE_WORKDIR)"
if [[ "$WORKDIR" != /* || ! -d "$WORKDIR" ]]; then
  WORKDIR="$ROOT_DIR"
fi
change "BRIDGE_WORKDIR=$WORKDIR"

# ---- Write

printf '%s' "$CHANGES" | node "$SCRIPT_DIR/bridge-env.js" set "$SECURE_ENV_FILE" ${FRESH:+--fresh}

echo "Secure dev setup complete."
echo ""
echo "Bridge network mode: $NETWORK_MODE"
echo "Bridge host: $HOST"
echo "Bridge port: $PORT"
echo "Agents: $(paste -sd, - <<<"${ENABLED:-all}")"
echo "Token source: $SECURE_ENV_FILE"

if [[ -f "$MOBILE_ENV_EXAMPLE" ]]; then
  if [[ ! -f "$MOBILE_ENV_FILE" ]]; then
    cp "$MOBILE_ENV_EXAMPLE" "$MOBILE_ENV_FILE"
  fi
  # Older app builds read the token from EXPO_PUBLIC_MAC_BRIDGE_TOKEN.
  node "$SCRIPT_DIR/bridge-env.js" set "$MOBILE_ENV_FILE" <<EOT
EXPO_PUBLIC_HOST_BRIDGE_TOKEN=$TOKEN
EXPO_PUBLIC_MAC_BRIDGE_TOKEN=$TOKEN
EXPO_PUBLIC_ALLOW_QUERY_TOKEN_AUTH=true
EXPO_PUBLIC_ALLOW_INSECURE_REMOTE_BRIDGE=true
EOT
  echo "Mobile env updated: $MOBILE_ENV_FILE"
fi
