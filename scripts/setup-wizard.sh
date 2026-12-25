#!/usr/bin/env bash
set -euo pipefail

# clawdex init: asks how the bridge of the current folder should run, writes that to .env.secure
# with setup-secure-dev.sh and starts the bridge.

# shellcheck source=scripts/setup-common.sh
source "$(dirname "${BASH_SOURCE[0]}")/setup-common.sh"
# shellcheck source=scripts/setup-menu.sh
source "$SCRIPT_DIR/setup-menu.sh"
export CLAWDEX_WORKSPACE_ROOT="$ROOT_DIR" # for the scripts that this one starts

FLOW="quickstart"
CONFIG_ACTION="configure" # or keep
FRESH=""                  # true: starts with an empty .env.secure
AUTO_START="true"
NETWORK_MODE="" # local or tailscale
HOST=""         # the address of this computer in that network
# The agents to write to .env.secure, separated by commas. Empty: its line stays as it is.
AGENTS=""
DEFAULT_AGENT=""
OS_NAME="$(uname -s)"
RERUN="clawdex init"
if [[ "$ROOT_DIR" -ef "$PACKAGE_ROOT" ]]; then
  RERUN="npm run setup:wizard"
fi

print_usage() {
  cat <<EOF
Usage: $RERUN [options]

Options:
  --no-start          Configure everything but do not start the bridge
  --engine <agent>    Limit the bridge to one agent: codex, opencode, claude or cursor
  --engines <agents>  Limit the bridge to several, for example codex,opencode.
                      The first one is the default for new chats.
  -h, --help          Show this help
EOF
}

usage_error() {
  echo "error: $1" >&2
  print_usage >&2
  exit 1
}

parse_args() {
  local names="" name=""
  while (($# > 0)); do
    case "$1" in
      --no-start)
        AUTO_START="false"
        ;;
      --engine | --engines)
        names="$(agent_names "${2:-}")"
        if [[ -z "$names" ]]; then
          usage_error "$1 needs an agent: codex, opencode, claude or cursor."
        fi
        while read -r name; do
          if ! is_built_in_agent "$name"; then
            usage_error "unknown agent '$name'. Use codex, opencode, claude or cursor."
          fi
        done <<<"$names"
        AGENTS="$(paste -sd, - <<<"$names")"
        DEFAULT_AGENT="${AGENTS%%,*}"
        shift
        ;;
      -h | --help)
        print_usage
        exit 0
        ;;
      *)
        usage_error "unknown option '$1'"
        ;;
    esac
    shift
  done
}

# ---- What this computer needs

run_with_privilege() {
  if [[ "${EUID:-$(id -u)}" -eq 0 ]]; then
    "$@"
    return $?
  fi

  if command -v sudo >/dev/null 2>&1; then
    sudo "$@"
    return $?
  fi

  fail "This step needs elevated privileges (sudo), but sudo is not available."
  return 1
}

install_git_cli() {
  if [[ "$OS_NAME" == "Darwin" ]]; then
    if ! command -v brew >/dev/null 2>&1; then
      fail "Homebrew is required to auto-install git on macOS."
      return 1
    fi
    brew install git
  elif command -v apt-get >/dev/null 2>&1; then
    run_with_privilege apt-get update
    run_with_privilege apt-get install -y git
  elif command -v dnf >/dev/null 2>&1; then
    run_with_privilege dnf install -y git
  elif command -v yum >/dev/null 2>&1; then
    run_with_privilege yum install -y git
  elif command -v apk >/dev/null 2>&1; then
    run_with_privilege apk add git
  else
    fail "Unsupported package manager. Install git manually."
    return 1
  fi
}

install_tailscale_cli() {
  if [[ "$OS_NAME" == "Darwin" ]]; then
    if ! command -v brew >/dev/null 2>&1; then
      fail "Homebrew is required to auto-install Tailscale on macOS."
      return 1
    fi
    brew install --cask tailscale
  else
    if ! command -v curl >/dev/null 2>&1; then
      fail "curl is required to auto-install Tailscale."
      return 1
    fi
    run_with_privilege bash -lc "curl -fsSL https://tailscale.com/install.sh | sh"
  fi
}

