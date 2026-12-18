#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Every source file must carry the AGPL SPDX tag within its first three lines.
set -eu
cd "$(dirname "$0")/.."
tag="SPDX-License-Identifier: AGPL-3.0-only"
missing=$(git ls-files --cached --others --exclude-standard \
  '*.rs' '*.swift' '*.ts' '*.tsx' '*.js' '*.jsx' '*.mjs' '*.vue' '*.svelte' \
  '*.py' '*.sh' '*.kt' '*.c' '*.h' '*.m' |
  while IFS= read -r f; do
    head -n 3 "$f" | grep -q "$tag" || echo "$f"
  done)
if [ -n "$missing" ]; then
  echo "Add '$tag' (in a comment) to the first three lines of:"
  echo "$missing"
  exit 1
fi
grep -q "GNU AFFERO GENERAL PUBLIC LICENSE" LICENSE
grep -q "Version 3, 19 November 2007" LICENSE
grep -q "AGPL-3.0-only" NOTICE
echo "License tags OK"
