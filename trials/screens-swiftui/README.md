<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# F0b trial: the chat window in SwiftUI

The same window as `../screens-tauri`, natively: SwiftUI on the Mac, with the F0a engine (`../engine`,
through its shared `session` module) called through **UniFFI**. `core/` is the Rust side (a static
library plus the `uniffi-bindgen` tool, so nothing is installed globally); `App/` is the Swift side.
`build.sh` builds the `.app` with `swiftc`, without an Xcode project.

```sh
./build.sh                              # → build/Frazy SwiftUI Trial.app
```

The model is `~/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf` (from `../engine/fetch.sh`) unless
`FRAZY_MODEL` says otherwise. Results and the comparison with Tauri: [ROADMAP.md → F0](../../ROADMAP.md#f0--trial).
