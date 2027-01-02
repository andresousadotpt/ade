//! The port for phones. `docs/phone.md` is the contract.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::agents::{Chat, Home};
use crate::support::{Answer, Server, Socket, TOKEN, folder_contains, raw, raw_bytes, seed};

pub const ORIGIN: &str = "https://made-up.example.ts.net";
pub const HOST: &str = "made-up.example.ts.net";
const INDEX: &str = "<!doctype html><title>phone</title>";

/// A server with a port for phones, its data, and its logs.
struct Place {
    folder: tempfile::TempDir,
    server: Server,
}

/// Something that talks to the port for phones, with or without a cookie.
#[derive(Clone)]
pub struct Phone {
    pub port: u16,
    pub cookie: String,
}

pub fn make_app(folder: &Path) -> String {
    let app = folder.join("app");
    std::fs::create_dir_all(app.join("assets")).unwrap();
    std::fs::write(app.join("index.html"), INDEX).unwrap();
    std::fs::write(app.join("app.webmanifest"), "{}").unwrap();
    std::fs::write(app.join("icon-maskable.png"), "png").unwrap();
    std::fs::write(app.join("assets/index-Bq3_x9Zk.js"), "start()").unwrap();
    std::fs::write(app.join(".hidden"), "hidden").unwrap();
    std::fs::create_dir_all(folder.join("outside")).unwrap();
    std::fs::write(folder.join("outside/file.txt"), "outside").unwrap();
    for (target, link) in [("../outside/file.txt", "link.txt"), ("../outside", "up")] {
        let _ = std::os::unix::fs::symlink(target, app.join(link));
    }
    app.to_str().unwrap().to_owned()
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        seed(folder.path(), 2, 1_000);
        Self::in_folder(folder, ORIGIN, &[])
    }

    fn in_folder(folder: tempfile::TempDir, origin: &str, more: &[&str]) -> Self {
        let server = Self::serve(folder.path(), origin, more);
        Self { folder, server }
    }

    fn serve(folder: &Path, origin: &str, more: &[&str]) -> Server {
        let app = make_app(folder);
        let logs = File::options()
            .create(true)
            .append(true)
            .open(folder.join("logs"))
            .unwrap();
        let flags = [
            "--bench",
            "--phone-port",
            "0",
            "--phone-origin",
            origin,
            "--phone-files",
            &app,
        ];
        Server::start_to(folder, &[&flags, more].concat(), Some(TOKEN), logs.into())
    }

    fn restart(&mut self, change: impl FnOnce(&Connection)) {
        let _ = self.server.child.kill();
        let _ = self.server.child.wait();
        change(&Connection::open(self.folder.path().join("ade.sqlite3")).unwrap());
        self.server = Self::serve(self.folder.path(), ORIGIN, &[]);
    }

    fn stranger(&self) -> Phone {
        Phone {
            port: phone_port(&self.server),
            cookie: String::new(),
        }
    }

    fn code(&self) -> String {
        new_code(&self.server)
    }

    fn connect(&self, name: &str) -> Phone {
        connect(&self.server, name)
    }

    fn phones(&self) -> Vec<Value> {
        let listed = self.server.get("/phones").json();
        listed["phones"].as_array().unwrap().clone()
    }

    fn remove(&self, phone: &Value) -> Answer {
        let path = format!("/phones/{}/remove", phone["id"].as_str().unwrap());
        self.server.try_post(&path, &json!({}))
    }
}

fn phone_port(server: &Server) -> u16 {
    let port = server.ready["phonePort"].as_u64();
    port.expect("no phonePort in the ready line") as u16
}

fn new_code(server: &Server) -> String {
    let answer = server.post("/phones/code", &json!({})).json();
    answer["code"].as_str().unwrap().to_owned()
}

/// Lets in a new phone.
pub fn connect(server: &Server, name: &str) -> Phone {
    let stranger = Phone {
        port: phone_port(server),
        cookie: String::new(),
    };
    let answer = stranger.pair(&new_code(server), name);
    assert_eq!((answer.status, &*answer.body), (200, r#"{"ok":true}"#));
    let cookie = answer.cookie.unwrap();
    Phone {
        cookie: cookie.split(';').next().unwrap().to_owned(),
        ..stranger
    }
}

/// A wrong code with the right form.
fn other_than(code: &str) -> String {
    let first = if code.starts_with('A') { "B" } else { "A" };
    format!("{first}{}", &code[1..])
}

impl Phone {
    pub fn get(&self, path: &str) -> Answer {
        let headers = [("Host", HOST), ("Cookie", &self.cookie)];
        raw(self.port, "GET", path, &headers, "")
    }

    pub fn post(&self, path: &str, body: &Value) -> Answer {
        let headers = [
            ("Host", HOST),
            ("Cookie", &self.cookie),
            ("Origin", ORIGIN),
            ("Sec-Fetch-Site", "same-origin"),
            ("Content-Type", "application/json"),
        ];
        raw(self.port, "POST", path, &headers, &body.to_string())
    }

    fn pair(&self, code: &str, name: &str) -> Answer {
        self.post("/pair", &json!({ "code": code, "name": name }))
    }

    async fn open(&self) -> Option<Socket> {
        self.open_at("/ws").await
    }

    pub async fn open_at(&self, path: &str) -> Option<Socket> {
        let headers = [
            ("Host", HOST),
            ("Origin", ORIGIN),
            ("Cookie", &*self.cookie),
        ];
        Socket::open_at(self.port, path, &headers).await.ok()
    }

    pub async fn socket(&self) -> Socket {
        self.socket_at("/ws").await
    }

    pub async fn socket_at(&self, path: &str) -> Socket {
        let mut socket = self.open_at(path).await.expect("no connection");
        socket.send(json!({ "type": "hello" })).await;
        assert_eq!(socket.next().await.unwrap()["type"], "ready");
        socket
    }
}

/// Reads to the end, and gives the code that the server closed with.
pub async fn close_code(socket: &mut Socket) -> Option<u16> {
    let read = async {
        while let Some(message) = socket.message().await {
            if let Message::Close(frame) = message {
                return frame.map(|frame| frame.code.into());
            }
        }
        None
    };
    let patience = tokio::time::timeout(Duration::from_secs(5), read);
    patience.await.expect("the connection stays open")
}

// ---- Start ----

#[test]
fn the_three_options_should_go_together_and_be_checked() {
    let folder = tempfile::tempdir().unwrap();
    let app = make_app(folder.path());
    let refused = |flags: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ade-daemon"))
            .args(["--port", "0", "--data"])
            .arg(folder.path())
            .args(flags)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success(), "{flags:?}");
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(!text.contains("made-up"), "{text}");
    };
    let (port, origin, files) = (
        ["--phone-port", "0"],
        ["--phone-origin", ORIGIN],
        ["--phone-files", &app],
    );
    for some in [
        &[port][..],
        &[origin],
        &[files],
        &[port, origin],
        &[port, files],
        &[origin, files],
    ] {
        refused(&some.concat());
    }
    for origin in [
        "http://made-up.example",
        "https://",
        "https://made-up.example/path",
        "https://made-up.example:0",
        "https://user@made-up.example",
        "https://made-up.example; script-src *",
        "http://localhost",
        "http://localhost:x",
        "http://127.0.0.1:7422",
        "made-up.example",
    ] {
        refused(&[port, ["--phone-origin", origin], files].concat());
    }
    let empty = folder.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    refused(&[port, origin, ["--phone-files", empty.to_str().unwrap()]].concat());
}

