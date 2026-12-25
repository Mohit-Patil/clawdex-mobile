#!/usr/bin/env bash
set -euo pipefail

# Stops the bridge of the current folder, and in a checkout also Expo and the old TypeScript bridge.
# Everything else on this computer keeps running: bridges of other folders or on other ports, and
# agents that somebody uses in a terminal.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -L)"
ROOT_DIR="${CLAWDEX_WORKSPACE_ROOT:-${INIT_CWD:-$(pwd -L)}}"
ENV_FILE="$ROOT_DIR/.env.secure"
PID_FILE="$ROOT_DIR/.bridge.pid"
SYSTEM="$(uname -s)"
FAILED="false"

PORT=""
if [[ -f "$ENV_FILE" ]]; then
  PORT="$(node "$SCRIPT_DIR/bridge-env.js" list "$ENV_FILE" | sed -n 's/^BRIDGE_PORT=//p')"
  PORT="${PORT:-8787}"
fi

# What this script has to know about processes is in /proc on Linux, where a small system has no ps or
# one with other options. macOS has no /proc, but always ps and lsof. Without -ww, ps cuts its lines
# at the width of the terminal.

# Prints the ids of all processes of the bridge program.
find_bridges() {
  if [[ "$SYSTEM" == "Darwin" ]]; then
    ps -axww -o pid= -o comm= | sed -n 's|^ *\([0-9]*\) \(.*/\)\{0,1\}codex-rust-bridge$|\1|p'
  else
    # The file has only the first 15 letters of the name.
    grep -lsx codex-rust-brid /proc/[0-9]*/comm | tr -dc '0-9\n'
  fi
}

# Prints one line "<pid> <command line>" for every process.
list_commands() {
  local process=""
  if [[ "$SYSTEM" == "Darwin" ]]; then
    ps -axww -o pid= -o args=
  else
    for process in /proc/[0-9]*; do
      echo "${process#/proc/} $(tr '\0\n' '  ' <"$process/cmdline")"
    done 2>/dev/null # Some end meanwhile.
  fi
}

# False also for a process that has ended while its parent has not collected it: a zombie (Z).
is_running() {
  local state=""
  if [[ "$SYSTEM" == "Darwin" ]]; then
    state="$(ps -o stat= -p "$1")" && [[ "$state" != *Z* ]]
  else
    grep -qs '^State:[[:space:]]*[^Z[:space:]]' "/proc/$1/status"
  fi
}

# Prints the folder that a process runs in. Says nothing about processes of other users.
folder_of() {
  if [[ "$SYSTEM" == "Darwin" ]]; then
    # lsof writes unusual characters as escape sequences.
    printf '%b' "$(lsof -a -p "$1" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')"
  else
    readlink "/proc/$1/cwd" 2>/dev/null || true
  fi
}

# True when a process runs in a folder. On Linux the path alone does not tell that: another folder can
# have the same one in a container.
runs_in() {
  local folder="/proc/$1/cwd"
  if [[ "$SYSTEM" == "Darwin" ]]; then
    folder="$(folder_of "$1")"
  fi
  [[ "$folder" -ef "$2" ]]
}

# Prints the ports that a bridge serves, one per line, or nothing when that cannot be told.
ports_of() {
  local port=""
  if [[ "$SYSTEM" == "Darwin" ]]; then
    lsof -a -nP -p "$1" -iTCP -sTCP:LISTEN -Fn 2>/dev/null | sed -n 's/^n.*://p'
  elif [[ -r "/proc/$1/environ" ]]; then
    port="$(tr '\0' '\n' <"/proc/$1/environ" | sed -n 's/^BRIDGE_PORT=//p')"
    echo "${port:-8787}"
  fi
}

# Prints the ids of the Node programs that run in a folder and whose command line matches a pattern.
find_node_programs() {
  local folder="$1" pattern="(^|/)node .*$2" pid="" command=""
  list_commands | while read -r pid command; do
    if [[ "$command" =~ $pattern ]] && runs_in "$pid" "$folder"; then
      echo "$pid"
    fi
  done
}

