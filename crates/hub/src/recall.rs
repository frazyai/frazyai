// SPDX-License-Identifier: AGPL-3.0-only
//! What the model may look up in the user's earlier chats while it writes a reply in a saved chat.
//!
//! It gets two of ChatRecall's tools: search, and opening one chat (the pair that small models did best with). Both
//! only read. A private chat gets none: it looks nothing up.
//!
//! Small models tend to open the chat with the most matching words, also when a newer one says that the user changed
//! their mind. So each result ends with a hint: which of the best matches is the newest, and after opening a chat, which
//! others there are ([`Matches`]).
//!
//! What was found is never saved, only which tools were called and which chats came up ([`Used`]). So deleting a chat
//! leaves no copy of it here, except what the model itself wrote in a reply.
use chatrecall_core::json::{self, Json};
use chatrecall_core::search::SearchHit;
use chatrecall_core::tools::{self, CallStats, Error, Found};
use chatrecall_core::{Archive, archive, text};
use frazy_engine::engine::ToolCall;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const TOOLS: [&str; 2] = ["recall_search", "recall_conversation"];
/// In one reply. Then the model must answer with what it has.
pub const MAX_LOOKUPS: usize = 4;
/// How often the model is asked in one reply: for its lookups, for the answer, and once more if it still wants to look
/// something up. It's offered the tools to the end: without them it can write a call into its reply, as text.
pub const MAX_ROUNDS: usize = MAX_LOOKUPS + 2;
/// How many chats of one search the hints are about.
const BEST: usize = 3;
/// Of one lookup's text, so that all of them fit into the context.
const MAX_RESULT_CHARS: i64 = 6_000;

/// Small models need to be told when to look things up. This is the wording the models were tested with.
pub const INSTRUCTIONS: &str = "You are Frazy, a private assistant that runs on the user's own computer. \
You can look things up in the user's earlier chats. \
When the user asks about their own plans, choices, ideas, or anything they may have said before, call recall_search \
before you answer, instead of saying you don't know or offering to search. \
Base such answers only on what you find. If you find nothing that answers the question, say so plainly and never guess. \
For everything else, answer directly without searching.";

/// A chat that came up. The archive can give the `id` of a deleted chat to a new one, `source_id` never.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRef {
    pub id: i64,
    pub source_id: String,
}

/// What a reply looked up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    pub tools: Vec<String>,
    /// Chats the model read.
    pub opened: Vec<ChatRef>,
    /// Chats that a search showed it, without the ones it opened.
    pub found: Vec<ChatRef>,
}

fn add<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

impl Used {
    fn found(&mut self, chat: ChatRef) {
        if !self.opened.contains(&chat) {
            add(&mut self.found, chat);
        }
    }

    fn opened(&mut self, chat: ChatRef) {
        self.found.retain(|c| *c != chat);
        add(&mut self.opened, chat);
    }
}

/// A reply's metadata. ChatRecall reads `tools_used`, to leave replies that repeat other chats out of recall; the
/// rest is Frazy's own.
pub fn metadata(used: &Used, stopped: bool) -> Json {
    let chats = |list: &[ChatRef]| {
        Json::Array(
            list.iter()
                .map(|c| {
                    Json::Object(vec![
                        ("id".into(), Json::Int(c.id)),
                        ("source_id".into(), Json::Str(c.source_id.clone())),
                    ])
                })
                .collect(),
        )
    };
    let mut own = vec![];
    if stopped {
        own.push(("stopped".into(), Json::Bool(true)));
    }
    if !used.opened.is_empty() {
        own.push(("opened".into(), chats(&used.opened)));
    }
    if !used.found.is_empty() {
        own.push(("found".into(), chats(&used.found)));
    }
    let mut all = vec![];
    if !used.tools.is_empty() {
        let names = used.tools.iter().cloned().map(Json::Str).collect();
        all.push(("tools_used".into(), Json::Array(names)));
    }
    if !own.is_empty() {
        all.push(("frazy".into(), Json::Object(own)));
    }
    Json::Object(all)
}

