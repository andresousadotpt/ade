//! Starts the real program on a free port, and talks to it like the app does.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const TOKEN: &str = "made-up-token-for-tests";
const PROGRAM: &str = env!("CARGO_BIN_EXE_ade-daemon");
pub const PATIENCE: Duration = Duration::from_secs(20);
/// Nobody can reach a computer that only controls others. It asks for news every 30 seconds.
pub const PATIENCE_FOR_CLIENTS: Duration = Duration::from_secs(50);

/// A port that is still free when a server starts for the second time. The system gives ports above
/// 32768 to others, so one of those can be gone in between.
pub fn lasting_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let start = u16::try_from(std::process::id() % 10_000).unwrap();
        let port = 20_000 + (start + count) % 10_000;
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

pub fn seed(folder: &Path, sessions: usize, events: usize) {
    let status = Command::new(PROGRAM)
        .args(["seed", "--sessions", &sessions.to_string()])
        .args(["--events", &events.to_string(), "--data"])
        .arg(folder)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

pub struct Server {
    pub child: Child,
    pub port: u16,
    pub ready: Value,
    pub token: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Answer {
    pub status: u16,
    /// In lower case.
    pub head: String,
    /// The cookie it sets, as sent.
    pub cookie: Option<String>,
    pub body: String,
    pub bytes: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

impl Server {
    pub fn start(folder: &Path) -> Self {
        Self::start_with(folder, &["--bench"], Some(TOKEN))
    }

    pub fn start_with(folder: &Path, flags: &[&str], token: Option<&str>) -> Self {
        Self::start_to(folder, flags, token, Stdio::inherit())
    }

    /// Like `start_with`, with a place for the logs.
    pub fn start_to(folder: &Path, flags: &[&str], token: Option<&str>, logs: Stdio) -> Self {
        Self::start_as(folder, flags, token, logs, &[])
    }

    /// Like `start_to`, with these variables.
    pub fn start_as(
        folder: &Path,
        flags: &[&str],
        token: Option<&str>,
        logs: Stdio,
        variables: &[(&str, OsString)],
    ) -> Self {
        let mut command = Command::new(PROGRAM);
        command
            .args(["--port", "0", "--data"])
            .arg(folder)
            .args(flags)
            // A plain shell without anyone's settings.
            .env("SHELL", "/bin/sh")
            .env("HOME", folder)
            .env("PS1", "$ ")
            .env("TMPDIR", folder)
            .env_remove("ENV")
            .env_remove("ADE_TOKEN")
            // No program that the server starts may get this.
            .env("ADE_EXTRA", "made-up")
            .envs(variables.iter().map(|(name, value)| (name, value)))
            .stdout(Stdio::piped())
            .stderr(logs);
        if let Some(token) = token {
            command.env("ADE_TOKEN", token);
        }
        let mut child = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let ready: Value = serde_json::from_str(&line).expect("no ready line");
        let port = ready["port"].as_u64().unwrap().try_into().unwrap();
        let token = token.or(ready["token"].as_str()).unwrap().to_owned();
        Self {
            child,
            port,
            ready,
            token,
        }
    }

    /// Sends `headers` and nothing else, so that a test can leave out or change any of them.
    pub fn raw(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        raw(self.port, method, path, headers, body)
    }

    pub fn get(&self, path: &str) -> Answer {
        let auth = format!("Bearer {}", self.token);
        self.raw(
            "GET",
            path,
            &[("Host", "localhost"), ("Authorization", &auth)],
            "",
        )
    }

    pub fn post(&self, path: &str, body: &Value) -> Answer {
        let answer = self.try_post(path, body);
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer
    }

    pub fn try_post(&self, path: &str, body: &Value) -> Answer {
        let auth = format!("Bearer {}", self.token);
        let headers = [
            ("Host", "127.0.0.1"),
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
        ];
        self.raw("POST", path, &headers, &body.to_string())
    }

    /// Sends a file as the body.
    pub fn upload(&self, path: &str, file: &[u8]) -> Answer {
        let auth = format!("Bearer {}", self.token);
        let headers = [("Host", "localhost"), ("Authorization", auth.as_str())];
        raw_bytes(self.port, "POST", path, &headers, file)
    }

    pub fn load(&self, sessions: &[&str], rate: u32) {
        let body = json!({ "sessions": sessions, "updatesPerSecond": rate });
        self.post("/bench/load", &body);
    }

    pub fn last_seq(&self, session: &str) -> i64 {
        self.get(&format!("/sessions/{session}/rows?limit=1"))
            .json()["seq"]
            .as_i64()
            .unwrap()
    }

    pub async fn connect(&self) -> Socket {
        let mut socket = Socket::open(self.port, None).await.unwrap();
        socket
            .send(json!({ "type": "hello", "token": self.token }))
            .await;
        assert_eq!(socket.next().await.unwrap()["type"], "ready");
        socket
    }

    pub fn signal(&self, name: &str) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill").args([name, &pid]).status().unwrap();
        assert!(sent.success());
    }
}

/// Sends one request with only these headers.
pub fn raw(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
    raw_bytes(port, method, path, headers, body.as_bytes())
}

pub fn raw_bytes(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    raw_unless_cut(port, method, path, headers, body).expect("no answer")
}

/// None when the server closes the connection in the place of an answer, as it does when the right
/// of its sender ends in the middle.
pub fn raw_unless_cut(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Option<Answer> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut request = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    // In one piece, because the server can answer and close as soon as it has seen the headers.
    // A large one can still be on its way then. What the server said before it closed counts.
    let closed = |error: std::io::Error| match error.kind() {
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset => (),
        _ => panic!("{error}"),
    };
    let all = [request.as_bytes(), body].concat();
    let _ = stream.write_all(&all).map_err(closed);
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).map_err(closed);
    let end = answer.windows(4).position(|part| part == b"\r\n\r\n")?;
    let bytes = answer.split_off(end + 4);
    let head = String::from_utf8(answer).unwrap();
    let head = head.trim_end();
    Some(Answer {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_ascii_lowercase(),
        cookie: head
            .lines()
            .find_map(|line| Some(line.split_once("set-cookie: ")?.1.to_owned())),
        body: String::from_utf8_lossy(&bytes).into_owned(),
        bytes,
    })
}

/// Whether any file in the folder, at any depth, has this text.
pub fn folder_contains(folder: &Path, text: &str) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return folder_contains(&path, text);
        }
        let bytes = std::fs::read(path).unwrap();
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

