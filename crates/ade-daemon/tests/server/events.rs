//! Event numbers, resuming, resets and rows.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::support::{Server, Socket, seed};
use serde_json::{Value, json};

/// What an app knows: every event of each session, by number.
#[derive(Default)]
struct Seen {
    events: HashMap<String, Vec<Value>>,
    first: HashMap<String, i64>,
}

impl Seen {
    fn new(server: &Server, sessions: &[&str]) -> Self {
        let mut seen = Self::default();
        for &session in sessions {
            seen.first
                .insert(session.to_owned(), server.last_seq(session) + 1);
            seen.events.insert(session.to_owned(), Vec::new());
        }
        seen
    }

    fn last(&self, session: &str) -> i64 {
        self.first[session] + self.events[session].len() as i64 - 1
    }

    /// Fails if any event is missing or repeated.
    fn add(&mut self, message: &Value) {
        let session = message["sessionId"].as_str().unwrap();
        for event in message["events"].as_array().unwrap() {
            assert_eq!(event["seq"], self.last(session) + 1, "gap or repeat");
            self.events.get_mut(session).unwrap().push(event.clone());
        }
    }
}

async fn resume(server: &Server, seen: &Seen) -> Socket {
    let mut socket = server.connect().await;
    for session in seen.first.keys() {
        socket.subscribe(session, seen.last(session)).await;
    }
    socket
}

#[tokio::test]
async fn resume_should_lose_and_repeat_nothing_across_100_drops_under_load() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 2, 1_000);
    let server = Server::start(folder.path());
    let mut seen = Seen::new(&server, &["s1", "s2"]);
    server.load(&["s1", "s2"], 2_000);

    for round in 0..100 {
        let mut socket = resume(&server, &seen).await;
        // Different moments: during the replay, just after it, and in the live stream.
        for _ in 0..round % 20 {
            match socket.next().await {
                Some(message) if message["type"] == "events" => seen.add(&message),
                Some(message) => assert_ne!(message["type"], "reset"),
                None => break,
            }
        }
        server.post("/bench/drop", &json!({}));
        while let Some(message) = socket.next().await {
            if message["type"] == "events" {
                seen.add(&message);
            }
        }
    }

    let last = server.post("/bench/stop", &json!({})).json()["lastSeq"].clone();
    let mut socket = resume(&server, &seen).await;
    for session in ["s1", "s2"] {
        while seen.last(session) < last[session].as_i64().unwrap() {
            seen.add(&socket.next_of("events").await);
        }
        assert_eq!(seen.last(session), last[session]);
        let count = seen.events[session].len();
        assert!(count > 2_000, "only {count} events: the load was too small");
    }
}

#[tokio::test]
async fn events_should_keep_their_numbers_after_the_server_is_killed() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 2, 1_000);
    let mut server = Server::start(folder.path());
    let mut seen = Seen::new(&server, &["s1", "s2"]);
    let start = seen.last("s1");

    for _ in 0..5 {
        server.load(&["s1", "s2"], 2_000);
        let mut socket = resume(&server, &seen).await;
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            seen.add(&socket.next_of("events").await);
        }
        server.child.kill().unwrap();
        while let Some(message) = socket.next().await {
            if message["type"] == "events" {
                seen.add(&message);
            }
        }
        server = Server::start(folder.path());
        assert!(
            server.last_seq("s1") >= seen.last("s1"),
            "a sent event was lost"
        );
    }

    // The restarted server must give the same content for the same numbers.
    let mut socket = server.connect().await;
    let count = 1_900.min(seen.events["s1"].len());
    let from = seen.last("s1") - count as i64;
    assert!(from >= start);
    socket.subscribe("s1", from).await;
    let mut again = Vec::new();
    while again.len() < count {
        let message = socket.next_of("events").await;
        again.extend(message["events"].as_array().unwrap().clone());
    }
    let known = &seen.events["s1"];
    assert_eq!(again[..count], known[known.len() - count..]);
}

#[tokio::test]
async fn subscribe_should_reset_only_after_more_than_2_000_missed_events() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 5_000);
    let server = Server::start(folder.path());
    let mut socket = server.connect().await;

    socket.subscribe("s1", 2_999).await;
    let reset = socket.next_of("reset").await;
    assert_eq!(
        reset,
        json!({ "type": "reset", "sessionId": "s1", "seq": 5_000 })
    );

    // Exactly 2,000 are replayed.
    socket.subscribe("s1", 3_000).await;
    let mut next = 3_001;
    while next <= 5_000 {
        for event in socket.next_of("events").await["events"].as_array().unwrap() {
            assert_eq!(event["seq"], next);
            next += 1;
        }
    }

    // An app with numbers that this database never gave must start again.
    socket.subscribe("s1", 9_999).await;
    assert_eq!(socket.next_of("reset").await["seq"], 5_000);

    socket.subscribe("nobody", 0).await;
    assert_eq!(socket.next_of("error").await["sessionId"], "nobody");
}

