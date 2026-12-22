<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# The app

Frazy's window ([ROADMAP → Step 3](../ROADMAP.md)): Tauri 2, with the screens in Svelte and TypeScript. For now it
starts the hub and the engine and shows how they are; chatting comes with Step 3b.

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
| `src/` | the page: `App.svelte`, and `hub.ts` with everything it can ask for |
| `src-tauri/src/connection.rs` | starts or finds the hub through its `Launcher`, stays connected, and answers the page |
| `src-tauri/src/helpers.rs` | where the hub and the engine are: `Contents/Helpers` on macOS, the app's resources elsewhere |
| `stage.sh` | puts those two together for the bundle |

**How it ends:** the app only holds a connection to the hub open. However the app ends, the system closes that
connection; 5 seconds later the hub stops the engine and itself (30 seconds if the app was gone before it had connected).

**What the page may do:** talk to the app, and nothing else. Its content security policy allows no other address, and
its web view keeps nothing on disk.

**Tests:** `cargo test -p frazy-app`, and with a built app (it opens windows for about half a minute):

```sh
cargo test -p frazy-app --test opens -- --ignored --nocapture
```

`.github/workflows/app.yml` builds the app and runs both on macOS, Linux and Windows.
