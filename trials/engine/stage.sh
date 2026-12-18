#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Builds the minimal engine folder an app bundles: llama-server, the dylibs it loads (under the
# names it asks for, so no symlinks are needed) and frazy-engine-guard. Output: vendor/stage/engine/
set -eu
here=$(cd "$(dirname "$0")" && pwd)
. "$here/engine.lock"
"$here/fetch.sh" >/dev/null
src="$here/vendor/$LLAMA_TAG"
out="$here/vendor/stage/engine"
rm -rf "$out" && mkdir -p "$out"
cp "$src/llama-server" "$out/"
# Every @rpath library llama-server needs, directly or through its libraries.
need=$(otool -L "$src/llama-server" "$src/libllama-server-impl.dylib" | awk '/@rpath/{sub("@rpath/","",$1); print $1}' | sort -u)
for lib in $need; do
  cp -L "$src/$lib" "$out/$lib"
done
PATH="$HOME/.cargo/bin:$PATH" cargo build --release --manifest-path "$here/Cargo.toml" --bin frazy-engine-guard -q
cp "$here/target/release/frazy-engine-guard" "$out/"
cp "$src/LICENSE" "$out/LICENSE-llama.cpp"
# Check it runs from there.
"$out/llama-server" --version 2>&1 | grep -q "build ${LLAMA_TAG#b}" || { echo "staged llama-server does not run" >&2; exit 1; }
du -sh "$out" | awk '{print "staged engine: " $1}'
ls "$out"
