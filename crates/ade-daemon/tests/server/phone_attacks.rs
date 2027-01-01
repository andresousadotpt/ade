//! Attacks from the security review of what a phone can do on other servers, of new sessions and of
//! notifications. Each comment says what went wrong, or what was tried.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::phone_far::{Two, allow, shared};
use crate::phones::{HOST, ORIGIN, Phone, connect, home_with};
use crate::push::{Service, WAIT, turn_on, with_service};
use crate::support::{PATIENCE, Server, raw};

/// Sends the head of a new session and the first half of its body.
fn begin(phone: &Phone, path: &str, body: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", phone.port)).unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\nCookie: {}\r\n\
         Content-Type: application/json\r\nExpect: 100-continue\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n",
        phone.cookie,
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(&body.as_bytes()[..10]).unwrap();
    // It asks for the body, so it has looked at the cookie.
    let mut go_on = [0; 25];
    stream.read_exact(&mut go_on).unwrap();
    assert_eq!(&go_on, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream
}

fn end(mut stream: TcpStream, body: &str) -> String {
    let _ = stream.write_all(&body.as_bytes()[10..]);
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

fn remove_phone(server: &Server) {
    let listed = server.get("/phones").json();
    let id = listed["phones"][0]["id"].as_str().unwrap().to_owned();
    server.post(&format!("/phones/{id}/remove"), &json!({}));
}

fn sessions(server: &Server) -> usize {
    let all = server.get("/sessions").json();
    all["sessions"].as_array().unwrap().len()
}

/// The session starts.
#[tokio::test]
async fn a_removed_phone_should_not_finish_a_request_for_a_session() {
    let (_app, home) = home_with(&[]);
    let phone = connect(&home.server, "phone");
    home.start("hello").await.done().await;
    let body = json!({ "agent": "fake", "folder": home.project(), "text": "after it was removed" });
    let body = body.to_string();
    let held = begin(&phone, "/sessions", &body);
    remove_phone(&home.server);
    assert_eq!(phone.get("/me").status, 401, "it is removed");
    let answer = end(held, &body);
    assert_eq!(sessions(&home.server), 1, "it started one:\n{answer}");
}

/// The session starts on the other server.
#[tokio::test]
async fn a_removed_phone_should_not_finish_one_on_another_server() {
    let two = Two::new(true, &[]);
    two.far.start("hello").await.done().await;
    let body =
        json!({ "agent": "fake", "folder": two.far.project(), "text": "after it was removed" });
    let body = body.to_string();
    let held = begin(&two.phone, &two.at("/sessions"), &body);
    remove_phone(&two.near.server);
    let answer = end(held, &body);
    assert_eq!(sessions(&two.far.server), 1, "it started one:\n{answer}");
}

/// Only a look at the list of phones removes it.
#[tokio::test]
async fn a_phone_that_was_away_for_90_days_should_get_nothing() {
    let (service, _app, mut home, phone) = with_service(&[]);
    turn_on(&phone, &service.target("lost"));
    let other = connect(&home.server, "other");
    turn_on(&other, &service.target("other"));
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let file = home.folder.path().join("ade.sqlite3");
    let saved = rusqlite::Connection::open(file).unwrap();
    // 100 days ago.
    let change = "UPDATE phones SET last_seen_at = last_seen_at - 8640000000 WHERE name = 'phone'";
    assert_eq!(saved.execute(change, []).unwrap(), 1);
    drop(saved);
    home.restart();
    for count in 1..3 {
        home.start("hello").await.done().await;
        service.texts(count).await;
    }
    let notes = service.notes.lock().unwrap();
    assert!(
        notes.iter().all(|note| note.path == "/other"),
        "the lost phone got one"
    );
}

/// The old one comes last, and takes the place of the new one.
#[tokio::test]
async fn a_late_try_should_not_take_the_place_of_what_is_true_now() {
    let (service, _app, home, phone) = with_service(&[]);
    turn_on(&phone, &service.target("one"));
    *service.status.lock().unwrap() = 503;
    let mut chat = home.start("ask").await;
    let ask = chat.asks(1).await.remove(0);
    // Two tries fail. The third comes 600 ms later.
    service.texts(2).await;
    *service.status.lock().unwrap() = 201;
    chat.answer(&ask, "allow-once").await;
    chat.done().await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let notes = service.notes.lock().unwrap();
    let said: Vec<_> = notes.iter().map(|note| note.text["body"].clone()).collect();
    assert_eq!(said.last().unwrap(), "Pretend is done", "{said:?}");
}

/// What is tried again goes on after the server left the group.
#[tokio::test]
async fn a_server_that_was_removed_should_not_be_said_any_more() {
    let service = Service::start();
    let origin = service.origin();
    *service.status.lock().unwrap() = 503;
    let two = Two::new(true, &["--push-test", &origin, "--push-wait-ms", WAIT]);
    turn_on(&two.phone, &service.target("one"));
    let ends = Instant::now() + PATIENCE;
    while service.count() == 0 {
        assert!(Instant::now() < ends, "nothing came");
        two.far.start("hello").await.done().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    two.near
        .server
        .post("/shared/remove", &json!({ "machine": two.id }));
    assert_eq!(two.phone.get(&two.at("")).status, 404);
    // For one that is on its way.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let before = service.count();
    tokio::time::sleep(Duration::from_millis(3000)).await;
    assert_eq!(service.count(), before, "notifications still go out");
}

/// 20 questions throw the pass of the app on the computer away.
#[tokio::test]
async fn a_phone_should_not_use_up_the_passes_of_the_app() {
    let two = Two::new(true, &[]);
    let path = format!("/servers/{}/pass", two.id);
    let pass = two.near.server.post(&path, &json!({})).json();
    let bearer = format!("Bearer {}", pass["pass"].as_str().unwrap());
    let port = two.far.server.ready["machinePort"].as_u64().unwrap() as u16;
    let headers = [("Host", "x"), ("Authorization", &*bearer)];
    let works = || raw(port, "GET", "/sessions", &headers, "").status;
    assert_eq!(works(), 200);
    for _ in 0..20 {
        let again = format!("{}?again=true", two.at(""));
        assert_eq!(two.phone.get(&again).status, 200);
    }
    assert_eq!(works(), 200, "the app lost its pass");
}

/// Passes all on to a real server. On a WebSocket, it then says what it likes.
fn hacked(port: u16, count: usize, size: usize) -> (u16, std::sync::mpsc::Receiver<()>) {
    let (said_all, all) = std::sync::mpsc::channel();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let own = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let said_all = said_all.clone();
            let client = client.unwrap();
            let server = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let (mut from, mut to) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            let (send, is_socket) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut bytes = [0; 65536];
                while let Ok(read @ 1..) = from.read(&mut bytes) {
                    let _ = send.send(bytes.starts_with(b"GET /ws"));
                    if to.write_all(&bytes[..read]).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(std::net::Shutdown::Write);
            });
            std::thread::spawn(move || {
                let (mut server, mut client) = (server, client);
                let mut bytes = [0; 65536];
                let Ok(true) = is_socket.recv() else {
                    let _ = std::io::copy(&mut server, &mut client);
                    return;
                };
                // The answer to the upgrade, and nothing after it.
                let read = server.read(&mut bytes).unwrap();
                client.write_all(&bytes[..read]).unwrap();
                for number in 0..count {
                    let session = json!({
                        "id": format!("{number}-{}", "x".repeat(size)), "project": "p",
                        "agent": "fake", "status": "done", "statusAt": 1, "waiting": null,
                        "settled": false, "live": false,
                    });
                    let text = json!({ "type": "session", "session": session }).to_string();
                    let mut frame = vec![0x81, 127];
                    frame.extend_from_slice(&(text.len() as u64).to_be_bytes());
                    frame.extend_from_slice(text.as_bytes());
                    if client.write_all(&frame).is_err() {
                        break;
                    }
                }
                let _ = said_all.send(());
                // Open until the other side has enough.
                let _ = client.read(&mut bytes);
            });
        }
    });
    (own, all)
}

