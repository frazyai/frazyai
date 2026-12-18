# Contributing to Frazy

Thank you for helping. This guide explains how to contribute.

## Before you start

- **License:** Frazy is published under the [GNU AGPL, version 3 only](LICENSE). Contributions are
  accepted under the same license.
- **Contributor License Agreement:** before your first pull request is merged, please agree to the
  [CLA](CLA.md) by adding the comment it describes to your pull request. You keep the copyright in your
  work. The CLA lets the project ship its apps in app stores and offer other licenses as well.
- For anything larger than a small fix, please open an issue first so we can agree on the approach.
- **Memory changes belong in [ChatRecall](https://github.com/samfrazier/ChatRecall)** (the archive, search,
  recall, memory tools, sync-ready storage). Frazy uses its core as a tagged git dependency.

## Making a change

```bash
scripts/check-license.sh
```

- **License tag:** start every new source file (`.rs`, `.swift`, `.ts`, `.tsx`, `.js`, `.py`, `.sh` and similar)
  with `SPDX-License-Identifier: AGPL-3.0-only` in a comment, within its first three lines. CI checks this.
- **Never use real chats or personal data** in code, tests, docs or comments. Use made-up examples, and point
  trials and tests at a sandbox data folder (`CHATRECALL_HOME` or `--db`), never your real archive.
- Keep the promises in the [roadmap](ROADMAP.md): fully local, no telemetry, deletions really erase, incognito
  chats are never saved or synced.

## Security problems

Please don't open a public issue for a security problem; contact the owner privately instead.
