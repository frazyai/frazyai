<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# F0c trial: ChatRecall's core in a Tauri window

Searches a **made-up** ChatRecall archive through `chatrecall-core`, pinned as a git dependency to
`v0.1.0-alpha.2` with its `serde` feature on. No Python is involved. The window only ever opens `$TMPDIR/frazy-f0c/home/chatrecall.db`
and refuses the real ChatRecall folder (`src-tauri/src/sandbox.rs`).

```sh
npm ci
npx tauri build --bundles app           # → src-tauri/target/release/bundle/macos/Frazy Recall Trial.app
cd src-tauri && cargo build --release --bin f0c
./target/release/f0c seed               # reset the sandbox and write the made-up chats
./target/release/f0c search "danube bike"
./target/release/f0c tool "danube bike" # what the model's recall_search tool returns
./target/release/f0c bench
./target/release/f0c guard              # the real folder and paths outside the sandbox are refused
```

A fresh sandbox is seeded automatically when the window opens. Results: [ROADMAP.md → F0](../../ROADMAP.md#f0--trial).