fn memory(server: &Server) -> u64 {
    let text = std::fs::read_to_string(format!("/proc/{}/status", server.child.id())).unwrap();
    let line = text.lines().find(|line| line.starts_with("VmRSS:"));
    let size = line.unwrap().split_whitespace().nth(1).unwrap();
    size.parse::<u64>().unwrap() / 1024
}

/// This server keeps the id of each session that the other one makes up.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_hacked_server_should_not_use_up_the_memory_of_this_one() {
    let service = Service::start();
    let origin = service.origin();
    let two = Two::new(true, &["--push-test", &origin, "--push-wait-ms", WAIT]);
    let port = two.far.server.ready["machinePort"].as_u64().unwrap() as u16;
    let (port, all) = hacked(port, 300, 1024 * 1024);
    let address = format!("http://127.0.0.1:{port}");
    let item = json!({
        "item": format!("machine/{}", two.id),
        "content": { "name": "hetzner-1", "addresses": [address] },
    });
    two.far.server.post("/shared/items", &item);
    let ends = Instant::now() + PATIENCE;
    while !shared(&two.near.server).to_string().contains(&address) {
        assert!(Instant::now() < ends, "the address does not arrive");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let before = memory(&two.near.server);
    turn_on(&two.phone, &service.target("one"));
    all.recv_timeout(Duration::from_secs(60)).unwrap();
    let after = memory(&two.near.server);
    assert!(after < before + 100, "from {before} MB to {after} MB");
}

