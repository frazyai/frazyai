<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# The bundled engine

`engine.lock` names the llama.cpp build that Frazy bundles on each system, and a small model for tests, each with its
sha256. `get.sh` fetches them:

```sh
engine/get.sh          # engine/stage/: llama-server and what it loads, as the app bundles it
engine/get.sh model    # the test model, Qwen3-0.6B (610 MB), in ~/.cache/frazy-trials/models
cargo test -p frazy-hub --test real_engine -- --ignored --nocapture
```

| System | Build | Needs |
|---|---|---|
| macOS, Apple silicon | Metal | |
| Linux, x64 | Vulkan, else the processor | glibc 2.34 (from 2021), OpenSSL 3, `libgomp`; for a graphics card, its Vulkan driver |
| Windows, x64 | Vulkan, else the processor | Microsoft's Visual C++ runtime; for a graphics card, its driver |

`.github/workflows/real-engine.yml` runs that test on all three when the code or the engine changes.
