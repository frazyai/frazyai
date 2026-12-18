<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# F0b trial: the chat window in Tauri 2

A message list, an input box, a streamed reply and a Stop button, around the F0a engine
(`../engine`, through its shared `session` module). The Rust core is reached through Tauri commands;
the reply streams to the page through a `Channel`. Plain HTML/JS, no framework, no bundler.

```sh
../engine/stage.sh                      # the engine folder the app bundles (llama-server + dylibs + guard)
npm install                             # @tauri-apps/cli, locally
npx tauri build --bundles app           # → src-tauri/target/release/bundle/macos/Frazy Tauri Trial.app
```

The model is `~/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf` (from `../engine/fetch.sh`) unless
`FRAZY_MODEL` says otherwise. Results and the comparison with SwiftUI: [ROADMAP.md → F0](../../ROADMAP.md#f0--trial).