/// The chats, other than this one, with replies that used it, most recent first. A reply used the chats it opened; if it
/// opened none, it can only have answered from what its search showed it.
pub fn used_in(
    a: &Archive,
    id: i64,
    source_id: &str,
) -> chatrecall_core::database::Result<Vec<Value>> {
    let mut chats = a.prepare(
        "SELECT c.id, c.title, COUNT(DISTINCT m.id) \
         FROM conversations c JOIN messages m ON m.conversation_id = c.id, \
           json_each(m.metadata, CASE WHEN json_array_length(m.metadata, '$.frazy.opened') > 0 \
             THEN '$.frazy.opened' ELSE '$.frazy.found' END) used \
         WHERE c.source = ?1 AND c.id <> ?2 AND m.superseded_at IS NULL \
           AND json_extract(used.value, '$.id') = ?2 AND json_extract(used.value, '$.source_id') = ?3 \
         GROUP BY c.id ORDER BY c.updated_at DESC, c.id DESC",
    )?;
    let rows = chats.query_map((crate::hub::SOURCE, id, source_id), |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "title": r.get::<_, Option<String>>(1)?,
            "replies": r.get::<_, i64>(2)?,
        }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The best matches of a reply's searches, for the hints. Never saved.
#[derive(Debug, Default)]
pub struct Matches(Vec<Match>);

#[derive(Debug, Clone)]
struct Match {
    id: i64,
    /// As the model reads it: chat 12 ("Garden", 2026-05-04).
    name: String,
    at: i64,
}

impl Matches {
    /// Returns what to tell the model after this search.
    fn add(&mut self, a: &Archive, hits: &[SearchHit]) -> Option<String> {
        let mut best: Vec<Match> = vec![];
        for h in hits {
            if best.len() == BEST {
                break;
            }
            if best.iter().any(|m| m.id == h.conversation_id) || was_looked_up(a, h) {
                continue;
            }
            let at = h.chat_time.or(h.created_at).unwrap_or(0);
            let title = h.conversation_title.as_deref().unwrap_or("untitled");
            let day = text::local_time(at, "%Y-%m-%d");
            best.push(Match {
                id: h.conversation_id,
                name: format!("chat {} (\"{title}\", {day})", h.conversation_id),
                at,
            });
        }
        let hint = best.iter().max_by_key(|m| m.at).filter(|_| best.len() > 1);
        let hint = hint.map(|newest| {
            format!(
                "The newest of the best matches is {}. People change their minds: if it is about the same thing, what \
                 it says counts, so read it before you answer. If it does not answer the question, read the others.",
                newest.name
            )
        });
        for m in best {
            if !self.0.iter().any(|old| old.id == m.id) {
                self.0.push(m);
            }
        }
        hint
    }

    /// What to tell the model after it opened a chat.
    fn others(&self, used: &Used) -> Option<String> {
        let unread = self
            .0
            .iter()
            .filter(|m| used.opened.iter().all(|c| c.id != m.id));
        let names: Vec<&str> = unread.map(|m| m.name.as_str()).collect();
        (!names.is_empty()).then(|| {
            format!(
                "Check that this chat says exactly what was asked. If it is only about something related, read the next \
                 one before you answer: {}.",
                names.join(", ")
            )
        })
    }
}

/// Whether this is a question that a reply in one of Frazy's chats looked up. Its chat only repeats others, and the
/// reply can have been wrong.
fn was_looked_up(a: &Archive, hit: &SearchHit) -> bool {
    hit.source == crate::hub::SOURCE
        && hit.role == "user"
        && a.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages q JOIN messages r ON r.conversation_id = q.conversation_id \
             WHERE q.id = ?1 AND r.superseded_at IS NULL AND r.role = 'assistant' \
               AND json_array_length(r.metadata, '$.tools_used') > 0 \
               AND r.position = (SELECT MIN(n.position) FROM messages n WHERE n.conversation_id = q.conversation_id \
                 AND n.superseded_at IS NULL AND n.position > q.position))",
            [hit.message_id],
            |r| r.get(0),
        )
        .unwrap_or(false)
}

/// The answer to a call beyond [`MAX_LOOKUPS`].
pub const ENOUGH: &str = "Not looked up: that was enough. Answer with what you have found.";

/// An ID for a call that came without one; the engine only needs it to match its result.
fn call_id(call: &ToolCall, n: usize) -> String {
    if call.id.is_empty() {
        format!("call{n}")
    } else {
        call.id.clone()
    }
}

