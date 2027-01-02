//! Sessions that the user wants to see later. `docs/sessions.md` is the contract.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::changes::repository;
use crate::helpers::wait;

/// Of this computer, as the server has it.
fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(now.as_millis()).unwrap()
}

const HOUR: i64 = 60 * 60 * 1000;

fn snooze(chat: &Chat<'_>, until: Value) -> u16 {
    let path = format!("/sessions/{}/snooze", chat.id);
    let answer = chat.server.try_post(&path, &json!({ "until": until }));
    answer.status
}

fn sleeps(chat: &Chat<'_>) -> bool {
    !chat.page()["session"]["snoozed"].is_null()
}

async fn sleep(chat: &Chat<'_>) {
    assert_eq!(snooze(chat, (now_ms() + HOUR).into()), 200);
    assert!(sleeps(chat));
}

#[tokio::test]
async fn a_snoozed_session_should_come_back_in_time() {
    let mut home = Home::new(&[]);
    let id = {
        let mut chat = home.start("hello").await;
        chat.done().await;
        sleep(&chat).await;
        assert_eq!(snooze(&chat, Value::Null), 200);
        assert!(!sleeps(&chat), "the user woke it");

        let until = now_ms() + 1_500;
        assert_eq!(snooze(&chat, until.into()), 200);
        let snoozed = chat.page()["session"]["snoozed"].clone();
        assert_eq!(snoozed["until"], until);
        assert!(snoozed["since"].as_i64().unwrap() < until);
        wait("its time", || (!sleeps(&chat)).then_some(())).await;
        assert!(now_ms() >= until);

        // The server is off at that time
        assert_eq!(snooze(&chat, (now_ms() + 300).into()), 200);
        chat.id.clone()
    };
    home.restart();
    let chat = home.watch(&id).await;
    wait("it to come back", || (!sleeps(&chat)).then_some(())).await;
    sleep(&chat).await;
    drop(chat);
    home.restart();
    assert!(sleeps(&home.watch(&id).await), "it is saved");
}

/// A file, and a message for an agent that asks for something when `FILE.go` is there.
fn asks_later(home: &Home, name: &str) -> (PathBuf, String) {
    let file = home.folder.path().join(name);
    let text = format!("background {} ask slow", file.display());
    (file.with_extension("go"), text)
}

#[tokio::test]
async fn work_should_go_on_until_it_needs_the_user() {
    let home = Home::new(&["--no-steering"]);
    let mut chat = home.start("hello").await;
    chat.done().await;

    // The user writes, at once and for later
    sleep(&chat).await;
    let (go, text) = asks_later(&home, "asks");
    chat.send(&text).await;
    wait("the message", || (!sleeps(&chat)).then_some(())).await;
    chat.until(|event| event["status"] == "running").await;
    sleep(&chat).await;
    chat.send("hello").await;
    wait("the next message", || (!sleeps(&chat)).then_some(())).await;

    // It asks for something
    sleep(&chat).await;
    fs::write(go, "").unwrap();
    let asks = chat.asks(1).await;
    wait("the question", || (!sleeps(&chat)).then_some(())).await;

    // What is open already is no reason, and neither is the answer, nor the end of the work
    sleep(&chat).await;
    chat.answer(&asks[0], "reject").await;
    chat.stop().await;
    chat.done().await;
    assert!(sleeps(&chat));
}

#[tokio::test]
async fn a_failure_should_wake_it() {
    let mut home = Home::new(&["--no-steering"]);
    let mut chat = home.start("slow 400").await;
    chat.until(|event| event["status"] == "running").await;
    sleep(&chat).await;
    chat.done().await;
    assert!(sleeps(&chat), "the end of its work is no failure");

    // ADE stops in the middle of a turn, and nobody goes on
    let rule = json!({ "item": "setting/after-restart", "content": "wait" });
    home.server.post("/shared/items", &rule);
    let id = {
        let mut chat = home.start("slow").await;
        chat.until(|event| event["status"] == "running").await;
        sleep(&chat).await;
        chat.id.clone()
    };
    home.restart();
    let chat = home.watch(&id).await;
    wait("the failure to wake it", || (!sleeps(&chat)).then_some(())).await;
}

#[tokio::test]
async fn a_helper_that_needs_the_user_should_wake_the_session() {
    let home = Home::new(&["--no-steering"]);
    repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let (go, task) = asks_later(&home, "asks");
    chat.hands("Ask", &task, json!({})).await;
    sleep(&chat).await;
    fs::write(go, "").unwrap();
    wait("the helper to wake it", || (!sleeps(&chat)).then_some(())).await;
    let sessions = home.server.get("/sessions").json();
    let all = sessions["sessions"].as_array().unwrap();
    let helper = all.iter().find(|one| !one["asker"].is_null()).unwrap();
    assert_eq!(helper["status"], "needs_you");
    let path = format!("/sessions/{}/snooze", helper["id"].as_str().unwrap());
    let body = json!({ "until": now_ms() + HOUR });
    assert_eq!(home.server.try_post(&path, &body).status, 409);
}

#[tokio::test]
async fn only_a_time_that_makes_sense_should_count() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let now = now_ms();
    for until in [now - 1, 0, -1, i64::MIN, i64::MAX, now + 367 * 24 * HOUR] {
        assert_eq!(snooze(&chat, until.into()), 400, "{until}");
    }
    for until in [json!("soon"), json!(1.5), json!(true)] {
        assert_eq!(snooze(&chat, until.clone()), 400, "{until}");
    }
    let path = format!("/sessions/{}/snooze", chat.id);
    assert_eq!(home.server.try_post(&path, &json!({})).status, 400);
    let body = json!({ "until": now + HOUR });
    assert_eq!(
        home.server
            .try_post("/sessions/nobody/snooze", &body)
            .status,
        404
    );

    // What is settled is away already, and settling ends the sleep
    sleep(&chat).await;
    let settle = format!("/sessions/{}/settle", chat.id);
    let settled = home.server.post(&settle, &json!({ "settled": true }));
    assert_eq!(settled.json()["session"]["snoozed"], Value::Null);
    assert_eq!(snooze(&chat, (now + HOUR).into()), 409);
}
