// SPDX-License-Identifier: AGPL-3.0-only
//! F0a trial: drive the bundled `llama-server` from Rust.
//!
//! - [`engine`]: start on a free port, wait until ready, stream a chat reply, cancel it, stop cleanly
//! - [`fit`]: from a GGUF file's header, its context length and the Mac's memory, say whether it fits
//! - The `frazy-engine-guard` binary kills `llama-server` when the app dies, even after `kill -9`
pub mod engine;
pub mod fit;
pub mod gguf;
pub mod http;
pub mod marks;
pub mod metal;
pub mod session;
