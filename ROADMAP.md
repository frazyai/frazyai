# Frazy Roadmap

Frazy is a private, memory-first chat app that runs local models on your own devices: the computer first (Mac, Windows or Linux;
the Mac is released first), then the phone.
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
| Core dependency | **ChatRecall's core (`chatrecall-core`) as a tagged git dependency**, started at `v0.1.0-alpha.1` (the Rust port plus schema v7); **now `v0.1.0-alpha.5`** (2026-12-30), with its optional `serde` feature on. Changes to the core are made in ChatRecall and picked up here by moving the tag |
| Model engine | **llama.cpp, built into the app; no other engine** (decided 2026-12-16). The app ships llama.cpp's `llama-server`, starts and stops it itself, and talks to it only through its OpenAI-style chat API. **Later: bring your own model** (any GGUF from disk or Hugging Face) |
| Screens | **Tauri 2** (decided 2026-12-18, after F0b): web-tech screens around the Rust core, one set for Mac, iPhone, Android and the hub's Remote mode in a browser. The Rust core is called through Tauri commands. SwiftUI was close (better feel, less memory and idle CPU) but Apple only |
| Screens code | **Svelte with TypeScript, built with Vite** (decided 2026-12-18), inside Tauri 2. The app outgrows F0's plain JS, and Svelte is light |
| The hub | **The app's backend, built first** (decided 2026-12-18). One process, `frazy-hub`, owns the archive and the engine; the Mac window is its client from the start, through the same interface the phone (Step 4) and a phone's browser will use. Locally it answers only on a socket file that only the user's account can open, never on a network port until Step 4 |
| Running in the background | **Off by default** until a device is paired (decided 2026-12-18): with no phone, nothing needs the hub while the window is closed. A setting, "Keep Frazy running when the window is closed", turns it on (a macOS Login Item) |
| Engine memory | **The engine unloads after 10 idle minutes** (decided 2026-12-18), a setting. Reloading takes ~0.4 s for a 0.6B model and ~2 s for a 4B one |
| Data folder | **The app's own folder, `~/Library/Application Support/Frazy`** (decided 2026-12-18). On first run the app offers to move an existing ChatRecall archive there with the core's `move` (which keeps the device ID and the change log). Development builds always use a sandbox folder, never the real archive |
| Incognito in the app | **Like a private browser window: an incognito chat is never written to the archive** (decided 2026-12-18). Chats imported with ChatRecall's incognito marker keep ChatRecall's behaviour (saved, but left out of recall) |
| Jan and LM Studio import | **Ported to Rust in ChatRecall as part of Step 3** (decided 2026-12-18), behind the existing Python tests as in R1–R8, so the app can import with no Python |
| Platforms | **The hub runs on macOS, Windows and Linux** (decided 2026-12-19). It is built and tested on all three from Step 1e on, so nothing Mac-only slips in. **The Mac app is released first**; Windows and Linux releases follow it, once their installers are made and they are tested on real PCs and graphics cards. The phone as before. Before: macOS first, Windows and Linux later |
| Audience | **Others too**, not only the owner (decided 2026-12-17): signed and notarized builds, updates, a privacy policy, setup that picks a model the computer can handle, and a small beta before a public release |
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

  **F0b results (2026-12-18, same Mac; code in `trials/screens-tauri/` and `trials/screens-swiftui/`): done.**
  Both windows have a message list, an input box, a streamed reply, Stop, and the conversation kept between messages. Both
  use the same Rust session (`trials/engine/src/session.rs`) and the same bundled engine folder (`stage.sh`, 33 MB), so
  only the screens and the bridge differ. Both tried by hand (send, stream, Stop mid-reply, a follow-up, Quit) and
  measured by `trials/f0b-measure.py` (5 warm launches each through `open`, with a prompt sent automatically):

  | | Tauri 2 (2.13.1) | SwiftUI (UniFFI 0.33) |
  |---|---|---|
  | App size (with the 33 MB engine) | 38.3 MB | 34 MB |
  | App size without the engine | 4.9 MB | 0.8 MB |
  | Window shown after launch (warm, median) | 0.36 s | 0.28 s |
  | Engine ready after launch (warm) | 0.71 s (started once the page loads) | 0.53 s (started at launch) |
  | First launch of a fresh build: window / engine | 0.9 s / 8.3 s | 0.2 s / 6.9 s |
  | Send → first token on screen | 20 ms | 19 ms |
  | CPU of the screens while streaming ~140 tok/s | 6.6% (app + 3 WebKit processes) | 7.3% (with updates grouped every 30 ms; 29% without) |
  | CPU at idle | ~4–5% (spread over the app and WebKit's GPU and page processes, most likely the blinking cursor) | 0% |
  | Memory of the screens at idle | 81 MiB (app 29 + WebKit helpers 52) | 34 MiB |
  | Memory of `llama-server` (0.6B model, 4k context) | 528 MiB | 529 MiB |
  | Stray processes after Quit / SIGTERM | 0 | 0 |
  | Bridge and window code | 86 lines Rust + 107 lines HTML/CSS/JS | 93 lines Rust + 205 lines Swift, plus 1,924 generated binding lines |
  | Crates / first clean build | 379 crates, 1 min 22 s | 88 crates, 2 min (with LTO) |

  How the Rust core is called:
  - **Tauri:** `#[tauri::command]` functions called from JS with `invoke`; the streamed reply comes through a typed
    `Channel` as JSON. No generated code, and the calls are checked only at run time (a misspelled argument is a JS error)
  - **SwiftUI:** `#[uniffi::export]` on a Rust object, a callback trait that Swift implements, and generated Swift
    bindings. The calls are typed on both sides, and a change on the Rust side shows up as a Swift compile error.
    Two traps were met and fixed: a SwiftUI `Text` re-laid out on every token costs 3–4× the CPU until updates are
    grouped (about 30 ms); and the Swift listener must be held strongly until the last update lands, or the end of the
    reply is lost (the Stop button stayed)

  How it feels (Claude's impression; the user's own try decides): the SwiftUI window is a real Mac window out of the box,
  with the system text field, scrolling, text selection, focus ring, Dark Mode and accessibility. The Tauri window is a
  web page in a window: it works, streams smoothly and needed only 13 lines of CSS, but making it feel native (menus,
  shortcuts, text fields, scroll behaviour) is work done by hand, page by page.

  What carries over to the phone and to Remote mode:
  - **Tauri 2:** the same HTML/JS screens and the same Rust commands build for iPhone and Android, and the hub can serve
    the very same page to a phone's browser for Remote mode, with no app installed. One set of screens everywhere
  - **SwiftUI:** most of the SwiftUI code runs on iPhone and iPad; UniFFI also generates Kotlin, but Android would need its
    own screens (Compose), and Remote mode in a browser would need a separate web page
  - **Both:** iOS does not let an app start another process, so on the phone llama.cpp must run inside the app as a
    library (the release ships an xcframework, 81 MB zipped), not as `llama-server`. This is the same work whichever
    screens are chosen; keeping the engine behind one Rust interface (as `session.rs` does) contains it

  Found on the way, for Step 3:
  - **Fixed in the guard:** an app that starts the engine from a thread that blocks signals (the SwiftUI app's GCD
    worker) passed that blocked mask on to `llama-server`, which then ignored SIGTERM and was killed only after the
    4 s grace period. The guard now clears the mask and resets SIGTERM/SIGINT before starting the server; after the
    fix the server is gone 81 ms after the app, cleanly. F0a's soak and crash tests pass again with it
  - Both apps put the engine in `Contents/Resources/engine`. For signing and notarization, executables belong in
    `Contents/MacOS` or `Contents/Helpers` (Tauri's `externalBin` does this); this Mac has only an Apple Development
    identity, so both trials are ad-hoc signed and the first-launch numbers are without notarization
  - Start the engine at app launch, not when the page or window is ready (Tauri lost ~0.2 s here)

  **For the "Screens" decision:** on what was measured, the two are close, and the model dominates: the 47 MiB the
  WebKit helpers cost is small next to the 0.5–8 GB the engine uses. SwiftUI wins on feel, idle CPU, memory and
  type-checked calls; Tauri 2 wins on reach: one set of screens for Mac, iPhone, Android and the hub's Remote mode in a
  browser, which the roadmap needs (Step 4) and which leaves the open "Phone platform first" question open. Claude's
  lean is **Tauri 2** because of that reach, unless the native feel matters more than Android and the browser.
- **F0c — The core from outside Python:** one window (in whichever screens technology leads after F0b) that calls
  ChatRecall's search on a sandbox archive through the git dependency pinned to `v0.1.0-alpha.1`, and shows the results.
  **Done when:** the window searches a made-up archive through the pinned core, with no Python involved, and anything
  the core needs to expose for the app (a missing public function, a binding) is listed as a ChatRecall change

  **F0c results (2026-12-18; code in `trials/recall-tauri/`): done.**
  - A Tauri 2 window (the screens chosen after F0b) with a search box, results with the matched words highlighted, the
    chat opened on a click, and a switch to show the same query **as the model sees it** through the `recall_search`
    tool. Tried by hand; `f0c` (a small CLI on the same code) seeds, searches, benchmarks and checks the guard
  - **The pinned core:** `chatrecall-core = { git = "https://github.com/samfrazier/ChatRecall", tag = "v0.1.0-alpha.1" }`,
    locked in `Cargo.lock` at commit `4d0c1a4` (the tag object is `8f54ee1`). It builds as a plain dependency of a
    Tauri app with no changes; schema v7 is created on first open
  - **No Python involved:** `cargo tree` has no PyO3 or Python crate (only ChatRecall's separate `crates/py` uses it),
    and there is **one SQLite** in the app (`libsqlite3-sys` 0.41, bundled via the core's `rusqlite`). That matters: the
    core warns that a second SQLite copy in one process releases the other's file locks, so the app must never add
    another SQLite (e.g. `tauri-plugin-sql`)
  - **Sandbox only:** the trial opens only `$TMPDIR/frazy-f0c/home/chatrecall.db` (with `CHATRECALL_HOME` pointed there
    too) and refuses `~/Library/Application Support/ChatRecall` and anything outside the sandbox (tested with
    `f0c guard`). The archive holds 24 hand-written made-up chats and 2,000 generated filler chats (12,052 messages,
    9.3 MB), written through the core's own `archive::sync_conversation` in 1.0 s
  - **Speed** (median of 50, release build): 40–110 µs for a specific query (0–2 hits), 2.4–3.4 ms for a word found in
    thousands of filler messages (30 hits); the `recall_search` tool's full answer in 0.2–5 ms. A round trip from the
    page through a Tauri command and back: 2–12 ms. The app's binary is 8.4 MB (the core with SQLite adds ~3.5 MB)

  **ChatRecall changes the app needs** (to be made in ChatRecall and picked up by moving the tag):
  1. **Serializable types:** `SearchHit`, `StoredConversation`, `StoredMessage`, `Stats` and the others have no
     `serde` support, so the app copies each into its own struct field by field. An optional `serde` feature on
     `chatrecall-core` would let them go straight to the screens (`Json` would need to serialize too)
  2. **One archive handle:** `database::open_archive` returns `(Connection, Option<InUse>)`, and the caller must keep
     both alive together. A small `Archive` type owning both (and refusing a folder that has moved, as now) would make
     that impossible to get wrong; the app wraps it in a `Mutex` because `Connection` is not `Sync`
  3. **Crate version:** the tag is `v0.1.0-alpha.1` but the crate still says `0.0.1` (`cargo tree` shows
     `chatrecall-core v0.0.1`); bump `workspace.package.version` with the next tag
  4. **The tools' clock:** `tools::Context::new` leaves `now_ms` at 0, and the caller must remember to set it (it decides
     which "question being asked right now" is skipped). A constructor that takes the time would remove the trap
  5. **Structured tool results:** `tools::run` returns only the text for the model. For the app to show what the
     model looked up (an "it remembered this" line under a reply), a variant that also returns the hits would help
  6. Not needed yet, for Step 3: an `app` source for chats the app writes itself (today `sync_conversation` takes any
     source string; the source name and its rules belong in ChatRecall's docs)

  **Done in ChatRecall (2026-12-18):** changes 1–5 are in the core's tag `v0.1.0-alpha.2` ([ChatRecall
  PR #24](https://github.com/samfrazier/ChatRecall/pull/24)): an optional `serde` feature, `chatrecall_core::Archive`,
  the crate version, `tools::Context::new(enabled, now_ms)` and `tools::run_detailed` (the same text plus `Found`). The
  trial now pins that tag with `features = ["serde"]`: its copy structs are gone (the page reads the core's own field
  names), it opens the sandbox through `Archive`, and the tool switch shows how many messages the model was shown.
  `cargo tree` shows `chatrecall-core v0.1.0-alpha.2` and still one SQLite. Change 6 waits for Step 3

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
One device is the **hub** (a Mac, Windows or Linux computer, running the hub service). Every other device picks a mode in its settings:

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
- **Order (decided 2026-12-18): Step 1 (the hub) before Step 3 (the Mac app)**, so the window is the hub's client from the
  start. Phase 6 Step E (data folder and `move`) and Step 2 are done in ChatRecall
- **Step 1 — The hub** (ChatRecall's Phase 6 Steps D and F, re-scoped: the always-on service no longer saves Jan or LM
  Studio chats; it is the app's backend). Planned 2026-12-18:
  - **1a — The hub process and its local connection:** a Rust program, `frazy-hub`, holding the archive through the
    core's `Archive` and running the engine through F0a's guard (the engine code from `trials/engine` becomes its own
    crate here). It answers HTTP, with streamed replies, on a socket file
    in the data folder that only the user's account can open (F0a found a local network port is reachable by any web
    page open in a browser). One hub at a time; the window and the hub check each other's version and refuse a mismatch
    cleanly. **Done when:** a small test client creates a chat, streams a reply, stops it, searches and deletes, all
    through the hub

    **1a results (2026-12-18): done.** Code in `crates/engine` (F0a's engine, now with a `Client` that any thread can
    use) and `crates/hub` (`frazy-hub`, `frazy-hub-client`); see `crates/hub/README.md`.
    - **API v1** on `hub.sock` (mode 0600, plus a check that the peer is the same user): `hello`, list / create / show /
      delete chats, a reply streamed as Server-Sent Events (`start`, `token`, `done` or `error`), Stop, and search.
      Every request but `hello` must carry `Frazy-Api: 1`, or it is refused (426). One hub per folder (`hub.lock`); a
      socket file left by a crashed hub is replaced. Logs hold method, path and status only
    - **Saving:** a new chat is a ChatRecall chat with source `frazy` (known to ChatRecall since its core `v0.1.0-alpha.3`),
      written through the core's `sync_conversation`; the user's message is saved before the reply starts, the
      reply when it ends. A stopped reply keeps what was written, marked `"frazy": {"stopped": true}`; an app that
      goes away mid-reply stops it the same way. One reply at a time; its chat can't be deleted meanwhile. Imported
      chats take no new messages. Delete is the core's delete plus its erase of freed pages
    - **Data folder:** `--data-folder`, `FRAZY_HOME`, else a sandbox in development builds; ChatRecall's own folders
      are refused
    - **HTTP:** our own small HTTP/1.1 (one request per connection, like F0a's client): no new crates. Step 4 (the
      network, encrypted) will need a full HTTP stack; this layer is small enough to swap then
    - **Checked:** 10 API tests with a stand-in engine (the full flow, Stop, one reply at a time, an app gone
      mid-reply, a missing engine, version mismatch, bad requests, imported chats, one hub per folder and a private
      socket, a leftover socket), run in CI; and a test of the `frazy-hub` program with the real engine and
      Qwen3-0.6B: the first reply including the engine's start in **0.48 s** warm (7.5 s on the very first run), Stop
      after 3 tokens, search, delete, SIGTERM (exits 0, engine stopped, socket gone) and `kill -9` of the hub
      mid-reply (llama-server gone **46 ms** later, through the guard), then a new hub over the leftover socket.
      Tried by hand with `frazy-hub-client`
  - **1b — Running in the background:** the hub is bundled inside the app and registered with macOS's own mechanism
    (SMAppService), so it shows under Login Items. With "Keep Frazy running when the window is closed" off (the default),
    the window starts the hub and the hub stops when the window closes. The engine loads on demand and unloads after 10
    idle minutes

    **1b results (2026-12-18): done,** with the Login Item proven in a tiny signed test app (`trials/login-item`); the
    app itself registers the hub in 3a.
    - **Engine unloading:** after `engine_idle_minutes` without a reply (10 by default, 1 to 1440, or null for never).
      Never during a reply; the next reply starts it again. An engine that crashed is started again too
    - **Settings:** `settings.json` in the data folder, read and changed through the hub (`GET` / `PATCH
      /v1/settings`). Unknown keys are kept; a damaged file stops the hub with a message and is never rewritten
    - **The window:** it holds `GET /v1/window` open, so the system tells the hub when it closes or crashes. With
      `keep_running` off, the hub stops 5 s after the last window is gone (time for a window to restart), or once a
      reply still being written has ended. The app starts the hub with `--for-window`: it stops if no window
      connects within 30 s. A hub started by hand stays until it's told to stop, or a window has come and gone
    - **Stopping mid-reply** now waits (up to 3 s) for what was written to be saved
    - **Checked:** 10 new tests in CI with a stand-in `llama-server` program. By hand, with the real engine and
      Qwen3-0.6B and a 1-minute limit: unloaded after 61 s (a 530 MB process gone), back on the next message; the hub
      alone used no measurable CPU in 20 s and 4 MB of memory (development build); after `kill -9` of the window it
      exited by itself in 5.1 s, with nothing left running
    - **The Login Item** (SMAppService agent; hub in `Contents/Helpers`, its launchd plist in
      `Contents/Library/LaunchAgents`; signed with an Apple Development identity and the hardened runtime, run from a
      build folder): registering worked the first time and the hub answered 0.2 s later, run by launchd. With
      `keep_running` on it outlived its window's crash and still replied. After `kill -9`, macOS started a new hub in
      3.2 s with the chats intact, and the old engine was gone. With it off, the hub stopped by itself after 5.1 s and
      stayed stopped (`KeepAlive` only after a failure). Unregistering stopped it at once and removed its socket
    - **For 3a:**
      - The plist is fixed when the app is built, so it can't name a user's folder or model. The default data folder and
        engine folder already work without arguments; the model has to come from the settings (3d)
      - The registration stays after the hub stops itself, so turning the setting off must also unregister
      - Unregistering stops the hub at once, even under an open window: the app then starts its own
      - Registering while a hub the app started is still running gives launchd one that can't run. Since 1c it ends
        quietly instead of being retried, but the app should still stop its own hub first
      - Still to check: a Developer ID signed, notarized app; a log-out and restart (1d)
  - **1c — Staying safe and clean:** macOS restarts the hub after a crash; it stops cleanly at log-out; an app update
    replaces the old hub; the window reconnects if the hub restarts; logs never hold chat text. ChatRecall's CLI and MCP
    server can still open the same archive (the core's locks handle it)

    **1c results (2026-12-19): done.**
    - **A crash loses no reply:** the reply being written is also kept in `run/reply.draft` (readable only by its owner)
      and removed once it's saved. After a crash the next hub saves it as a stopped reply, once. If its chat has been
      deleted meanwhile, also by ChatRecall's own tools, the draft goes too. It's handed to the system as it is
      written, so it survives the hub being killed; a power cut can still lose the last moments
    - **The app's side (`launcher.rs`):** finds the hub, starts one if none runs (the program itself, or the Login Item
      through launchd), and connects again when it goes away; after more than 5 losses in a minute it shows a problem
      instead
    - **Updates:** a newer app asks an older hub to stop (a reply being written is saved as stopped) and starts its own.
      An older app leaves a newer hub alone and asks for a restart. `GET /v1/hello` and `POST /v1/hub/stop` work without
      the API header and must stay the same in every version. A release sets its version with `FRAZY_VERSION`
    - **No endless restarts:** with `--login-item` a hub that can't start, or that finds 5 crashes in a row before it,
      exits 0, so macOS leaves it stopped; the reason is in `run/problem.txt` and the app shows it. Opening the app
      tries again
    - **Logs:** `run/hub.log`, at most 512 KB plus one older file: method, path and status, never searches, titles or
      text; a panic is logged by its place in the code only. The engine's log holds timings only, and `LLAMA_*`
      variables (one of them logs prompts) are no longer passed on to it. It starts over with each engine start
    - **Checked:** 14 new tests in CI, 9 of them on the `frazy-hub` program itself. By hand with the real engine: 12
      deletes, 12 lists and 12 searches by ChatRecall's command line, and a call to its MCP server, while a reply was
      being written to the same archive: none failed, and the integrity check was clean
    - **Checked under launchd** (`trials/login-item/try-update.sh`, a signed test app): the app replaced in place during a
      reply (the new hub took over, the cut reply was saved, no need to register again); a hub killed with the window
      open; the log-out signal during a reply (saved, exit 0); damaged settings; and 5 crashes in a row, after which
      macOS didn't start it again
    - **Found by that check, and fixed:** asked to start the hub while the old one's process is still ending, launchd
      does nothing and reports no error. The app now asks again until the hub answers
    - **Still open:** an update of a notarized app (the step before the beta); a real log-out and restart (1d)
  - **1d — The hub check** (Phase 6 Step F): runs with the window closed, survives a log-out and a restart, saves
    nothing twice, the engine really unloads when idle, no stray processes; idle CPU and memory measured

    **1d results (2026-12-19, M2 Pro, macOS 27.2): passed.** A signed test app's real Login Item
    (`trials/login-item/try-restart.sh`), with the real engine and Qwen3-0.6B, its window closed, and "Reopen windows
    when logging back in" off, so only the Login Item could bring the hub back:
    - **Log-out,** with the engine loaded: the hub stopped in good order, and macOS started a new one 10 s later, at the
      log-in. The old hub and engine were gone
    - **Restart,** also with the engine loaded: stopped in good order; a new hub was up 28 s after the Mac started
    - **Nothing lost or saved twice:** every chat was identical after both, and the archive's integrity check is clean
    - **The engine** unloaded after 60 s with a 1-minute limit (529 MB given back). After a log-in it isn't loaded until
      the first message
    - **Idle cost:** left alone for 10 h 55 min with the engine loaded, the hub's CPU time didn't
      visibly grow (0.22 s in all, the same as after its first 78 s) and it held 3.6 MB of memory (the Mac may have slept
      for part of it). The next message was answered as usual

    **Step 1 is done on the Mac.** 1e takes the hub to Windows and Linux
  - **1e — The hub on Windows and Linux** (added 2026-12-19, before 3a; Linux first, it's closest to what exists). The hub
    only builds on a Mac today. ChatRecall's core (tested on all three in CI), Tauri 2, llama.cpp (the pinned b13368 has
    ready-made builds for all three) and most of the hub's logic carry over. What doesn't moves behind one small
    platform layer, with a version for each system:
    - the private connection between the app and the hub, and checking that it's the same user
    - stopping the engine when the hub dies, and an engine left over from before
    - stopping in good order at log-out, and one hub per folder
    - starting at login (launchd on the Mac; proposed: a systemd user service on Linux, Windows' own startup)
    - the data folder, and who can read it
    - fetching the right llama.cpp build: CPU and Vulkan first (about 15 to 30 MB each); the CUDA builds are hundreds of
      MB, so whether to offer them is decided later
    - the memory-fit check: the Mac's answer comes from Metal, where the memory is shared. A PC may have a graphics card
      with its own. A careful first version counts on ordinary memory only; graphics memory needs real machines

    **Done when:** the hub's tests pass on macOS, Windows and Linux in CI on every change, with the stand-in engine, and
    the real engine with the small model answers on each of them at least on the CPU. Not covered by CI, and said so:
    real graphics cards, and a real log-out and restart on Windows and Linux

    **Planned 2026-12-19, in four parts:** (1) the platform layer and Linux; (2) Windows; (3) the real engine on all three;
    (4) the owner's machines: a Linux laptop without a graphics card, and a PC with an RTX 4070

    **Part 1 results (2026-12-19): the hub runs on Linux.**
    - **`crates/platform`** holds everything that depends on the system; `scripts/check-platform.sh` fails CI if such code
      appears in the engine or the hub. CI runs all tests on macOS and Linux (34 s on Linux), also for a pushed `ci/...`
      branch, to try something on every system before there is a pull request
    - **On Linux:** the same private socket (mode 0600, same user only), the same folder lock and log-out handling; data in
      `$XDG_DATA_HOME/frazy` or `~/.local/share/frazy`; memory from `/proc/meminfo`. The app starts the hub's service
      through systemd
    - **The engine guard** waits on pidfds (Linux 5.3 and later; older ones are looked at five times a second). Linux's
      "stop when my parent dies" flag can't be used for the guard: it reacts to the end of the thread that started it,
      and the hub's is short-lived. It is used for `llama-server`, so there even a killed guard leaves no engine behind
    - **Checked:** 58 tests on both systems, the same ones, among them 5 new ones for the real guard, and the real engine on
      the Mac with the new guard
    - **Not yet:** the real engine on Linux (part 3); the systemd service itself, a log-out and a restart (part 4);
      graphics memory, so the fit check counts on two thirds of ordinary memory there

    **Part 2 results (2026-12-19): the hub runs on Windows.**
    - **`crates/platform`** now has a `unix` and a `windows` half with the same modules; the hub and the engine call both
      the same way. CI runs the tests on macOS, Linux and Windows for every change
    - **The connection** is a named pipe. Every program can see pipe names and the first to take one has it, so the hub
      makes a new random name each time and leaves it in `hub.sock`, a small private file in the data folder. The pipe
      lets in only the user's account, from the same computer, and each end checks whose the other is
    - **The engine:** no guard program there. The hub holds `llama-server` in a job object, and Windows ends it with the
      hub, however the hub ends
    - **Log-out:** Windows only tells programs that have a window, so the hub has one that is never shown. It gets about
      five seconds; the draft of a reply is the safety net
    - **The data** is in `%LOCALAPPDATA%\Frazy`. A folder that other users can read is closed to them; the system and the
      computer's administrators can always read it
    - **Checked:** 56 tests on Windows and 58 on the other two (the guard program's 5 are theirs; Windows has 3 more of its own).
      All of them 20 times in a row on Windows, in the development and the release build, without a failure; and the real
      engine on the Mac again, because the guard's code moved
    - **Not yet:** the real engine on Windows (part 3); a real log-out and restart, starting at log-in, a normal account
      without administrator rights (CI's has them), and graphics memory (part 4)

    **Part 3 results (2026-12-19): the real engine answers on all three systems.**
    - **`engine/`** is the lasting place for the pinned builds (`engine.lock`, with a sha256 for each system) and the script
      that fetches them and puts together the folder the app bundles (`get.sh`). The trials keep their own copies
    - **One build per system:** Metal on the Mac; on Linux and Windows the one with Vulkan (27 and 29 MB to download, 60 and
      57 MB unpacked), which chooses its processor code by itself. Without a graphics card or Vulkan it runs on the processor
    - **In CI:** `real-engine.yml` runs the hub with the real engine and the 0.6B model on all three (a reply, Stop, search,
      delete, log-out, the hub killed mid-reply, the next hub) whenever the code or the engine changes
    - **Measured in CI,** on the processor, 4096 tokens of context: the engine starts in 0.59 s on Linux and 1.04 s on
      Windows (medians of 12), and is gone about 0.1 s after the hub is killed. The test passed 10 times in a row on
      both. CI's Mac needs 37 s to start it (a virtual machine); the M2 Pro 0.8 s
    - **No delay to fix on Windows:** a refused local connection takes 2 s there, but asking more often doesn't
      start the engine sooner (1.05 s)
    - **What a computer must have:** on Linux, glibc 2.34 (from 2021), OpenSSL 3 and `libgomp`; on Windows, Microsoft's
      Visual C++ runtime, which a new PC may lack: the installer has to bring it
    - **Not yet:** a real graphics card, and everything else on the owner's machines (part 4)
  - **Left for Step 4:** pairing, the network listener with encryption, and serving the screens to a phone
- **Step 2 — Sync-ready storage:** schema change for device IDs, the change log and deletion records, on the current archive.
  No syncing yet. Useful on its own: the log makes "what changed since…" cheap.
  **Done in ChatRecall (2026-12-18), schema v7**, in the core this app pins. Two things carried here: a backup
  copied to a second machine carries the same device ID, which pairing (Step 4) must catch; and the conflict rule and
  log cleanup are Step 5. The "sensitive" marker for defender facts waits for the defender's design
- **F0 — Trial:** see [F0](#f0--trial) above. Settles the screens question before Step 3
- **Step 3 — The Mac app:** Tauri 2 screens (Svelte + TypeScript), the hub's client. Planned 2026-12-18:
  - **3a — App skeleton:** an `app/` project (the trials stay throwaway) with the hub and the engine bundled: both in
    `Contents/Helpers` (so signing works later), the engine with a random API key on 127.0.0.1 only. **Done when:** the app opens, starts the hub and engine, and quitting or a crash leaves no stray process

    **Built 2026-12-22, on the Mac.**
    - **`app/`** is the window (Tauri 2, Svelte 5, TypeScript). On macOS the hub is in `Contents/Helpers`, with the engine
      in a folder beside it; elsewhere both are in the app's resources. The whole app is 44 MB
    - **The first screen** says whether the hub and the engine run, and shows the reason with "Try again" when one
      doesn't. The page asks for the engine as soon as it is connected (new: `POST /v1/engine/start`), so the first reply
      won't wait for it; unused, it unloads after the usual idle time
    - **The page is shut in:** it can talk to the app and to no other address, and its web view keeps nothing on disk
    - **The engine's key** is no longer on its command line, where other users of the computer could read it. A server that
      answers without the key is refused
    - **Checked on the M2 Pro with the real engine:** quitting, closing the window and a crash each leave nothing
      running after 5 s (at most 30 s if the app crashes before it has connected); a hub that stops under an open window
      is replaced in under a second, and its engine too
    - **Not yet:** choosing a model (3d; until then `FRAZY_MODEL` names one), the icon (a placeholder), and installers for
      Linux and Windows (their release)

  - **3b — Chat, saved into the archive:** streamed replies, Stop, a chat list, new chat, rename, delete (the core's real
    erase), and incognito chats that are never written. Messages are saved through the core as the app's own source,
    which needs ChatRecall change 6 (the source name, and how the recall tools' app filter and descriptions name it).
    **Done when:** chats survive a restart, a deleted one leaves nothing behind, and an incognito one never touches the disk

    In three parts: ChatRecall knows Frazy by name (done, core `v0.1.0-alpha.3`), the hub, then the chat screen.

    **The hub's part, built 2026-12-26, on the Mac:**
    - **Renaming** a chat Frazy wrote (`PATCH /v1/chats/{id}`), also while its reply is written; it keeps its place in the
      list. Imported chats keep their names
    - **Private chats** (`/v1/private`, the app's name for incognito) live only in the hub's memory. They go when closed,
      with the last window (even if the hub keeps running), and when the hub stops; the log doesn't mention them
    - **Checked** by searching every file of the data folder for the chat's words: during a private reply, after it,
      after closing, and after `kill -9` of the hub, nothing; the same search does find a saved chat and its draft, and
      nothing of that one after it's deleted. Also with the real engine, whose log stays clean too

    **The chat screen, built 2026-12-29, on the Mac:**
    - **Chats** by day in a list beside the open one, with new, rename and delete (which asks first). Replies appear as
      they're written, and Stop keeps what's there. A reply goes on while another chat is open, and the page says so
    - **Private chats** look different: a solid bar on top and a dashed message box
    - **Imported chats** can be read and deleted, not continued or renamed
    - **Formatting** (headings, lists, bold, code) is our own small parser that never makes HTML. Links and pictures are
      shown as text, so a reply can't make the app load anything
    - **Checked** in the built app with a real model, on a sandbox: a chat survived quitting and reopening; after
      deleting it, no file in the data folder had its words; a private chat's words were in no file while it was open or
      after. Windows and Linux are checked in CI only, up to the page listing the chats
  - **3c — Recall built in:** the model gets the core's tool definitions through llama-server's tool calling; the opt-in
    tools (save, export) ask for approval in the app; under a reply, an "it remembered this" line from `run_detailed`; the
    app's instructions tell small models to look things up. First check: which candidate models make reliable tool calls
    through llama-server. **Done when:** a new chat recalls an earlier one and shows where the answer came from
    - **Models tested** (2026-12-29, 30 questions about made-up chats, three times each): Qwen3.5 4B is the default and
      Qwen3.5 9B the larger choice. Granite 4.2 3B and Gemma 4 E4B often didn't look things up, or didn't finish
    - **The hub** (2026-12-30): in a saved chat the model can search the earlier chats and open one, at most three lookups
      for a reply. Only the tools' names and the chats' IDs are saved, never what was found. Private chats look nothing up.
      The context is now 8,192 tokens, and a chat that outgrows it goes on without its oldest messages (the saved chat
      stays whole)
    - **Checked** with Qwen3.5 4B through the hub, each question once: 19 of 19 lookups right, 5 of 5 questions about
      things never said answered with "not found", no needless lookup in 6 others; half of the replies took under 3 s
      (M2 Pro)
    - **The screen** (2027-01-01): "Looking through your chats…" while the model looks; under the reply, links to the
      chats it read, with a way back, and the others its search showed. Deleting a chat first says which replies used it:
      what they say about it stays
    - **Changed decisions** (2027-01-01): asked about something decided twice, the model often gave the older choice. Now
      it hears which of the best matches is the newest, and after opening a chat, which others there are; four lookups
      instead of three. On made-up chats with Qwen3.5 4B: 15 of 16 right on questions not used for tuning (3 of 16
      before), 48 of 48 on the others (39 before). The price: when the newer chat is about something else, the model
      sometimes stops there (3 of 24 such questions, none before)
    - **Still to come:** saving and exporting, each approved by the user
  - **3d — Model manager:** a short list of tested models (chosen by recall tests on a few candidates), downloads from
    Hugging Face only when the user asks, checked against their checksums; F0a's fit check decides the context before
    loading (a model that doesn't fit still "loads" and crawls); deleting a model
  - **3e — One-time import of Jan and LM Studio:** the importers ported to Rust in ChatRecall, behind the existing Python
    tests; the app imports through them
  - **3f — The Step 3 check:** the done-when below, on a sandbox copy of the real archive, with the internet off
  - **Not in Step 3:** signing, notarization and updates (their own step before the beta)

  **Done when:** a new chat in the app can recall an earlier one, including an imported one; deleting a chat in the app
  really erases it; incognito chats aren't saved; it works with the internet off
- **Windows and Linux releases** (after the Mac app's release): installers (on Windows with the Visual C++ runtime), signing and updates for each, the fit check
  with graphics memory, starting at login checked through a real log-out and restart, and testing on real PCs with
  graphics cards from different makers. The app itself (Step 3) is built to run on all three from the start
- **Step 4 — Remote mode:** pairing, and the phone (or another computer) using the hub over the home network or a private link
- **Step 5 — Own copy mode, then Automatic:** sync through the change log, the conflict rule, re-sync after long offline gaps
- **Later — bring your own model:** load any compatible GGUF model from disk or Hugging Face, with a warning that untested
  models may be worse at recall
- **Step 6 — Optional model on the phone (llama.cpp there too):** only after a test shows a ~4B model handles recall acceptably on a phone
  (speed, battery, heat)

**Done when (whole plan):** on a computer (Mac, Windows or Linux) and a phone, a chat saved on one is recallable on the other in every mode the user picks;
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
- ~~Screens~~ — decided 2026-12-18 after F0b: **Tauri 2** (see Decisions and F0b)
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
