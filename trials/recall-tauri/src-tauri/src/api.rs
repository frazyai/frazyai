// SPDX-License-Identifier: AGPL-3.0-only
//! What the window asks of ChatRecall's core. The core's types have no serde support, so each is
//! copied into a plain struct here (listed as a ChatRecall change in ROADMAP → F0c).
use chatrecall_core::rusqlite::Connection;
use chatrecall_core::{archive, json, search, tools};
use serde::Serialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Marks the matched words in snippets; private-use characters, so the page can split on them
/// without ever treating archive text as HTML.
pub const MARK_START: &str = "\u{E000}";
pub const MARK_END: &str = "\u{E001}";

#[derive(Serialize)]
pub struct Info {
    pub path: String,
    pub chats: i64,
    pub messages: i64,
    pub schema: i64,
}

#[derive(Serialize)]
pub struct Hit {
    pub conversation_id: i64,
    pub title: String,
    pub role: String,
    pub snippet: String,
    pub when_ms: Option<i64>,
    pub score: f64,
}

#[derive(Serialize)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub micros: u128,
}

#[derive(Serialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
pub struct Chat {
    pub title: String,
    pub messages: Vec<Message>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn info(conn: &Connection, path: &str) -> Result<Info, String> {
    let s = archive::stats(conn).map_err(|e| e.to_string())?;
    let schema: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(Info {
        path: path.into(),
        chats: s.conversations,
        messages: s.messages,
        schema,
    })
}

/// The user's own keyword search (as `chatrecall search` does), best first.
pub fn search(
    conn: &Connection,
    query: &str,
    any_words: bool,
    limit: i64,
) -> Result<Results, String> {
    let opts = search::Options {
        any_words,
        limit,
        marks: (MARK_START.into(), MARK_END.into()),
        ..Default::default()
    };
    let t = Instant::now();
    let hits = search::search(conn, query, &opts).map_err(|e| e.to_string())?;
    let micros = t.elapsed().as_micros();
    Ok(Results {
        micros,
        hits: hits
            .into_iter()
            .map(|h| Hit {
                conversation_id: h.conversation_id,
                title: h.conversation_title.unwrap_or_else(|| "(untitled)".into()),
                role: h.role,
                snippet: h.snippet,
                when_ms: h.created_at.or(h.chat_time),
                score: h.score,
            })
            .collect(),
    })
}

/// The same query as the model sees it through the `recall_search` tool.
pub fn recall_tool(conn: &Connection, query: &str) -> Result<String, String> {
    let mut ctx = tools::Context::new(&["recall_search", "recall_conversation"]);
    ctx.now_ms = now_ms();
    let args = json::parse(&serde_json::json!({ "query": query }).to_string())
        .map_err(|e| e.to_string())?;
    let mut stats = tools::CallStats::default();
    let call =
        tools::prepare("recall_search", &args, &ctx, &mut stats).map_err(|e| e.to_string())?;
    tools::run(conn, call, &ctx, &mut stats).map_err(|e| e.to_string())
}

pub fn chat(conn: &Connection, id: i64) -> Result<Chat, String> {
    let c = archive::get_conversation_by_id(conn, id)
        .map_err(|e| e.to_string())?
        .ok_or("no such chat")?;
    let msgs = archive::messages(conn, id, false).map_err(|e| e.to_string())?;
    Ok(Chat {
        title: c.title.unwrap_or_else(|| "(untitled)".into()),
        messages: msgs
            .into_iter()
            .map(|m| Message {
                role: m.role,
                content: m.content,
            })
            .collect(),
    })
}