#[test]
fn without_the_options_there_should_be_no_phone_port() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    assert_eq!(server.ready.get("phonePort"), None);
    let listed = server.get("/phones").json();
    assert_eq!(
        listed,
        json!({ "address": null, "port": null, "phones": [] })
    );
    let refused = server.try_post("/phones/code", &json!({}));
    assert_eq!(refused.status, 409);
    assert!(refused.json()["error"].is_string());
}

// ---- Connecting ----

#[test]
fn a_right_code_should_connect_one_phone_once() {
    let place = Place::new();
    let made = place.server.post("/phones/code", &json!({})).json();
    let code = made["code"].as_str().unwrap();
    assert_eq!(code.len(), 6);
    assert!(
        code.bytes()
            .all(|b| b"ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(&b))
    );

    let stranger = place.stranger();
    let answer = stranger.pair(&format!(" {} ", code.to_lowercase()), " My phone ");
    assert_eq!((answer.status, &*answer.body), (200, r#"{"ok":true}"#));
    let cookie = answer.cookie.unwrap();
    let (pair, rules) = cookie.split_once("; ").unwrap();
    let key = pair.strip_prefix("__Host-ade=").unwrap();
    assert_eq!(key.len(), 64);
    for rule in ["Secure", "HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(rules.split("; ").any(|r| r == rule), "{rule}: {rules}");
    }

    let phone = Phone {
        cookie: pair.to_owned(),
        ..stranger.clone()
    };
    let me = phone.get("/me");
    assert_eq!((me.status, me.json()), (200, json!({ "name": "My phone" })));
    // Other cookies may come along.
    let more = Phone {
        cookie: format!("a=b; {pair}; c"),
        ..stranger.clone()
    };
    assert_eq!(more.get("/me").status, 200);

    let again = stranger.pair(code, "Second");
    assert_eq!(again.status, 403);
    let second = place.connect("Second");
    assert_ne!(second.cookie, phone.cookie);
    assert_eq!(phone.get("/me").json()["name"], "My phone");
    assert_eq!(second.get("/me").json()["name"], "Second");

    let listed = place.server.get("/phones").json();
    assert_eq!(listed["address"], ORIGIN);
    assert_eq!(listed["port"], place.server.ready["phonePort"]);
    let phones = listed["phones"].as_array().unwrap();
    assert_eq!(phones.len(), 2);
    assert_eq!(phones[0]["name"], "My phone");
    assert_eq!(phones[0]["connected"], false);
    assert!(phones[0]["lastSeenAt"].as_i64() >= phones[0]["addedAt"].as_i64());
    assert!(!listed.to_string().contains(key));
}

#[test]
fn every_code_that_does_not_work_should_get_the_same_answer() {
    let folder = tempfile::tempdir().unwrap();
    let place = Place::in_folder(folder, ORIGIN, &["--phone-code-seconds", "2"]);
    let stranger = place.stranger();
    let none = stranger.pair("ABCDEF", "x");
    assert_eq!(none.status, 403);
    let same = |answer: Answer| {
        assert_eq!((answer.status, &answer.body), (403, &none.body));
        let without_date =
            |answer: &Answer| answer.head.split("\r\ndate:").next().map(str::to_owned);
        assert_eq!(without_date(&answer), without_date(&none));
    };

    let code = place.code();
    same(stranger.pair(&other_than(&code), "x"));
    same(stranger.pair("", "x"));
    same(stranger.pair(&code.repeat(50), "x"));

    let replaced = place.code();
    let code = place.code();
    same(stranger.pair(&replaced, "x"));
    assert_eq!(stranger.pair(&code, "x").status, 200);
    same(stranger.pair(&code, "x"));

    let old = place.code();
    std::thread::sleep(Duration::from_millis(2_100));
    same(stranger.pair(&old, "x"));
    assert_eq!(place.phones().len(), 1);
}

#[test]
fn a_code_should_be_gone_after_5_wrong_tries() {
    let place = Place::new();
    let stranger = place.stranger();
    let code = place.code();
    for _ in 0..4 {
        assert_eq!(stranger.pair(&other_than(&code), "x").status, 403);
    }
    assert_eq!(stranger.pair(&code, "fifth").status, 200);

    let code = place.code();
    for _ in 0..5 {
        assert_eq!(stranger.pair(&other_than(&code), "x").status, 403);
    }
    assert_eq!(stranger.pair(&code, "sixth").status, 403);
    // The user can always make a new one.
    place.connect("after");
    assert_eq!(place.phones().len(), 2);
}

#[test]
fn many_tries_at_once_should_not_get_more_than_5() {
    let place = Place::new();
    let stranger = place.stranger();
    for _ in 0..10 {
        let code = place.code();
        // The right code comes after 5 wrong ones have been answered, in a crowd of others.
        std::thread::scope(|scope| {
            let wrong: Vec<_> = (0..12)
                .map(|_| scope.spawn(|| stranger.pair(&other_than(&code), "x").status))
                .collect();
            let statuses: Vec<_> = wrong.into_iter().map(|t| t.join().unwrap()).collect();
            assert!(statuses.iter().all(|status| *status == 403));
        });
        assert_eq!(stranger.pair(&code, "x").status, 403);
    }

    // And one right code lets in only one phone, however many send it together.
    let code = place.code();
    let let_in = std::thread::scope(|scope| {
        let tries: Vec<_> = (0..12)
            .map(|_| scope.spawn(|| stranger.pair(&code, "x").status))
            .collect();
        let statuses = tries.into_iter().map(|t| t.join().unwrap());
        statuses.filter(|status| *status == 200).count()
    });
    assert_eq!(let_in, 1);
    assert_eq!(place.phones().len(), 1);
}

#[test]
fn a_mistake_in_the_request_should_use_up_no_try() {
    let place = Place::new();
    let stranger = place.stranger();
    let code = place.code();
    for name in ["", "   ", &"x".repeat(41), "a\nb", "a\u{202e}b"] {
        let answer = stranger.pair(&code, name);
        assert_eq!(answer.status, 400, "{name:?}");
        assert!(answer.json()["error"].is_string());
    }
    for body in [json!({}), json!({ "code": code }), json!([1])] {
        assert_eq!(stranger.post("/pair", &body).status, 400);
    }
    let long = json!({ "code": code, "name": "x", "more": "x".repeat(10_000) });
    assert_eq!(stranger.post("/pair", &long).status, 400);
    // A form of another site could send this kind of text.
    let headers = [
        ("Host", HOST),
        ("Origin", ORIGIN),
        ("Content-Type", "text/plain"),
    ];
    let body = json!({ "code": code, "name": "x" }).to_string();
    let port = stranger.port;
    assert_eq!(raw(port, "POST", "/pair", &headers, &body).status, 400);
    assert_eq!(stranger.pair(&code, &"é".repeat(40)).status, 200);
}

#[test]
fn there_should_be_at_most_20_phones() {
    let place = Place::new();
    for number in 0..20 {
        place.connect(&format!("phone {number}"));
    }
    let full = place.server.try_post("/phones/code", &json!({}));
    assert_eq!(full.status, 409);
    assert!(full.json()["error"].as_str().unwrap().contains("20"));
    assert_eq!(place.remove(&place.phones()[3]).status, 200);
    place.connect("new");
    assert_eq!(place.phones().len(), 20);
}

#[tokio::test]
async fn localhost_should_get_a_cookie_that_works_without_https() {
    let folder = tempfile::tempdir().unwrap();
    let origin = "http://localhost:7422";
    let place = Place::in_folder(folder, origin, &[]);
    let port = phone_port(&place.server);
    let headers = [
        ("Host", "localhost:7422"),
        ("Origin", origin),
        ("Content-Type", "application/json"),
    ];
    let body = json!({ "code": place.code(), "name": "test" }).to_string();
    let answer = raw(port, "POST", "/pair", &headers, &body);
    assert_eq!(answer.status, 200);
    let cookie = answer.cookie.unwrap();
    assert!(cookie.starts_with("ade="));
    assert!(!cookie.contains("Secure"));
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    assert!(
        answer
            .head
            .contains("connect-src 'self' ws://localhost:7422;")
    );
    let cookie = cookie.split(';').next().unwrap();
    let headers = [headers[0], headers[1], ("Cookie", cookie)];
    let mut socket = Socket::open_with(port, &headers).await.unwrap();
    socket.send(json!({ "type": "hello" })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "ready");
}

// ---- What is refused ----

#[test]
fn wrong_hosts_origins_and_sites_should_be_refused() {
    let place = Place::new();
    let phone = place.connect("phone");
    let status = |method: &str, path: &str, more: &[(&str, &str)]| {
        let cookie = [("Cookie", phone.cookie.as_str())];
        raw(phone.port, method, path, &[&cookie, more].concat(), "").status
    };
    let host = ("Host", HOST);
    let same = ("Sec-Fetch-Site", "same-origin");

    for wrong in [
        "127.0.0.1",
        "localhost",
        "made-up.example.ts.net:7422",
        "made-up.example.ts.net.evil.example",
        "evil.example",
        "",
    ] {
        for path in ["/", "/health", "/me", "/sessions"] {
            assert_eq!(status("GET", path, &[("Host", wrong)]), 403, "{wrong}");
        }
    }
    assert!(matches!(status("GET", "/me", &[]), 400 | 403));
    assert_eq!(
        status("GET", "/me", &[("Host", "MADE-UP.example.ts.net")]),
        200
    );

    for wrong in [
        "null",
        "https://evil.example",
        "http://made-up.example.ts.net",
        "https://made-up.example.ts.net:444",
        "app://ade",
        "http://localhost:5173",
    ] {
        for (method, path) in [("GET", "/"), ("GET", "/me"), ("POST", "/leave")] {
            let headers = [host, ("Origin", wrong)];
            assert_eq!(status(method, path, &headers), 403, "{wrong}");
        }
    }
    // A request that changes something must name its origin.
    assert_eq!(status("POST", "/leave", &[host, same]), 403);

    for site in ["cross-site", "same-site", "none"] {
        let site = ("Sec-Fetch-Site", site);
        assert_eq!(status("GET", "/me", &[host, site]), 403);
        assert_eq!(status("GET", "/health", &[host, site]), 403);
        let post = [host, ("Origin", ORIGIN), site];
        assert_eq!(status("POST", "/leave", &post), 403);
        // Opening the app from the Home Screen or a link.
        assert_eq!(status("GET", "/", &[host, site]), 200);
    }
    assert_eq!(status("GET", "/me", &[host, same, ("Origin", ORIGIN)]), 200);
}

#[tokio::test]
async fn a_phone_should_have_only_the_listed_requests() {
    let place = Place::new();
    let phone = place.connect("phone");
    let stranger = place.stranger();
    let made_up = Phone {
        cookie: format!("__Host-ade={}", "0".repeat(64)),
        ..stranger.clone()
    };

    for path in [
        "/me",
        "/agents",
        "/sessions",
        "/sessions/s1/rows",
        "/sessions/s1/rows?start=3&limit=2",
        "/sessions/s1/turns",
        "/sessions/s1/images",
        "/sessions/s1/commands",
        "/projects",
    ] {
        for nobody in [&stranger, &made_up] {
            let refused = nobody.get(path);
            assert_eq!(refused.status, 401, "{path}");
            assert!(!refused.body.contains("s1"));
        }
        let given = phone.get(path);
        assert_eq!(given.status, 200, "{path}");
        if path != "/me" {
            assert_eq!(given.body, place.server.get(path).body);
        }
    }
    // This session has no folder, which also the desktop is told.
    let path = "/sessions/s1/find?q=a";
    assert_eq!(stranger.get(path).status, 401);
    assert_eq!(made_up.get(path).status, 401);
    assert_eq!(phone.get(path).body, place.server.get(path).body);
    assert_eq!(phone.get(path).status, 400);
    let rows = place.server.get("/sessions/s1/rows?limit=200").json()["rows"].clone();
    let tool = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["outputBytes"].as_i64() > Some(0))
        .unwrap();
    let path = format!("/sessions/s1/rows/{}/output", tool["id"].as_str().unwrap());
    assert_eq!(stranger.get(&path).status, 401);
    assert_eq!(phone.get(&path).body, place.server.get(&path).body);

    // The pretend picture is only a header, and has no pixels to show.
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";
    let upload = |caller: &Phone| {
        let headers = [
            ("Host", HOST),
            ("Cookie", &*caller.cookie),
            ("Origin", ORIGIN),
        ];
        raw_bytes(caller.port, "POST", "/images?name=a.png", &headers, png)
    };
    assert_eq!(upload(&stranger).status, 401);
    let image = upload(&phone).json()["image"].clone();
    let path = format!("/images/{}", image["id"].as_str().unwrap());
    assert_eq!(stranger.get(&path).status, 401);
    let given = phone.get(&path);
    assert_eq!(given.bytes, png);
    assert!(given.head.contains("cache-control: private"));

    let id = place.phones()[0]["id"].as_str().unwrap().to_owned();
    let remove = format!("/phones/{id}/remove");
    let session = json!({ "agent": "fake", "folder": "/", "text": "x" });
    for caller in [&stranger, &made_up, &phone] {
        for path in [
            "/phones",
            "/phones/code",
            "/diff/bench",
            "/bench/memory",
            "/sessions/s1/options",
            "/sessions/s1/search?q=a",
            "/search?q=abc",
            "/sessions/s1/written",
            "/sessions/s1/back?row=0",
            "/sessions/s1/result",
            "/sessions/s1/files",
            "/sessions/s1/file?path=a",
            "/computer",
            "/variables",
            "/mcp",
            "/tools",
            "/tools/signed-in",
        ] {
            assert_eq!(caller.get(path).status, 404, "{path}");
        }
        for path in [
            "/phones/code",
            &remove,
            "/copies/remove",
            "/variables",
            "/variables/x",
            "/sessions/s1/secrets/x",
            "/sessions/s1/commands/x",
            "/sessions/s1/back",
            "/sessions/several",
            "/sessions/s1/keep",
            "/mcp",
            "/tools",
            "/tools/await",
            "/bench/load",
            "/bench/drop",
        ] {
            let status = caller.post(path, &session).status;
            assert!(matches!(status, 401 | 404 | 405), "{path}: {status}");
        }
        for path in ["/sessions/s1/rows", "/agents", "/me", "/health", "/"] {
            let status = caller.post(path, &json!({})).status;
            assert!(matches!(status, 401 | 405), "{path}: {status}");
        }
    }

    // Each key opens only its own door.
    let bearer = format!("Bearer {TOKEN}");
    let token = [("Host", HOST), ("Authorization", &*bearer)];
    assert_eq!(raw(phone.port, "GET", "/sessions", &token, "").status, 401);
    let token = Phone {
        cookie: format!("__Host-ade={TOKEN}"),
        ..stranger.clone()
    };
    assert_eq!(token.get("/sessions").status, 401);
    let key = phone.cookie.strip_prefix("__Host-ade=").unwrap();
    let bearer = format!("Bearer {key}");
    let port = place.server.port;
    for headers in [
        [("Host", "localhost"), ("Authorization", &*bearer)],
        [("Host", "localhost"), ("Cookie", &*phone.cookie)],
    ] {
        assert_eq!(raw(port, "GET", "/sessions", &headers, "").status, 401);
        assert_eq!(raw(port, "GET", "/phones", &headers, "").status, 401);
    }
    let mut socket = Socket::open(port, None).await.unwrap();
    socket.send(json!({ "type": "hello", "token": key })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");
    assert_eq!(socket.next().await, None);
    assert_eq!(phone.get("/me").status, 200);
}

#[tokio::test]
async fn a_web_socket_should_need_the_cookie_and_the_origin() {
    let place = Place::new();
    let phone = place.connect("phone");
    let (host, origin, cookie) = (
        ("Host", HOST),
        ("Origin", ORIGIN),
        ("Cookie", phone.cookie.as_str()),
    );
    for headers in [
        &[host, origin][..],
        &[host, cookie],
        &[origin, cookie],
        &[host, cookie, ("Origin", "app://ade")],
        &[host, cookie, origin, ("Sec-Fetch-Site", "cross-site")],
    ] {
        assert!(Socket::open_with(phone.port, headers).await.is_err());
    }
    // The first message must still be hello.
    let mut socket = phone.open().await.unwrap();
    socket.subscribe("s1", 0).await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");
    assert_eq!(socket.next().await, None);
}

#[tokio::test]
async fn a_phone_should_send_only_the_listed_messages() {
    let place = Place::new();
    let mut socket = place.connect("phone").socket().await;
    for refused in [
        json!({ "type": "term_open", "termId": 1, "cols": 80, "rows": 24, "mode": "shell" }),
        json!({ "type": "term_input", "termId": 1, "data": "x" }),
        json!({ "type": "term_resize", "termId": 1, "cols": 80, "rows": 24 }),
        json!({ "type": "term_ack", "termId": 1, "bytes": 1 }),
        json!({ "type": "term_close", "termId": 1 }),
        json!({ "type": "retry", "sessionId": "s1" }),
        json!({ "type": "set_option", "sessionId": "s1", "optionId": "model", "value": "x" }),
        json!({ "type": "sign_in_open", "agent": "fake" }),
        json!({ "type": "sign_in_start", "agent": "fake", "methodId": "x" }),
        json!({ "type": "sign_in_link", "agent": "fake", "linkId": "x", "accept": true }),
        json!({ "type": "sign_in_cancel", "agent": "fake" }),
        json!({ "type": "sign_in_close", "agent": "fake" }),
        json!({ "type": "sign_out", "agent": "fake" }),
    ] {
        socket.send(refused.clone()).await;
        let error = socket.next().await.unwrap();
        assert_eq!(error["type"], "error", "{refused}");
        assert_eq!(error["message"], "a phone cannot do this", "{refused}");
    }
    for kind in ["waiting_remove", "waiting_now", "waiting_resume"] {
        socket
            .send(json!({ "type": kind, "sessionId": "s1", "id": "x" }))
            .await;
        let error = socket.next().await.unwrap();
        assert_eq!(error["message"], "this session has no agent", "{kind}");
    }
    socket.send(json!({ "type": "nothing" })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");
    socket.send(json!({ "type": "ping", "id": 7 })).await;
    assert_eq!(
        socket.next().await.unwrap(),
        json!({ "type": "pong", "id": 7 })
    );
}

// ---- Files ----

#[test]
fn files_should_be_served_by_exact_name_with_strict_headers() {
    let place = Place::new();
    let stranger = place.stranger();
    let app = place.folder.path().join("app");
    std::fs::write(app.join("later.txt"), "later").unwrap();
    std::fs::write(app.join("index.html"), "changed").unwrap();

    for (path, content_type, body, keep) in [
        ("/", "text/html; charset=utf-8", INDEX, false),
        ("/index.html", "text/html; charset=utf-8", INDEX, false),
        ("/app.webmanifest", "application/manifest+json", "{}", false),
        ("/icon-maskable.png", "image/png", "png", false),
        (
            "/assets/index-Bq3_x9Zk.js",
            "text/javascript; charset=utf-8",
            "start()",
            true,
        ),
    ] {
        let answer = stranger.get(path);
        assert_eq!((answer.status, &*answer.body), (200, body), "{path}");
        let has = |line: &str| answer.head.lines().any(|l| l == line);
        assert!(has(&format!("content-type: {content_type}")), "{path}");
        assert_eq!(has("cache-control: no-store"), !keep, "{path}");
        assert_eq!(answer.head.contains("immutable"), keep, "{path}");
    }
    for path in [
        "/later.txt",
        "/link.txt",
        "/up/file.txt",
        "/.hidden",
        "/assets",
        "/assets/",
        "/INDEX.html",
        "/../outside/file.txt",
        "/assets/../../outside/file.txt",
        "/%2e%2e/outside/file.txt",
        "//index.html",
        "/index.html/",
    ] {
        assert_eq!(stranger.get(path).status, 404, "{path}");
    }
    let phone = place.connect("phone");
    for answer in [
        stranger.get("/"),
        stranger.get("/nothing"),
        stranger.get("/me"),
        stranger.pair("x", "x"),
        phone.get("/sessions"),
        raw(phone.port, "GET", "/", &[("Host", "evil.example")], ""),
    ] {
        for part in [
            "default-src 'none'",
            "script-src 'self';",
            "img-src 'self' data: blob:;",
            "connect-src 'self' wss://made-up.example.ts.net;",
            "frame-ancestors 'none'",
            "referrer-policy: no-referrer",
            "x-content-type-options: nosniff",
            "cache-control: no-store",
        ] {
            assert!(answer.head.contains(part), "{part}: {}", answer.head);
        }
        assert!(!answer.head.contains("access-control"));
    }
    let head = raw(phone.port, "HEAD", "/", &[("Host", HOST)], "");
    assert_eq!((head.status, &*head.body), (200, ""));
}

// ---- Removing ----

#[tokio::test]
async fn removing_a_phone_should_close_its_connections_at_once() {
    let mut place = Place::new();
    let phone = place.connect("first");
    let other = place.connect("second");
    let mut sockets = [phone.socket().await, phone.socket().await];
    let mut silent = phone.open().await.unwrap();
    let mut staying = other.socket().await;
    let listed = place.phones();
    assert_eq!(
        (&listed[0]["connected"], &listed[1]["connected"]),
        (&json!(true), &json!(true))
    );
    // Messages that wait unread must not hide the reason.
    place.server.load(&["s1", "s2"], 5_000);
    sockets[0].subscribe("s1", 0).await;

    let start = Instant::now();
    assert_eq!(place.remove(&listed[0]).body, r#"{"ok":true}"#);
    for socket in sockets.iter_mut().chain([&mut silent]) {
        assert_eq!(close_code(socket).await, Some(4401));
    }
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(phone.get("/me").status, 401);
    assert!(phone.open().await.is_none());
    assert_eq!(place.remove(&listed[0]).status, 404);

    place.server.post("/bench/stop", &json!({}));
    staying.send(json!({ "type": "ping", "id": 1 })).await;
    staying.next_of("pong").await;
    assert_eq!(other.get("/me").status, 200);
    drop(staying);

    place.restart(|_| {});
    let port = phone_port(&place.server);
    assert_eq!(Phone { port, ..phone }.get("/me").status, 401);
    assert_eq!(Phone { port, ..other }.get("/me").status, 200);
}

#[tokio::test]
async fn a_phone_should_be_able_to_leave() {
    let place = Place::new();
    let phone = place.connect("phone");
    let mut socket = phone.socket().await;
    let answer = phone.post("/leave", &json!({}));
    assert_eq!((answer.status, &*answer.body), (200, r#"{"ok":true}"#));
    let cookie = answer.cookie.unwrap();
    assert!(
        cookie.starts_with("__Host-ade=; Max-Age=0; Path=/;"),
        "{cookie}"
    );
    assert!(cookie.contains("Secure"));
    assert_eq!(close_code(&mut socket).await, Some(4401));
    assert_eq!(phone.get("/me").status, 401);
    assert!(place.phones().is_empty());
}

#[test]
fn a_phone_should_be_removed_after_90_days() {
    let mut place = Place::new();
    let [away, near] = ["away", "near"].map(|name| place.connect(name));
    place.restart(|conn| {
        for (name, days) in [("away", 91), ("near", 89)] {
            let change = "UPDATE phones SET last_seen_at = last_seen_at - ?2 WHERE name = ?1";
            let ms = days * 24 * 60 * 60 * 1000_i64;
            assert_eq!(conn.execute(change, (name, ms)).unwrap(), 1);
        }
    });
    let port = phone_port(&place.server);
    assert_eq!(Phone { port, ..away }.get("/me").status, 401);
    let near = Phone { port, ..near };
    assert_eq!(near.get("/me").status, 200);
    let listed = place.phones();
    assert_eq!(listed.len(), 1);
    let age = place.server.get("/phones").json()["phones"][0]["lastSeenAt"]
        .as_i64()
        .unwrap()
        - listed[0]["addedAt"].as_i64().unwrap();
    assert!((0..60_000).contains(&age), "being here was not noted");
    // The list and the date reach the disk, a moment after the answer.
    std::thread::sleep(Duration::from_millis(300));
    place.restart(|conn| {
        let count = "SELECT count(*) FROM phones WHERE last_seen_at >= added_at";
        let count: i64 = conn.query_row(count, [], |row| row.get(0)).unwrap();
        assert_eq!(count, 1);
    });
}

// ---- Limits ----

#[tokio::test]
async fn a_fifth_connection_should_close_the_oldest() {
    let place = Place::new();
    let phone = place.connect("phone");
    let mut sockets = Vec::new();
    for _ in 0..5 {
        sockets.push(phone.socket().await);
    }
    assert_eq!(close_code(&mut sockets[0]).await, Some(1013));
    for socket in &mut sockets[1..] {
        socket.send(json!({ "type": "ping", "id": 1 })).await;
        assert_eq!(socket.next().await.unwrap()["type"], "pong");
    }
    drop(sockets);
    for _ in 0..50 {
        if place.phones()[0]["connected"] == false {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the phone still counts as connected");
}

#[tokio::test]
async fn strangers_who_hold_connections_should_not_keep_phones_out() {
    let place = Place::new();
    let phone = place.connect("phone");
    let mut socket = phone.socket().await;
    let hold = |text: String| {
        let mut stream = TcpStream::connect(("127.0.0.1", phone.port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        stream.set_nonblocking(true).unwrap();
        stream
    };
    let slow_body = format!(
        "POST /pair HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\n\
         Content-Type: application/json\r\nContent-Length: 100\r\n\r\n{{"
    );
    let ask = format!(
        "GET /me HTTP/1.1\r\nHost: {HOST}\r\nCookie: {}\r\n\r\n",
        phone.cookie
    );
    let mut kept = TcpStream::connect(("127.0.0.1", phone.port)).unwrap();
    let mut ask_again = || {
        kept.write_all(ask.as_bytes()).unwrap();
        let mut answer = [0; 2_000];
        let length = kept.read(&mut answer).unwrap();
        assert!(answer[..length].starts_with(b"HTTP/1.1 200"));
    };
    ask_again();
    let mut held = Vec::new();
    for number in 0..120 {
        held.push(hold(match number % 3 {
            0 => String::new(),
            1 => "GET / HTTP/1.1\r\nHo".to_owned(),
            _ => slow_body.clone(),
        }));
    }
    let start = Instant::now();
    assert_eq!(phone.get("/me").status, 200);
    let second = phone.socket().await;
    assert!(start.elapsed() < Duration::from_secs(1));
    ask_again();
    // The older ones close, and only as many as allowed stay open.
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let open = held
            .iter_mut()
            .filter_map(|stream| stream.read(&mut [0; 1]).err())
            .filter(|error| error.kind() == std::io::ErrorKind::WouldBlock)
            .count();
        assert!(open >= 40, "only {open} stay open");
        if open < 50 {
            break;
        }
        assert!(Instant::now() < end, "{open} stay open");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    socket.send(json!({ "type": "ping", "id": 1 })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "pong");
    drop(second);
}

#[tokio::test]
async fn a_connection_without_a_request_should_end() {
    let place = Place::new();
    let mut stream = TcpStream::connect(("127.0.0.1", place.stranger().port)).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let start = Instant::now();
    assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
    let time = start.elapsed().as_secs();
    assert!((9..13).contains(&time), "ended after {time} s");
}

#[tokio::test]
#[ignore = "takes 35 seconds"]
async fn a_phone_that_is_gone_without_a_word_should_not_stay_connected() {
    let place = Place::new();
    let phone = place.connect("phone");
    let mut here = place.connect("here").socket().await;
    // Nobody reads this one, so it gives no sign of life.
    let _gone = phone.socket().await;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(33) {
        // Reading answers the questions of the server.
        let _ = tokio::time::timeout(Duration::from_secs(1), here.message()).await;
    }
    let listed = place.phones();
    assert_eq!(listed[0]["connected"], false);
    assert_eq!(listed[1]["connected"], true);
}

// ---- Data ----

#[test]
fn an_old_database_should_still_open() {
    let mut place = Place::new();
    let before = place.server.get("/sessions").body;
    place.restart(|conn| conn.execute_batch("DROP TABLE phones").unwrap());
    assert_eq!(place.server.get("/sessions").body, before);
    assert_eq!(place.connect("phone").get("/me").status, 200);
}

#[tokio::test]
async fn keys_codes_and_names_should_be_in_no_log_and_keys_in_no_file() {
    let place = Place::new();
    let code = place.code();
    let stranger = place.stranger();
    let wrong = other_than(&code);
    assert_eq!(stranger.pair(&wrong, "Secret name").status, 403);
    let answer = stranger.pair(&code, "Secret name");
    let cookie = answer.cookie.unwrap();
    let phone = Phone {
        cookie: cookie.split(';').next().unwrap().to_owned(),
        ..stranger
    };
    let unused = place.code();
    let mut socket = phone.socket().await;
    socket.send(json!({ "type": "nothing" })).await;
    phone.get("/nothing");
    place.remove(&place.phones()[0]);
    close_code(&mut socket).await;

    let key = phone.cookie.strip_prefix("__Host-ade=").unwrap();
    for secret in [key, &code, &wrong, &unused, HOST] {
        assert!(!folder_contains(place.folder.path(), secret), "{secret}");
    }
    let logs = std::fs::read_to_string(place.folder.path().join("logs")).unwrap();
    assert!(
        !logs.contains("Secret name") && !logs.contains("phone"),
        "{logs}"
    );
}

// ---- Sessions ----

#[tokio::test]
async fn a_phone_should_lose_and_repeat_nothing_across_100_drops() {
    let place = Place::new();
    let phone = place.connect("phone");
    let mut last = place.server.last_seq("s1");
    let first = last;
    let mut texts = HashSet::new();
    place.server.load(&["s1"], 1_000);
    let mut read = async |socket: &mut Socket, count: usize, last: &mut i64| {
        for _ in 0..count {
            let Some(message) = socket.next().await else {
                return;
            };
            assert_ne!(message["type"], "reset");
            let events = message["events"].as_array().cloned().unwrap_or_default();
            for event in events {
                assert_eq!(event["seq"], *last + 1, "gap or repeat");
                *last += 1;
                texts.insert(*last);
            }
        }
    };
    for round in 0..100 {
        let mut socket = phone.socket().await;
        socket.subscribe("s1", last).await;
        read(&mut socket, round % 10, &mut last).await;
        place.server.post("/bench/drop", &json!({}));
        read(&mut socket, usize::MAX, &mut last).await;
    }
    let end = place.server.post("/bench/stop", &json!({})).json()["lastSeq"]["s1"]
        .as_i64()
        .unwrap();
    let mut socket = phone.socket().await;
    socket.subscribe("s1", last).await;
    while last < end {
        read(&mut socket, 1, &mut last).await;
    }
    assert_eq!(texts.len() as i64, end - first);
    assert!(end - first > 200, "the load was too small");
}

/// A server with the pretend agent and a port for phones.
pub fn home() -> (tempfile::TempDir, Home) {
    home_with(&[])
}

pub fn home_with(more: &[&str]) -> (tempfile::TempDir, Home) {
    let folder = tempfile::tempdir().unwrap();
    let app = make_app(folder.path());
    let flags = [
        "--phone-port",
        "0",
        "--phone-origin",
        ORIGIN,
        "--phone-files",
        &app,
    ];
    (folder, Home::with(&[], &[&flags, more].concat()))
}

async fn state_of_ask(chat: &Chat<'_>) -> Value {
    let rows = chat.page()["rows"].clone();
    let rows = rows.as_array().unwrap();
    rows.iter()
        .find(|row| row["type"] == "ask")
        .unwrap()
        .clone()
}

#[tokio::test]
async fn an_approval_should_take_one_answer_from_phone_or_desktop() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    for phone_first in [true, false] {
        let mut chat = home.start("ask").await;
        let ask = chat.asks(1).await.remove(0);
        let options = ask["options"].as_array().unwrap();
        let (one, two) = (&options[0]["id"], &options[1]["id"]);
        let mut socket = phone.socket().await;
        let answer = |option: &Value| {
            json!({
                "type": "answer", "sessionId": chat.id, "rowId": ask["rowId"], "optionId": option
            })
        };
        let (made_up, first, second) = (answer(&json!("made-up")), answer(one), answer(two));
        // An option that the agent did not offer changes nothing.
        socket.send(made_up).await;
        assert_eq!(socket.next_of("error").await["sessionId"], chat.id);

        if phone_first {
            socket.send(first).await;
            chat.done().await;
            chat.socket.send(second).await;
            chat.error().await;
        } else {
            chat.socket.send(first).await;
            chat.done().await;
            socket.send(second).await;
            assert_eq!(socket.next_of("error").await["sessionId"], chat.id);
        }
        let row = state_of_ask(&chat).await;
        assert!(row.to_string().contains(one.as_str().unwrap()), "{row}");
    }
}

#[tokio::test]
async fn a_phone_should_answer_a_question() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    let mut chat = home.start("question-one").await;
    let question = chat.question().await;
    let mut socket = phone.socket().await;
    socket
        .send(json!({
            "type": "reply", "sessionId": chat.id, "rowId": question["rowId"],
            "result": "answered", "content": { "question_0": "Keep it" },
        }))
        .await;
    let events = chat.done().await;
    let end = events.iter().find(|e| e["kind"] == "question_end").unwrap();
    assert_eq!(end["content"], json!({ "question_0": "Keep it" }));
}

#[tokio::test]
async fn answers_at_the_same_time_should_count_once() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    for _ in 0..10 {
        let mut chat = home.start("ask").await;
        let ask = chat.asks(1).await.remove(0);
        let mut sockets = [
            phone.socket().await,
            phone.socket().await,
            home.server.connect().await,
        ];
        let sent = sockets.iter_mut().enumerate().map(|(index, socket)| {
            let option = &ask["options"][index % 2]["id"];
            socket.send(json!({
                "type": "answer", "sessionId": chat.id, "rowId": ask["rowId"], "optionId": option
            }))
        });
        join_all(sent).await;
        let events = chat.done().await;
        let answered = events.iter().filter(|event| event["kind"] == "ask_end");
        assert_eq!(answered.count(), 1, "{events:?}");
    }
}

#[tokio::test]
async fn a_phone_should_follow_a_session_send_a_message_and_stop() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    assert_eq!(phone.get("/agents").body, home.server.get("/agents").body);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let mut socket = phone.socket().await;
    let prompt = json!({ "type": "prompt", "sessionId": chat.id, "text": "slow" });
    socket.send(prompt).await;
    chat.until(|event| event["kind"] == "text_delta").await;
    socket
        .send(json!({ "type": "stop", "sessionId": chat.id }))
        .await;
    chat.done().await;
    chat.closed_rows();
}

#[tokio::test]
async fn a_phone_should_settle_only_what_is_done() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    let mut chat = home.start("ask").await;
    let ask = chat.asks(1).await.remove(0);
    let path = format!("/sessions/{}/settle", chat.id);
    let settle = |settled: bool| phone.post(&path, &json!({ "settled": settled }));
    let refused = settle(true);
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert_eq!(state_of_ask(&chat).await["state"], "open");
    chat.answer(&ask, "reject").await;
    chat.done().await;
    assert_eq!(settle(true).json()["session"]["settled"], true);
    assert_eq!(settle(false).json()["session"]["settled"], false);
    assert_eq!(phone.post(&path, &json!({})).status, 400);
    let nobody = Phone {
        cookie: String::new(),
        ..phone.clone()
    };
    let path = format!("/sessions/{}/settle", chat.id);
    assert_eq!(nobody.post(&path, &json!({ "settled": true })).status, 401);
    assert_eq!(chat.page()["session"]["settled"], false);
}

#[tokio::test]
async fn a_phone_should_not_hear_about_variables() {
    let (_app, home) = home();
    let mut socket = connect(&home.server, "phone").socket().await;
    let mut app = home.server.connect().await;
    let port = json!({
        "name": "PORT", "kind": "plain", "value": "4000", "project": null, "environment": null,
    });
    let body = json!({ "variables": [port], "replace": false });
    assert_eq!(home.server.try_post("/variables", &body).status, 200);
    app.next_of("variables").await;
    // Something that it does hear about, later.
    let _chat = home.start("hello").await;
    loop {
        let message = socket.next().await.unwrap();
        assert_ne!(message["type"], "variables");
        if message["type"] == "sessions" || message["type"] == "session" {
            break;
        }
    }
}

#[tokio::test]
async fn the_server_should_stop_quickly_with_an_open_phone() {
    let mut place = Place::new();
    let mut socket = place.connect("phone").socket().await;
    let _idle = TcpStream::connect(("127.0.0.1", phone_port(&place.server))).unwrap();
    let start = Instant::now();
    place.server.signal("-TERM");
    assert_eq!(socket.next().await, None);
    assert!(place.server.child.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(1));
}
