// SPDX-License-Identifier: AGPL-3.0-only
//! F0c: ChatRecall's core (pinned git dependency, no Python) driven from a Tauri window.
//!
//! - [`sandbox`]: the only archive this trial opens is a made-up one under `$TMPDIR/frazy-f0c/`;
//!   the user's real ChatRecall folder is refused
//! - [`seed`]: writes made-up chats into it through the core's own `archive::sync_conversation`
//! - [`api`]: search, the model's recall tool, and opening a chat, as plain serializable types
pub mod api;
pub mod sandbox;
pub mod seed;
