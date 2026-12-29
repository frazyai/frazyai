// SPDX-License-Identifier: AGPL-3.0-only
//! The window's connection to the hub, and what the page may ask of it.
use std::sync::{Mutex, MutexGuard};

use frazy_hub::client::Client;
use frazy_hub::folder;
use frazy_hub::hub::VERSION;
use frazy_hub::launcher::{Launcher, Start, Status};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::helpers;

/// The event the page hears whenever the connection changes, with a [`Connection`].
const CHANGED: &str = "connection";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Connection {
    Connecting,
    Connected {
        version: String,
    },
    /// Trying again by itself won't help; the user can ask for it.
    Failed {
        problem: String,
    },
}

pub struct Hub(Mutex<(Connection, Option<Client>)>);

impl Default for Hub {
    fn default() -> Hub {
        Hub(Mutex::new((Connection::Connecting, None)))
    }
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, (Connection, Option<Client>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn client(&self) -> Result<Client, String> {
        self.lock()
            .1
            .clone()
            .ok_or_else(|| "Frazy isn't connected to its hub".into())
    }
}

/// Start or find the hub and stay connected, on a thread of its own, until that fails.
pub fn follow(app: AppHandle) {
    std::thread::spawn(move || {
        let set = |connection: Connection, client| {
            // Told under the lock, so that the page hears of changes in their order.
            let hub = app.state::<Hub>();
            let mut now = hub.lock();
            *now = (connection, client);
            let _ = app.emit(CHANGED, &now.0);
        };
        match launcher(&app) {
            Ok(launcher) => launcher.stay_connected(|status| {
                match status {
                    Status::Connected(client) => {
                        let version = VERSION.into(); // the launcher accepts no other
                        set(Connection::Connected { version }, Some(client));
                    }
                    Status::Lost => set(Connection::Connecting, None),
                    Status::Failed(problem) => set(Connection::Failed { problem }, None),
                }
                true
            }),
            Err(problem) => set(Connection::Failed { problem }, None),
        }
    });
}

fn launcher(app: &AppHandle) -> Result<Launcher, String> {
    let folder = folder::prepare(None, &folder::chatrecall_folders())?;
    let program = std::env::current_exe().map_err(|e| format!("can't find Frazy itself: {e}"))?;
    let hub = helpers::hub(&program, app.path().resource_dir().ok().as_deref())?;
    // The hub finds the engine beside itself.
    Ok(Launcher::new(folder, Start::Program { hub, args: vec![] }))
}

#[tauri::command]
pub fn connection(hub: State<'_, Hub>) -> Connection {
    hub.lock().0.clone()
}

#[tauri::command]
pub fn try_again(app: AppHandle, hub: State<'_, Hub>) {
    let mut now = hub.lock();
    // Otherwise the last try is still going.
    if matches!(now.0, Connection::Failed { .. }) {
        now.0 = Connection::Connecting;
        let _ = app.emit(CHANGED, &now.0);
        follow(app.clone());
    }
}

/// The engine's state and model (`crates/hub/src/hub.rs`), after starting it if a model is chosen.
#[tauri::command]
pub async fn start_engine(hub: State<'_, Hub>) -> Result<Value, String> {
    let client = hub.client()?;
    // It can take many seconds with a large model.
    tauri::async_runtime::spawn_blocking(move || {
        let engine = client.engine()?;
        if engine["model"].is_null() {
            return Ok(engine);
        }
        client.start_engine()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.message)
}
