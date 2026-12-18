<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# F0a trial: the engine

Drives the bundled `llama-server` from Rust: start on a free port, wait until ready, stream a reply over the
OpenAI-style API, cancel it midway, stop cleanly, and never leave a stray process, even when the app is killed.
Also a memory-fit check that reads a GGUF header and says whether a model fits before loading it.
Results are in [ROADMAP.md → F0](../../ROADMAP.md#f0--trial).

```sh
./fetch.sh                                  # pinned llama.cpp b13368 + Qwen3-0.6B, both sha256-checked
cargo build --release                       # Rust in ~/.cargo/bin
M=~/.cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf
./target/release/f0a fit "$M" 8192          # fit check, no loading
./target/release/f0a chat "$M" "Hello"      # start, stream, stop
./target/release/f0a soak "$M" 50           # start → stream → cancel → reply → stop, 50 times
./target/release/f0a crash "$M" 10          # kill -9 the app mid-reply; the server must go too
./target/release/f0a guard-kill "$M"        # kill -9 the guard; the next start sweeps the orphan
./target/release/f0a measure "$M" 8192      # load for real and compare with the fit check
```

| Piece | File |
|---|---|
| Pinned build and model, with hashes | `engine.lock`, `fetch.sh` |
| Start / stream / cancel / stop | `src/engine.rs`, `src/http.rs` |
| Kills the server when the app dies (kqueue on the app's pid) | `src/bin/frazy-engine-guard.rs` |
| Memory-fit check | `src/fit.rs`, `src/gguf.rs`, `src/metal.rs` |
| Trial runner | `src/bin/f0a.rs` |

`vendor/` (the downloaded build) and model files are never committed.
