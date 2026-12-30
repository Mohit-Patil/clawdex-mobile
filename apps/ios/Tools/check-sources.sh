#!/bin/bash
# Checks rules that compile everywhere but break on a Mac, on an older iPhone or at the App Store. Needs no Mac.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

sources=(Clawdex ClawdexTests ClawdexUITests Packages/ClawdexKit/Sources)
outside_platform=(Packages/ClawdexKit/Sources)
for path in Clawdex/*; do
  [ "$path" = Clawdex/Platform ] || outside_platform+=("$path")
done
broken=0

# forbid <what to do instead> <pattern> <folder>...
forbid() {
  local advice=$1 pattern=$2
  shift 2
  if grep -rnE --include='*.swift' "$pattern" "$@"; then
    echo "  -> $advice"
    broken=1
  fi
}

# The App Store refuses an upload that uses one of these without a reason in the privacy manifest.
needs_reason() {
  local category=NSPrivacyAccessedAPICategory$1 pattern=$2
  if grep -rqE --include='*.swift' "$pattern" "${sources[@]}" && ! grep -q "$category" Clawdex/PrivacyInfo.xcprivacy; then
    echo "The sources match /$pattern/, but Clawdex/PrivacyInfo.xcprivacy does not name $category."
    broken=1
  fi
}

needs_reason FileTimestamp 'contentModificationDate|creationDate|modificationDate'
needs_reason SystemBootTime 'systemUptime|mach_absolute_time'
needs_reason DiskSpace 'volumeAvailableCapacity|systemFreeSize'
needs_reason UserDefaults 'UserDefaults'

forbid 'Write "@State private var x = value". @State is a macro in Xcode 27, and it refuses the other forms.' \
  'State\((initialValue|wrappedValue):|: State<' "${sources[@]}"
forbid 'Write String(describing: error). debugDescription needs iOS 26.4 on coding errors.' \
  'error\.debugDescription' "${sources[@]}"
forbid 'Apple frameworks without a SwiftUI form belong in Clawdex/Platform.' \
  '^ *import (UIKit|AVFoundation|AVFAudio|ImageIO|LocalAuthentication|Network|PhotosUI|Security|StoreKit|UserNotifications|VisionKit)' \
  "${outside_platform[@]}"
forbid 'Call model.router.present(...). Every sheet goes through Router.sheets; the one .sheet is in Clawdex/App/RootView.swift.' \
  '\.(sheet|fullScreenCover)\(' $(find Clawdex -name '*.swift' ! -path Clawdex/App/RootView.swift)
forbid 'Leave the bar empty instead (see DockBar): this takes the keyboard inset away from the list above it.' \
  'ignoresSafeArea\(\.keyboard' "${sources[@]}"
forbid 'Write the method without nonisolated: UIKit aborts when a notification delegate method finishes off the main thread.' \
  'nonisolated[^)]*func userNotificationCenter' "${sources[@]}"
forbid 'Call BridgeSocket.ping(). sendPing is used in URLSessionSocket.swift alone, which resumes its caller once: the system calls the handler twice when the socket is cancelled.' \
  'sendPing' $(find "${sources[@]}" -name '*.swift' ! -path Packages/ClawdexKit/Sources/ClawdexWire/URLSessionSocket.swift)
forbid 'Scene tests set the text size with -UIPreferredContentSizeCategoryName, and a platform branch is #if canImport(...) alone.' \
  'ClawdexTextSize|StubGaps|LINUX_TYPECHECK' "${sources[@]}"
forbid 'Point to docs/plans/2026-12-25-ios-native-app-design.md or docs/ios-ui-spec.md: a comment must lead to a file in this repository.' \
  '[Ww]ork order|work-order' "${sources[@]}"

exit $broken
