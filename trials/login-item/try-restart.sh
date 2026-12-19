#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# 1d, the hub check: the hub as a real Login Item through a log-out and a restart.
#
#   ./try-restart.sh setup    builds and registers the trial app, checks it, and LEAVES it registered
#   (log out and in)          ./try-restart.sh check
#   (restart the Mac)         ./try-restart.sh check
#   ./try-restart.sh remove   unregisters it and deletes everything it made
#
# The sandbox is in build/restart, because the temp folder may not survive a restart.
set -u
here=$(cd "$(dirname "$0")" && pwd)
dir="$here/build/restart"; home="$dir/home"; notes="$dir/notes"
item="$here/build/Frazy Login Item Trial.app/Contents/MacOS/login-item-trial"
job="gui/$(id -u)/ai.frazy.trial.login-item.hub"
c() { "$here/build/frazy-hub-client" --data-folder "$home" "$@"; }
info() { launchctl print "$job" 2>/dev/null | awk -v k="$1" '$0 ~ "^\t"k" = " {sub(/.* = /,""); print; exit}'; }
until_ok() { local t; t=$(date +%s); until "$@" >/dev/null 2>&1; do [ $(($(date +%s) - t)) -lt "${limit:-30}" ] || { echo "TIMED OUT: $*"; return 1; }; sleep 0.2; done; }
memory() { footprint "$1" 2>/dev/null | sed -n 's/.*Footprint: \(.*\) (.*/\1/p' | head -1; }
state() { [ "$(c engine)" = "$1" ]; }
everything() { c chats; c chats | awk '{print $1}' | while read -r n; do c show "$n"; done; }
reply() { c send 1 "$1" | tail -1 | cut -c1-70; }
engines() { pgrep -f "$here/../engine/|/trials/engine/.*llama-server" | while read -r p; do ps -o comm= -p "$p" | grep -q "llama-server$" && echo "$p"; done; }
record() { everything > "$notes/chats"; echo "$(info pid) $(cat "$home/run/llama-server.pid" 2>/dev/null)" > "$notes/pids"; }

case "${1:-}" in
setup)
  rm -rf "$dir"; mkdir -p "$home" "$notes"
  FRAZY_TRIAL_HOME="$home" "$here/build.sh" 2>&1 | grep -v "replacing existing"
  echo "register: $("$item" register)"; until_ok c hello || exit 1
  c settings '{"keep_running": true, "engine_idle_minutes": 1}' > /dev/null
  "$here/build/frazy-hub-client" --data-folder "$home" window > "$notes/window" & w=$!
  until_ok grep -q open "$notes/window"; c new "Window herbs" > /dev/null
  kill -9 $w; wait $w 2>/dev/null
  echo "reply with the window closed: $(reply "Name one herb.")"
  echo "engine: $(c engine), $(memory "$(cat "$home/run/llama-server.pid")")"; t=$(date +%s)
  limit=90 until_ok state stopped && echo "engine unloaded after $(($(date +%s) - t)) s; llama-server processes left: $(engines | wc -l | tr -d ' ')"
  # Kept loaded from here on, so that the log-out meets a running engine.
  c settings '{"engine_idle_minutes": null}' > /dev/null
  echo "reply after unloading: $(reply "Name another one.")"
  record; echo "recorded: hub and engine pids $(cat "$notes/pids"), $(wc -l < "$notes/chats" | tr -d ' ') lines of chats"
  ;;
check)
  echo "now $(date '+%F %T'); Mac started $(date -r "$(sysctl -n kern.boottime | sed 's/.*{ sec = \([0-9]*\).*/\1/')" '+%F %T')"
  last | grep -E "console|reboot|shutdown" | head -5
  echo "item: $("$item" status); job: $(info state), pid $(info pid), last exit code $(info 'last exit code')"
  until_ok c hello || exit 1
  read -r hub engine < "$notes/pids"
  for p in $hub $engine; do
    # A pid can be given to another program after a restart, so look at the name too.
    if ps -o comm= -p "$p" | grep -qE "frazy-hub|llama-server"; then echo "OLD PROCESS STILL THERE: $p"; else echo "old process $p: gone"; fi
  done
  echo "engine before any message: $(c engine); llama-server processes: $(engines | paste -sd' ' -)"
  everything > "$notes/now"; cmp "$notes/chats" "$notes/now" && echo "chats: exactly as before, nothing lost or saved twice"
  p=$(info pid); echo "hub since it started: $(ps -o etime=,cputime= -p "$p" | awk '{print $1" running, "$2" of CPU"}'), $(memory "$p")"
  echo "reply: $(reply "And one more?")"; record
  echo "log:"; grep -vE "(GET|POST|PATCH|DELETE) " "$home/run/hub.log" | tail -8
  ls "$home/run"
  ;;
remove)
  "$item" unregister
  gone() { [ -z "$(info pid)" ]; }; until_ok gone
  launchctl print "$job" >/dev/null 2>&1 && echo "STILL REGISTERED" || echo "launchd no longer knows the job"
  { pgrep -fl "$here/build"; engines; } | grep . || echo "no processes left"
  rm -rf "$here/build"
  ;;
*) sed -n '3,11p' "$0" | cut -c3-; exit 2 ;;
esac
