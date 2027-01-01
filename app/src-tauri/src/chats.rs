// SPDX-License-Identifier: AGPL-3.0-only
//! The chats, for the page: each command is one request to the hub (`crates/hub/src/hub.rs` lists them), whose answers
//! are passed on as they are.
use frazy_hub::client::{Client, Error};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::State;
use tauri::ipc::Channel;

use crate::connection::Hub;

/// A saved chat's ID is a number, a private one's is text.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ChatId {
    Saved(i64),
    Private(String),
}

/// Ask the hub, away from the window's own thread: an answer can take as long as a whole reply.
async fn ask<T: Send + 'static>(
    hub: State<'_, Hub>,
    question: impl FnOnce(Client) -> Result<T, Error> + Send + 'static,
) -> Result<T, String> {
    let client = hub.client()?;
    tauri::async_runtime::spawn_blocking(move || question(client))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.message)
}

/// `{"saved", "private"}`: every chat, most recent first.
#[tauri::command]
pub async fn chats(hub: State<'_, Hub>) -> Result<Value, String> {
    ask(hub, |c| {
        Ok(json!({ "saved": c.chats()?, "private": c.private_chats()? }))
    })
    .await
}

#[tauri::command]
pub async fn chat(hub: State<'_, Hub>, id: ChatId) -> Result<Value, String> {
    ask(hub, move |c| match id {
        ChatId::Saved(id) => c.chat(id),
        ChatId::Private(id) => c.private_chat(&id),
    })
    .await
}

/// The other chats with replies that used this saved one.
#[tauri::command]
pub async fn used_in(hub: State<'_, Hub>, id: i64) -> Result<Value, String> {
    ask(hub, move |c| c.used(id)).await
}

#[tauri::command]
pub async fn create_chat(hub: State<'_, Hub>, private: bool) -> Result<Value, String> {
    ask(hub, move |c| {
        if private {
            c.create_private()
        } else {
            c.create_chat(None)
        }
    })
    .await
}

#[tauri::command]
pub async fn rename_chat(hub: State<'_, Hub>, id: i64, title: String) -> Result<Value, String> {
    ask(hub, move |c| c.rename(id, &title)).await
}

/// Delete a saved chat for good, or close a private one.
#[tauri::command]
pub async fn delete_chat(hub: State<'_, Hub>, id: ChatId) -> Result<Value, String> {
    ask(hub, move |c| match id {
        ChatId::Saved(id) => c.delete(id),
        ChatId::Private(id) => c.close_private(&id),
    })
    .await
}

/// Send a message. The page hears `{"event", "data"}` as the reply is written; this returns once it has ended. An error
/// here means that the hub didn't take the message, or was lost.
#[tauri::command]
pub async fn send_message(
    hub: State<'_, Hub>,
    id: ChatId,
    content: String,
    on_event: Channel<Value>,
) -> Result<(), String> {
    ask(hub, move |c| {
        let tell = |event: &str, data: &Value| {
            let _ = on_event.send(json!({ "event": event, "data": data }));
        };
        match id {
            ChatId::Saved(id) => c.reply(id, &content, tell),
            ChatId::Private(id) => c.private_reply(&id, &content, tell),
        }
        .map(|_| ())
    })
    .await
}

/// Stop the reply being written; what was written is kept.
#[tauri::command]
pub async fn stop_reply(hub: State<'_, Hub>) -> Result<Value, String> {
    ask(hub, |c| c.stop()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_saved_chats_and_text_is_private_ones() {
        let id = |v: Value| serde_json::from_value::<ChatId>(v).ok();
        assert_eq!(id(json!(7)), Some(ChatId::Saved(7)));
        assert_eq!(id(json!("7")), Some(ChatId::Private("7".into())));
        assert_eq!(id(json!(null)), None);
    }
}
