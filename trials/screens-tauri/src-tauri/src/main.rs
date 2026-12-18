// SPDX-License-Identifier: AGPL-3.0-only
//! F0b, Tauri 2: the trial chat window. The Rust core is reached through Tauri commands; the streamed
//! reply goes to the page through a Channel.
use frazy_engine_trial::marks::mark;
use frazy_engine_trial::session::{default_model, Event, Session};
use serde::Serialize;
use std::sync::Arc;
use tauri::{ipc::Channel, Manager, RunEvent, State};

const APP: &str = "tauri";

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum UiEvent {
    Delta {
        text: String,
    },
    Done {
        tokens_per_second: f64,
        cancelled: bool,
    },
    Error {
        message: String,
    },
}

#[tauri::command]
async fn start_engine(
    app: tauri::AppHandle,
    session: State<'_, Arc<Session>>,
) -> Result<f64, String> {
    let dir = app
        .path()
        .resource_dir()
        .map_err(|e| e.to_string())?
        .join("engine");
    let session = session.inner().clone();
    let runtime = std::env::temp_dir().join("frazy-f0b-tauri");
    let r =
        tauri::async_runtime::spawn_blocking(move || session.start(dir, default_model(), runtime))
            .await
            .map_err(|e| e.to_string())?;
    if r.is_ok() {
        mark(APP, "engine_ready");
    }
    r
}

#[tauri::command]
fn send(messages: serde_json::Value, on_event: Channel<UiEvent>, session: State<'_, Arc<Session>>) {
    mark(APP, "sent");
    let session = session.inner().clone();
    std::thread::spawn(move || {
        let mut first = true;
        session.send(messages, |e| {
            let ev = match e {
                Event::Delta(text) => {
                    if first {
                        mark(APP, "first_token");
                        first = false;
                    }
                    UiEvent::Delta { text }
                }
                Event::Done {
                    tokens_per_second,
                    cancelled,
                } => UiEvent::Done {
                    tokens_per_second,
                    cancelled,
                },
                Event::Error(message) => UiEvent::Error { message },
            };
            let _ = on_event.send(ev);
        });
    });
}

#[tauri::command]
fn cancel(session: State<'_, Arc<Session>>) {
    session.cancel();
}

/// For the measuring script: a prompt to send as soon as the engine is ready.
#[tauri::command]
fn autoprompt() -> Option<String> {
    std::env::var("FRAZY_AUTOPROMPT").ok()
}

#[tauri::command]
fn ui_mark(name: String) {
    mark(APP, &name);
}

fn main() {
    mark(APP, "main");
    let session = Arc::new(Session::default());
    let app = tauri::Builder::default()
        .manage(session.clone())
        .invoke_handler(tauri::generate_handler![
            start_engine,
            send,
            cancel,
            ui_mark,
            autoprompt
        ])
        .build(tauri::generate_context!())
        .expect("tauri app");
    app.run(move |_, ev| {
        if let RunEvent::Exit = ev {
            session.stop();
        }
    });
}
