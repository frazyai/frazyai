#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Registers the trial app's hub as a real Login Item, checks how macOS runs it, and always removes it again.
# Run build.sh first. Uses a sandbox data folder only.
set -u
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
item="$here/build/Frazy Login Item Trial.app/Contents/MacOS/login-item-trial"
job="gui/$(id -u)/ai.frazy.trial.login-item.hub"
home="${TMPDIR%/}/frazy-login-item-trial/home"
c() { "$repo/target/release/frazy-hub-client" --data-folder "$home" "$@"; }
pid() { launchctl print "$job" 2>/dev/null | awk '/^\tpid = /{print $3}'; }
now() { perl -MTime::HiRes=time -e 'printf "%.2f", time'; }
since() { perl -e "printf '%.1f s', $(now) - $1"; }
until_ok() { local t; t=$(date +%s); until "$@" >/dev/null 2>&1; do [ $(($(date +%s) - t)) -lt 40 ] || { echo "TIMED OUT: $*"; return 1; }; sleep 0.1; done; }
answers() { c hello; }
gone() { [ -z "$(pid)" ]; }
replaced() { local p; p=$(pid); [ -n "$p" ] && [ "$p" != "$old" ] && c hello; }
no_engine() { ! kill -0 "$engine"; }
open_and_close_window() { # plays the app's window, then crashes it
  rm -f "$home/../window" # or the last window's output would pass for this one's
  # Not through c(): $! would be the function's subshell, and killing that leaves the client connected.
  "$repo/target/release/frazy-hub-client" --data-folder "$home" window > "$home/../window" & local w=$!
  until_ok grep -q open "$home/../window"; kill -9 $w; wait $w 2>/dev/null
  pgrep -qf "frazy-hub-client .* window" && echo "A WINDOW CLIENT IS STILL THERE"
}
cleanup() { "$item" unregister; until_ok gone; launchctl print "$job" >/dev/null 2>&1 && echo "STILL REGISTERED" || echo "launchd no longer knows the job"; }
trap cleanup EXIT
rm -rf "$home"; mkdir -p "$home"

echo "1. before: $("$item" status)"
t=$(now); echo "2. register: $("$item" register)"
until_ok answers || { launchctl print "$job" | grep -E "state|last exit|reason"; exit 1; }
echo "   hub answers after $(since "$t"), pid $(pid), parent $(ps -o ppid= -p "$(pid)" | tr -d ' ') (1 is launchd)"
launchctl print "$job" | grep -E "^\s(path|type|state|program|parent bundle identifier) = " | sed "s|$HOME|~|g"

c settings '{"keep_running": true}' >/dev/null; old=$(pid)
open_and_close_window
c new >/dev/null; echo "3. reply with no window open: $(c send 1 "Name one herb." | tail -1)"
sleep 7
[ "$(pid)" = "$old" ] && echo "4. keep_running on: still running, over 7 s after its window crashed"

engine=$(cat "$home/run/llama-server.pid"); t=$(now); kill -9 "$old"
until_ok replaced && echo "5. after kill -9 of the hub: macOS started a new one in $(since "$t"), chats kept: $(c chats | wc -l | tr -d ' ')"
until_ok no_engine && echo "   the old engine is gone"

c settings '{"keep_running": false}' >/dev/null; t=$(now); open_and_close_window
until_ok gone && echo "6. keep_running off: stopped by itself $(since "$t") after its window crashed"
sleep 12; gone && echo "   and macOS left it stopped (12 s later); status: $("$item" status)"

launchctl kickstart "$job"; until_ok answers
t=$(now); echo "7. unregister while running: $("$item" unregister)"
until_ok gone && echo "   hub gone in $(since "$t"), socket $([ -e "$home/hub.sock" ] && echo LEFT || echo removed)"