ensure_or_install_command() {
  local cmd="$1"
  local pretty="$2"
  local installer="$3"

  if command -v "$cmd" >/dev/null 2>&1; then
    ok "Found $pretty: $(command -v "$cmd")"
    return 0
  fi

  warn "$pretty is not installed."
  if ! confirm_prompt "Install $pretty now?" "Y"; then
    return 1
  fi

  if ! "$installer"; then
    fail "Failed to install $pretty."
    return 1
  fi

  if ! command -v "$cmd" >/dev/null 2>&1; then
    fail "$pretty still not found after install attempt."
    return 1
  fi

  ok "Installed $pretty: $(command -v "$cmd")"
}

ensure_core_tools() {
  local required_cmd=""
  for required_cmd in node npm; do
    if ! command -v "$required_cmd" >/dev/null 2>&1; then
      abort_wizard "'$required_cmd' is not installed. Install it and rerun: $RERUN"
    fi
  done
  ok "Node: $(node --version 2>/dev/null || echo "detected")"
  ok "npm:  $(npm --version 2>/dev/null || echo "detected")"

  if ! ensure_or_install_command "git" "git" install_git_cli; then
    abort_wizard "git is required."
  fi

  if ! node "$SCRIPT_DIR/bridge-binary.js" has-current-packaged >/dev/null 2>&1; then
    abort_wizard "No packaged bridge binary found for this host. Reinstall clawdex-mobile so npm installs the bundled bridge binary, then rerun setup."
  fi
  ok "Found packaged Rust bridge binary for this host."
}

open_url() {
  local url="$1"

  if command -v open >/dev/null 2>&1; then
    open "$url" >/dev/null 2>&1 || true
    return 0
  fi

  if command -v xdg-open >/dev/null 2>&1; then
    xdg-open "$url" >/dev/null 2>&1 || true
    return 0
  fi

  rail_echo "Open this URL: $url"
}

# ---- Questions at the start

require_security_ack() {
  print_note_box "Security" "Security warning - please read.

Clawdex is still evolving. Expect sharp edges.
The bridge can execute terminal commands and git actions.
A bad prompt could trick it into unsafe operations.

If you are not comfortable with security and access control, do not expose this bridge.
Use trusted networks only and keep auth enabled.

Recommended baseline:
- Pairing/allowlists and mention gating.
- Least-privilege tools.
- Keep secrets out of reachable workspace paths."

  if ! confirm_prompt "I understand this is powerful and inherently risky. Continue?" "N"; then
    abort_wizard "Aborted at security checkpoint."
  fi
}

choose_flow() {
  menu_select "Onboarding mode" "QuickStart" "Manual"
  if [[ "$MENU_RESULT" == "QuickStart" ]]; then
    FLOW="quickstart"
    info "QuickStart selected. You can re-run this wizard later with Manual mode."
  else
    FLOW="manual"
    info "Manual mode selected."
  fi
}

# True when other users may read .env.secure. The setup never leaves it like that, but Git and unzip
# do.
is_foreign_config() {
  local rights=""
  [[ -f "$SECURE_ENV_FILE" ]] || return 1
  rights="$(ls -ldL "$SECURE_ENV_FILE")"
  [[ "${rights:4:6}" != "------" ]]
}

choose_config_action() {
  local summary=""

  if is_foreign_config; then
    warn "Clawdex did not write $SECURE_ENV_FILE like this. It can have come with this folder."
    warn "The settings in such a file can start any program and let a stranger in."
    if ! confirm_prompt "Did you make this file yourself?" "N"; then
      abort_wizard "Delete $SECURE_ENV_FILE, then rerun: $RERUN"
    fi
  fi
  load_settings
  if [[ -z "$(setting BRIDGE_HOST)$(setting BRIDGE_PORT)$(setting BRIDGE_AUTH_TOKEN)" ]]; then
    return 0
  fi

  summary="bridge.host: $(setting BRIDGE_HOST)
bridge.port: $(setting BRIDGE_PORT)
bridge.networkMode: $(setting BRIDGE_NETWORK_MODE)
bridge.connectUrl: $(setting BRIDGE_CONNECT_URL)
bridge.agents: $(describe_agents)"
  if [[ -n "$(setting BRIDGE_AUTH_TOKEN)" ]]; then
    summary="$summary
bridge.token: present"
  fi
  print_note_box "Existing config detected" "$summary
source: ${SECURE_ENV_FILE/#$HOME/~}"

  menu_select "Config handling" "Use existing values" "Update values" "Reset + reconfigure"
  case "$MENU_RESULT" in
    "Use existing values")
      CONFIG_ACTION="keep"
      ;;
    "Reset + reconfigure")
      FRESH="true"
      SETTINGS=""
      info "The new settings will replace all of $SECURE_ENV_FILE."
      ;;
  esac
}

