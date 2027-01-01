// SPDX-License-Identifier: AGPL-3.0-only
//! The hub's API end to end, through its socket, with a stand-in for `llama-server` (so this runs anywhere, with
//! no model). The same flow against the real engine and model is in `real_engine.rs`.
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use frazy_engine::engine::Client as EngineClient;
use frazy_hub::client::Client;
use frazy_hub::folder;
use frazy_hub::hub::{self, Config, EngineSource, Hub, Timing};
use frazy_platform::{files, ipc};
use serde_json::{Value, json};

const KEY: &str = "test-key";
const WORDS: [&str; 6] = ["Cherry ", "tomatoes ", "grow ", "well ", "in ", "pots. "];

/// A stand-in `llama-server`: streams `tokens` words, `delay` apart, and notes what it was sent and whether
/// the reply was cut off.
type Round = (&'static str, Vec<(&'static str, String)>);

#[derive(Clone, Default)]
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
    /// The tools to call instead of writing, one round after the other: what to say first, then (name, arguments).
    calls: Arc<Mutex<VecDeque<Round>>>,
    cut_off: Arc<AtomicUsize>,
}

fn fake_engine(tokens: usize, delay: Duration) -> (EngineClient, Fake) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Fake::default();
    let f = fake.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(conn) = conn else { continue };
            let f = f.clone();
            std::thread::spawn(move || serve_fake(conn, &f, tokens, delay));
        }
    });
    (EngineClient::new(port, KEY), fake)
}

fn serve_fake(conn: std::net::TcpStream, f: &Fake, tokens: usize, delay: Duration) {
    let mut r = BufReader::new(conn.try_clone().unwrap());
    let (mut first, mut len, mut auth) = (String::new(), 0usize, false);
    r.read_line(&mut first).unwrap();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        if h.trim().is_empty() {
            break;
        }
        let lower = h.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            len = v.trim().parse().unwrap();
        }
        auth |= lower.trim() == format!("authorization: bearer {KEY}");
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).unwrap();
    let mut w = conn;
    if !auth {
        let _ = w.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    if first.starts_with("GET /health") {
        let _ = w.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        return;
    }
    let body: Value = serde_json::from_slice(&body).unwrap();
    if first.starts_with("POST /v1/chat/completions/input_tokens") {
        // A token for each byte of text.
        let messages = body["messages"].as_array().unwrap().iter();
        let n: usize = messages.map(|m| m["content"].as_str().unwrap().len()).sum();
        let answer = json!({ "input_tokens": n }).to_string();
        let _ = write!(
            w,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}",
            answer.len()
        );
        return;
    }
    let has_tools = body["tools"].is_array();
    f.requests.lock().unwrap().push(body);
    let _ = w.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
    let round = f.calls.lock().unwrap().pop_front();
    if let Some((said, calls)) = round.filter(|_| has_tools) {
        let mut send = |delta: Value, reason: Value| {
            let chunk = json!({ "choices": [{ "delta": delta, "finish_reason": reason }] });
            let _ = w.write_all(format!("data: {chunk}\n\n").as_bytes());
        };
        send(json!({ "content": said }), Value::Null);
        for (i, (name, arguments)) in calls.iter().enumerate() {
            let (a, b) = arguments.split_at(arguments.len() / 2);
            send(
                json!({ "tool_calls": [{ "index": i, "id": format!("c{i}"), "type": "function",
                                         "function": { "name": name, "arguments": a } }] }),
                Value::Null,
            );
            send(
                json!({ "tool_calls": [{ "index": i, "function": { "arguments": b } }] }),
                Value::Null,
            );
        }
        send(json!({}), json!("tool_calls"));
        let _ = w.write_all(b"data: [DONE]\n\n");
        return;
    }
    for i in 0..tokens {
        let chunk = json!({ "choices": [{ "delta": { "content": WORDS[i % WORDS.len()] } }] });
        if w.write_all(format!("data: {chunk}\n\n").as_bytes())
            .is_err()
            || w.flush().is_err()
        {
            f.cut_off.fetch_add(1, Ordering::SeqCst);
            return;
        }
        std::thread::sleep(delay);
    }
    let last = json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }],
                       "timings": { "predicted_per_second": 123.0 } });
    let _ = w.write_all(format!("data: {last}\n\ndata: [DONE]\n\n").as_bytes());
}

struct TestHub {
    hub: Arc<Hub>,
    client: Client,
    dir: tempfile::TempDir,
}

impl Drop for TestHub {
    fn drop(&mut self) {
        self.hub.shutdown();
    }
}

fn start(engine: EngineClient) -> TestHub {
    let dir = tempfile::tempdir().unwrap();
    start_in(dir, engine)
}

