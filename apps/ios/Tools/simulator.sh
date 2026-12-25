#!/bin/bash
# Prints the id of the simulator with the newest iOS whose name starts with $1, for example "iPhone 17 Pro".
# An exact name wins over a longer one ("iPhone 17 Pro" over "iPhone 17 Pro Max").
set -euo pipefail

id=$(xcrun simctl list devices available --json | jq -r --arg name "$1" '
  [.devices | to_entries[] | select(.key | contains(".iOS-"))
    | (.key | [scan("[0-9]+") | tonumber]) as $version
    | .value[] | select(.name | startswith($name)) | {version: $version, exact: (.name == $name), udid}]
  | sort_by(.exact, .version) | last | .udid // empty')

if [ -z "$id" ]; then
  echo "No simulator named \"$1\". Available:" >&2
  xcrun simctl list devices available >&2
  exit 1
fi
echo "$id"
