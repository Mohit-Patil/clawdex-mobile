# shellcheck shell=bash
# How setup-wizard.sh talks to the person: a rail of sections, boxed notes and menus.

if [[ -t 1 ]] && command -v tput >/dev/null 2>&1 && [[ "$(tput colors 2>/dev/null || echo 0)" -ge 8 ]]; then
  BOLD="$(tput bold)"
  DIM="$(tput dim)"
  GREEN="$(tput setaf 2)"
  YELLOW="$(tput setaf 3)"
  BLUE="$(tput setaf 4)"
  RED="$(tput setaf 1)"
  RESET="$(tput sgr0)"
else
  BOLD=""
  DIM=""
  GREEN=""
  YELLOW=""
  BLUE=""
  RED=""
  RESET=""
fi

MENU_RESULT=""
# The options that are checked when menu_multiselect starts, separated by commas.
MENU_MULTI_PRESELECTED=""
declare -a MENU_MULTI_RESULT_ITEMS=()
SECTION_COUNT=0
RAIL_GLYPH="${DIM}│${RESET}"
RAIL_BRANCH="${DIM}├─${RESET}"
RAIL_CHILD="${DIM}│${RESET}"

rail_echo() { printf "%s %s\n" "$RAIL_GLYPH" "$1"; }
rail_blank() { printf "%s\n" "$RAIL_GLYPH"; }
info() { rail_echo "${BLUE}$*${RESET}"; }
warn() { rail_echo "${YELLOW}$*${RESET}"; }
ok() { rail_echo "${GREEN}$*${RESET}"; }
fail() { printf "%s ${RED}%s${RESET}\n" "$RAIL_GLYPH" "$*" >&2; }

section() {
  if (( SECTION_COUNT > 0 )); then
    rail_blank
  fi
  printf "%s %s ${GREEN}◆${RESET} ${BOLD}%s${RESET}\n" "$RAIL_GLYPH" "$RAIL_BRANCH" "$1"
  SECTION_COUNT=$((SECTION_COUNT + 1))
}

print_note_box() {
  local title="$1"
  local body="$2"
  local cols=100
  local width=76
  local inner_width=0
  local rule=""
  local line=""
  local prefix="$RAIL_GLYPH $RAIL_CHILD "

  if command -v tput >/dev/null 2>&1; then
    cols="$(tput cols 2>/dev/null || echo 100)"
  fi
  if (( width > cols - 10 )); then
    width=$((cols - 10))
  fi
  if (( width < 56 )); then
    width=56
  fi
  inner_width=$((width - 4))
  rule="$(printf '%*s' "$((width - 2))" '' | tr ' ' '-')"

  printf "%s %s ${BOLD}%s${RESET}\n" "$RAIL_GLYPH" "$RAIL_BRANCH" "$title"
  echo "${prefix}+$rule+"
  # Not from a process in the background: bash 3.2 gives up printing when one ends meanwhile.
  while IFS= read -r line; do
    printf "%s| %-*s |\n" "$prefix" "$inner_width" "$line"
  done <<<"$(fold -s -w "$inner_width" <<<"$body")"
  echo "${prefix}+$rule+"
}

abort_wizard() {
  echo ""
  fail "${1:-Aborted.}"
  exit 1
}

menu_select() {
  local prompt="$1"
  shift
  local -a options=("$@")
  local option_count="${#options[@]}"
  local selected=0
  local lines_to_render=$((option_count + 2))
  local i=0
  local key=""
  local key_rest=""
  local rail="$RAIL_GLYPH"
  local branch="$RAIL_BRANCH"
  local child="$RAIL_CHILD"

  tput civis >/dev/null 2>&1 || true

  while true; do
    printf "\r\033[2K%s\n" "$rail"
    printf "\r\033[2K%s %s %s\n" "$rail" "$branch" "$prompt"
    for ((i = 0; i < option_count; i++)); do
      if (( i == selected )); then
        printf "\r\033[2K%s %s ${GREEN}◆${RESET} %s\n" "$rail" "$child" "${options[$i]}"
      else
        printf "\r\033[2K%s %s ${DIM}◇${RESET} %s\n" "$rail" "$child" "${options[$i]}"
      fi
    done

    IFS= read -rsn1 key || abort_wizard

    if [[ "$key" == $'\x03' ]]; then
      abort_wizard
    fi

    if [[ "$key" == $'\x1b' ]]; then
      key_rest=""
      IFS= read -rsn2 key_rest || true
      key+="$key_rest"
    fi

    case "$key" in
      "")
        MENU_RESULT="${options[$selected]}"
        break
        ;;
      $'\x1b[A'|k|K)
        selected=$(((selected - 1 + option_count) % option_count))
        ;;
      $'\x1b[B'|j|J)
        selected=$(((selected + 1) % option_count))
        ;;
      q|Q)
        abort_wizard
        ;;
      *)
        ;;
    esac

    printf "\033[%dA" "$lines_to_render"
  done

  tput cnorm >/dev/null 2>&1 || true
  printf "\033[%dA" "$lines_to_render"
  for ((i = 0; i < lines_to_render; i++)); do
    printf "\r\033[2K\n"
  done
  printf "\033[%dA" "$lines_to_render"
  printf "\r\033[2K%s %s %s: %s\n" "$rail" "$branch" "$prompt" "$MENU_RESULT"
}