fn start_in(dir: tempfile::TempDir, engine: EngineClient) -> TestHub {
    let folder = folder::prepare(Some(&dir.path().join("home")), &[]).unwrap();
    let running = hub::bind(Config {
        folder,
        engine: EngineSource::Attached {
            client: engine,
            model_name: "stand-in".into(),
            ctx: 8192,
        },
        max_tokens: 64,
        for_window: false,
        login_item: false,
        version: hub::VERSION.into(),
        timing: Timing::default(),
    })
    .unwrap();
    let hub = running.hub();
    let client = Client::new(hub.folder().socket());
    std::thread::spawn(move || running.serve());
    TestHub { hub, client, dir }
}

/// A request written by hand, for what the client never sends. Returns (status, body).
fn raw(socket: &Path, request: &str) -> (u16, String) {
    let mut c = ipc::connect(socket).unwrap();
    c.write_all(request.as_bytes()).unwrap();
    let mut text = String::new();
    c.read_to_string(&mut text).unwrap();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    (
        status,
        text.split("\r\n\r\n").nth(1).unwrap_or("").to_string(),
    )
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_chat_from_start_to_deletion() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let c = &t.client;

    let hello = c.hello().unwrap();
    assert_eq!(hello["service"], "frazy-hub");
    assert_eq!(hello["api"], 1);
    assert_eq!(hello["schema"], 7);

    let chat = c.create_chat(None).unwrap();
    let id = chat["id"].as_i64().unwrap();
    assert_eq!(chat["source"], "frazy");
    assert_eq!(c.chats().unwrap().as_array().unwrap().len(), 1);

    let mut tokens = String::new();
    let (event, done) = c
        .reply(id, "Which tomatoes grow well in pots?", |e, d| {
            if e == "token" {
                tokens.push_str(d["text"].as_str().unwrap());
            }
        })
        .unwrap();
    assert_eq!(event, "done");
    assert_eq!(done["stopped"], false);
    assert_eq!(done["tokens_per_second"], 123.0);
    assert_eq!(tokens, "Cherry tomatoes grow well in pots. ");

    let shown = c.chat(id).unwrap();
    assert_eq!(
        shown["conversation"]["title"],
        "Which tomatoes grow well in pots?"
    );
    let messages = shown["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"], tokens);
    assert_eq!(messages[1]["model"], "stand-in");
    assert_eq!(messages[1]["id"], done["message_id"]);

    // The next message carries the whole chat so far to the model.
    c.reply(id, "And how often should I water them?", |_, _| {})
        .unwrap();
    let sent = fake.requests.lock().unwrap().last().unwrap()["messages"].clone();
    assert_eq!(sent.as_array().unwrap().len(), 4);
    assert_eq!(sent[0]["role"], "system");
    assert_eq!(sent[3]["content"], "And how often should I water them?");
    assert_eq!(c.chat(id).unwrap()["messages"].as_array().unwrap().len(), 4);

    let hits = c.search("tomatoes", 10).unwrap();
    assert!(!hits["hits"].as_array().unwrap().is_empty());
    assert!(
        hits["hits"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("tomatoes")
    );

    assert_eq!(c.delete(id).unwrap()["deleted"], true);
    assert_eq!(c.chat(id).unwrap_err().status, 404);
    assert_eq!(c.delete(id).unwrap_err().status, 404);
    assert!(
        c.search("tomatoes", 10).unwrap()["hits"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(c.chats().unwrap().as_array().unwrap().is_empty());
}

#[test]
fn stopping_a_reply_keeps_what_was_written() {
    let (engine, fake) = fake_engine(500, Duration::from_millis(10));
    let t = start(engine);
    let id = t.client.create_chat(Some("Long answer")).unwrap()["id"]
        .as_i64()
        .unwrap();

    let client = t.client.clone();
    let writer = std::thread::spawn(move || {
        let mut got = 0;
        let stopper = client.clone();
        let r = client.reply(id, "Tell me everything about tomatoes.", |e, _| {
            if e == "token" {
                got += 1;
                if got == 5 {
                    assert_eq!(stopper.stop().unwrap()["stopped"], true);
                }
            }
        });
        (r.unwrap(), got)
    });
    let ((event, done), got) = writer.join().unwrap();
    assert_eq!(event, "done");
    assert_eq!(done["stopped"], true);
    assert!(got < 100, "the reply went on after Stop ({got} tokens)");
    wait_until("the stand-in to see the cut", || {
        fake.cut_off.load(Ordering::SeqCst) == 1
    });

    let messages = t.client.chat(id).unwrap()["messages"].clone();
    let reply = &messages[1];
    assert_eq!(reply["metadata"]["frazy"]["stopped"], true);
    assert!(
        reply["content"]
            .as_str()
            .unwrap()
            .starts_with("Cherry tomatoes")
    );
    // Title given at creation is kept.
    assert_eq!(
        t.client.chat(id).unwrap()["conversation"]["title"],
        "Long answer"
    );
    // Nothing is being written now: Stop says so, and a new reply can start.
    assert_eq!(t.client.stop().unwrap()["stopped"], false);
}

#[test]
fn one_reply_at_a_time_and_its_chat_cant_be_deleted_meanwhile() {
    let (engine, _) = fake_engine(500, Duration::from_millis(10));
    let t = start(engine);
    let a = t.client.create_chat(Some("A")).unwrap()["id"]
        .as_i64()
        .unwrap();
    let b = t.client.create_chat(Some("B")).unwrap()["id"]
        .as_i64()
        .unwrap();
    let client = t.client.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        client
            .reply(a, "Go on for a while.", |e, _| {
                if e == "token" {
                    let _ = tx.send(());
                }
            })
            .unwrap()
    });
    rx.recv().unwrap();
    assert_eq!(
        t.client.reply(b, "Me too?", |_, _| {}).unwrap_err().status,
        409
    );
    assert_eq!(t.client.delete(a).unwrap_err().status, 409);
    assert_eq!(t.client.delete(b).unwrap()["deleted"], true); // another chat can go
    t.client.stop().unwrap();
    assert_eq!(writer.join().unwrap().0, "done");
    assert_eq!(t.client.delete(a).unwrap()["deleted"], true);
}

