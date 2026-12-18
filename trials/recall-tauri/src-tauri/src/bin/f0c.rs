// SPDX-License-Identifier: AGPL-3.0-only
//! F0c from the command line, through the same code as the window:
//!   f0c seed [FILLER]     reset the sandbox archive and write the made-up chats (default 2000 filler)
//!   f0c search QUERY      search it and print the hits
//!   f0c tool QUERY        what the model's recall_search tool returns for QUERY
//!   f0c bench             time searches
//!   f0c guard             show that the real ChatRecall folder and paths outside the sandbox are refused
use frazy_recall::{api, sandbox, seed};
use std::time::Instant;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("seed") => {
            sandbox::reset()?;
            let ar = sandbox::open()?;
            let t = Instant::now();
            let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2000);
            let (chats, msgs) = seed::seed(&ar, n)?;
            let i = api::info(&ar)?;
            println!(
                "seeded {chats} chats / {msgs} messages in {:.1}s into {} (schema v{})",
                t.elapsed().as_secs_f64(),
                i.path,
                i.schema
            );
            let size = std::fs::metadata(ar.path()).map(|m| m.len()).unwrap_or(0);
            println!("archive file: {:.1} MB (plus WAL)", size as f64 / 1e6);
        }
        Some("search") => {
            let ar = sandbox::open()?;
            let r = api::search(&ar, a.get(2).ok_or("query?")?, false, 10)?;
            println!("{} hits in {} µs", r.hits.len(), r.micros);
            for h in r.hits {
                let s = h
                    .snippet
                    .replace(api::MARK_START, "[")
                    .replace(api::MARK_END, "]");
                println!(
                    "  #{} {:<38} {:<9} {s}",
                    h.conversation_id,
                    h.conversation_title.as_deref().unwrap_or("(untitled)"),
                    h.role
                );
            }
        }
        Some("tool") => {
            let ar = sandbox::open()?;
            let d = api::recall_tool(&ar, a.get(2).ok_or("query?")?)?;
            println!("{}", d.text);
            println!(
                "--- found: {}",
                serde_json::to_string(&d.found).map_err(|e| e.to_string())?
            );
        }
        Some("bench") => {
            let ar = sandbox::open()?;
            let i = api::info(&ar)?;
            println!(
                "archive: {} chats, {} messages",
                i.stats.conversations, i.stats.messages
            );
            for q in [
                "sourdough starter",
                "danube bike",
                "rivers",
                "garden",
                "kitchen budget",
                "telescope saturn rings",
                "xylophone",
            ] {
                let mut v: Vec<u128> = (0..50)
                    .map(|_| api::search(&ar, q, false, 30).unwrap().micros)
                    .collect();
                v.sort();
                let hits = api::search(&ar, q, false, 30)?.hits.len();
                let t = Instant::now();
                let tool = api::recall_tool(&ar, q).map(|d| d.text).unwrap_or_default();
                let tool_us = t.elapsed().as_micros();
                println!("{q:<24} {hits:>2} hits  search median {:>6} µs  max {:>6} µs   recall tool {:>6} µs ({} chars)", v[25], v[49], tool_us, tool.len());
            }
        }
        Some("guard") => {
            let real = sandbox::real_home().join("chatrecall.db");
            println!("real folder:     {:?}", sandbox::check(&real));
            println!(
                "home folder:     {:?}",
                sandbox::check(&std::env::temp_dir().join("elsewhere/chatrecall.db"))
            );
            println!(
                "sandbox:         {:?}",
                sandbox::check(&sandbox::sandbox_home().join("chatrecall.db"))
            );
        }
        _ => return Err("usage: f0c seed|search|tool|bench|guard".into()),
    }
    Ok(())
}