# ---- Agents

agent_label() {
  case "$1" in
    codex) printf 'Codex' ;;
    opencode) printf 'OpenCode' ;;
    claude) printf 'Claude' ;;
    cursor) printf 'Cursor' ;;
    *) printf '%s' "$1" ;;
  esac
}

# Prints the agents that are on, by the choice made here or else by .env.secure.
describe_agents() {
  local names="" name="" result=""
  names="$(agent_names "${AGENTS:-$(setting BRIDGE_ENABLED_ENGINES)}")"
  while read -r name; do
    result="${result:+$result, }$(agent_label "$name")"
  done <<<"$names"
  printf '%s' "${result:-all}"
}

# Prints the names of the built-in agents that are on.
selected_agents() {
  local names=""
  names="$(agent_names "${AGENTS:-$(setting BRIDGE_ENABLED_ENGINES)}")"
  if [[ -z "$names" ]]; then
    printf '%s\n' codex opencode claude cursor
  else
    # The bridge starts Codex when it knows none of the names.
    grep -xE 'codex|opencode|claude|cursor' <<<"$names" || echo codex
  fi
}

choose_agents() {
  local name="" label="" others=""

  MENU_MULTI_PRESELECTED=""
  for name in $(selected_agents); do
    MENU_MULTI_PRESELECTED="$MENU_MULTI_PRESELECTED,$(agent_label "$name")"
  done
  info "Select the agents that the phone should control."
  menu_multiselect "Agents" "Codex" "OpenCode" "Claude" "Cursor"
  for label in "${MENU_MULTI_RESULT_ITEMS[@]}"; do
    AGENTS="${AGENTS:+$AGENTS,}$(tr '[:upper:]' '[:lower:]' <<<"$label")"
  done

  # The menu does not show the agents that somebody has added to agents.json. They stay.
  others="$(agent_names "$(setting BRIDGE_ENABLED_ENGINES)" |
    grep -vxE 'codex|opencode|claude|cursor' | paste -sd, - || true)"
  AGENTS="$AGENTS${others:+,$others}"
}

agent_install_command() {
  case "$1" in
    codex) echo "npm i -g @openai/codex" ;;
    opencode) echo "curl -fsSL https://opencode.ai/install | bash" ;;
    claude) echo "npm i -g @anthropic-ai/claude-code" ;;
    cursor) echo "curl https://cursor.com/install -fsS | bash" ;;
  esac
}

# Prints the program that the bridge starts for an agent.
agent_program() {
  local override="" program=""
  override="$(tr '[:lower:]' '[:upper:]' <<<"$1")_CLI_BIN"
  program="${!override:-$(setting "$override")}"
  if [[ -n "$program" ]]; then
    printf '%s' "$program"
  elif [[ "$1" == "cursor" ]]; then
    printf 'cursor-agent'
  else
    printf '%s' "$1"
  fi
}

# Prints why the Node that will run the Codex adapter is too old for it, or nothing.
codex_node_problem() {
  local node="" version=""
  node="$(setting CLAWDEX_NODE_BIN)"
  version="$("${node:-node}" --version 2>/dev/null || true)"
  if [[ -n "$version" ]]; then
    node -p 'require(process.argv[1]).nodeProblem("Codex", process.argv[2]) || ""' \
      "$SCRIPT_DIR/agents.js" "${version#v}"
  fi
}

