#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Builds "Frazy SwiftUI Trial.app": the Rust core (static library) + UniFFI Swift bindings + the
# SwiftUI sources, with the same staged engine folder as the Tauri trial. No Xcode project needed.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
"$here/../engine/stage.sh" >/dev/null
cargo build --release --manifest-path "$here/core/Cargo.toml" -q
rel="$here/core/target/release"
(cd "$here/core" && "$rel/uniffi-bindgen" generate --library "$rel/libfrazy_swift_core.dylib" --language swift --out-dir "$here/gen" >/dev/null)
# Link the static library (not the dylib): keep it alone in a folder.
mkdir -p "$here/build/lib" && cp "$rel/libfrazy_swift_core.a" "$here/build/lib/"
app="$here/build/Frazy SwiftUI Trial.app"
rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
swiftc -O -parse-as-library -swift-version 5 -target arm64-apple-macos14.0 \
  -module-name FrazySwiftUI \
  -I "$here/gen" -Xcc -fmodule-map-file="$here/gen/frazy_swift_coreFFI.modulemap" \
  "$here/gen/frazy_swift_core.swift" "$here"/App/*.swift \
  -L "$here/build/lib" -lfrazy_swift_core -framework Metal -lobjc -liconv \
  -Xlinker -dead_strip -o "$app/Contents/MacOS/FrazySwiftUI"
strip -x "$app/Contents/MacOS/FrazySwiftUI"
cp "$here/App/Info.plist" "$app/Contents/"
cp "$here/../screens-tauri/src-tauri/icons/icon.icns" "$app/Contents/Resources/icon.icns"
cp -R "$here/../engine/vendor/stage/engine" "$app/Contents/Resources/engine"
codesign --force --sign - "$app" >/dev/null 2>&1
du -sh "$app" | awk '{print "built: " $2 " " $3 " (" $1 ")"}'
