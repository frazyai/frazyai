#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Builds "build/Frazy Login Item Trial.app": main.swift, the hub in Contents/Helpers, and the launchd plist that
# SMAppService registers, and the matching client beside the app. `./build.sh 0.0.2 build/next` builds another
# version somewhere else, to try an update. Signed with the first Apple Development identity in the keychain. Registers nothing.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
id=ai.frazy.trial.login-item
home=${FRAZY_TRIAL_HOME:-"${TMPDIR%/}/frazy-login-item-trial/home"}
version=${1:-0.0.1}
out="$here/${2:-build}"
app="$out/Frazy Login Item Trial.app"
identity=$(security find-identity -v -p codesigning | awk '/Apple Development/ {print $2; exit}')
[ -n "$identity" ] || { echo "no Apple Development signing identity" >&2; exit 1; }

FRAZY_VERSION=$version PATH="$HOME/.cargo/bin:$PATH" cargo build -q --release --manifest-path "$repo/Cargo.toml" --bin frazy-hub --bin frazy-hub-client
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Library/LaunchAgents"
swiftc -O -o "$app/Contents/MacOS/login-item-trial" "$here/main.swift"
cp "$repo/target/release/frazy-hub" "$app/Contents/Helpers/"
cp "$repo/target/release/frazy-hub-client" "$out/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>Frazy Login Item Trial</string>
  <key>CFBundleExecutable</key><string>login-item-trial</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
# KeepAlive/SuccessfulExit false: macOS restarts a hub that crashed, not one that stopped by itself. With
# --login-item the hub also ends that way when starting it again can't help.
cat > "$app/Contents/Library/LaunchAgents/$id.hub.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$id.hub</string>
  <key>BundleProgram</key><string>Contents/Helpers/frazy-hub</string>
  <key>ProgramArguments</key><array>
    <string>frazy-hub</string>
    <string>--login-item</string>
    <string>--data-folder</string><string>$home</string>
    <string>--engine-dir</string><string>$repo/trials/engine/vendor/stage/engine</string>
    <string>--model</string><string>$HOME/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf</string>
    <string>--max-tokens</string><string>1000</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict></plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist" "$app/Contents/Library/LaunchAgents/$id.hub.plist"
codesign --force --options runtime --timestamp=none -i "$id.hub" -s "$identity" "$app/Contents/Helpers/frazy-hub"
codesign --force --options runtime --timestamp=none -s "$identity" "$app"
codesign --verify --strict --deep "$app"
echo "built $app"
