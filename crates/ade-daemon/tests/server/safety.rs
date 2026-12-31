//! The safety rules of the contract.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::support::{Server, Socket, TOKEN, seed};
use serde_json::json;

const HOST: (&str, &str) = ("Host", "127.0.0.1");

#[test]
fn http_should_need_the_token_except_for_health() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    assert_eq!(
        server.ready.get("token"),
        None,
        "the given token was printed"
    );
    assert_eq!(
        server.raw("GET", "/health", &[HOST], "").body,
        r#"{"ok":true}"#
    );

    let prefix = format!("Bearer {}", &TOKEN[..5]);
    for path in ["/sessions", "/diff/bench", "/bench/memory", "/nothing"] {
        assert_eq!(server.raw("GET", path, &[HOST], "").status, 401);
        for wrong in ["Bearer wrong", "Bearer ", TOKEN, &prefix] {
            let headers = [HOST, ("Authorization", wrong)];
            assert_eq!(server.raw("GET", path, &headers, "").status, 401);
        }
    }
    assert_eq!(server.get("/sessions").status, 200);
}

#[test]
fn requests_should_be_refused_for_a_wrong_host_or_origin() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let status = |headers: &[(&str, &str)]| server.raw("GET", "/health", headers, "").status;

    for host in [
        "evil.example",
        "127.0.0.1.evil.example",
        "localhost.evil:80",
        "0.0.0.0",
    ] {
        assert_eq!(status(&[("Host", host)]), 403, "{host}");
    }
    assert_eq!(status(&[("Host", "localhost:7421")]), 200);
    for origin in [
        "null",
        "https://evil.example",
        "http://localhost:5174",
        "app://ade.evil",
    ] {
        assert_eq!(status(&[HOST, ("Origin", origin)]), 403, "{origin}");
    }
}

#[test]
fn allowed_origins_should_pass_the_browser_check() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    for origin in ["app://ade", "http://localhost:5173"] {
        let headers = [HOST, ("Origin", origin)];
        let asked = server.raw("OPTIONS", "/sessions", &headers, "");
        assert_eq!(asked.status, 204);
        let allowed = format!("access-control-allow-origin: {origin}");
        assert!(asked.head.contains(&allowed));
        assert!(asked.head.contains("authorization"));
        // Asking gives no data, and the request itself still needs the token.
        let refused = server.raw("GET", "/sessions", &headers, "");
        assert_eq!(refused.status, 401);
    }
}

#[tokio::test]
async fn web_socket_should_need_the_right_origin() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    assert!(
        Socket::open(server.port, Some("https://evil.example"))
            .await
            .is_err()
    );
    assert!(Socket::open(server.port, Some("app://ade")).await.is_ok());
}

#[tokio::test]
async fn web_socket_should_end_without_a_right_hello() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 100);
    let server = Server::start(folder.path());
    for first in [
        json!({ "type": "hello", "token": "wrong" }),
        json!({ "type": "hello" }),
        json!({ "type": "subscribe", "sessionId": "s1", "afterSeq": 0 }),
        json!({ "type": "term_open", "termId": 1, "cols": 80, "rows": 24, "mode": "shell" }),
    ] {
        let mut socket = Socket::open(server.port, None).await.unwrap();
        socket.send(first).await;
        assert_eq!(socket.next().await.unwrap()["type"], "error");
        assert_eq!(socket.next().await, None);
    }

    let mut silent = Socket::open(server.port, None).await.unwrap();
    let start = Instant::now();
    assert_eq!(silent.next().await.unwrap()["type"], "error");
    assert_eq!(silent.next().await, None);
    let time = start.elapsed();
    assert!((4..7).contains(&time.as_secs()), "ended after {time:?}");
}

#[tokio::test]
async fn bench_should_exist_only_with_the_flag() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_with(folder.path(), &[], Some(TOKEN));
    let auth = format!("Bearer {TOKEN}");
    let headers = [HOST, ("Authorization", auth.as_str())];
    for path in ["/bench/load", "/bench/stop", "/bench/drop"] {
        assert_eq!(server.raw("POST", path, &headers, "{}").status, 404);
    }
    assert_eq!(server.get("/bench/memory").status, 404);
    assert_eq!(server.get("/diff/bench").status, 200);

    let mut socket = server.connect().await;
    socket.open_terminal(1, "flood").await;
    assert_eq!(socket.next_of("error").await["termId"], 1);
}

#[test]
fn a_made_token_should_be_new_each_time_and_never_be_saved() {
    let folder = tempfile::tempdir().unwrap();
    let tokens = [(); 2].map(|()| {
        let server = Server::start_with(folder.path(), &[], None);
        let token = server.ready["token"].as_str().unwrap().to_owned();
        let headers = [HOST, ("Authorization", &*format!("Bearer {token}"))];
        assert_eq!(server.raw("GET", "/sessions", &headers, "").status, 200);
        token
    });
    assert_eq!(tokens[0].len(), 64);
    assert_ne!(tokens[0], tokens[1]);
    assert!(!folder_contains(folder.path(), &tokens[1]));
}

fn folder_contains(folder: &Path, text: &str) -> bool {
    std::fs::read_dir(folder).unwrap().any(|file| {
        std::fs::read(file.unwrap().path())
            .unwrap()
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

#[test]
fn a_folder_should_have_one_server() {
    let folder = tempfile::tempdir().unwrap();
    let _server = Server::start(folder.path());
    let second = std::process::Command::new(env!("CARGO_BIN_EXE_ade-daemon"))
        .args(["--port", "0", "--data"])
        .arg(folder.path())
        .output()
        .unwrap();
    assert!(!second.status.success());
}

#[tokio::test]
async fn stop_signal_should_end_the_server_quickly_with_an_open_socket() {
    let folder = tempfile::tempdir().unwrap();
    let mut server = Server::start(folder.path());
    let mut socket = server.connect().await;
    let start = Instant::now();
    server.signal("-TERM");
    assert_eq!(socket.next().await, None);
    assert!(server.child.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(1));
}