# True for a bridge that runs in this folder, unless it serves another port than the one in
# .env.secure. The port does not matter for the one that the launcher has written down: the file can
# have been edited since.
is_our_bridge() {
  local pid="$1" folder="$2" launched="" ports=""
  launched="$(cat "$PID_FILE" 2>/dev/null || true)"
  if [[ -z "$folder" ]]; then
    [[ "$pid" == "$launched" ]]
    return
  fi
  if ! runs_in "$pid" "$ROOT_DIR" && ! runs_in "$pid" "$ROOT_DIR/services/rust-bridge"; then
    return 1
  fi
  ports="$(ports_of "$pid")"
  [[ "$pid" == "$launched" || -z "$PORT" || -z "$ports" ]] || grep -qx "$PORT" <<<"$ports"
}

# Sends a signal, if one is given, to the processes that still run. Succeeds as soon as all have
# ended and fails when some still run after the given number of seconds.
end_within() {
  local seconds="$1" signal="$2" pids="$3" running="" pid="" turn=0
  while true; do
    running=""
    for pid in $pids; do
      if is_running "$pid"; then
        running="$running $pid"
      fi
    done
    if [[ -z "$running" ]]; then
      return 0
    fi
    if (( turn == 0 )) && [[ -n "$signal" ]]; then
      # shellcheck disable=SC2086 # several ids
      kill -s "$signal" $running 2>/dev/null || true
    fi
    if (( turn == seconds * 5 )); then
      return 1
    fi
    turn=$((turn + 1))
    sleep 0.2
  done
}

# The bridge needs up to 8 seconds to stop its agents, and a second signal makes it kill them at
# once.
stop_processes() {
  local name="$1" first_signal="$2" pids="$3"
  if [[ -z "$pids" ]]; then
    return 0
  fi
  echo "Stopping $name ($(echo "$pids" | tr '\n' ' ' | sed 's/ *$//'))..."
  if end_within 9 "$first_signal" "$pids" || end_within 1 TERM "$pids"; then
    echo "Stopped."
  elif end_within 1 KILL "$pids"; then
    echo "It did not stop by itself and was killed."
  else
    echo "error: $name could not be stopped. Does it belong to another user?" >&2
    FAILED="true"
  fi
}

echo "Stopping Clawdex services for project: $ROOT_DIR"

BRIDGES=""
OTHERS=""
for pid in $(find_bridges); do
  folder="$(folder_of "$pid")"
  if is_our_bridge "$pid" "$folder"; then
    BRIDGES="$BRIDGES$pid"$'\n'
  elif [[ -n "$folder" ]]; then
    OTHERS="$OTHERS  $pid in $folder"$'\n'
  fi
done

if [[ -z "$BRIDGES" ]]; then
  echo "No bridge runs for this folder."
fi
FIRST_SIGNAL="INT"
LAUNCHD_JOB="gui/$(id -u)/clawdex.bridge.$PORT"
if [[ -n "$BRIDGES" && -n "$PORT" ]] && launchctl print "$LAUNCHD_JOB" >/dev/null 2>&1; then
  # launchd would start the bridge again. It sends the first signal itself.
  echo "Stopping launchd job: $LAUNCHD_JOB"
  launchctl bootout "$LAUNCHD_JOB" >/dev/null 2>&1 || true
  FIRST_SIGNAL=""
fi
stop_processes "the bridge" "$FIRST_SIGNAL" "$BRIDGES"
if [[ -n "$OTHERS" ]]; then
  echo "Bridges of other folders or ports keep running:"
  printf '%s' "$OTHERS"
fi

if [[ -d "$ROOT_DIR/apps/mobile" ]]; then
  stop_processes "Expo" TERM "$(find_node_programs "$ROOT_DIR/apps/mobile" '/node_modules/\.bin/expo start')"
  stop_processes "the TypeScript bridge" TERM \
    "$(find_node_programs "$ROOT_DIR/services/mac-bridge" '(src/index\.ts|dist/index\.js)')"
fi

if [[ "$FAILED" == "true" ]]; then
  exit 1
fi
rm -f "$PID_FILE"
echo "Done."