#[test]
fn an_app_that_goes_away_mid_reply_stops_it() {
    let (engine, fake) = fake_engine(500, Duration::from_millis(10));
    let t = start(engine);
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let body = r#"{"content":"Write a long story."}"#;
    let mut c = ipc::connect(&t.hub.folder().socket()).unwrap();
    write!(
        c,
        "POST /v1/chats/{id}/reply HTTP/1.1\r\nFrazy-Api: 1\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut r = BufReader::new(c);
    let mut line = String::new();
    while !line.starts_with("event: token") {
        line.clear();
        r.read_line(&mut line).unwrap();
    }
    drop(r); // the app is gone
    wait_until("the hub to stop the reply", || {
        fake.cut_off.load(Ordering::SeqCst) == 1 && t.client.stop().unwrap()["stopped"] == false
    });
    let messages = t.client.chat(id).unwrap()["messages"].clone();
    assert_eq!(messages.as_array().unwrap().len(), 2);
    assert_eq!(messages[1]["metadata"]["frazy"]["stopped"], true);
}

#[test]
fn an_engine_that_isnt_there_is_an_error_event() {
    let unused = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let t = start(EngineClient::new(unused, KEY));
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let (event, data) = t.client.reply(id, "Hello?", |_, _| {}).unwrap();
    assert_eq!(event, "error");
    assert!(data["message"].as_str().unwrap().contains("engine"));
    // The user's message is kept, and the slot is free again.
    assert_eq!(
        t.client.chat(id).unwrap()["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(t.client.stop().unwrap()["stopped"], false);
}

#[test]
fn the_api_version_must_match() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let t = start(engine);
    let s = t.hub.folder().socket();
    assert_eq!(raw(&s, "GET /v1/hello HTTP/1.1\r\n\r\n").0, 200);
    let (status, body) = raw(&s, "GET /v1/chats HTTP/1.1\r\n\r\n");
    assert_eq!(status, 426);
    assert!(body.contains("API v1") && body.contains("none"));
    let (status, body) = raw(&s, "GET /v1/chats HTTP/1.1\r\nFrazy-Api: 2\r\n\r\n");
    assert_eq!(status, 426);
    assert!(body.contains("v2"));
    assert_eq!(
        raw(&s, "GET /v1/chats HTTP/1.1\r\nFrazy-Api: 1\r\n\r\n").0,
        200
    );
}

#[test]
fn bad_requests_get_clear_answers() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let t = start(engine);
    let s = t.hub.folder().socket();
    let send = |method: &str, path: &str, body: &str| {
        raw(
            &s,
            &format!(
                "{method} {path} HTTP/1.1\r\nFrazy-Api: 1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
        .0
    };
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    assert_eq!(
        send("POST", &format!("/v1/chats/{id}/reply"), "{not json"),
        400
    );
    assert_eq!(
        send(
            "POST",
            &format!("/v1/chats/{id}/reply"),
            r#"{"content":"  "}"#
        ),
        400
    );
    assert_eq!(send("POST", "/v1/chats", r#"{"title":5}"#), 400);
    assert_eq!(send("GET", "/v1/search?q=x&limit=0", ""), 400);
    assert_eq!(send("GET", "/v1/chats/abc", ""), 404);
    assert_eq!(send("PATCH", &format!("/v1/chats/{id}"), "{}"), 400);
    assert_eq!(send("PATCH", "/v1/private/x", r#"{"title":"y"}"#), 405);
    assert_eq!(send("GET", "/v1/private/1", ""), 404);
    assert_eq!(send("GET", "/v1/nothing", ""), 404);
    assert_eq!(send("PUT", "/v1/chats", ""), 405);
    assert_eq!(send("GET", &format!("/v1/chats/{id}/reply"), ""), 405);
    assert_eq!(raw(&s, "BROKEN\r\n\r\n").0, 400);
}

#[test]
fn imported_chats_take_no_new_messages() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let t = start(engine);
    // Another ChatRecall process (the CLI importing from Jan, say) writes into the same archive.
    let other =
        chatrecall_core::Archive::open(&t.hub.folder().archive().to_string_lossy()).unwrap();
    let conv = chatrecall_core::models::ConversationIn {
        source: "jan".into(),
        source_id: "imported-1".into(),
        title: Some("From Jan".into()),
        model: None,
        system_prompt: None,
        created_at: Some(1),
        updated_at: Some(1),
        metadata: chatrecall_core::json::Json::empty_object(),
    };
    let id = chatrecall_core::archive::sync_conversation(&other, &conv, &[], 1)
        .unwrap()
        .conversation_id;
    let err = t.client.reply(id, "Hi", |_, _| {}).unwrap_err();
    assert_eq!(err.status, 409);
    assert!(err.message.contains("imported"));
    assert_eq!(t.client.rename(id, "Mine").unwrap_err().status, 409);
    assert_eq!(
        t.client.chat(id).unwrap()["conversation"]["title"],
        "From Jan"
    );
}

#[test]
fn one_hub_per_folder_and_the_socket_is_private() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let t = start(engine.clone());
    let socket = t.hub.folder().socket();
    assert!(files::is_private(&socket).unwrap());
    let again = hub::bind(Config {
        folder: t.hub.folder().clone(),
        engine: EngineSource::Attached {
            client: engine,
            model_name: "x".into(),
            ctx: 8192,
        },
        max_tokens: 1,
        for_window: false,
        login_item: false,
        version: hub::VERSION.into(),
        timing: Timing::default(),
    });
    assert!(again.err().unwrap().to_string().contains("another hub"));
    // The first one still answers.
    assert!(t.client.hello().is_ok());
    t.hub.shutdown();
    assert!(!socket.exists(), "shutdown removes the socket");
    assert!(
        t.dir.path().join("home").join("chatrecall.db").exists(),
        "the archive stays"
    );
}

#[test]
fn a_hub_left_behind_doesnt_block_the_next_one() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let folder = folder::prepare(Some(&home), &[]).unwrap();
    // A socket file from a hub that crashed, with no lock held.
    std::fs::write(folder.socket(), b"").unwrap();
    let t = start_in(dir, engine);
    assert!(t.client.hello().is_ok());
}

#[test]
fn a_chat_deleted_by_another_tool_mid_reply_stays_deleted() {
    let (engine, _) = fake_engine(60, Duration::from_millis(10));
    let t = start(engine);
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let db = t.hub.folder().archive();
    let draft = t.hub.folder().runtime().join("reply.draft");
    let (mut deleted, mut had_draft) = (false, false);
    let (event, data) = t
        .client
        .reply(id, "Which tomatoes grow well in pots?", |e, _| {
            if e == "token" && !deleted {
                // As ChatRecall's own command line would.
                let other = chatrecall_core::Archive::open(&db.to_string_lossy()).unwrap();
                deleted =
                    chatrecall_core::archive::delete_conversation(&other, id, Some(1)).unwrap();
                had_draft = draft.exists();
            }
        })
        .unwrap();
    assert!(deleted && had_draft);
    assert_eq!(event, "error");
    assert!(data["message"].as_str().unwrap().contains("deleted"));
    assert!(!draft.exists(), "its text goes with it");
    assert_eq!(t.client.chat(id).unwrap_err().status, 404);
    assert_eq!(t.client.stop().unwrap()["stopped"], false);
}

#[test]
fn a_client_that_leaves_at_once_is_still_heard() {
    let (engine, _) = fake_engine(1, Duration::ZERO);
    let t = start(engine);
    for _ in 0..20 {
        let mut c = ipc::connect(&t.hub.folder().socket()).unwrap();
        c.write_all(b"POST /v1/chats HTTP/1.1\r\nFrazy-Api: 1\r\n\r\n")
            .unwrap();
    }
    wait_until("all 20 chats", || {
        t.client.chats().unwrap().as_array().unwrap().len() == 20
    });
}

#[test]
fn renaming_a_chat() {
    let (engine, _) = fake_engine(200, Duration::from_millis(5));
    let t = start(engine);
    let c = &t.client;
    let new = |title| c.create_chat(title).unwrap()["id"].as_i64().unwrap();
    let id = new(None);
    std::thread::sleep(Duration::from_millis(5)); // so the second is newer
    let newer = new(Some("Pots"));
    let before = c.chat(id).unwrap();

    let renamed = c.rename(id, "  Balcony\nherbs ").unwrap();
    assert_eq!(renamed["title"], "Balcony herbs");
    assert_eq!(
        renamed["updated_at"], before["conversation"]["updated_at"],
        "a new name isn't a new message"
    );
    let order: Vec<i64> = (c.chats().unwrap().as_array().unwrap().iter())
        .map(|s| s["conversation"]["id"].as_i64().unwrap())
        .collect();
    assert_eq!(order, [newer, id]);

    // While a reply is written, and the messages stay as they are.
    let (mut n, other) = (0, c.clone());
    c.reply(id, "Which herbs like shade?", |e, _| {
        if e == "token" {
            n += 1;
            if n == 3 {
                other.rename(id, "Shade").unwrap();
                other.stop().unwrap();
            }
        }
    })
    .unwrap();
    let written = c.chat(id).unwrap();
    assert_eq!(written["conversation"]["title"], "Shade");
    assert_eq!(written["messages"].as_array().unwrap().len(), 2);
    c.rename(id, "Herbs for the north side").unwrap();
    let after = c.chat(id).unwrap();
    assert_eq!(after["messages"], written["messages"]);
    assert_eq!(after["conversation"]["title"], "Herbs for the north side");

    assert_eq!(c.rename(id, "  ").unwrap_err().status, 400);
    assert_eq!(c.rename(id, &"x".repeat(201)).unwrap_err().status, 400);
    assert_eq!(c.rename(999, "Nobody").unwrap_err().status, 404);
    assert_eq!(
        c.chat(id).unwrap()["conversation"]["title"],
        "Herbs for the north side"
    );
}

#[test]
fn a_private_chat_from_start_to_close() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let c = &t.client;
    let chat = c.create_private().unwrap();
    let id = chat["id"].as_str().unwrap();
    assert_eq!(chat["private"], true);
    let mut tokens = String::new();
    let (event, done) = c
        .private_reply(id, "Which tomatoes grow well in pots?", |e, d| match e {
            "start" => assert_eq!(d["chat_id"], id),
            "token" => tokens.push_str(d["text"].as_str().unwrap()),
            _ => {}
        })
        .unwrap();
    assert_eq!((event.as_str(), &done["stopped"]), ("done", &json!(false)));
    assert_eq!(done["message_id"], 2);

    // It remembers itself, and the model gets the whole chat.
    c.private_reply(id, "And herbs?", |_, _| {}).unwrap();
    let sent = fake.requests.lock().unwrap().last().unwrap()["messages"].clone();
    assert_eq!(sent.as_array().unwrap().len(), 3);
    assert_eq!(sent[1]["content"], tokens);
    // It looks nothing up.
    let requests = fake.requests.lock().unwrap().clone();
    assert!(requests.iter().all(|r| r["tools"].is_null()));
    let shown = c.private_chat(id).unwrap();
    assert_eq!(
        shown["conversation"]["title"],
        "Which tomatoes grow well in pots?"
    );
    assert_eq!(shown["messages"].as_array().unwrap().len(), 4);
    assert_eq!(shown["messages"][1]["content"], tokens);
    assert_eq!(shown["messages"][1]["model"], "stand-in");
    let open = c.private_chats().unwrap();
    assert_eq!(open[0]["conversation"]["id"], id);
    assert_eq!(open[0]["message_count"], 4);

    // Nothing else knows it.
    assert_eq!(c.chats().unwrap(), json!([]));
    assert_eq!(c.search("tomatoes", 10).unwrap()["hits"], json!([]));

    assert_eq!(c.private_reply(id, " ", |_, _| {}).unwrap_err().status, 400);
    assert_eq!(c.close_private(id).unwrap()["closed"], true);
    assert_eq!(c.private_chats().unwrap(), json!([]));
    assert_eq!(c.private_chat(id).unwrap_err().status, 404);
    assert_eq!(c.close_private(id).unwrap_err().status, 404);
    assert_eq!(
        c.private_reply(id, "Hi", |_, _| {}).unwrap_err().status,
        404
    );
    // The next chat isn't told anything of it.
    let next = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    c.reply(next, "Hello", |_, _| {}).unwrap();
    let sent = fake.requests.lock().unwrap().last().unwrap()["messages"].clone();
    assert_eq!(sent.as_array().unwrap().len(), 2);
    assert_eq!(sent[1], json!({ "role": "user", "content": "Hello" }));
}

#[test]
fn closing_a_private_chat_ends_its_reply_and_no_other() {
    let (engine, fake) = fake_engine(500, Duration::from_millis(10));
    let t = start(engine);
    let c = &t.client;
    let new = || {
        c.create_private().unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (a, b) = (new(), new());
    let mut n = 0;
    let (event, _) = c
        .private_reply(&a, "Go on for a while.", |e, _| {
            if e == "token" {
                n += 1;
                match n {
                    2 => assert_eq!(c.close_private(&b).unwrap()["closed"], true),
                    20 => assert_eq!(c.close_private(&a).unwrap()["closed"], true),
                    _ => {}
                }
            }
        })
        .unwrap();
    assert_eq!(event, "error", "there is nowhere left to keep it");
    assert!((20..100).contains(&n), "{n} tokens");
    wait_until("the stand-in to see the cut", || {
        fake.cut_off.load(Ordering::SeqCst) == 1
    });
    assert_eq!(c.private_chats().unwrap(), json!([]));
    assert_eq!(c.stop().unwrap()["stopped"], false);

    // Stop keeps what was written, as in a saved chat.
    let d = new();
    let (_, done) = c
        .private_reply(&d, "Go on again.", |e, _| {
            if e == "token" {
                c.stop().unwrap();
            }
        })
        .unwrap();
    assert_eq!(done["stopped"], true);
    let reply = c.private_chat(&d).unwrap()["messages"][1].clone();
    assert_eq!(reply["metadata"]["frazy"]["stopped"], true);
}

/// Write a chat into the hub's archive, as if it had been had earlier. Returns its ID.
fn earlier_chat(t: &TestHub, title: &str, messages: &[&str]) -> i64 {
    earlier_chat_at(t, title, messages, 1)
}

fn earlier_chat_at(t: &TestHub, title: &str, messages: &[&str], at: i64) -> i64 {
    use chatrecall_core::models::{ConversationIn, MessageIn};
    let a = chatrecall_core::Archive::open(&t.hub.folder().archive().to_string_lossy()).unwrap();
    let conv = ConversationIn {
        source: hub::SOURCE.into(),
        source_id: format!("earlier {title}"),
        title: Some(title.into()),
        model: None,
        system_prompt: None,
        created_at: Some(at),
        updated_at: Some(at),
        metadata: chatrecall_core::json::Json::empty_object(),
    };
    let messages: Vec<MessageIn> = messages
        .iter()
        .enumerate()
        .map(|(i, text)| MessageIn {
            key: format!("m{i}"),
            position: i as i64,
            role: if i % 2 == 0 { "user" } else { "assistant" }.into(),
            content: text.to_string(),
            thinking: None,
            model: None,
            created_at: Some(1),
            metadata: chatrecall_core::json::Json::empty_object(),
        })
        .collect();
    chatrecall_core::archive::sync_conversation(&a, &conv, &messages, 1)
        .unwrap()
        .conversation_id
}

fn search_for(words: &str) -> (&'static str, String) {
    ("recall_search", json!({ "query": words }).to_string())
}

#[test]
fn a_reply_looks_things_up_in_earlier_chats() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let c = &t.client;
    let garden = earlier_chat(
        &t,
        "Garden",
        &[
            "Which fence for the garden?",
            "Wood?",
            "Okay, the willow one.",
        ],
    );
    let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    fake.calls.lock().unwrap().extend([
        ("Let me look.", vec![search_for("garden fence")]),
        (
            "",
            vec![("recall_conversation", json!({ "id": garden }).to_string())],
        ),
    ]);
    let mut events = vec![];
    let mut shown = String::new();
    let (event, done) = c
        .reply(id, "Which garden fence did I pick?", |e, d| match e {
            "looking" => events.push(d["tool"].as_str().unwrap().to_string()),
            "token" => shown.push_str(d["text"].as_str().unwrap()),
            _ => {}
        })
        .unwrap();
    assert_eq!((event.as_str(), &done["stopped"]), ("done", &json!(false)));
    assert_eq!(events, ["recall_search", "recall_conversation"]);
    assert_eq!(shown, "Let me look.\n\nCherry tomatoes grow well in pots. ");

    let requests = fake.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    let last = requests[2]["messages"].as_array().unwrap();
    let roles: Vec<&str> = last.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(
        roles,
        ["system", "user", "assistant", "tool", "assistant", "tool"]
    );
    assert_eq!(last[2]["content"], "Let me look.");
    assert_eq!(last[2]["tool_calls"][0]["id"], last[3]["tool_call_id"]);
    let found = last[3]["content"].as_str().unwrap();
    assert!(found.contains("Garden"), "{found}");
    assert!(!found.contains("did I pick"), "the question found itself");
    assert!(last[5]["content"].as_str().unwrap().contains("willow"));

    // Saved: what was called and which chats came up, never what they said.
    let saved = c.chat(id).unwrap();
    let messages = saved["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["content"], shown);
    assert_eq!(
        messages[1]["metadata"],
        json!({ "tools_used": ["recall_search", "recall_conversation"],
                "frazy": { "opened": [{ "id": garden, "source_id": "earlier Garden" }] } })
    );
    assert!(!saved.to_string().contains("willow"));
}

#[test]
fn a_chat_knows_which_replies_used_it() {
    let (engine, fake) = fake_engine(2, Duration::ZERO);
    let t = start(engine);
    let c = &t.client;
    let garden = earlier_chat(&t, "Garden", &["Which fence for the garden?", "Wood?"]);
    let shed = earlier_chat(
        &t,
        "Shed",
        &["A fence or a shed for the garden?", "A shed."],
    );
    let ask = |id: i64, rounds: Vec<(&'static str, String)>| {
        let rounds = rounds.into_iter().map(|call| ("", vec![call]));
        fake.calls.lock().unwrap().extend(rounds);
        c.reply(id, "So, what about it?", |_, _| {}).unwrap();
    };
    let new = || c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let open = |id: i64| ("recall_conversation", json!({ "id": id }).to_string());
    let used = |id: i64| c.used(id).unwrap()["chats"].clone();
    assert_eq!(used(garden), json!([]));

    // One that opened Garden twice and saw Shed too, and one that only saw both.
    let opened = new();
    for _ in 0..2 {
        ask(opened, vec![search_for("garden fence"), open(garden)]);
    }
    let saw = new();
    ask(saw, vec![search_for("garden fence")]);
    c.rename(opened, "Opened").unwrap();
    c.rename(saw, "Saw").unwrap();

    let row = |id, title, replies| json!({ "id": id, "title": title, "replies": replies });
    assert_eq!(used(shed), json!([row(saw, "Saw", 1)]));
    let mut both = used(garden).as_array().unwrap().clone();
    both.sort_by_key(|r| r["id"].as_i64());
    assert_eq!(both, [row(opened, "Opened", 2), row(saw, "Saw", 1)]);

    c.delete(saw).unwrap();
    assert_eq!(used(shed), json!([]));
    assert!(c.used(saw).is_err(), "no such chat");
}

#[test]
fn lookups_end_and_bad_ones_are_explained() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    fake.calls.lock().unwrap().extend([
        ("", vec![("delete_everything", "{}".into())]),
        ("", vec![("recall_search", "{\"query\": ".into())]),
        ("", vec![search_for("one"), search_for("two")]),
        ("", vec![search_for("three")]),
    ]);
    let (event, _) = t.client.reply(id, "What did I say?", |_, _| {}).unwrap();
    assert_eq!(event, "done");
    let requests = fake.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 5);
    assert!(requests.iter().all(|r| r["tools"].is_array()));
    let last = &requests[4]["messages"];
    let text = |i: usize| last[i]["content"].as_str().unwrap();
    assert!(text(3).contains("no such tool"));
    assert!(text(5).contains("valid JSON"));
    // The engine refuses a chat with broken JSON in it.
    assert_eq!(last[4]["tool_calls"][0]["function"]["arguments"], "{}");
    assert!(!text(8).contains("Not looked up"));
    assert!(text(10).contains("Not looked up"));
    let reply = t.client.chat(id).unwrap()["messages"][1].clone();
    assert_eq!(
        reply["metadata"],
        json!({ "tools_used": ["recall_search"] })
    );
}

#[test]
fn a_model_that_only_looks_things_up_is_an_error() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let id = t.client.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let rounds = (0..9).map(|_| ("", vec![search_for("fence")]));
    fake.calls.lock().unwrap().extend(rounds);
    let (event, d) = t.client.reply(id, "Which fence?", |_, _| {}).unwrap();
    assert_eq!(event, "error");
    assert!(d["message"].as_str().unwrap().contains("ask again"));
    assert_eq!(fake.requests.lock().unwrap().len(), 6);
}

#[test]
fn the_model_hears_of_the_newest_match_and_of_the_others() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let c = &t.client;
    let first = earlier_chat(&t, "First", &["A willow fence for the garden."]);
    let later = earlier_chat_at(
        &t,
        "Later",
        &["The garden fence: oak instead."],
        90_000_000_000,
    );
    let ask = |question: &str| {
        let open = |id: i64| ("recall_conversation", json!({ "id": id }).to_string());
        fake.calls.lock().unwrap().extend([
            ("", vec![search_for("garden fence")]),
            ("", vec![open(later)]),
            ("", vec![open(first)]),
        ]);
        let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
        c.reply(id, question, |_, _| {}).unwrap();
        let last = fake.requests.lock().unwrap().last().unwrap()["messages"].clone();
        [3, 5, 7].map(|i| last[i]["content"].as_str().unwrap().to_string())
    };
    let hints = |[found, read, all]: [String; 3]| {
        let newest =
            format!("The newest of the best matches is chat {later} (\"Later\", 1972-11-0");
        assert!(found.contains(&newest), "{found}");
        assert!(
            read.contains(&format!(
                "read the next one before you answer: chat {first} (\"First\""
            )),
            "{read}"
        );
        assert!(!read.contains("garden fence?"), "{read}");
        assert!(!all.contains("read the next one"), "{all}");
    };
    hints(ask("Which garden fence?"));
    // That question is the newest match now, but its chat only repeats the others.
    hints(ask("Which garden fence again?"));
}

