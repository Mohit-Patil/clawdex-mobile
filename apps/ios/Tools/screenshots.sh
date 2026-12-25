#!/bin/bash
# Exports the pictures the UI tests attached: screenshots.sh <folder> <result bundle>...
# A picture keeps the name its test gave it. A result bundle that does not exist is skipped, because an earlier step failed.
set -euo pipefail

folder=$1
shift
mkdir -p "$folder"

for bundle in "$@"; do
  [ -d "$bundle" ] || continue
  raw=$(mktemp -d)
  xcrun xcresulttool export attachments --path "$bundle" --output-path "$raw"
  # "home-iphone-dark-large_0_<uuid>.png" is how Xcode writes the name "home-iphone-dark-large".
  jq -r '.[].attachments[] | [.exportedFileName, .suggestedHumanReadableName] | @tsv' "$raw/manifest.json" |
    while IFS=$'\t' read -r file name; do
      case $name in
        *.png) mv "$raw/$file" "$folder/$(sed -E 's/_[0-9]+_[0-9A-Fa-f-]{36}\.png$/.png/' <<< "$name")" ;;
      esac
    done
  rm -rf "$raw"
done
ls "$folder"
