#!/bin/bash
# Builds Clawdex as the App Store gets it and checks what came out.
# usage: Tools/release.sh           needs no Apple account
#        Tools/release.sh upload    then signs the build and sends it to TestFlight
# Signs with the Apple account that is signed in to Xcode. A machine without one, like GitHub's, needs a team key of
# App Store Connect with the role Admin: ASC_KEY_FILE (path of the .p8 file), ASC_KEY_ID and ASC_ISSUER_ID.
set -euo pipefail
cd "$(dirname "$0")/.."

team=4NWUS8362L
bundle=com.mohitpatil973.clawdexmobile
# The time in UTC: always above every earlier build, so App Store Connect never refuses it as too old.
build=$(date -u +%Y%m%d).$((10#$(date -u +%H%M)))
out=$PWD/build/release
archive=$out/Clawdex.xcarchive

# expect <what> <value> <wanted value>
expect() {
  if [ "$2" != "$3" ]; then
    echo "error: $1 is \"$2\", expected \"$3\"" >&2
    exit 1
  fi
  echo "$1: $2"
}
value() { /usr/libexec/PlistBuddy -c "Print :$2" "$1" 2>/dev/null || echo missing; }
entitlements() { codesign -d --entitlements - --xml "$1" 2>/dev/null > "$out/entitlements.plist"; }

rm -rf "$out"
mkdir -p "$out"

# An ad hoc signature needs no certificate. It is there because the export takes the entitlements from it.
xcodebuild -quiet archive -project Clawdex.xcodeproj -scheme Clawdex -configuration Release \
  -destination 'generic/platform=iOS' -archivePath "$archive" -derivedDataPath build \
  -clonedSourcePackagesDirPath build/SourcePackages \
  -skipPackagePluginValidation -skipMacroValidation -disableAutomaticPackageResolution \
  CURRENT_PROJECT_VERSION="$build" COMPILER_INDEX_STORE_ENABLE=NO \
  CODE_SIGN_IDENTITY=- AD_HOC_CODE_SIGNING_ALLOWED=YES PROVISIONING_PROFILE_REQUIRED=NO PROVISIONING_PROFILE_SUPPORTED=NO

app=$archive/Products/Applications/Clawdex.app
entitlements "$app"
expect "Bundle id" "$(value "$app/Info.plist" CFBundleIdentifier)" "$bundle"
expect "Build" "$(value "$app/Info.plist" CFBundleVersion)" "$build"
expect "Push in the archive" "$(value "$out/entitlements.plist" aps-environment)" development
[ -f "$app/PrivacyInfo.xcprivacy" ] || { echo "error: the privacy manifest is missing" >&2; exit 1; }
echo "Version: $(value "$app/Info.plist" CFBundleShortVersionString), $(du -sh "$app" | cut -f1) unpacked"
[ "${1:-}" = upload ] || exit 0

case $(sw_vers -buildVersion) in
  *[a-z]) echo "warning: this Mac runs a beta of macOS, and the App Store may refuse what it builds. The workflow does not." ;;
esac

key=()
if [ -n "${ASC_KEY_FILE:-}" ]; then
  key=(-authenticationKeyPath "$ASC_KEY_FILE" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
fi

# export_to <export: a file on this machine, upload: App Store Connect>
export_to() {
  cat > "$out/options.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>$1</string>
  <key>teamID</key><string>$team</string>
  <key>signingStyle</key><string>automatic</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST
  xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/$1" -exportOptionsPlist "$out/options.plist" \
    -allowProvisioningUpdates ${key[@]+"${key[@]}"}
}

# Looks at the signed file before anything leaves this machine.
export_to export
unzip -q "$out"/export/*.ipa -d "$out/ipa"
app=$out/ipa/Payload/Clawdex.app
entitlements "$app"
expect "Signed for" "$(value "$out/entitlements.plist" application-identifier)" "$team.$bundle"
expect "Push" "$(value "$out/entitlements.plist" aps-environment)" production
expect "Debugger may attach" "$(value "$out/entitlements.plist" get-task-allow | sed s/missing/false/)" false

export_to upload
echo "Build $build is on its way. It shows up in TestFlight after Apple has processed it."
