//! Turns that the end of a server cut off. `docs/chat.md` is the contract.

use std::collections::BTreeSet;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::changes::repository;
use crate::helpers::wait;
use crate::schedules::{HOUR, Timed};

const STOPPED: &str = "ADE stopped while the agent was working";
const AGAIN: &str = "ADE stopped before the agent was at work, so it sends this message again";

fn set(home: &Home, name: &str, content: Value) {
    let body = json!({ "item": format!("setting/{name}"), "content": content });
    home.server.post("/shared/items", &body);
}

/// Changes what the server saved, while it is off.
fn change(home: &mut Home, sql: &str) {
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    assert!(conn.execute(sql, []).unwrap() > 0);
}

/// The messages in a chat: who wrote them, and their first words.
fn messages(chat: &Chat<'_>) -> Vec<(String, String)> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    let users = rows.filter(|row| row["type"] == "user");
    users
        .map(|row| {
            let from = row["from"].as_str().unwrap_or("user").to_owned();
            let text = row["text"].as_str().unwrap();
            (from, text.chars().take(24).collect())
        })
        .collect()
}

fn said(from: &str, text: &str) -> (String, String) {
    (from.to_owned(), text.to_owned())
}

fn go_on() -> (String, String) {
    said("ade", "Go on where you stopped.")
}

/// The texts of the rows of this type.
fn rows(chat: &Chat<'_>, kind: &str) -> Vec<String> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    let texts = rows.filter(|row| row["type"] == kind);
    texts
        .map(|row| row["text"].as_str().unwrap().to_owned())
        .collect()
}

/// The notices of a session that waits for the user again.
fn told(chat: &Chat<'_>) -> Vec<String> {
    chat.closed_rows();
    rows(chat, "notice")
}

fn status(chat: &Chat<'_>) -> Value {
    chat.page()["session"]["status"].clone()
}

/// A session that is in the middle of a turn, after one that ended.
async fn at_work(home: &Home, task: &str, kind: &str) -> String {
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.send(task).await;
    chat.until(|event| event["kind"] == kind).await;
    chat.id.clone()
}

#[tokio::test]
async fn a_turn_should_go_on_and_then_the_messages_that_waited() {
    let mut home = Home::new(&["--no-steering"]);
    let id = at_work(&home, "slow", "text_delta").await;
    let mut chat = home.watch(&id).await;
    chat.send("model").await;
    chat.waiting(|waiting| waiting["messages"].as_array().unwrap().len() == 1)
        .await;
    let now = home.server.get("/working").json();
    assert_eq!(now, json!({ "working": 1, "goOn": 1 }));
    drop(chat);
    home.restart();

    // It works again before any app can look.
    let chat = home.watch(&id).await;
    assert_eq!(status(&chat), "running");
    wait("the end of both", || {
        let texts = rows(&chat, "text");
        (status(&chat) == "done" && texts.last()? == "small medium").then_some(())
    })
    .await;
    assert!(told(&chat).is_empty());
    assert!(rows(&chat, "text")[2].starts_with("You said: Go on where you stopped."));
    let expected = [
        said("user", "hello"),
        said("user", "slow"),
        go_on(),
        said("user", "model"),
    ];
    assert_eq!(messages(&chat), expected);
    let now = home.server.get("/working").json();
    assert_eq!(now, json!({ "working": 0, "goOn": 0 }));
}

#[tokio::test]
async fn what_waited_for_a_yes_should_be_asked_again() {
    let mut home = Home::new(&[]);
    let mut first = home.start("ask-two").await;
    let asks = first.asks(2).await;
    let id = first.id.clone();
    drop(first);
    home.restart();
    let mut chat = home.watch(&id).await;
    let events = chat.done().await;
    for ask in &asks {
        let mut ends = events.iter().filter(|event| event["kind"] == "ask_end");
        let end = ends.find(|event| event["rowId"] == ask["rowId"]).unwrap();
        assert_eq!(end["answer"], Value::Null);
    }
    // A late yes to the old one does nothing.
    chat.answer(&asks[0], "allow").await;
    chat.error().await;
    assert_eq!(messages(&chat), [said("user", "ask-two"), go_on()]);
    wait("the end", || (status(&chat) == "done").then_some(())).await;
    assert!(told(&chat).is_empty());
}

#[tokio::test]
async fn an_agent_without_any_work_should_get_the_message_again() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("quiet").await;
    chat.until(|event| event["status"] == "running").await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(status(&chat), "running");
    assert_eq!(rows(&chat, "notice"), [AGAIN]);
    assert_eq!(messages(&chat), [said("user", "quiet")]);
}

