// SPDX-License-Identifier: AGPL-3.0-only
//! Runs the bundled `llama-server` for the hub (from F0a, `trials/engine`; macOS only for now).
//!
//! - [`engine`]: start on a free port with a random API key, wait until ready, stream a chat reply, cancel it,
//!   stop cleanly. [`engine::Client`] talks to a running server from any thread
//! - [`fit`]: from a GGUF file's header, its context length and the Mac's memory, say whether it fits
//! - The `frazy-engine-guard` binary kills `llama-server` when its parent dies, even after `kill -9`
pub mod engine;
pub mod fit;
pub mod gguf;
pub mod http;
pub mod metal;
