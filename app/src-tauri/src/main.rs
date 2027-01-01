// SPDX-License-Identifier: AGPL-3.0-only
//! Frazy's window. Everything lasting happens in the hub (`crates/hub`), a program of its own inside the app: this one
//! starts it, keeps a connection open for as long as the window is, and passes the page's requests on. However this
//! program ends, the system closes that connection, and the hub stops the engine and itself.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod chats;
mod connection;
mod helpers;

use connection::Hub;

fn main() {
    tauri::Builder::default()
        .manage(Hub::default())
        .invoke_handler(tauri::generate_handler![
            connection::connection,
            connection::try_again,
            connection::start_engine,
            chats::chats,
            chats::chat,
            chats::used_in,
            chats::create_chat,
            chats::rename_chat,
            chats::delete_chat,
            chats::send_message,
            chats::stop_reply,
        ])
        .setup(|app| {
            connection::follow(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the window couldn't be opened");
}