#[tokio::test]
async fn a_turn_that_the_user_stopped_should_stay_stopped() {
    let mut home = Home::new(&[]);
    let id = at_work(&home, "stubborn", "text_delta").await;
    let mut chat = home.watch(&id).await;
    chat.stop().await;
    wait("the stop on disk", || {
        let now = home.server.get("/working").json();
        (now == json!({ "working": 1, "goOn": 0 })).then_some(())
    })
    .await;
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    assert_eq!(told(&chat).last().unwrap(), STOPPED);
    assert_eq!(status(&chat), "done");
    chat.done().await;
    assert!(text(&chat.say("hello").await).contains("Hello!"));
}

#[tokio::test]
async fn it_should_not_try_a_third_time_in_a_row() {
    let mut home = Home::new(&["--slow-again"]);
    let id = at_work(&home, "slow", "text_delta").await;
    for count in 1..=3 {
        home.restart();
        let mut chat = home.watch(&id).await;
        let page = chat.page();
        if count == 3 {
            let why = format!(
                "{STOPPED}, again and soon after it had let the agent go on. So it waits for you now"
            );
            assert_eq!(told(&chat), [why]);
            assert_eq!(page["session"]["status"], "done");
            break;
        }
        assert_eq!(page["session"]["status"], "running", "{count}");
        // Until the agent has it, and works on it.
        // It looks at the events from the first one again each time.
        let mut told = BTreeSet::new();
        chat.until(|event| {
            let at = event["seq"].as_i64();
            if event["kind"] == "user" && event["from"] == "ade" {
                told.insert(at);
            }
            let is_later = told.last().is_some_and(|last| at > *last);
            let works = event["kind"] == "text_delta" && event["text"] != "";
            told.len() == count && is_later && works
        })
        .await;
    }
    // The user starts it from the beginning.
    let mut chat = home.watch(&id).await;
    chat.done().await;
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(status(&chat), "running");
    drop(chat);

    // After more than five minutes of work, it is no row any more.
    let sql = "UPDATE live SET tries = 2, tried_at = tried_at - 400000";
    change(&mut home, sql);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(status(&chat), "running");
}

#[tokio::test]
async fn it_should_wait_for_the_user_when_it_must() {
    // The setting
    let mut home = Home::new(&[]);
    let id = at_work(&home, "slow", "text_delta").await;
    set(&home, "after-restart", json!("wait"));
    wait("the rule", || {
        let now = home.server.get("/working").json();
        (now == json!({ "working": 1, "goOn": 0 })).then_some(())
    })
    .await;
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(told(&chat).last().unwrap(), STOPPED);
    assert_eq!(status(&chat), "done");
    drop(chat);

    // Too long ago
    set(&home, "after-restart", json!("go-on"));
    let mut chat = home.watch(&id).await;
    chat.done().await;
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    drop(chat);
    let week = 7 * 24 * 60 * 60 * 1000;
    change(
        &mut home,
        &format!("UPDATE sessions SET updated_at = updated_at - {week}"),
    );
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(told(&chat).last().unwrap(), STOPPED);
    drop(chat);

    // A computer that only controls others
    let mut chat = home.watch(&id).await;
    chat.done().await;
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    drop(chat);
    home.restart_as_client();
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(told(&chat).last().unwrap(), STOPPED);
    assert_eq!(status(&chat), "done");
    drop(chat);

    // A limit
    let cost = json!({
        "sessionUpdate": "usage_update", "used": 1, "size": 2,
        "cost": { "amount": 2, "currency": "USD" },
    });
    let mut chat = home
        .start(&format!(
            "usage {}",
            json!({ "updates": [cost], "usage": {} })
        ))
        .await;
    chat.done().await;
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let id = chat.id.clone();
    drop(chat);
    let limit = json!({ "hours": null, "cost": { "amount": 1, "currency": "USD" } });
    set(&home, "limits", limit);
    home.restart();
    let chat = home.watch(&id).await;
    let why =
        format!("{STOPPED}. It did not go on by itself: The limit of 1 USD in 30 days is reached");
    assert_eq!(told(&chat), [why]);
}

#[tokio::test]
async fn an_agent_that_cannot_continue_should_wait() {
    let mut home = Home::new(&["--no-continue"]);
    let id = at_work(&home, "slow", "text_delta").await;
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(told(&chat).last().unwrap(), STOPPED);
    assert_eq!(status(&chat), "done");
}