# Says which of the agents this computer has. The bridge finds one that is installed later by
# itself, so a missing one does not stop the setup.
check_agents() {
  local name="" program="" problem="" first="" found=""

  for name in $(selected_agents); do
    first="${first:-$name}"
    program="$(agent_program "$name")"
    if command -v "$program" >/dev/null 2>&1; then
      ok "Found $(agent_label "$name"): $(command -v "$program")"
      found="true"
    else
      warn "$(agent_label "$name") was not found ($program). To install it: $(agent_install_command "$name")"
    fi
    if [[ "$name" == "codex" ]]; then
      problem="$(codex_node_problem)"
      if [[ -n "$problem" ]]; then
        warn "$problem"
      fi
    fi
    if [[ "$name" == "cursor" && -z "${CURSOR_API_KEY:-$(setting CURSOR_API_KEY)}" ]]; then
      info "Cursor needs a sign-in on this computer. If you have not done that yet: cursor-agent login"
    fi
  done

  if [[ -z "$found" ]] && confirm_prompt "The bridge needs an agent. Install $(agent_label "$first") now?" "Y"; then
    bash -c "$(agent_install_command "$first")" || warn "The installation failed."
  fi
}

# ---- Network

choose_bridge_network_mode() {
  menu_select "Bridge network mode" "Local (LAN)" "Tailscale"
  if [[ "$MENU_RESULT" == "Tailscale" ]]; then
    NETWORK_MODE="tailscale"
    info "Tailscale mode selected."
  else
    NETWORK_MODE="local"
    info "Local (LAN) mode selected."
  fi
}

# Takes the network from .env.secure. Leaves HOST empty when the file has no usable address.
keep_bridge_network() {
  HOST="$(setting BRIDGE_HOST)"
  NETWORK_MODE="$(setting BRIDGE_NETWORK_MODE)"
  if [[ "$NETWORK_MODE" != "local" && "$NETWORK_MODE" != "tailscale" ]]; then
    NETWORK_MODE="local"
    if [[ "$HOST" == 100.* ]]; then
      NETWORK_MODE="tailscale"
    fi
  fi
  case "$HOST" in
    0.0.0.0 | :: | "[::]")
      if [[ -z "$(setting BRIDGE_CONNECT_URL)" ]]; then
        warn "BRIDGE_HOST=$HOST is an address to listen on, the phone cannot connect to it."
        HOST=""
      fi
      ;;
  esac
}

open_tailscale_app() {
  if ! command -v open >/dev/null 2>&1; then
    return 1
  fi

  open -a Tailscale >/dev/null 2>&1 || true
  return 0
}

ensure_tailscale_cli() {
  if ! ensure_or_install_command "tailscale" "Tailscale CLI" install_tailscale_cli; then
    abort_wizard "Tailscale is required for secure setup."
  fi
  open_tailscale_app || true
}

find_tailscale_address() {
  HOST="$(current_tailscale_ip)"
  while [[ -z "$HOST" ]]; do
    warn "No active Tailscale IPv4 detected."
    menu_select "Tailscale action" "Open login flow" "Retry check" "Show tailscale status" "Abort"
    case "$MENU_RESULT" in
      "Open login flow")
        info "Starting Tailscale login flow..."
        open_tailscale_app || true
        # It shows the address to sign in at and waits for that.
        tailscale up || true
        ;;
      "Show tailscale status")
        tailscale status || true
        press_enter_to_continue
        ;;
      "Abort")
        abort_wizard "Connect Tailscale, then rerun: $RERUN"
        ;;
    esac
    HOST="$(current_tailscale_ip)"
  done
  ok "Tailscale IPv4 detected: $HOST"
}

show_network_interfaces() {
  if command -v ifconfig >/dev/null 2>&1; then
    ifconfig || true
  elif command -v ip >/dev/null 2>&1; then
    ip addr || true
  else
    warn "No network interface command available."
  fi
  press_enter_to_continue
}

find_lan_address() {
  HOST="$(current_lan_ip)"
  while [[ -z "$HOST" ]]; do
    warn "No active local/LAN IPv4 detected."
    menu_select "Local network action" "Retry auto-detect" "Enter host IP manually" "Show network interfaces" "Abort"
    case "$MENU_RESULT" in
      "Enter host IP manually")
        rail_echo "Enter LAN IP for this machine (example: 192.168.1.30):"
        read -r HOST || abort_wizard
        if is_non_loopback_ipv4 "$HOST"; then
          break
        fi
        warn "Invalid IPv4 '$HOST'."
        ;;
      "Show network interfaces")
        show_network_interfaces
        ;;
      "Abort")
        abort_wizard "Connect this machine to LAN/VPN, then rerun: $RERUN"
        ;;
    esac
    HOST="$(current_lan_ip)"
  done
  ok "Local LAN IPv4 detected: $HOST"
}

