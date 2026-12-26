// SPDX-License-Identifier: AGPL-3.0-only
//! Private chats: held in the hub's memory and nowhere else, like a private browser window. They are never in the
//! archive, the draft file or the hub's log, so search and recall can't find them, and a hub that stops (or crashes)
//! has forgotten them.
//!
//! Their IDs are random text, never a number, so one can't be taken for a saved chat, nor for a private chat that an
//! earlier hub had. In JSON they look like saved chats, with only the fields that make sense for them.
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
pub struct Message {
    /// Counted from 1 in each chat.
    pub id: i64,
    pub role: &'static str,
    pub content: String,
    pub model: Option<String>,
    pub created_at: i64,
    pub metadata: Value,
}

struct Chat {
    id: String,
    title: Option<String>,
    created_at: i64,
    updated_at: i64,
    messages: Vec<Message>,
}

impl Chat {
    fn conversation(&self) -> Value {
        json!({
            "id": self.id,
            "private": true,
            "title": self.title,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }
}

#[derive(Default)]
pub struct PrivateChats(Vec<Chat>);

impl PrivateChats {
    /// `id` must be new (the hub draws it at random).
    pub fn create(&mut self, id: String, now: i64) -> Value {
        let chat = Chat {
            id,
            title: None,
            created_at: now,
            updated_at: now,
            messages: vec![],
        };
        let shown = chat.conversation();
        self.0.push(chat);
        shown
    }

    /// The open ones, most recent first.
    pub fn list(&self) -> Value {
        let mut chats: Vec<&Chat> = self.0.iter().rev().collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        chats
            .iter()
            .map(|c| json!({ "conversation": c.conversation(), "message_count": c.messages.len() }))
            .collect()
    }

    pub fn show(&self, id: &str) -> Option<Value> {
        self.find(id)
            .map(|c| json!({ "conversation": c.conversation(), "messages": c.messages }))
    }

    pub fn messages(&self, id: &str) -> Option<&[Message]> {
        self.find(id).map(|c| c.messages.as_slice())
    }

    /// Add a message; returns its ID, or `None` if the chat has been closed. `title` is used if it has none yet.
    pub fn add(&mut self, id: &str, title: Option<String>, mut message: Message) -> Option<i64> {
        let chat = self.0.iter_mut().find(|c| c.id == id)?;
        message.id = chat.messages.len() as i64 + 1;
        chat.updated_at = message.created_at;
        if chat.title.is_none() {
            chat.title = title;
        }
        chat.messages.push(message);
        Some(chat.messages.len() as i64)
    }

    /// Forget a chat. False if there is none.
    pub fn close(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|c| c.id != id);
        self.0.len() < before
    }

    pub fn close_all(&mut self) {
        self.0.clear();
    }

    fn find(&self, id: &str) -> Option<&Chat> {
        self.0.iter().find(|c| c.id == id)
    }
}
