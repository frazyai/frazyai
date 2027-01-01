// SPDX-License-Identifier: AGPL-3.0-only
//! `frazy-hub-client`: try the hub by hand.
//!
//!   frazy-hub-client [--data-folder PATH] hello | chats | new [TITLE] | show ID | send ID TEXT | stop
//!                    | search QUERY | rename ID TITLE | delete ID | engine
//!                    | private | private-send ID TEXT | private-close ID
//!                    | settings [JSON] | window | app [JOB] [-- HUB ARGS] | stop-hub
//!
//! `private` opens a private chat (kept only in the hub's memory) and prints its ID.
//!
//! `app` plays the app: it starts the `frazy-hub` beside it (or the Login Item JOB, e.g. `gui/501/ai.frazy.hub`) if
//! none runs, replaces an older one, and connects again when the hub restarts. `settings` shows the settings, or changes the ones named, e.g. `settings '{"keep_running": true}'`. `window`
//! plays the app's window until it's interrupted or the hub stops. `send` prints the reply as it streams. The data folder is found as the
//! hub finds it.
use std::io::Write;
use std::path::PathBuf;

use frazy_hub::client::Client;
use frazy_hub::folder;
use frazy_hub::launcher::{Launcher, Start, Status};
use serde_json::Value;

fn usage() -> ! {
    eprintln!(
        "usage: frazy-hub-client [--data-folder PATH] hello | chats | new [TITLE] | show ID | send ID TEXT | stop | search QUERY | rename ID TITLE | delete ID | private | private-send ID TEXT | private-close ID | engine | settings [JSON] | window | app [JOB] [-- HUB ARGS] | stop-hub"
    );
    std::process::exit(2)
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn print_token(event: &str, data: &Value) {
    if event == "token" {
        print!("{}", data["text"].as_str().unwrap_or(""));
        let _ = std::io::stdout().flush();
    } else if event == "looking" {
        println!("[{}]", data["tool"].as_str().unwrap_or(""));
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut data = None;
    if args.first().map(String::as_str) == Some("--data-folder") {
        if args.len() < 2 {
            usage();
        }
        data = Some(PathBuf::from(args.remove(1)));
        args.remove(0);
    }
    let folder = match folder::prepare(data.as_deref(), &folder::chatrecall_folders()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("frazy-hub-client: {e}");
            std::process::exit(1)
        }
    };
    let c = Client::new(folder.socket());
    let id =
        |s: Option<&String>| -> i64 { s.and_then(|s| s.parse().ok()).unwrap_or_else(|| usage()) };
    let a: Vec<&String> = args.iter().collect();
    let text = |n: usize| -> &str { a.get(n).map(|s| s.as_str()).unwrap_or_else(|| usage()) };
    let result = match a.first().map(|s| s.as_str()) {
        Some("hello") => c.hello().map(|v| print(&v)),
        Some("chats") => c.chats().map(|v| {
            for s in v.as_array().into_iter().flatten() {
                let conv = &s["conversation"];
                println!(
                    "{:>5}  {:<40}  {} messages ({})",
                    conv["id"],
                    conv["title"].as_str().unwrap_or("(untitled)"),
                    s["message_count"],
                    conv["source"].as_str().unwrap_or("")
                );
            }
        }),
        Some("new") => c
            .create_chat(a.get(1).map(|s| s.as_str()))
            .map(|v| print(&v)),
        Some("show") => c.chat(id(a.get(1).copied())).map(|v| {
            println!(
                "# {}",
                v["conversation"]["title"].as_str().unwrap_or("(untitled)")
            );
            for m in v["messages"].as_array().into_iter().flatten() {
                println!(
                    "\n[{}] {}",
                    m["role"].as_str().unwrap_or(""),
                    m["content"].as_str().unwrap_or("")
                );
            }
        }),
        Some("send") => {
            let chat = id(a.get(1).copied());
            c.reply(chat, text(2), print_token)
                .map(|(event, data)| println!("\n--- {event}: {data}"))
        }
        Some("private") => c.create_private().map(|v| print(&v)),
        Some("private-send") => c
            .private_reply(text(1), text(2), print_token)
            .map(|(event, data)| println!("\n--- {event}: {data}")),
        Some("private-close") => c.close_private(text(1)).map(|v| print(&v)),
        Some("rename") => c.rename(id(a.get(1).copied()), text(2)).map(|v| print(&v)),
        Some("stop") => c.stop().map(|v| print(&v)),
        Some("search") => c
            .search(a.get(1).map(|s| s.as_str()).unwrap_or_else(|| usage()), 20)
            .map(|v| {
                for h in v["hits"].as_array().into_iter().flatten() {
                    println!(
                        "chat {:>5}  {:<9}  {}",
                        h["conversation_id"],
                        h["role"].as_str().unwrap_or(""),
                        h["snippet"].as_str().unwrap_or("")
                    );
                }
            }),
        Some("delete") => c.delete(id(a.get(1).copied())).map(|v| print(&v)),
        Some("engine") => c.engine_state().map(|s| println!("{s}")),
        Some("settings") => match a.get(1) {
            None => c.settings().map(|v| print(&v)),
            Some(text) => {
                let changes = serde_json::from_str(text).unwrap_or_else(|_| usage());
                c.change_settings(&changes).map(|v| print(&v))
            }
        },
        Some("window") => c.open_window().map(|mut w| {
            println!("window open");
            w.wait_for_hub_to_stop();
            println!("the hub stopped");
        }),
        Some("stop-hub") => c.stop_hub().map(|v| print(&v)),
        Some("app") => {
            let split = args.iter().position(|s| s == "--").unwrap_or(args.len());
            let start = match args[1..split].first() {
                Some(job) => Start::LoginItem { job: job.clone() },
                None => Start::Program {
                    hub: std::env::current_exe()
                        .unwrap_or_default()
                        .with_file_name("frazy-hub"),
                    args: args.iter().skip(split + 1).map(Into::into).collect(),
                },
            };
            Launcher::new(folder, start).stay_connected(|s| {
                match s {
                    Status::Connected(c) => println!(
                        "connected to hub {}",
                        c.version().unwrap_or_else(|e| e.to_string())
                    ),
                    Status::Lost => println!("lost the hub"),
                    Status::Failed(e) => println!("failed: {e}"),
                }
                true
            });
            Ok(())
        }
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("frazy-hub-client: {e}");
        std::process::exit(1)
    }
}
