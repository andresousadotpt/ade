//! Attacks from the review of settling on a phone, and of what waits above the page. Each comment
//! says what went wrong, or what was tried.

use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::json;

use crate::phone_far::Two;
use crate::phones::{HOST, ORIGIN, Phone, connect, home, home_with};
use crate::support::raw;

fn send(phone: &Phone, path: &str, body: &str) -> u16 {
    let headers = [
        ("Host", HOST),
        ("Cookie", &*phone.cookie),
        ("Origin", ORIGIN),
        ("Content-Type", "application/json"),
    ];
    raw(phone.port, "POST", path, &headers, body).status
}

/// Tried: it held. Nothing but `settled` comes through, on both doors.
#[tokio::test]
async fn settling_should_do_nothing_else() {
    let two = Two::new(true, &[]);
    let mut near = two.near.start("hello").await;
    near.done().await;
    let mut far = two.far.start("hello").await;
    far.done().await;
    for (chat, at) in [
        (&near, String::new()),
        (&far, two.at("").trim_end_matches('/').to_owned()),
    ] {
        let before = chat.page()["session"].clone();
        let path = format!("{at}/sessions/{}/settle", chat.id);
        for body in [
            "",
            "null",
            "[]",
            "true",
            r#"{"settled":"true"}"#,
            r#"{"settled":null}"#,
            r#"{"settled":true,"settled":false}"#,
            r#"{"Settled":true}"#,
        ] {
            assert_eq!(send(&two.phone, &path, body), 400, "{body}");
        }
        let large = json!({ "settled": true, "x": "x".repeat(2_000_000) }).to_string();
        assert!([0, 400, 413].contains(&send(&two.phone, &path, &large)));
        for id in ["nobody", "%2e%2e", "..", "a%2Fb", "%00", "x%27%20OR%201=1"] {
            let path = format!("{at}/sessions/{id}/settle");
            let status = send(&two.phone, &path, r#"{"settled":true}"#);
            assert!([400, 404].contains(&status), "{id}: {status}");
        }
        assert_eq!(chat.page()["session"], before);
        let more = r#"{"settled":true,"title":"other","status":"running","permission":"edits"}"#;
        assert_eq!(send(&two.phone, &path, more), 200);
        let mut after = chat.page()["session"].clone();
        assert_eq!(after["settled"], true);
        after["settled"] = false.into();
        assert_eq!(after, before);
    }
}

/// Tried: it held. The body arrives after the phone was removed.
#[tokio::test]
async fn a_removed_phone_should_not_finish_settling() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    let mut chat = home.start("hello").await;
    chat.done().await;
    let body = r#"{"settled":true}"#;
    let mut stream = TcpStream::connect(("127.0.0.1", phone.port)).unwrap();
    let head = format!(
        "POST /sessions/{}/settle HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\nCookie: {}\r\n\
         Content-Type: application/json\r\nExpect: 100-continue\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n",
        chat.id,
        phone.cookie,
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut go_on = [0; 25];
    stream.read_exact(&mut go_on).unwrap();
    let listed = home.server.get("/phones").json();
    let id = listed["phones"][0]["id"].as_str().unwrap();
    home.server
        .post(&format!("/phones/{id}/remove"), &json!({}));
    let _ = stream.write_all(body.as_bytes());
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    assert_eq!(chat.page()["session"]["settled"], false, "{answer}");
}

/// The contract says: "It works only when nothing goes on in the session." But a request for a
/// secret that waits for the user is refused by it, and a phone can't answer one otherwise.
#[tokio::test]
async fn a_phone_should_not_settle_what_waits_for_a_value() {
    let (_app, home) = home_with(&["--tool-seconds", "1"]);
    let phone = connect(&home.server, "phone");
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    let turns = format!("/sessions/{}/turns", chat.id);
    for _ in 0..1_200 {
        if !home.server.get(&turns).json()["turns"][0]["end"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(chat.row(&ask)["state"], "waiting");
    let path = format!("/sessions/{}/settle", chat.id);
    let answer = phone.post(&path, &json!({ "settled": true }));
    assert_eq!(
        (answer.status, &chat.row(&ask)["state"]),
        (409, &json!("waiting")),
        "{}",
        answer.body
    );
}

/// Every page of the chat, also one with a single row, has all open approvals in full.
#[tokio::test]
async fn open_approvals_should_not_make_every_page_large() {
    let (_app, home) = home();
    let phone = connect(&home.server, "phone");
    let mut chat = home.start("ask-many 400").await;
    chat.asks(400).await;
    let path = format!("/sessions/{}/rows?limit=1&start=0", chat.id);
    let page = phone.get(&path);
    let open = page.json()["open"].as_array().map_or(0, Vec::len);
    assert!(
        page.body.len() < 1024 * 1024,
        "one row, and {open} approvals: {} bytes",
        page.body.len()
    );
}