#[test]
fn stop_works_while_looking_and_after() {
    let (engine, fake) = fake_engine(500, Duration::from_millis(10));
    let t = start(engine);
    let c = &t.client;
    let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let look = || {
        let round = ("", vec![search_for("garden")]);
        fake.calls.lock().unwrap().push_back(round);
    };
    look();
    let (event, done) = c
        .reply(id, "Which fence?", |e, _| {
            if e == "looking" {
                c.stop().unwrap();
            }
        })
        .unwrap();
    assert_eq!((event.as_str(), &done["stopped"]), ("done", &json!(true)));
    let kept = c.chat(id).unwrap()["messages"].as_array().unwrap().len();
    assert!(kept <= 2);
    assert_eq!(c.stop().unwrap()["stopped"], false, "the slot is free");

    look();
    let mut n = 0;
    let (_, done) = c
        .reply(id, "And which gate?", |e, _| {
            n += (e == "token") as usize;
            if n == 5 {
                c.stop().unwrap();
            }
        })
        .unwrap();
    assert_eq!(done["stopped"], true);
    assert!(n < 100, "{n} tokens after Stop");
    let messages = c.chat(id).unwrap()["messages"].clone();
    let last = messages.as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        last["metadata"],
        json!({ "tools_used": ["recall_search"], "frazy": { "stopped": true } })
    );
}