pub fn is_alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

pub async fn assert_ends(pid: &str) {
    for _ in 0..100 {
        if !is_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("still running: {pid} {}", command_of(pid));
}

pub fn command_of(pid: &str) -> String {
    let listed = Command::new("ps")
        .args(["-o", "command=", "-p", pid])
        .output()
        .unwrap();
    String::from_utf8(listed.stdout).unwrap()
}

pub struct Socket(WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>);

impl Socket {
    pub async fn open(port: u16, origin: Option<&str>) -> Result<Self, Box<Error>> {
        let headers: Vec<_> = origin
            .map(|origin| ("Origin", origin))
            .into_iter()
            .collect();
        Self::open_with(port, &headers).await
    }

    pub async fn open_with(
        port: u16,
        headers: &[(&'static str, &str)],
    ) -> Result<Self, Box<Error>> {
        Self::open_at(port, "/ws", headers).await
    }

    pub async fn open_at(
        port: u16,
        path: &str,
        headers: &[(&'static str, &str)],
    ) -> Result<Self, Box<Error>> {
        let mut request = format!("ws://127.0.0.1:{port}{path}")
            .into_client_request()
            .unwrap();
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        let (stream, _) = tokio_tungstenite::connect_async(request).await?;
        Ok(Self(stream))
    }

    pub async fn send(&mut self, message: Value) {
        // The server may have cut the connection. The next read shows it.
        let _ = self.0.send(Message::text(message.to_string())).await;
    }

    /// Sends this as it is.
    pub async fn send_text(&mut self, text: &str) {
        let _ = self.0.send(Message::text(text.to_owned())).await;
    }

    pub async fn subscribe(&mut self, session: &str, after: i64) {
        self.send(json!({ "type": "subscribe", "sessionId": session, "afterSeq": after }))
            .await;
    }

    /// The next message of any kind, or nothing when the connection has ended.
    pub async fn message(&mut self) -> Option<Message> {
        tokio::time::timeout(PATIENCE, self.0.next())
            .await
            .expect("no message in time")
            .and_then(Result::ok)
    }

    /// The next JSON message, or nothing when the connection has ended.
    pub async fn next(&mut self) -> Option<Value> {
        let next = async {
            loop {
                match self.message().await? {
                    Message::Text(text) => return Some(serde_json::from_str(&text).unwrap()),
                    Message::Close(_) => return None,
                    _ => {}
                }
            }
        };
        // Other kinds of messages can keep coming, so each of them alone has no say here.
        let patience = tokio::time::timeout(PATIENCE, next);
        patience.await.expect("no JSON message in time")
    }

    /// The next JSON message of type `kind`. Skips others.
    pub async fn next_of(&mut self, kind: &str) -> Value {
        loop {
            let message = self.next().await.expect("the connection ended");
            if message["type"] == kind {
                return message;
            }
        }
    }

    pub async fn open_terminal(&mut self, id: u32, mode: &str) {
        self.send(json!({
            "type": "term_open", "termId": id, "cols": 80, "rows": 24, "mode": mode
        }))
        .await;
    }

    pub async fn type_text(&mut self, id: u32, data: &str) {
        self.send(json!({ "type": "term_input", "termId": id, "data": data }))
            .await;
    }

    /// Reads output of terminal `id` until it contains `text`, and returns all of it.
    pub async fn read_until(&mut self, id: u32, text: &str) -> String {
        let mut seen = String::new();
        while !seen.contains(text) {
            if let Message::Binary(bytes) = self.message().await.expect("the connection ended") {
                assert_eq!(bytes[..4], id.to_le_bytes());
                seen.push_str(&String::from_utf8_lossy(&bytes[4..]));
            }
        }
        seen
    }

    /// Counts output bytes until none arrives for `quiet`.
    pub async fn count_output(&mut self, quiet: Duration) -> usize {
        let mut count = 0;
        while let Ok(Some(Ok(message))) = tokio::time::timeout(quiet, self.0.next()).await {
            if let Message::Binary(bytes) = message {
                count += bytes.len() - 4;
            }
        }
        count
    }
}
