#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# 1c: an app update, a log-out signal, a hub that can't start and one that keeps crashing, with the hub run by macOS
# as a real Login Item. Always removes it again. First: ./build.sh 0.0.1 build && ./build.sh 0.0.2 build/next
set -u
here=$(cd "$(dirname "$0")" && pwd)
app="$here/build/Frazy Login Item Trial.app"
item="$app/Contents/MacOS/login-item-trial"
job="gui/$(id -u)/ai.frazy.trial.login-item.hub"
home="${TMPDIR%/}/frazy-login-item-trial/home"
new="$here/build/next/frazy-hub-client"
c() { "$new" --data-folder "$home" "$@"; }
info() { launchctl print "$job" 2>/dev/null | awk -v k="$1" '$0 ~ "^\t"k" = " {sub(/.* = /,""); print; exit}'; }
pid() { info pid; }
until_ok() { local t; t=$(date +%s); until "$@" >/dev/null 2>&1; do [ $(($(date +%s) - t)) -lt 60 ] || { echo "TIMED OUT: $*"; exit 1; }; sleep 0.05; done; }
says() { grep -q "$1" "$home/../app"; }
gone() { [ -z "$(pid)" ]; }
back_or_given_up() { [ -s "$home/run/problem.txt" ] && gone || { [ -n "$(pid)" ] && [ "$(pid)" != "$old" ] && c hello; }; }
start_reply() { # in a new chat; returns once it's being written
  c new > /dev/null; n=$((n + 1)); : > "$home/../reply"
  c send $n "Write a very long, detailed guide to growing herbs." > "$home/../reply" 2>&1 &
  until_ok test -s "$home/../reply"
}
saved() { c show $n | awk '/^\[assistant\]/{a=1} a{print}' | wc -c | tr -d ' '; }
cleanup() {
  kill "${window:-}" 2>/dev/null; "$item" unregister; until_ok gone
  launchctl print "$job" >/dev/null 2>&1 && echo "STILL REGISTERED" || echo "launchd no longer knows the job"
}
trap 'trap - EXIT; cleanup' EXIT
rm -rf "$home"; mkdir -p "$home"; n=0

echo "1. register: $("$item" register)"; until_ok c hello
c settings '{"keep_running": true}' > /dev/null
echo "   hub $(c hello | awk -F'"' '/version/{print $4}'), pid $(pid)"
start_reply; old=$(pid)
rm -rf "$app"; mv "$here/build/next/Frazy Login Item Trial.app" "$app" # as an updater would
"$new" --data-folder "$home" app "$job" > "$home/../app" 2>&1 & window=$!
until_ok says . ; says connected || { cat "$home/../app"; exit 1; }; echo "2. updated app, mid-reply: $(tail -1 "$home/../app"); pid $(pid), run by launchd: $(ps -o ppid= -p "$(pid)" | tr -d ' ')"
echo "   item: $("$item" status); the cut reply is saved: $(saved) bytes"

old=$(pid); kill -9 "$old"; until_ok says lost
until_ok eval 'tail -1 "$home/../app" | grep -q connected'
echo "3. kill -9 of the hub, window open: $(tail -2 "$home/../app" | paste -sd, -); pid $(pid)"
kill $window; wait $window 2>/dev/null

start_reply; launchctl kill SIGTERM "$job"; until_ok gone
echo "4. log-out signal mid-reply: last exit code $(info 'last exit code'), draft $([ -e "$home/run/reply.draft" ] && echo LEFT || echo none)"
mv "$home/settings.json" "$home/../ok.json"; echo "{oops" > "$home/settings.json"
echo "5. damaged settings: $(c app "$job" | cut -c1-30)...$(c app "$job" | grep -o 'is damaged.*' | cut -c1-40)"
until_ok gone; echo "   last exit code $(info 'last exit code')"
mv "$home/../ok.json" "$home/settings.json"
launchctl kickstart "$job"; until_ok c hello; echo "   fixed: the hub is back, the reply from step 4 is saved: $(saved) bytes"

crashes=0
while [ ! -s "$home/run/problem.txt" ] && [ $crashes -lt 9 ]; do
  old=$(pid); kill -9 "$old"; crashes=$((crashes + 1)); until_ok back_or_given_up
done
runs=$(info runs); echo "6. $crashes crashes in a row: $(cat "$home/run/problem.txt")"
sleep 12; gone && [ "$(info runs)" = "$runs" ] && echo "   macOS hasn't started it again 12 s later"
launchctl kickstart "$job"; until_ok c hello && echo "   opening the app does: $(c chats | wc -l | tr -d ' ') chats there"
grep -il "herbs" "$home"/run/* || echo "7. no chat text in $(ls "$home/run" | paste -sd' ' -)"