#[test]
fn a_chat_longer_than_the_context_goes_on() {
    let (engine, fake) = fake_engine(6, Duration::ZERO);
    let t = start(engine);
    let long: Vec<String> = (0..10).map(|i| format!("{i}{}", "x".repeat(999))).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let id = earlier_chat(&t, "Long", &long);
    let sent = || fake.requests.lock().unwrap().last().unwrap()["messages"].clone();

    let (event, _) = t.client.reply(id, "Go on.", |_, _| {}).unwrap();
    assert_eq!(event, "done");
    let first = sent();
    let kept = first.as_array().unwrap().len();
    assert!((4..11).contains(&kept), "{kept} messages");
    assert_eq!(first[0]["role"], "system");
    assert_eq!(first[1]["role"], "user");
    assert_eq!(first[kept - 1]["content"], "Go on.");
    // The next one begins with the same message, so the engine reads only what's new.
    t.client.reply(id, "And on.", |_, _| {}).unwrap();
    assert_eq!(sent()[1], first[1]);
    assert_eq!(sent().as_array().unwrap().len(), kept + 2);
    let saved = t.client.chat(id).unwrap();
    assert_eq!(saved["messages"].as_array().unwrap().len(), 14);

    // A message that can't fit says so, and the chat goes on after it.
    let (event, data) = t.client.reply(id, &"y".repeat(9000), |_, _| {}).unwrap();
    assert_eq!(event, "error");
    assert!(data["message"].as_str().unwrap().contains("too long"));
    let (event, _) = t.client.reply(id, "Shorter, then.", |_, _| {}).unwrap();
    assert_eq!(event, "done");
}
