#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Puts together what the app carries besides its window, in app/stage/helpers/: frazy-hub, and the engine in engine/.
# `npx tauri build` copies it into the app. On Windows, run it in Git's shell (Git Bash).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$here/..
PATH="$HOME/.cargo/bin:$PATH"

"$root/engine/get.sh"
cargo build --release --locked --manifest-path "$root/Cargo.toml" -p frazy-hub --bin frazy-hub
exe=
case "$(uname -s)" in MINGW* | MSYS*) exe=.exe ;; esac
rm -rf "$here/stage"
mkdir -p "$here/stage/helpers"
cp "$root/target/release/frazy-hub$exe" "$here/stage/helpers/"
cp -R "$root/engine/stage" "$here/stage/helpers/engine"
echo "helpers: $here/stage/helpers"
