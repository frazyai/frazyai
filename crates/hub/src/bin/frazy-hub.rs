// SPDX-License-Identifier: AGPL-3.0-only
//! `frazy-hub`: run the hub until it's told to stop (through its API, by log-out, or with Ctrl-C).
//!
//!   frazy-hub [--data-folder PATH] [--engine-dir PATH] [--model FILE] [--ctx N] [--max-tokens N] [--for-window | --login-item]
//!
//! The data folder defaults to FRAZY_HOME, else a sandbox under the temp folder in a development build
//! (the user's own folder for app data in a release build, e.g. `~/Library/Application Support/Frazy`). ChatRecall's own folder is always refused.
//! With `--for-window` (how the app starts it) the hub stops if no window connects within 30 seconds. Once a
//! window has been open, closing the last one stops the hub, unless the `keep_running` setting is on.
//! With `--login-item` (how the system starts it) it exits 0 when it can't start, or has crashed too often, so that it
//! isn't started again; the reason is in `run/problem.txt`. Otherwise it exits 1, or 3 if another hub is running.
//! The engine folder holds `llama-server`, its libraries and `frazy-engine-guard` (`trials/engine/stage.sh`
//! builds one); the model defaults to FRAZY_MODEL.
//! A release build has no terminal window on Windows, so there its messages are only in `run/hub.log`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::PathBuf;

use frazy_hub::folder;
use frazy_hub::hub::{self, BindError, Config, EngineSource};
use frazy_hub::log;
use frazy_platform::files;
use frazy_platform::process::StopRequests;

fn usage() -> ! {
    eprintln!(
        "usage: frazy-hub [--data-folder PATH] [--engine-dir PATH] [--model FILE] [--ctx N] [--max-tokens N] [--for-window | --login-item]"
    );
    std::process::exit(2)
}

fn default_engine_dir() -> PathBuf {
    // Inside the app: Contents/Helpers/frazy-hub next to Contents/Helpers/engine.
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("engine")))
        .unwrap_or_default()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut data, mut engine_dir, mut model) = (
        None,
        None,
        std::env::var_os("FRAZY_MODEL").map(PathBuf::from),
    );
    let (mut ctx, mut max_tokens) = (4096u32, 1024u32);
    let (mut for_window, mut login_item) = (false, false);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--for-window" => for_window = true,
            "--login-item" => login_item = true,
            "--data-folder" => data = Some(PathBuf::from(value())),
            "--engine-dir" => engine_dir = Some(PathBuf::from(value())),
            "--model" => model = Some(PathBuf::from(value())),
            "--ctx" => ctx = value().parse().unwrap_or_else(|_| usage()),
            "--max-tokens" => max_tokens = value().parse().unwrap_or_else(|_| usage()),
            _ => usage(),
        }
    }
    let fail = |message: &str, code: i32| -> ! {
        log::write(message);
        std::process::exit(if login_item { 0 } else { code })
    };
    // Everything the hub writes is the user's alone.
    files::make_everything_private();
    let folder = folder::prepare(data.as_deref(), &folder::chatrecall_folders())
        .unwrap_or_else(|e| fail(&e, 1));
    log::start(&folder.runtime());
    let engine = EngineSource::Bundled {
        engine_dir: engine_dir.unwrap_or_else(default_engine_dir),
        model: model.unwrap_or_default(),
        ctx,
    };

    // Before any thread starts. The engine's guard undoes this for llama-server.
    let stop = StopRequests::take_over();

    let running = hub::bind(Config {
        folder,
        engine,
        max_tokens,
        for_window,
        login_item,
        version: hub::VERSION.into(),
        timing: hub::Timing::default(),
    })
    .unwrap_or_else(|e| match e {
        BindError::AlreadyRunning(_) => fail(&e.to_string(), hub::EXIT_ALREADY_RUNNING),
        BindError::Problem(_) => fail(&e.to_string(), 1),
    });
    let h = running.hub();
    log::write(&format!("version {} started", hub::VERSION));
    std::thread::spawn(move || {
        let why = stop.wait();
        log::write(&format!("stopping ({why})"));
        h.shutdown();
        std::process::exit(0);
    });
    running.serve();
}
