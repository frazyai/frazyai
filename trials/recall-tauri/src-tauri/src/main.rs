// SPDX-License-Identifier: AGPL-3.0-only
//! F0c: a Tauri 2 window that searches a made-up ChatRecall archive through the pinned core.
use chatrecall_core::tools::Detailed;
use chatrecall_core::Archive;
use frazy_recall::{api, sandbox, seed};
use std::sync::Mutex;
use tauri::State;

// The core's Connection isn't Sync, so the window's commands take turns.
struct App(Mutex<Archive>);

#[tauri::command]
fn info(app: State<'_, App>) -> Result<api::Info, String> {
    api::info(&app.0.lock().unwrap())
}

#[tauri::command]
fn search(query: String, any_words: bool, app: State<'_, App>) -> Result<api::Results, String> {
    api::search(&app.0.lock().unwrap(), &query, any_words, 30)
}

#[tauri::command]
fn recall_tool(query: String, app: State<'_, App>) -> Result<Detailed, String> {
    api::recall_tool(&app.0.lock().unwrap(), &query)
}

#[tauri::command]
fn open_chat(id: i64, app: State<'_, App>) -> Result<api::Chat, String> {
    api::chat(&app.0.lock().unwrap(), id)
}

fn main() {
    let archive = sandbox::open().expect("open the sandbox archive");
    // A fresh sandbox gets the made-up chats, so the window works on its own.
    if api::info(&archive)
        .map(|i| i.stats.conversations == 0)
        .unwrap_or(false)
    {
        seed::seed(&archive, 2000).expect("seed the sandbox archive");
    }
    tauri::Builder::default()
        .manage(App(Mutex::new(archive)))
        .invoke_handler(tauri::generate_handler![
            info,
            search,
            recall_tool,
            open_chat
        ])
        .run(tauri::generate_context!())
        .expect("tauri app");
}