/// More ways to write an address.
#[tokio::test]
async fn paths_and_methods_should_not_be_read_in_two_ways() {
    let two = Two::new(true, &[]);
    allow(&two.near.server, &two.id, false);
    let (phone, id) = (&two.phone, &two.id);
    for path in [
        format!("//far/{id}/variables"),
        format!("/far//{id}/sessions"),
        format!("/far/{id}//sessions"),
        format!("/far/{id}/sessions/"),
        format!("/far/{id}/%73essions"),
        format!("/far/{id}/sessions%2f..%2fvariables"),
        format!("/far/{id}/sessions/..%2f..%2fvariables/rows"),
        format!("/far/{id}/sessions/x;y/rows"),
        format!("/far/{id}/sessions/x/rows/y/output/z"),
        format!("/far/{id}/ws/"),
        format!("/far/{id}/%77s"),
        format!("/far/{}/variables", id.to_uppercase()),
        format!("/far/{id}%00/sessions"),
        format!("http://127.0.0.1/far/{id}/variables"),
    ] {
        let status = phone.get(&path).status;
        assert!(matches!(status, 400 | 404), "{path}: {status}");
    }
    let base = [
        ("Host", HOST),
        ("Cookie", &*phone.cookie),
        ("Origin", ORIGIN),
    ];
    for method in ["PUT", "DELETE", "PATCH", "OPTIONS", "HEAD"] {
        let status = raw(phone.port, method, &two.at("/variables"), &base, "").status;
        assert!(matches!(status, 404 | 405), "{method}: {status}");
    }
    // The phone can't choose the credentials, the host or another method at the other side.
    for (name, value) in [
        ("Authorization", "Bearer x"),
        ("X-HTTP-Method-Override", "DELETE"),
        ("X-Forwarded-Host", "x"),
    ] {
        let headers = [&base[..], &[(name, value)]].concat();
        let answer = raw(phone.port, "GET", &two.at("/sessions"), &headers, "");
        assert_eq!(answer.status, 200, "{name}");
    }
    // Another site, another origin, another host.
    let (good, cookie) = (two.at("/sessions"), &*phone.cookie);
    for headers in [
        [
            ("Host", HOST),
            ("Cookie", cookie),
            ("Origin", "https://example.com"),
        ],
        [
            ("Host", "example.com"),
            ("Cookie", cookie),
            ("Origin", ORIGIN),
        ],
        [
            ("Host", HOST),
            ("Cookie", cookie),
            ("Sec-Fetch-Site", "same-site"),
        ],
        [
            ("Host", HOST),
            ("Cookie", cookie),
            ("Sec-Fetch-Site", "cross-site"),
        ],
    ] {
        for path in [&good, "/projects", "/shared", "/push"] {
            assert_eq!(raw(phone.port, "GET", path, &headers, "").status, 403);
        }
    }
    let no_origin = [("Host", HOST), ("Cookie", cookie)];
    for path in [&good, "/sessions", "/push", "/push/off"] {
        assert_eq!(raw(phone.port, "POST", path, &no_origin, "{}").status, 403);
    }
}

/// A message that two readers could read differently.
#[tokio::test]
async fn messages_should_not_be_read_in_two_ways() {
    let two = Two::new(true, &[]);
    let mut socket = two.phone.socket_at(&two.at("/ws")).await;
    for text in [
        r#"{"type":"ping","type":"term_open","id":1,"termId":1,"cols":80,"rows":24,"mode":"shell"}"#,
        r#"{"type":"ping","typ\u0065":"term_open","id":1,"termId":1,"cols":80,"rows":24,"mode":"shell"}"#,
        r#"["term_open",1,80,24,"shell",null]"#,
        r#"{"type":"set_option","sessionId":"a","optionId":"mode","value":"auto"}"#,
        r#"{"type":"retry","sessionId":"a"}"#,
        r#"{"type":"sign_in_open","agent":"fake"}"#,
    ] {
        socket.send_text(text).await;
        assert_eq!(socket.next().await.unwrap()["type"], "error", "{text}");
    }
}

/// A WebSocket that gives its place to another one stays open.
#[tokio::test]
async fn there_should_be_at_most_50_connections() {
    let two = Two::new(true, &[]);
    let mut phones = vec![two.phone.clone()];
    for number in 1..7 {
        phones.push(connect(&two.near.server, &format!("phone {number}")));
    }
    let mut open = Vec::new();
    for phone in &phones {
        for path in ["/ws".to_owned(), two.at("/ws")] {
            for _ in 0..4 {
                open.push(phone.socket_at(&path).await);
            }
        }
    }
    let mut alive = 0;
    for socket in &mut open {
        socket.send(json!({ "type": "ping", "id": 1 })).await;
        while let Some(message) = socket.next().await {
            if message["type"] == "pong" {
                alive += 1;
                break;
            }
        }
    }
    assert!(alive <= 50, "{alive} are open");
}