# ---- Phone

print_phone_tailscale_note() {
  print_note_box "Phone setup (Tailscale)" "Install Tailscale on your phone and sign in to the same Tailscale account as this machine.

Steps:
- Install Tailscale on phone:
  iOS: https://apps.apple.com/app/tailscale/id1475387142
  Android: https://play.google.com/store/apps/details?id=com.tailscale.ipn
- Open the Tailscale app on phone and log in.
- Confirm your phone and this machine both appear in the same Tailscale network.
- Keep Tailscale connected while using Clawdex."
}

confirm_phone_tailscale_quickstart() {
  local note_shown="false"

  while true; do
    if [[ "$note_shown" == "false" ]]; then
      print_phone_tailscale_note
      note_shown="true"
    fi

    if confirm_prompt "Is your phone now connected to this same Tailscale network?" "Y"; then
      return 0
    fi

    if confirm_prompt "Open Tailscale download page on this computer?" "Y"; then
      open_url "https://tailscale.com/download"
    fi

    warn "Complete phone app install/login, then continue."
    if ! confirm_prompt "Retry phone readiness check?" "Y"; then
      abort_wizard "Set up Tailscale on your phone, then rerun: $RERUN"
    fi
  done
}

confirm_phone_tailscale_manual() {
  local show_note="true"

  while true; do
    if [[ "$show_note" == "true" ]]; then
      print_phone_tailscale_note
      show_note="false"
    fi

    menu_select "Phone Tailscale status" \
      "Phone is ready (installed + logged in)" \
      "Show instructions again" \
      "Open Tailscale downloads" \
      "Show local tailscale status" \
      "Abort"

    case "$MENU_RESULT" in
      "Phone is ready (installed + logged in)")
        return 0
        ;;
      "Show instructions again")
        show_note="true"
        ;;
      "Open Tailscale downloads")
        open_url "https://tailscale.com/download"
        ;;
      "Show local tailscale status")
        tailscale status || true
        press_enter_to_continue
        ;;
      "Abort")
        abort_wizard "Set up Tailscale on your phone, then rerun: $RERUN"
        ;;
      *)
        ;;
    esac
  done
}

confirm_phone_tailscale_ready() {
  if ! command -v tailscale >/dev/null 2>&1; then
    warn "Tailscale CLI is not available for host-side verification."
    print_phone_tailscale_note
    if ! confirm_prompt "Continue after finishing phone Tailscale setup?" "N"; then
      abort_wizard "Install/login Tailscale on phone first, then rerun: $RERUN"
    fi
    return 0
  fi

  if [[ "$FLOW" == "quickstart" ]]; then
    confirm_phone_tailscale_quickstart
    return 0
  fi

  confirm_phone_tailscale_manual
}

print_phone_local_note() {
  print_note_box "Phone setup (Local LAN)" "Connect your phone and this machine to the same local network.

Steps:
- Ensure both are on the same Wi-Fi (or same private VPN segment).
- Keep the bridge running on this machine.
- Use the shown LAN bridge URL in app onboarding.
- Scan the bridge token QR from the bridge terminal."
}

confirm_phone_local_quickstart() {
  local note_shown="false"

  while true; do
    if [[ "$note_shown" == "false" ]]; then
      print_phone_local_note
      note_shown="true"
    fi

    if confirm_prompt "Is your phone on the same local network as this machine?" "Y"; then
      return 0
    fi

    warn "Connect both devices to the same network, then continue."
    if ! confirm_prompt "Retry phone local network check?" "Y"; then
      abort_wizard "Connect phone to same network, then rerun: $RERUN"
    fi
  done
}

confirm_phone_local_manual() {
  local show_note="true"

  while true; do
    if [[ "$show_note" == "true" ]]; then
      print_phone_local_note
      show_note="false"
    fi

    menu_select "Phone local network status" \
      "Phone is ready (same network)" \
      "Show instructions again" \
      "Show host network interfaces" \
      "Abort"

    case "$MENU_RESULT" in
      "Phone is ready (same network)")
        return 0
        ;;
      "Show instructions again")
        show_note="true"
        ;;
      "Show host network interfaces")
        show_network_interfaces
        ;;
      "Abort")
        abort_wizard "Connect phone to same network, then rerun: $RERUN"
        ;;
      *)
        ;;
    esac
  done
}

