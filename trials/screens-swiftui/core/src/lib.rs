// SPDX-License-Identifier: AGPL-3.0-only
//! F0b, SwiftUI: the Rust core as Swift sees it, through UniFFI. Same session as the Tauri window.
use frazy_engine_trial::marks::mark;
use frazy_engine_trial::session::{default_model, Event, Session};
use std::path::PathBuf;
use std::sync::Arc;

uniffi::setup_scaffolding!();

const APP: &str = "swiftui";

#[derive(uniffi::Record)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Swift implements this to receive the streamed reply (called on a background thread).
#[uniffi::export(with_foreign)]
pub trait ChatListener: Send + Sync {
    fn on_delta(&self, text: String);
    fn on_done(&self, tokens_per_second: f64, cancelled: bool);
    fn on_error(&self, message: String);
}

#[derive(Debug, uniffi::Error)]
pub enum EngineError {
    Failed { message: String },
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let EngineError::Failed { message } = self;
        f.write_str(message)
    }
}

#[derive(uniffi::Object, Default)]
pub struct ChatEngine {
    session: Arc<Session>,
}

#[uniffi::export]
impl ChatEngine {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Blocking: start the engine bundled at `engine_dir`. Returns seconds to ready.
    pub fn start(&self, engine_dir: String) -> Result<f64, EngineError> {
        let runtime = std::env::temp_dir().join("frazy-f0b-swiftui");
        let r = self
            .session
            .start(PathBuf::from(engine_dir), default_model(), runtime);
        if r.is_ok() {
            mark(APP, "engine_ready");
        }
        r.map_err(|message| EngineError::Failed { message })
    }

    /// Streams the reply to `listener` from a worker thread; returns at once.
    pub fn send(&self, messages: Vec<ChatMessage>, listener: Arc<dyn ChatListener>) {
        mark(APP, "sent");
        let session = self.session.clone();
        let messages: Vec<serde_json::Value> = messages
            .into_iter()
            .map(|m| serde_json::json!({"role": m.role, "content": m.content}))
            .collect();
        std::thread::spawn(move || {
            let mut first = true;
            session.send(serde_json::Value::Array(messages), |e| match e {
                Event::Delta(t) => {
                    if first {
                        mark(APP, "first_token");
                        first = false;
                    }
                    listener.on_delta(t)
                }
                Event::Done {
                    tokens_per_second,
                    cancelled,
                } => listener.on_done(tokens_per_second, cancelled),
                Event::Error(m) => listener.on_error(m),
            });
        });
    }

    pub fn cancel(&self) {
        self.session.cancel();
    }

    pub fn stop(&self) {
        self.session.stop();
    }

    pub fn mark(&self, name: String) {
        mark(APP, &name);
    }
}
