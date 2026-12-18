// SPDX-License-Identifier: AGPL-3.0-only
//! What the window asks of ChatRecall's core. With the core's `serde` feature its types go straight to the
//! page; only the combinations below are this trial's own.
use chatrecall_core::archive::{self, Stats};
use chatrecall_core::models::{StoredConversation, StoredMessage};
use chatrecall_core::search::{self, SearchHit};
use chatrecall_core::{json, tools, Archive};
use serde::Serialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Marks the matched words in snippets; private-use characters, so the page can split on them
/// without ever treating archive text as HTML.
pub const MARK_START: &str = "\u{E000}";
pub const MARK_END: &str = "\u{E001}";

#[derive(Serialize)]
pub struct Info {
    pub path: String,
    pub schema: i64,
    /// conversations, messages, superseded_messages, source_deleted_conversations
    #[serde(flatten)]
    pub stats: Stats,
}

#[derive(Serialize)]
pub struct Results {
    pub hits: Vec<SearchHit>,
    pub micros: u128,
}

#[derive(Serialize)]
pub struct Chat {
    pub conversation: StoredConversation,
    pub messages: Vec<StoredMessage>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn info(archive: &Archive) -> Result<Info, String> {
    Ok(Info {
        path: archive.path().to_string_lossy().into_owned(),
        schema: archive.schema_version().map_err(|e| e.to_string())?,
        stats: archive::stats(archive).map_err(|e| e.to_string())?,
    })
}

/// The user's own keyword search (as `chatrecall search` does), best first.
pub fn search(
    archive: &Archive,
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
    let hits = search::search(archive, query, &opts).map_err(|e| e.to_string())?;
    Ok(Results {
        micros: t.elapsed().as_micros(),
        hits,
    })
}

/// The same query as the model sees it through the `recall_search` tool, plus what it found.
pub fn recall_tool(archive: &Archive, query: &str) -> Result<tools::Detailed, String> {
    let ctx = tools::Context::new(&["recall_search", "recall_conversation"], now_ms());
    let args = json::parse(&serde_json::json!({ "query": query }).to_string())
        .map_err(|e| e.to_string())?;
    let mut stats = tools::CallStats::default();
    let call =
        tools::prepare("recall_search", &args, &ctx, &mut stats).map_err(|e| e.to_string())?;
    tools::run_detailed(archive, call, &ctx, &mut stats).map_err(|e| e.to_string())
}

pub fn chat(archive: &Archive, id: i64) -> Result<Chat, String> {
    let conversation = archive::get_conversation_by_id(archive, id)
        .map_err(|e| e.to_string())?
        .ok_or("no such chat")?;
    let messages = archive::messages(archive, id, false).map_err(|e| e.to_string())?;
    Ok(Chat {
        conversation,
        messages,
    })
}