#[tokio::test]
async fn each_one_should_wait_for_its_start_and_can_be_stopped_before() {
    let mut home = Home::new(&["--slow-again"]);
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(at_work(&home, "slow", "text_delta").await);
    }
    /// The one of these that has got something from its agent after the restart.
    async fn at_work_again(home: &Home, ids: &[String]) -> usize {
        let mut chats = Vec::new();
        for id in ids {
            chats.push(home.watch(id).await);
        }
        let works = |chat: &Chat<'_>| {
            let page = chat.page();
            let rows = page["rows"].as_array().unwrap();
            rows.last().unwrap()["type"] == "text" && page["session"]["status"] == "running"
        };
        wait("one that goes on", || chats.iter().position(works)).await
    }
    // So long that no test gets to the second one.
    home.restart_with(&["--go-on-apart-ms", "600000"]);
    let sessions = home.server.get("/sessions").json();
    let all = sessions["sessions"].as_array().unwrap();
    assert!(all.iter().all(|one| one["status"] == "running"), "{all:?}");
    // All of them worked until the end, so each can be the first.
    ids.remove(at_work_again(&home, &ids).await);
    let stopped = ids.pop().unwrap();
    let mut waits = home.watch(&stopped).await;
    waits.stop().await;
    waits
        .until(|event| event["kind"] == "notice" && event["text"] == "Stopped")
        .await;
    assert_eq!(rows(&waits, "text").len(), 2, "its agent did something");
    drop(waits);
    // The other one still waits for its time when that server ends.
    assert_eq!(rows(&home.watch(&ids[0]).await, "text").len(), 2);
    home.restart_with(&[]);
    at_work_again(&home, &ids).await;
    assert_eq!(status(&home.watch(&stopped).await), "done");
}

#[tokio::test]
async fn helpers_and_side_chats_should_not_go_on() {
    let mut home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let helper = chat.hands("Look", "slow", json!({})).await;
    let side = home.server.post(
        &format!("/sessions/{}/side", chat.id),
        &json!({ "text": "slow" }),
    );
    let side = side.json()["session"]["id"].as_str().unwrap().to_owned();
    let helper = wait("the helper", || {
        let row = chat.task_row(&helper);
        row["helper"]["session"].as_str().map(str::to_owned)
    })
    .await;
    for id in [&side, &helper] {
        let mut one = home.watch(id).await;
        one.until(|event| event["kind"] == "text_delta").await;
    }
    drop(chat);
    home.restart();
    for id in [&side, &helper] {
        let one = home.watch(id).await;
        assert_eq!(told(&one), [STOPPED]);
        assert_eq!(status(&one), "done");
    }
}

#[tokio::test]
async fn a_run_of_a_schedule_should_not_go_on() {
    let mut timed = Timed::new();
    let id = timed.save(&timed.schedule("slow", json!({})));
    timed.set(2 * HOUR);
    let session = wait("the run", || {
        let sessions = timed.home.server.get("/sessions").json();
        let one = sessions["sessions"].as_array().unwrap().first()?.clone();
        let chat = one["rowCount"].as_i64().unwrap() > 1;
        (chat && one["status"] == "running").then(|| one["id"].as_str().unwrap().to_owned())
    })
    .await;
    timed.home.restart();
    let chat = timed.home.watch(&session).await;
    assert_eq!(status(&chat), "done");
    assert_eq!(timed.ended(&id, 1).await["state"], "failed");
    assert!(messages(&chat).iter().all(|(from, _)| from != "ade"));
}

#[tokio::test]
async fn a_message_that_was_just_going_should_come_with_the_word_of_ade() {
    let mut home = Home::new(&[]);
    let id = at_work(&home, "slow", "text_delta").await;
    change(&mut home, "UPDATE live SET stage = 3");
    home.restart();
    let chat = home.watch(&id).await;
    wait("the end", || (status(&chat) == "done").then_some(())).await;
    assert_eq!(
        messages(&chat),
        [said("user", "hello"), said("user", "slow"), go_on()]
    );
    let last = rows(&chat, "user").pop().unwrap();
    assert!(last.ends_with("If you don't know it, this is it:\n\nslow"));
    assert!(told(&chat).is_empty());
}

/// Nothing goes on, and nobody can tell it again.
#[tokio::test]
async fn a_server_that_ended_by_itself_long_after_the_last_start_should_count_anew() {
    for (ended, goes_on) in [("tried_at", false), ("tried_at + 1000000", true)] {
        let mut home = Home::new(&[]);
        let id = at_work(&home, "ask", "ask").await;
        change(
            &mut home,
            "UPDATE live SET tries = 2, tried_at = (SELECT updated_at FROM sessions LIMIT 1)",
        );
        change(
            &mut home,
            &format!("UPDATE last_server SET ended_at = (SELECT {ended} FROM live)"),
        );
        home.restart();
        let chat = home.watch(&id).await;
        assert_eq!(status(&chat) != "done", goes_on, "{ended}");
    }
}
