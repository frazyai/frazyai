#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Gets what engine.lock names, for the system this runs on, and refuses anything whose sha256 differs.
#
#   engine/get.sh           the engine folder the app bundles, in engine/stage/: llama-server, the libraries it loads
#                           and, where the system needs one, frazy-engine-guard
#   engine/get.sh model     the small test model, in $FRAZY_MODELS (by default ~/.cache/frazy-trials/models)
#
# On Windows, run it in Git's shell (Git Bash).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
. "$here/engine.lock"

get() { # url file sha256
  if [ ! -f "$2" ]; then
    mkdir -p "$(dirname "$2")"
    curl -fL --retry 3 --proto '=https' -o "$2.part" "$1"
    if command -v sha256sum >/dev/null; then got=$(sha256sum <"$2.part"); else got=$(shasum -a 256 <"$2.part"); fi
    got=${got%% *}
    if [ "$got" != "$3" ]; then
      rm -f "$2.part"
      echo "sha256 mismatch for $1: $got" >&2
      exit 1
    fi
    mv "$2.part" "$2"
  fi
}

if [ "${1:-}" = model ]; then
  model="${FRAZY_MODELS:-$HOME/.cache/frazy-trials/models}/$MODEL_FILE"
  get "$MODEL_URL" "$model" "$MODEL_SHA256"
  echo "model: $model"
  exit
fi

# What llama-server loads, under the names it asks for. The others in the package belong to other programs.
tar=tar
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64)
    file=$MACOS_ARM64_FILE sha=$MACOS_ARM64_SHA256 guard=yes
    libs='lib*.1.dylib libllama-server-impl.dylib'
    ;;
  Linux-x86_64)
    file=$LINUX_X64_FILE sha=$LINUX_X64_SHA256 guard=yes
    libs='lib*.so.1 libllama-server-impl.so libggml-cpu-*.so libggml-vulkan.so'
    ;;
  MINGW*-x86_64 | MSYS*-x86_64)
    file=$WINDOWS_X64_FILE sha=$WINDOWS_X64_SHA256 guard=
    libs='ggml.dll ggml-base.dll ggml-cpu-*.dll ggml-vulkan.dll libomp.dll llama.dll llama-common.dll llama-server-impl.dll mtmd.dll LICENSE-LLVM-OpenMP'
    tar=$(cygpath "$SYSTEMROOT")/System32/tar.exe # Windows' own reads zip files, Git's doesn't
    ;;
  *)
    echo "no engine for $(uname -s) on $(uname -m) yet" >&2
    exit 1
    ;;
esac
get "$LLAMA_URL/$file" "$here/downloads/$file" "$sha"

rm -rf "$here/downloads/unpacked" "$here/stage"
mkdir -p "$here/downloads/unpacked" "$here/stage"
# From inside: a path like C:/… would look like another computer's to some versions of tar.
(cd "$here/downloads/unpacked" && "$tar" -xf "../$file")
server=$(find "$here/downloads/unpacked" -type f \( -name llama-server -o -name llama-server.exe \))
(cd "$(dirname "$server")" && cp -L "$(basename "$server")" $libs "$here/stage/")
rm -rf "$here/downloads/unpacked"
cp "$here/LICENSE-llama.cpp" "$here/stage/"
if [ "$guard" ]; then
  PATH="$HOME/.cargo/bin:$PATH" cargo build --release --manifest-path "$here/../Cargo.toml" -p frazy-engine --bin frazy-engine-guard -q
  cp "$here/../target/release/frazy-engine-guard" "$here/stage/"
fi

# Check that it runs from there, with nothing missing.
version=$("$here/stage/$(basename "$server")" --version 2>&1) || true
case "$version" in
  *"build ${LLAMA_TAG#b}"*) ;;
  *)
    echo "the staged llama-server doesn't run: $version" >&2
    exit 1
    ;;
esac
du -sh "$here/stage" | awk '{print "engine: " $2 " (" $1 ")"}'