menu_multiselect() {
  local prompt="$1"
  shift
  local -a options=("$@")
  local option_count="${#options[@]}"
  local selected=0
  local lines_to_render=$((option_count + 3))
  local i=0
  local key=""
  local key_rest=""
  local rail="$RAIL_GLYPH"
  local branch="$RAIL_BRANCH"
  local child="$RAIL_CHILD"
  local help_text="${DIM}Space toggles. Enter continues.${RESET}"
  local summary=""
  local mark=""
  local selected_count=0
  local option=""
  local preselected=",${MENU_MULTI_PRESELECTED},"
  local -a checked=()

  for option in "${options[@]}"; do
    if [[ "$preselected" == *",$option,"* ]]; then
      checked+=(1)
    else
      checked+=(0)
    fi
  done

  tput civis >/dev/null 2>&1 || true

  while true; do
    printf "\r\033[2K%s\n" "$rail"
    printf "\r\033[2K%s %s %s\n" "$rail" "$branch" "$prompt"
    for ((i = 0; i < option_count; i++)); do
      if (( checked[i] == 1 )); then
        mark="[x]"
      else
        mark="[ ]"
      fi

      if (( i == selected )); then
        printf "\r\033[2K%s %s ${GREEN}%s${RESET} %s\n" "$rail" "$child" "$mark" "${options[$i]}"
      else
        printf "\r\033[2K%s %s ${DIM}%s${RESET} %s\n" "$rail" "$child" "$mark" "${options[$i]}"
      fi
    done
    printf "\r\033[2K%s %s %s\n" "$rail" "$child" "$help_text"

    IFS= read -rsn1 key || abort_wizard

    if [[ "$key" == $'\x03' ]]; then
      abort_wizard
    fi

    if [[ "$key" == $'\x1b' ]]; then
      key_rest=""
      IFS= read -rsn2 key_rest || true
      key+="$key_rest"
    fi

    case "$key" in
      "")
        selected_count=0
        for ((i = 0; i < option_count; i++)); do
          if (( checked[i] == 1 )); then
            selected_count=$((selected_count + 1))
          fi
        done
        if (( selected_count > 0 )); then
          break
        fi
        help_text="${YELLOW}Select at least one option. Space toggles. Enter continues.${RESET}"
        ;;
      " ")
        checked[selected]=$((1 - checked[selected]))
        help_text="${DIM}Space toggles. Enter continues.${RESET}"
        ;;
      $'\x1b[A'|k|K)
        selected=$(((selected - 1 + option_count) % option_count))
        ;;
      $'\x1b[B'|j|J)
        selected=$(((selected + 1) % option_count))
        ;;
      q|Q)
        abort_wizard
        ;;
      *)
        ;;
    esac

    printf "\033[%dA" "$lines_to_render"
  done

  MENU_MULTI_RESULT_ITEMS=()
  for ((i = 0; i < option_count; i++)); do
    if (( checked[i] == 1 )); then
      MENU_MULTI_RESULT_ITEMS+=("${options[$i]}")
      summary="${summary:+$summary, }${options[$i]}"
    fi
  done

  tput cnorm >/dev/null 2>&1 || true
  printf "\033[%dA" "$lines_to_render"
  for ((i = 0; i < lines_to_render; i++)); do
    printf "\r\033[2K\n"
  done
  printf "\033[%dA" "$lines_to_render"
  printf "\r\033[2K%s %s %s: %s\n" "$rail" "$branch" "$prompt" "$summary"
}

confirm_prompt() {
  local prompt="$1"
  local default="${2:-N}"

  if [[ "$default" == "Y" ]]; then
    menu_select "$prompt" "Yes" "No"
  else
    menu_select "$prompt" "No" "Yes"
  fi

  [[ "$MENU_RESULT" == "Yes" ]]
}

press_enter_to_continue() {
  printf "%s Press Enter to continue..." "$RAIL_GLYPH"
  read -r
}
