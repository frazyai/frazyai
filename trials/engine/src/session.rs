// SPDX-License-Identifier: AGPL-3.0-only
//! One chat session around the engine, shared by both F0b windows so that only the bridge differs:
//! Tauri commands in one, UniFFI in the other.
use crate::engine::{Engine, EngineConfig};
use crate::http::Canceller;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

pub enum Event {
    /// A streamed piece of the reply.
    Delta(String),
    /// The reply ended: finished (with generation speed) or cancelled.
    Done {
        tokens_per_second: f64,
        cancelled: bool,
    },
    Error(String),
}

#[derive(Default)]
pub struct Session {
    engine: Mutex<Option<Engine>>,
    canceller: Mutex<Option<Canceller>>,
}

/// The test model unless FRAZY_MODEL says otherwise.
pub fn default_model() -> PathBuf {
    std::env::var_os("FRAZY_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf")
        })
}

impl Session {
    /// Start the engine from `engine_dir` (llama-server + dylibs + frazy-engine-guard). Returns seconds to ready.
    pub fn start(
        &self,
        engine_dir: PathBuf,
        model: PathBuf,
        runtime_dir: PathBuf,
    ) -> Result<f64, String> {
        let mut slot = self.engine.lock().unwrap();
        if let Some(e) = slot.as_ref() {
            return Ok(e.startup.as_secs_f64());
        }
        let cfg = EngineConfig {
            guard: Some(engine_dir.join("frazy-engine-guard")),
            server_dir: engine_dir,
            model,
            ctx: 4096,
            extra_args: vec![],
            runtime_dir,
            ready_timeout: Duration::from_secs(120),
        };
        let e = Engine::start(&cfg).map_err(|e| e.to_string())?;
        let s = e.startup.as_secs_f64();
        *slot = Some(e);
        Ok(s)
    }

    /// Stream a reply to an OpenAI-style `messages` array; blocks until the reply ends, so call it on a worker thread.
    pub fn send(&self, messages: Value, mut on: impl FnMut(Event)) {
        let stream = {
            let slot = self.engine.lock().unwrap();
            let Some(e) = slot.as_ref() else {
                return on(Event::Error("engine not started".into()));
            };
            e.chat(messages, 1024, false)
        };
        let mut stream = match stream {
            Ok(s) => s,
            Err(e) => return on(Event::Error(e.to_string())),
        };
        *self.canceller.lock().unwrap() = Some(stream.canceller());
        let (mut tps, mut finished) = (0.0, false);
        while let Some(d) = stream.next_delta() {
            match d {
                Ok(d) => {
                    if !d.content.is_empty() {
                        on(Event::Delta(d.content));
                    }
                    if let Some(t) = d.timings {
                        tps = t["predicted_per_second"].as_f64().unwrap_or(0.0);
                    }
                    finished |= d.finish_reason.is_some();
                }
                Err(e) => {
                    *self.canceller.lock().unwrap() = None;
                    return on(Event::Error(e.to_string()));
                }
            }
        }
        *self.canceller.lock().unwrap() = None;
        on(Event::Done {
            tokens_per_second: tps,
            cancelled: !finished,
        });
    }

    pub fn cancel(&self) {
        if let Some(c) = self.canceller.lock().unwrap().take() {
            c.cancel();
        }
    }

    pub fn stop(&self) {
        self.cancel();
        if let Some(mut e) = self.engine.lock().unwrap().take() {
            let _ = e.stop(Duration::from_secs(5));
        }
    }
}
