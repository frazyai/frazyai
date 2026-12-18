# Frazy Roadmap

Frazy is a private, memory-first chat app that runs local models on your own devices: the Mac first, then the phone.
Its memory is [ChatRecall](https://github.com/samfrazier/ChatRecall), the open memory engine (archive, search, recall,
memory packages, sync-ready storage), used here as a tagged git dependency.

This plan moved here from ChatRecall's ROADMAP on 2026-12-18, when this repository was created. The memory core's own
history (Phases 0–6, the port to Rust, sync-ready storage) stays in
[ChatRecall's ROADMAP](https://github.com/samfrazier/ChatRecall/blob/main/ROADMAP.md).

## Decisions

| Topic | Decision |
|---|---|
| Direction | **Our own chat app, with ChatRecall as its memory** (decided 2026-12-16). Jan and LM Studio are no longer used: their chats are imported once into the app. Not a fork of Jan |
| Name | **Frazy** (Frazy AI), chosen 2026-12-17. Domain: **frazy.ai** (bought 2026-12-18) |
| Repository | **This repository, `frazyai/frazyai`, public from the first commit** (decided 2026-12-18). ChatRecall stays in its own repository as the open memory engine |
| What lives where | **Here:** the screens, the bundled llama.cpp engine and model manager, the hub service (ChatRecall's Phase 6 Steps D and F), pairing and sync between devices, and the phone apps. **In ChatRecall:** the Rust memory core, the memory tool definitions, sync-ready storage (device IDs, change log, deletion records), the data folder and `move`, the CLI, the MCP server and the importers |
| Core dependency | **ChatRecall's core (`chatrecall-core`) as a tagged git dependency**, starting at `v0.1.0-alpha.1` (the Rust port plus schema v7). Changes to the core are made in ChatRecall and picked up here by moving the tag |
| Model engine | **llama.cpp, built into the app; no other engine** (decided 2026-12-16). The app ships llama.cpp's `llama-server`, starts and stops it itself, and talks to it only through its OpenAI-style chat API. **Later: bring your own model** (any GGUF from disk or Hugging Face) |
| Platforms | **macOS first** (the hub), the phone next; Windows and Linux later |
| Audience | **Others too**, not only the owner (decided 2026-12-17): signed and notarized builds, updates, a privacy policy, setup that picks a model the Mac can handle, and a small beta before a public release |
| License | **AGPL-3.0-only**, with the same contributor license agreement as ChatRecall ([CLA.md](CLA.md)). Every source file carries an SPDX tag, checked in CI (`scripts/check-license.sh`). Names and logos are protected by trademark, not by the license |
| Your data in the code | **Never.** Tests, fixtures and docs use made-up examples. Trials and tests use a sandbox data folder (`CHATRECALL_HOME` or `--db`), never the real archive |

## F0 — Trial
Before building the Mac app, three small trials answer the questions the app depends on. Trial code lives under
`trials/` and is thrown away or kept only if it earns its place; the results are written up here.

- **F0a — The engine:** bundle `llama-server` (pinned llama.cpp release, Apple Silicon, Metal), have a small program start
  it on a free local port, wait until it is ready, stream a reply through the OpenAI-style chat API, cancel a reply
  midway, and stop it cleanly (no stray process when the app quits or crashes). Plus a **memory-fit check**: from the
  model file's size, its context length and the Mac's memory, say whether a model fits before loading it.
  **Done when:** start, stream, cancel and stop work reliably on this Mac with one small tested model, the fit check's
  answer matches what really happens for two or three model sizes, and startup time and memory use are written down

  **F0a results (2026-12-18, M2 Pro, 16 GB, macOS 27.2; code in `trials/engine/`): done.**
  - **Pinned build:** llama.cpp **b13368** = the exact commit of the stable tag **v1.2.0** (which ships no binaries),
    `llama-b13368-bin-macos-arm64.tar.gz`, sha256 checked by `fetch.sh` against `engine.lock`. What the app must
    bundle: `llama-server` + 9 dylibs (with symlinks 29 files, **33 MB**; the whole tarball is 44 MB). The binaries find
    their dylibs through `@loader_path`, so the folder can sit anywhere inside the `.app`; the Metal shaders are
    embedded. Tested from a copied folder: works
  - **Tested model:** Qwen3-0.6B-Q8_0 (610 MiB, Apache-2.0). Also measured: Jan-v3.5-4B-Q4_K_XL (2.8 GB), already on this Mac
  - **Reliability:** 2 × 50 rounds of start → stream → cancel after 20 tokens → check idle → a second full reply →
    stop: **0 failures, 0 stray processes**. 2 × 10 rounds of `kill -9` of the app mid-reply: **the server was gone
    every time**, after 31–43 ms
  - **How the app stays clean:** a tiny guard process (`frazy-engine-guard`, 0.4 MB) starts `llama-server` and waits
    on kqueue for the app's pid to exit (macOS has no "die with my parent" flag); then it stops the server (SIGTERM,
    SIGKILL after 4 s). If the guard itself is `kill -9`ed the server is orphaned, so a pidfile is swept on the next
    start (tested: the orphan is killed; the process name is checked first so a reused pid is never touched)
  - **Cancel:** closing the connection is enough: the server logs "cancel task" and its slot is idle **14 ms
    (median; max 21 ms)** later; the next reply works. The HTTP client is our own ~150 lines so the socket can be shut
    from another thread even while the server is still reading a long prompt
  - **Startup** (spawn → `/health` 200): **0.40 s** median warm for the 0.6B model (p95 0.44 s), 1.5–2.1 s for the 4B.
    First run of freshly unpacked, unsigned binaries from a new folder: **~8 s**, once (macOS checks the new code);
    to measure again with the signed, notarized app in F0b. First token 20 ms; clean stop 160 ms
  - **Speed:** 0.6B: ~130–145 tok/s; 4B: ~35–38 tok/s
  - **Security finding:** `llama-server` has no API key by default and allows CORS from every origin, so any web page
    open in a browser could use it. The engine passes a random `--api-key` per launch and binds 127.0.0.1 only.
    (A Unix socket via `--host /path.sock` is also supported by this build: an option for the app)
  - **Fit check** (`fit.rs`): reads the GGUF header only; device memory = file size + KV cache (layers × context ×
    K+V width × 2 bytes) + compute buffer (calibrated: ubatch × width × 64 B + context × 1 KiB) + 64 MiB; compared with
    Metal's `recommendedMaxWorkingSetSize` (12,124 MiB here), keeping llama.cpp's own 1 GiB margin. It also says the
    largest context that fits, and warns when the memory free right now is less than needed. The server runs one slot
    (`-np 1`), so memory is predictable. Against reality (measured = process footprint + mapped weights):

    | Model, context | Estimate | Measured | Verdict | What happened |
    |---|---|---|---|---|
    | 0.6B, 4k | 1,158 MiB | 1,165 MiB | fits | loads in 0.34 s, 144 tok/s |
    | 0.6B, 8k | 1,610 MiB | 1,612 MiB | fits | loads, 136 tok/s |
    | 4B, 4k | 3,584 MiB | 3,544 MiB | fits | loads in 2.1 s, 38 tok/s |
    | 4B, 32k | 7,644 MiB | 7,580 MiB | fits | loads in 1.5 s, 35 tok/s; warned that only ~6 GB was free (0.3–0.9 GB swapped) |
    | 4B, 61k | 11,704 MiB | 11,601 MiB | tight | loads in 4.4 s but only 12 tok/s, 2 GB pushed to swap |
    | 4B, 98k | 16,924 MiB | 17,196 MiB | doesn't fit | still loads (17 s), but **0.7 tok/s**: unusable |

    The estimate is within 2% in every case. llama.cpp's own `llama-fit-params`
    agrees with every verdict (4B: all layers on the GPU at 32k; it would move 2 of 37 layers to the CPU at 61k and 13 at 98k).
  - **For Step 3:** llama.cpp's `--fit` never refuses a context the app sets with `-c`: it only moves layers to the
    CPU, which on Apple Silicon uses the same RAM and so does not help. A model that doesn't fit still "loads" and
    crawls. **The app's own fit check must decide the context before starting** (e.g. use the largest that fits, here
    57k for the 4B model, or the model's 32k default if smaller), and should look at the memory free right now, not
    only the total
- **F0b — The screens:** the same tiny chat window twice, once in **Tauri 2** and once in **SwiftUI**: a message list, an
  input box and a streamed reply from F0a's engine. Compare how it feels, app size, memory at idle, startup time, how
  the Rust core is called (Tauri commands vs UniFFI) and what carries over to the phone.
  **Done when:** both windows work and the comparison is written down, so the open "Screens" question can be decided
- **F0c — The core from outside Python:** one window (in whichever screens technology leads after F0b) that calls
  ChatRecall's search on a sandbox archive through the git dependency pinned to `v0.1.0-alpha.1`, and shows the results.
  **Done when:** the window searches a made-up archive through the pinned core, with no Python involved, and anything
  the core needs to expose for the app (a missing public function, a binding) is listed as a ChatRecall change

## The app
**The idea:** a memory-first chat app of our own, with ChatRecall's core inside it, running local models through its own
model engine, on the Mac first and then the phone. It is not a fork of Jan: a fork would mean rewriting the memory layer
in Rust/TypeScript, merging a fast-moving upstream forever, and carrying Jan's own memory alongside ours.

### What carries over, and what changes
Carries over unchanged: the archive and keyword search, recall ranking, memory packages and their approval, local incognito
mode, deletions that really erase and stay erased, readable copies, exports, the settings file, the one-saver lock and the
always-on service (which becomes the hub).

Changes:
- **Chats are written by the app straight into the archive**, as their own source, instead of being read from another app's files
- **Recall is built in.** The app calls ChatRecall's core directly instead of going through MCP. The model still gets recall as
  tools, using the same tool definitions and descriptions that were tuned in ChatRecall's Phases 3–5
- **Jan and LM Studio become a one-time import:** the existing importers bring the user's history into the app once; after
  that ChatRecall stops saving from them (turned off in both apps). The importers stay, but aren't kept up to date with
  future versions of Jan or LM Studio
- **ChatRecall's MCP server stays as it is** but isn't developed further until its future is decided (Step 0)


### How devices work together: the user picks
One device is the **hub** (normally the Mac, running the hub service). Every other device picks a mode in its settings:

| Mode | Where the memory is | Works when the hub is unreachable? |
|---|---|---|
| **Remote** | Only on the hub; the device asks the hub | No |
| **Own copy** | A full copy on the device, synced with the hub when both can reach each other | Yes (recall from its copy) |
| **Automatic** | A copy on the device; uses the hub when reachable, its own copy otherwise | Yes |

The app looks and behaves the same in every mode; only where the memory comes from changes. The mode can be changed later:
switching to Remote offers to erase the device's copy, and switching to Own copy downloads it.

### Ground rules
- **AGPL's network rule:** whenever another device uses the app's screens through the hub (Remote mode), the app shows an
  **About → Source code** link to the source of the exact version it runs
- **No cloud, in any mode.** Devices talk directly, on the home network or through a private link the user sets up
  (e.g. Tailscale). No Frazy server exists. If a relay is ever offered, it only sees encrypted data
- **Devices pair explicitly** (a code or QR shown on the hub); an unpaired device gets nothing. Unpairing removes its
  access, and in Own copy mode offers to erase its copy
- **Sync-ready data from day one**, even though syncing ships later: every chat and memory item records which device made it,
  changes are kept as a log (added / edited / deleted), and deletions leave a record (as `forgotten_chats` does today), so
  a chat deleted on one device is deleted on all of them and never comes back from a device that was offline
- **Never sync the database file itself** (iCloud/Dropbox can corrupt a live SQLite file, see ChatRecall's Phase 6); devices exchange the change log
- **Existing promises carry over:** tools only read unless turned on, model saves need approval, incognito chats are never
  saved or synced, deletions really erase, no telemetry
- Own copy mode puts all of the user's chats on that device; the app says so plainly when the mode is picked
- Small models need to be told to look things up (learned in ChatRecall's Phases 3–5): the app's own instructions to the model say so

### Steps
- **Step 0 — Decide:** the open questions below
- **Port — the core to Rust:** done in ChatRecall (R0–R8, 2026-12-18)
- **Step 1 — Finish Phase 6 for the hub, in Rust:** Step E (data folder and `move`) done in ChatRecall (2026-12-18); Step D (the hub service, macOS) and Step F (the hub check) are built here, with Remote mode
- **Step 2 — Sync-ready storage:** schema change for device IDs, the change log and deletion records, on the current archive.
  No syncing yet. Useful on its own: the log makes "what changed since…" cheap.
  **Done in ChatRecall (2026-12-18), schema v7**, in the core this app pins. Two things carried here: a backup
  copied to a second machine carries the same device ID, which pairing (Step 4) must catch; and the conflict rule and
  log cleanup are Step 5. The "sensitive" marker for defender facts waits for the defender's design
- **F0 — Trial:** see [F0](#f0--trial) above. Settles the screens question before Step 3
- **Step 3 — The Mac app:** screens built with Tauri 2 (proposed: web-tech screens around the Rust core, which also run on
  phones and can be served to a phone's browser for Remote mode), chat window, the bundled llama.cpp engine (started and stopped by the app), a small model manager
  (a short list of tested models, downloads from Hugging Face only when the user asks, a check that a model fits in
  memory), recall built in, chats saved into the archive, and the one-time import of Jan and LM Studio history. The app
  talks to the engine only through its OpenAI-style chat API, so engine updates stay contained.
  **Done when:** a new chat in the app can recall an earlier one, including an imported one; deleting a chat in the app
  really erases it; incognito chats aren't saved; it works with the internet off
- **Step 4 — Remote mode:** pairing, and the phone (or another computer) using the hub over the home network or a private link
- **Step 5 — Own copy mode, then Automatic:** sync through the change log, the conflict rule, re-sync after long offline gaps
- **Later — bring your own model:** load any compatible GGUF model from disk or Hugging Face, with a warning that untested
  models may be worse at recall
- **Step 6 — Optional model on the phone (llama.cpp there too):** only after a test shows a ~4B model handles recall acceptably on a phone
  (speed, battery, heat)

**Done when (whole plan):** on a Mac and a phone, a chat saved on one is recallable on the other in every mode the user picks;
a chat deleted on either is gone on both, including after one was offline; and nothing ever leaves the user's devices.

### Defender: helping people defend themselves online
Decided 2026-12-18. The project's second intention: help people defend their online presence against scammers, other
attackers and AI agents. It builds on what makes the app different, a private AI that knows its user, instead of competing
head-on with the protections Google, Apple and security companies already ship. In this order:

1. **Scams first, as a personal second opinion.** Start inside the app with **"Is this a scam?"**: the user pastes or
   shares a message (text, email, a link, a call they describe) and the local model checks it, including against what the
   memory knows about them: which bank they really use, who their real contacts are, a family code word they chose. For
   example: *"This says it's from your bank, but you bank somewhere else."* Generic filters know scam patterns; only a
   private memory knows the person. Natural extension: **family protection**, e.g. helping someone check things for an
   older parent
2. **An agent guard, built into the app from the day it gets tools** (web pages, files, email): content from outside is
   marked as untrusted, hidden instructions in it are never followed, and actions need the user's approval. A safety
   feature of the app, not a separate product
3. **Exposure later** (data brokers, leaked accounts, what's public about the user): most likely by working with an
   existing open-source tool rather than building one

Ground rules for the defender:
- **Local only.** Messages checked never leave the device; the same promises as the rest of the app (no cloud, no telemetry)
- **Nothing is read without being asked.** The app checks what the user gives it; watching mail or messages automatically,
  if ever, is opt-in and per source
- **A second opinion, not a guarantee.** Answers explain the warning signs and say how sure they are, and the app says
  plainly that a message it doesn't flag can still be a scam
- **Personal facts for the defender are memory the user controls**: they see, edit and delete them like any memory package

Background (2026-12-18): AI-powered scams are the largest harm (the FBI logged about $893 million in reported AI-related
losses for 2025); Google already runs on-device scam detection in Android's Phone and Messages apps; data-broker removal is
crowded (paid services, plus several open-source local tools in 2026); defence against prompt injection is mostly
enterprise tooling so far.

### Open questions (Step 0)
- ~~Model engine~~ — decided 2026-12-16: llama.cpp built in, no other engine (see Decisions)
- ~~Core language~~ — decided 2026-12-16: Rust, ported first (see Decisions)
- **Screens:** Tauri 2 (proposed; web-tech screens on Mac, iPhone and Android around the Rust core) or native SwiftUI on Apple
  devices (calls the Rust core through UniFFI; best feel, Apple only)
- **Phone platform first:** iPhone, Android, or the web page
- **What the agent does:** memory-first chat only (recall and saving), or later also actions (files, reminders, web)? On
  2026-12-12 the answer was "neither for now"; this plan assumes memory-first chat only
- **Conflict rule** for a memory package edited on two devices while apart: keep both and show them, or newest wins
- **Which settings follow the user** to every device (incognito marker, tool switches) and which stay per device (mode, data folder)
- **The MCP server's future:** keep it so other apps that speak MCP can still reach the memory, or retire it
- ~~Audience~~ — decided 2026-12-17: **others too**, not only the owner. The app needs real packaging (signed and notarized,
  updates), a privacy policy, setup that picks a model the Mac can handle, and a small beta before a public release


## Later
- Ideas saved for the app's interface:
  - An on/off **incognito toggle** per chat (the same setting as the title marker)
  - The "know where your data is" view: paths, sizes, chats per source, open-folder button
