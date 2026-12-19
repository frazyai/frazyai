// SPDX-License-Identifier: AGPL-3.0-only
//! The hub: the app's backend (ROADMAP → Step 1). One process owns the archive (through ChatRecall's core) and
//! the model engine, and answers the app on a socket file in the data folder that only the user can open.
//!
//! - [`folder`]: where the data lives, and refusing ChatRecall's own folder
//! - [`hub`]: the single-instance lock, the socket, and API v1 (chats, a streamed reply, stop, search, delete)
//! - [`settings`]: the settings file, changed through the hub
//! - [`http`]: the small HTTP/1.1 spoken on the socket
//! - [`client`]: a client for the socket, for the app, the tests and `frazy-hub-client`
pub mod client;
pub mod folder;
pub mod http;
pub mod hub;
pub mod settings;
