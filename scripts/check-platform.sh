#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Frazy's hub runs on more than one system: code that depends on the system belongs in crates/platform. This looks for
# it in the other crates (their tests may have some).
set -eu
cd "$(dirname "$0")/.."
found=$(git ls-files --cached --others --exclude-standard 'crates/*/src/*.rs' | grep -v '^crates/platform/' |
  xargs awk '
    FNR == 1 { tests = 0 }
    /^#\[cfg\(test\)\]/ { tests = 1 }
    !tests && !/^ *\/\// && /libc::|windows_sys|std::os::(unix|linux|macos|fd|windows)|cfg!?\((unix|windows|target_os)|"\/dev\/|"\/proc\/|launchctl|systemctl/ {
      print FILENAME ":" FNR ": " $0
    }')
if [ -n "$found" ]; then
  echo "Move this into crates/platform:"
  echo "$found"
  exit 1
fi
echo "No system-specific code outside crates/platform"