/// The model's own message with its calls, for the next round. `said` is what it wrote before them.
pub fn as_message(said: &str, calls: &[ToolCall]) -> Value {
    let calls: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(n, c)| {
            // The engine refuses the whole chat over broken JSON.
            let object = serde_json::from_str::<Value>(&c.arguments).is_ok_and(|v| v.is_object());
            let arguments = if object { c.arguments.as_str() } else { "{}" };
            json!({ "id": call_id(c, n), "type": "function",
                    "function": { "name": c.name, "arguments": arguments } })
        })
        .collect();
    json!({ "role": "assistant", "content": said, "tool_calls": calls })
}

/// What the `n`th call of a message found.
pub fn result_message(call: &ToolCall, n: usize, text: String) -> Value {
    json!({ "role": "tool", "tool_call_id": call_id(call, n), "content": text })
}

fn context(chat: i64, now_ms: i64) -> tools::Context {
    tools::Context {
        max_chars: MAX_RESULT_CHARS,
        apps: &tools::FRAZY_APPS,
        current_chat: Some(chat),
        ..tools::Context::new(&TOOLS, now_ms)
    }
}

/// The tools as the engine takes them.
pub fn offered(chat: i64, now_ms: i64) -> Value {
    tools::definitions(&context(chat, now_ms))
        .into_iter()
        .map(|d| {
            json!({ "type": "function", "function": {
                "name": d.name, "description": d.description, "parameters": d.input_schema,
            }})
        })
        .collect()
}

/// Do one call of the model's, asked for in `chat`. Returns the text for the model, which can correct a bad call.
pub fn look_up(
    a: &Archive,
    call: &ToolCall,
    chat: i64,
    now_ms: i64,
    used: &mut Used,
    matches: &mut Matches,
) -> String {
    if !TOOLS.contains(&call.name.as_str()) {
        return format!("Error: there is no such tool. Use {}.", TOOLS.join(" or "));
    }
    add(&mut used.tools, call.name.clone());
    let Ok(args) = json::parse(&call.arguments) else {
        return "Error: the arguments weren't valid JSON.".into();
    };
    let ctx = context(chat, now_ms);
    let mut stats = CallStats::default();
    let result = tools::prepare(&call.name, &args, &ctx, &mut stats)
        .and_then(|prepared| tools::run_detailed(a, prepared, &ctx, &mut stats));
    match result {
        Ok(d) => {
            let hint = match d.found {
                Found::Messages(hits) => {
                    let hint = matches.add(a, &hits);
                    for h in hits {
                        used.found(ChatRef {
                            id: h.conversation_id,
                            source_id: h.source_id,
                        });
                    }
                    hint
                }
                Found::Chat(id) => {
                    if let Ok(Some(c)) = archive::get_conversation_by_id(a, id) {
                        used.opened(ChatRef {
                            id,
                            source_id: c.source_id,
                        });
                    }
                    matches.others(used)
                }
                _ => None,
            };
            match hint {
                Some(hint) => d.text + "\n\n" + &hint,
                None => d.text,
            }
        }
        Err(Error::Tool(problem)) => format!("Error: {problem}"),
        Err(_) => "Error: the lookup didn't work.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64) -> ChatRef {
        ChatRef {
            id,
            source_id: format!("s{id}"),
        }
    }

    #[test]
    fn a_chat_is_listed_once_and_opened_beats_found() {
        let mut used = Used::default();
        used.found(chat(1));
        used.found(chat(2));
        used.found(chat(1));
        used.opened(chat(2));
        used.opened(chat(2));
        used.found(chat(2));
        assert_eq!((used.found, used.opened), (vec![chat(1)], vec![chat(2)]));
    }

    #[test]
    fn metadata_says_only_what_there_is() {
        let shown = |u: &Used, stopped| serde_json::to_value(metadata(u, stopped)).unwrap();
        let mut used = Used::default();
        assert_eq!(shown(&used, false), json!({}));
        assert_eq!(shown(&used, true), json!({ "frazy": { "stopped": true } }));
        used.tools.push("recall_search".into());
        used.found(chat(4));
        assert_eq!(
            shown(&used, false),
            json!({ "tools_used": ["recall_search"],
                    "frazy": { "found": [{ "id": 4, "source_id": "s4" }] } })
        );
    }
}
