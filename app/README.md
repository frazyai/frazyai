<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# The app

Frazy's window ([ROADMAP → Step 3](../ROADMAP.md)): Tauri 2, with the screens in Svelte and TypeScript. It starts
the hub and the engine, and is where you chat: saved chats, and private ones that are never written to disk.

```sh
cd app
npm ci --ignore-scripts     # once: the screens' building blocks
./stage.sh                  # after a change to the hub or the engine: puts both in stage/helpers/
npx tauri build             # → ../target/release/bundle/macos/Frazy.app (on Linux and Windows add --no-bundle)
npx tauri dev               # or: a development build that follows changes to src/ while it runs
```

On Linux it needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-dev`); on Windows, run `stage.sh` in Git's shell.

**A release build uses the real data folder** (`~/Library/Application Support/Frazy` on macOS), a development build a
sandbox. To try a release build on a sandbox, with the test model (`engine/get.sh model`):

```sh
open -n ../target/release/bundle/macos/Frazy.app --env FRAZY_HOME=/tmp/frazy-try \
  --env FRAZY_MODEL="$HOME/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf"
```

**What is where**

| | |
|---|---|
| `src/App.svelte` | the page: `ChatList.svelte` beside `Conversation.svelte` |
| `src/chats.svelte.ts` | what the page knows and does: the chats, the open one, the reply being written |
| `src/hub.ts` | everything the page can ask the app for |
| `src/markdown.ts`, `Reply.svelte` | a reply's formatting. It never becomes HTML, and links and pictures stay text |
| `src-tauri/src/chats.rs` | the chat commands, passed on to the hub |
| `src-tauri/src/connection.rs` | starts or finds the hub through its `Launcher`, stays connected, and answers the page |
| `src-tauri/src/helpers.rs` | where the hub and the engine are: `Contents/Helpers` on macOS, the app's resources elsewhere |
| `stage.sh` | puts those two together for the bundle |

**How it ends:** the app only holds a connection to the hub open. However the app ends, the system closes that
connection; 5 seconds later the hub stops the engine and itself (30 seconds if the app was gone before it had connected).

**What the page may do:** talk to the app, and nothing else. Its content security policy allows no other address, and
its web view keeps nothing on disk.

**Tests:** `npm test` (the page's logic and the formatting), `cargo test -p frazy-app`, and with a built app (it opens windows for about half a minute):

```sh
cargo test -p frazy-app --test opens -- --ignored --nocapture
```

`.github/workflows/app.yml` builds the app and runs them all on macOS, Linux and Windows.
