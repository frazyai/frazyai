<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# 1b and 1c trials: the hub as a Login Item

Does macOS accept the hub as a background item (SMAppService), and does it run it the way the app needs? A tiny
signed app around the real `frazy-hub`, with its own identifier (`ai.frazy.trial.login-item`) and a sandbox data
folder. Results are in [ROADMAP.md → 1b and 1c](../../ROADMAP.md).

```sh
./build.sh    # builds and signs build/Frazy Login Item Trial.app; registers nothing
./try.sh      # registers it (it shows under Login Items), checks it, and always removes it again
```

And for 1c, an update of the app in place, the log-out signal, and a hub that can't start or keeps crashing:

```sh
./build.sh 0.0.1 build && ./build.sh 0.0.2 build/next
./try-update.sh
```

Needs an Apple Development identity in the keychain, and the engine and model from `trials/engine` (`stage.sh`).
