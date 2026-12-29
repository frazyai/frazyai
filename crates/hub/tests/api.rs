// SPDX-License-Identifier: AGPL-3.0-only
//! The hub's API end to end, through its socket, with a stand-in for `llama-server` (so this runs anywhere, with
//! no model). The same flow against the real engine and model is in `real_engine.rs`.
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
#[derive(Clone, Default)]
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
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
    f.requests
        .lock()
        .unwrap()
        .push(serde_json::from_slice(&body).unwrap());
    let _ = w.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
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
    assert_eq!(sent.as_array().unwrap().len(), 3);
    assert_eq!(sent[2]["content"], "And how often should I water them?");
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
    assert_eq!(sent, json!([{ "role": "user", "content": "Hello" }]));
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
