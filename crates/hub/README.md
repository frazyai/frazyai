<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# frazy-hub

The app's backend ([ROADMAP → Step 1](../../ROADMAP.md)). One process owns the archive (through ChatRecall's core)
and the model engine (`crates/engine`, the bundled `llama-server`), and answers the app on a socket file that only
the user's account can open (on Windows, a named pipe; see below). It runs on macOS, Windows and Linux. The app's
window will be its client; so will the phone, in Step 4.

```sh
engine/get.sh                               # once: the pinned llama-server + frazy-engine-guard
engine/get.sh model                         # once: the test model (Qwen3-0.6B, 610 MB)
cargo build --release
target/release/frazy-hub --engine-dir engine/stage \
  --model ~/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf &
target/release/frazy-hub-client hello
target/release/frazy-hub-client new
target/release/frazy-hub-client send 1 "Name two herbs that grow on a windowsill."
target/release/frazy-hub-client search herbs
target/release/frazy-hub-client rename 1 "Windowsill herbs"
target/release/frazy-hub-client delete 1
target/release/frazy-hub-client private     # a private chat; then private-send ID TEXT and private-close ID
kill %1                                     # SIGTERM: stops the engine, removes the socket
```

**Where the data goes:** `--data-folder`, else `FRAZY_HOME`, else a sandbox (`$TMPDIR/frazy-dev/home`) in a
development build. In a release build: `~/Library/Application Support/Frazy` on macOS, `~/.local/share/frazy` (or
`$XDG_DATA_HOME/frazy`) on Linux, `%LOCALAPPDATA%\Frazy` on Windows. ChatRecall's own data folder (its
default one and the one its settings file names) is always refused. The folder holds `chatrecall.db`, `hub.sock`
(mode 0600), `hub.lock` (one hub per folder) and `run/` (the engine's pidfile and log).

**When it stops, and when the engine unloads:** the app holds `GET /v1/window` open while its window is. When the last
window closes or crashes, the hub stops 5 seconds later, unless the `keep_running` setting is on (off by default).
Started by hand, as above, it stays until SIGTERM or until a window has come and gone. The engine unloads after
`engine_idle_minutes` without a reply (10 by default, `null` for never) and starts again with the next one. To try it:
`frazy-hub-client window`, `frazy-hub-client engine` and `frazy-hub-client settings '{"engine_idle_minutes": 1}'`.
The settings live in `settings.json` in the data folder.

**Crashes, updates and the app's side:** the app uses `Launcher` (`src/launcher.rs`), which finds or starts the hub,
replaces an older one, and connects again after a crash; `frazy-hub-client app -- HUB ARGS` plays that app. A reply cut
off by a crash is kept in `run/reply.draft` and saved by the next hub. `frazy-hub` exits 0 after a normal stop, 1 if it
can't start (the reason is in `run/problem.txt`) and 3 if another hub has the folder; with `--login-item` always 0, so
that macOS restarts it only after a crash. `run/hub.log` is its log.

**Private chats** (`src/private.rs`) are held in the hub's memory and nowhere else: not in the archive, not in
`run/reply.draft`, and not in the log, which doesn't even say that there was one. They are gone when closed, when the
last window closes (also with `keep_running` on), and when the hub stops or crashes. Two limits, as with a private
browser window: `llama-server` can keep the last chats it read in its own memory until it unloads, and the system can
move any program's memory to its swap file.

**Looking things up** (`src/recall.rs`): in a saved chat the model gets two of ChatRecall's tools, search and opening one
chat, and the hub runs them, at most four for a reply. After a search it tells the model which of the best matches is the
newest, because people change their minds, and after opening a chat, which others there are. The chat being written in is left out, and so are replies that
looked something up themselves (they only repeat other chats). A reply's metadata keeps the tools' names (`tools_used`)
and the chats that came up (`frazy.opened`, `frazy.found`), never what they said. The app hears a `looking` event for
each lookup. `GET /v1/chats/{id}/used` says which chats have replies that used a chat: deleting it leaves those replies
as they are, and the app says so first. A private chat looks nothing up.

**Long chats** (`src/room.rs`): the context is 8,192 tokens (`--ctx`), with 1,024 kept for the reply (`--max-tokens`). When
a chat has outgrown it, the model no longer gets the oldest messages; the saved chat stays whole. The cut then stays where
it is for a few messages, because the engine has to read everything again when the beginning changes.

**Renaming** is for Frazy's own chats; an imported one keeps its name, which the next import would bring back. A renamed
chat keeps its place in the list. ChatRecall's marker works here too: a title that starts with 🕶 or contains
`[incognito]` keeps a saved chat out of recall.

**API v1** is listed at the top of `src/hub.rs`. Every request but `GET /v1/hello` and `POST /v1/hub/stop` carries `Frazy-Api: 1`; a
different version is refused (426) so an app and a hub of different versions never half-work together. Replies
stream as Server-Sent Events. Only the user's own processes are answered (the socket's mode, plus a peer check).
Logs hold the method, path and status only, never a search or chat text.

**On Windows** `hub.sock` is a small private file that holds the random name of the hub's named pipe. The pipe lets in
only the user's account, from the same computer, and each end checks whose the other is. There is no
`frazy-engine-guard`: Windows itself ends `llama-server` with the hub (a job object).

**Tests:** `cargo test` runs the API end to end with a stand-in engine. With the real engine and model:

```sh
cargo test -p frazy-hub --test real_engine -- --ignored
```