#[tokio::test]
async fn slow_app_should_get_a_reset_and_not_use_memory() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 500);
    let server = Server::start(folder.path());
    let mut slow = server.connect().await;
    slow.subscribe("s1", 500).await;
    slow.send(json!({ "type": "ping", "id": 1 })).await;
    slow.next_of("pong").await;

    // 40 MB for an app that reads nothing. The other app must not notice.
    let mut other = server.connect().await;
    let mut after = 500;
    other.subscribe("s1", after).await;
    let text = "é".repeat(500_000);
    for _ in 0..40 {
        other
            .send(json!({ "type": "prompt", "sessionId": "s1", "text": text }))
            .await;
        let seq = other.next_of("events").await["events"][0]["seq"]
            .as_i64()
            .unwrap();
        assert_eq!(seq, after + 1, "the other app got something wrong");
        after = seq;
    }
    assert_eq!(after, 540);
    let memory = server.get("/bench/memory").json()["footprintBytes"]
        .as_u64()
        .unwrap();
    assert!(memory < 60_000_000, "{memory} bytes for a slow app");

    let reset = slow.next_of("reset").await;
    assert_eq!(reset["seq"], 540);
    // Nothing more until it subscribes again.
    other
        .send(json!({ "type": "prompt", "sessionId": "s1", "text": "short" }))
        .await;
    let session = loop {
        let message = slow.next().await.unwrap();
        assert_ne!(message["type"], "events");
        if message["session"]["lastSeq"] == 541 {
            break message;
        }
    };
    assert_eq!(session["type"], "session");
    slow.subscribe("s1", 540).await;
    assert_eq!(slow.next_of("events").await["events"][0]["text"], "short");
}

#[tokio::test]
async fn rows_and_events_should_agree_while_text_is_streaming() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 500);
    let server = Server::start(folder.path());
    server.load(&["s1"], 1_000);
    tokio::time::sleep(Duration::from_millis(350)).await;
    let page = server.get("/sessions/s1/rows?limit=1").json();
    let row = &page["rows"][0];
    assert_eq!(row["done"], false);

    // The row, and then every event after `seq`, must give the final text.
    let mut text = row["text"].as_str().unwrap().to_owned();
    let mut socket = server.connect().await;
    socket.subscribe("s1", page["seq"].as_i64().unwrap()).await;
    'row: loop {
        for event in socket.next_of("events").await["events"].as_array().unwrap() {
            if event["rowId"] == row["id"] {
                match event["kind"].as_str().unwrap() {
                    "text_delta" => text.push_str(event["text"].as_str().unwrap()),
                    _ => break 'row,
                }
            }
        }
    }
    server.post("/bench/stop", &json!({}));
    let path = format!("/sessions/s1/rows?start={}&limit=1", row["index"]);
    let finished = server.get(&path).json()["rows"][0].clone();
    assert_eq!(finished["id"], row["id"]);
    assert_eq!(finished["done"], true);
    assert_eq!(finished["text"], text);
}

#[tokio::test]
async fn session_messages_should_come_at_most_4_times_a_second() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 500);
    let server = Server::start(folder.path());
    let mut socket = server.connect().await;
    server.load(&["s1"], 500);
    let start = Instant::now();
    for _ in 0..9 {
        socket.next_of("session").await;
    }
    let time = start.elapsed();
    assert!(
        time >= Duration::from_millis(1_900),
        "9 messages in {time:?}"
    );
    assert!(
        time <= Duration::from_millis(3_000),
        "9 messages in {time:?}"
    );
}

#[test]
fn rows_should_be_read_by_index() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 50_000);
    let server = Server::start(folder.path());

    let last = server.get("/sessions/s1/rows").json();
    let count = last["session"]["rowCount"].as_i64().unwrap();
    assert_eq!(last["seq"], 50_000);
    assert!(count >= 20_000, "only {count} rows");
    assert_eq!(last["rows"].as_array().unwrap().len(), 100);
    assert_eq!(last["rows"][99]["index"], count - 1);

    let middle = server.get("/sessions/s1/rows?start=4000&limit=500").json();
    let rows = middle["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[0]["index"], 4_000);
    let after_end = server.get("/sessions/s1/rows?start=999999").json();
    assert_eq!(after_end["rows"], json!([]));

    let tool = rows.iter().find(|row| row["type"] == "tool").unwrap();
    let path = format!("/sessions/s1/rows/{}/output", tool["id"].as_str().unwrap());
    let output = server.get(&path);
    assert!(output.head.contains("text/plain; charset=utf-8"));
    assert_eq!(output.body.len() as u64, tool["outputBytes"]);
    assert!(output.body.starts_with(tool["preview"].as_str().unwrap()));
    assert_eq!(server.get("/sessions/s1/rows/nothing/output").status, 404);
}

#[test]
fn seed_should_give_the_same_data_for_the_same_numbers() {
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let [first, second] = folders.each_ref().map(|folder| {
        seed(folder.path(), 4, 3_000);
        std::fs::read(folder.path().join("ade.sqlite3")).unwrap()
    });
    assert!(first == second, "the databases differ");
}