confirm_phone_local_ready() {
  if [[ "$FLOW" == "quickstart" ]]; then
    confirm_phone_local_quickstart
    return 0
  fi

  confirm_phone_local_manual
}

# ---- The setup

parse_args "$@"

if [[ ! -t 0 ]]; then
  echo "error: setup wizard is interactive. Run it in a terminal." >&2
  exit 1
fi
trap 'tput cnorm 2>/dev/null || true' EXIT # a menu hides the cursor

echo "${BOLD}Clawdex onboarding${RESET}"
rail_echo "Guided setup for secure bridge launch."
rail_echo "Project root: $ROOT_DIR"
rail_echo "${DIM}Use Up/Down (or j/k) and Enter to select.${RESET}"

section "Security checkpoint"
require_security_ack

section "Onboarding mode"
choose_flow

section "Prerequisites"
ensure_core_tools

section "Config handling"
choose_config_action

section "Agents"
if [[ -n "$AGENTS" ]]; then
  info "Selected by option: $(describe_agents)."
elif [[ "$CONFIG_ACTION" == "keep" ]]; then
  info "Keeping: $(describe_agents)."
else
  choose_agents
fi
check_agents

if [[ "$CONFIG_ACTION" == "keep" ]]; then
  keep_bridge_network
else
  section "Bridge network mode"
  choose_bridge_network_mode
fi
if [[ -z "$HOST" && "$NETWORK_MODE" == "tailscale" ]]; then
  section "Tailscale connectivity"
  ensure_tailscale_cli
  find_tailscale_address
elif [[ -z "$HOST" ]]; then
  section "Local network connectivity"
  find_lan_address
fi

section "Write secure config"
BRIDGE_NETWORK_MODE="$NETWORK_MODE" BRIDGE_HOST_OVERRIDE="$HOST" \
  BRIDGE_ENABLED_ENGINES="$AGENTS" BRIDGE_ACTIVE_ENGINE="$DEFAULT_AGENT" \
  "$SCRIPT_DIR/setup-secure-dev.sh" ${FRESH:+--fresh}
load_settings

section "Phone pairing"
if [[ "$NETWORK_MODE" == "tailscale" ]]; then
  confirm_phone_tailscale_ready
  ok "Phone Tailscale readiness confirmed."
else
  confirm_phone_local_ready
  ok "Phone local network readiness confirmed."
fi

BRIDGE_URL="$(setting BRIDGE_CONNECT_URL)"
BRIDGE_URL="${BRIDGE_URL:-http://$HOST:$(setting BRIDGE_PORT)}"

section "Summary"
rail_echo "Bridge mode: $NETWORK_MODE"
rail_echo "Bridge endpoint: $BRIDGE_URL"
rail_echo "Agents: $(describe_agents)"
rail_echo "Secure env: $SECURE_ENV_FILE"
if [[ "$FLOW" == "quickstart" ]]; then
  rail_echo "${DIM}Tip: re-run with Manual mode for full control at each step.${RESET}"
fi

section "Hatch"
if [[ "$AUTO_START" == "true" ]]; then
  rail_echo "Launching bridge in background..."
  echo ""
  node "$SCRIPT_DIR/start-bridge-secure.js" --background
else
  rail_echo "Auto-start disabled by --no-start."
  rail_echo "Skipping bridge launch."
fi

section "Next steps"
if [[ "$AUTO_START" == "true" ]]; then
  rail_echo "1) Open the mobile app and use onboarding to connect."
  rail_echo "Bridge URL: $BRIDGE_URL"
  rail_echo "Bridge token: $(setting BRIDGE_AUTH_TOKEN)"
  rail_echo "Bridge logs: $ROOT_DIR/.bridge.log"
  rail_echo "2) Stop the bridge later with: clawdex stop"
else
  rail_echo "1) Start the bridge in $ROOT_DIR with: $RERUN"
  rail_echo "2) Open the mobile app and use onboarding to connect (URL + token QR)."
fi
rail_blank
rail_echo "${DIM}You can rerun this anytime: $RERUN${RESET}"

section "Agents on this computer"
node "$PACKAGE_ROOT/bin/clawdex.js" agents list || true
