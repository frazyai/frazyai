<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# 1b trial: the hub as a Login Item

Does macOS accept the hub as a background item (SMAppService), and does it run it the way the app needs? A tiny
signed app around the real `frazy-hub`, with its own identifier (`ai.frazy.trial.login-item`) and a sandbox data
folder. Results are in [ROADMAP.md → 1b](../../ROADMAP.md).

```sh
./build.sh    # builds and signs build/Frazy Login Item Trial.app; registers nothing
./try.sh      # registers it (it shows under Login Items), checks it, and always removes it again
```

Needs an Apple Development identity in the keychain, and the engine and model from `trials/engine` (`stage.sh`).
