// SPDX-License-Identifier: AGPL-3.0-only
//! `frazy-hub-client`: try the hub by hand.
//!
//!   frazy-hub-client [--data-folder PATH] hello | chats | new [TITLE] | show ID | send ID TEXT | stop
//!                    | search QUERY | delete ID | engine
//!                    | settings [JSON] | window
//!
//! `settings` shows the settings, or changes the ones named, e.g. `settings '{"keep_running": true}'`. `window`
//! plays the app's window until it's interrupted or the hub stops. `send` prints the reply as it streams. The data folder is found as the
//! hub finds it.
use std::io::Write;
use std::path::PathBuf;

use frazy_hub::client::Client;
use frazy_hub::folder;
use serde_json::Value;

fn usage() -> ! {
    eprintln!(
        "usage: frazy-hub-client [--data-folder PATH] hello | chats | new [TITLE] | show ID | send ID TEXT | stop | search QUERY | delete ID | engine | settings [JSON] | window"
    );
    std::process::exit(2)
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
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
            let text = a.get(2).map(|s| s.as_str()).unwrap_or_else(|| usage());
            c.reply(chat, text, |event, data| {
                if event == "token" {
                    print!("{}", data["text"].as_str().unwrap_or(""));
                    let _ = std::io::stdout().flush();
                }
            })
            .map(|(event, data)| println!("\n--- {event}: {data}"))
        }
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
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("frazy-hub-client: {e}");
        std::process::exit(1)
    }
}
