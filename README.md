# Frazy

**A private AI chat app that remembers, on your own devices.** · [frazy.ai](https://frazy.ai)

Frazy runs local models on your computer (the Mac first, then Windows and Linux, and later your phone) and remembers your conversations, so a new chat can recall
an earlier one when you ask. Nothing leaves your devices: no cloud, no accounts, no telemetry.

Its memory is [ChatRecall](https://github.com/samfrazier/ChatRecall), the open-source memory engine: one private,
searchable archive of your chats, memory packages you approve, local incognito mode, and deletions that really erase.
Frazy adds the app around it: the screens, a built-in model engine (llama.cpp), a model manager, and later the phone
and syncing between your devices.

> **Status: early development (started December 2026).** Nothing to install yet. The hub (the archive and the model
> engine in the background) runs on macOS, Windows and Linux; the [app's window](app/README.md) is being built on it,
> for the Mac first. See the [roadmap](ROADMAP.md).

## Principles

- **100% local.** Models run on your device; chats and memory never leave your devices
- **Memory you control.** You can see, edit and delete what it remembers; deleted means erased everywhere
- **Recall when you ask.** The model looks things up with tools you can see, rather than having memory slipped in
- **No cloud, even across devices.** Devices pair directly, on your home network or a private link you set up

## License

Frazy is free software under the [GNU AGPL, version 3 only](LICENSE) (see [NOTICE](NOTICE)). Contributions are
welcome under the [contributor license agreement](CLA.md); see [CONTRIBUTING.md](CONTRIBUTING.md). The Frazy name and
logo are not covered by the license.
