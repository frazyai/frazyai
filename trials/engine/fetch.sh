#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Downloads the pinned llama.cpp build into vendor/ and the test model into $FRAZY_MODELS,
# refusing anything whose sha256 does not match engine.lock.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
. "$here/engine.lock"
models=${FRAZY_MODELS:-$HOME/.cache/frazy-trials/models}

check() { # file expected-sha
  got=$(shasum -a 256 "$1" | cut -d' ' -f1)
  [ "$got" = "$2" ] || { echo "sha256 mismatch for $1: $got" >&2; rm -f "$1"; exit 1; }
}

vendor="$here/vendor/$LLAMA_TAG"
if [ ! -x "$vendor/llama-server" ]; then
  tmp=$(mktemp -d)
  curl -fL --proto '=https' -o "$tmp/$LLAMA_ASSET" "$LLAMA_URL"
  check "$tmp/$LLAMA_ASSET" "$LLAMA_SHA256"
  mkdir -p "$tmp/x" "$vendor"
  tar -xzf "$tmp/$LLAMA_ASSET" -C "$tmp/x"
  # The tarball holds one top-level folder (build/bin or llama-<tag>); flatten it.
  src=$(dirname "$(find "$tmp/x" -name llama-server -type f | head -1)")
  cp -R "$src/." "$vendor/"
  rm -rf "$tmp"
fi
echo "llama-server: $vendor/llama-server"

mkdir -p "$models"
if [ ! -f "$models/$MODEL_FILE" ]; then
  curl -fL --proto '=https' -o "$models/$MODEL_FILE.part" "$MODEL_URL"
  check "$models/$MODEL_FILE.part" "$MODEL_SHA256"
  mv "$models/$MODEL_FILE.part" "$models/$MODEL_FILE"
fi
echo "model: $models/$MODEL_FILE"
