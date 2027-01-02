//! Turns that a limit ended. `docs/chat.md` is the contract.

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::helpers::wait;

const LIMIT: &str = "Pretend reached a limit: 5-hour limit reached";

fn set(home: &Home, name: &str, content: Value) {
    let body = json!({ "item": format!("setting/{name}"), "content": content });
    home.server.post("/shared/items", &body);
}

fn limit(chat: &Chat<'_>) -> Value {
    let mut limit = chat.page()["session"]["limit"].clone();
    if let Some(limit) = limit.as_object_mut() {
        assert!(limit.remove("since").unwrap().is_i64());
        assert!(limit.remove("chosen").unwrap().is_boolean());
    }
    limit
}

async fn then(chat: &mut Chat<'_>, then: &str) {
    chat.command(json!({ "type": "after_limit", "then": then }))
        .await;
}

/// What is in the chat, in short.
fn rows(chat: &Chat<'_>) -> Vec<String> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.map(|row| {
        let who = row["from"].as_str().or(row["type"].as_str()).unwrap();
        let text: String = row["text"].as_str().unwrap().chars().take(60).collect();
        format!("{who}: {text}")
    })
    .collect()
}

/// The session has gone on, and its last answer is this.
async fn went_on(chat: &Chat<'_>, start: &str) {
    wait("the session to go on", || {
        let page = chat.page();
        let last = page["rows"].as_array().unwrap().last().unwrap().clone();
        let is_done = page["session"]["status"] == "done";
        let fits = last["text"].as_str().is_some_and(|t| t.starts_with(start));
        (is_done && last["type"] == "text" && fits).then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_session_should_go_on_when_the_limit_ends() {
    let home = Home::new(&["--no-steering"]);
    let mut chat = home.start("limit 4").await;
    chat.done().await;
    let now = limit(&chat);
    assert_eq!(now["waits"], false);
    let until = now["until"].as_i64().unwrap();
    assert_eq!(rows(&chat).last().unwrap(), &format!("notice: {LIMIT}"));

    // The user decides
    then(&mut chat, "wait").await;
    wait("it to wait", || {
        (limit(&chat)["waits"] == true).then_some(())
    })
    .await;
    then(&mut chat, "rest").await;
    wait("it to rest", || {
        (limit(&chat)["waits"] == false).then_some(())
    })
    .await;
    then(&mut chat, "wait").await;
    went_on(&chat, "You said: Go on where you stopped. A usage limit").await;
    let page = chat.page();
    assert!(page["session"]["statusAt"].as_i64().unwrap() > until);
    assert_eq!(limit(&chat), Value::Null);
    assert_eq!(
        rows(&chat)[..4],
        [
            "user: limit 4",
            "text: I'll start with the orders.",
            "notice: Pretend reached a limit: 5-hour limit reached",
            "ade: Go on where you stopped. A usage limit ended your turn in th",
        ]
    );
}

#[tokio::test]
async fn nobody_should_guess_when_a_limit_ends() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.say("limit-at-once").await;
    assert_eq!(limit(&chat), json!({ "until": null, "waits": false }));
    then(&mut chat, "wait").await;
    assert_eq!(
        chat.error().await,
        "the agent did not say when the limit ends"
    );
    // The agent may not have the message, so it comes again.
    then(&mut chat, "now").await;
    chat.done().await;
    went_on(&chat, "You said: Go on where you stopped. A usage limit").await;
    assert!(
        chat.page()["rows"].as_array().unwrap().last().unwrap()["text"]
            .as_str()
            .unwrap()
            .ends_with("limit-at-once")
    );

    // A time that is over is no time, and another error is no limit.
    chat.say("limit -5").await;
    assert_eq!(limit(&chat), json!({ "until": null, "waits": false }));
    chat.say("error").await;
    assert_eq!(limit(&chat), Value::Null);
    then(&mut chat, "now").await;
    assert_eq!(
        chat.error().await,
        "this session does not wait for a limit any more"
    );
}

#[tokio::test]
async fn a_message_or_settling_should_end_the_wait() {
    let home = Home::new(&[]);
    let mut chat = home.start("limit 600").await;
    chat.done().await;
    then(&mut chat, "wait").await;
    wait("it to wait", || {
        (limit(&chat)["waits"] == true).then_some(())
    })
    .await;
    chat.say("hello").await;
    assert_eq!(limit(&chat), Value::Null);

    set(&home, "after-limit", json!("go-on"));
    let waits = || async {
        let mut chat = home.start("limit 600").await;
        chat.done().await;
        limit(&chat)["waits"].clone()
    };
    // The setting needs a moment.
    let mut tries = 0;
    while waits().await != true {
        tries += 1;
        assert!(tries < 50);
    }
    chat.say("limit 600").await;
    assert_eq!(limit(&chat)["waits"], true);
    let path = format!("/sessions/{}/settle", chat.id);
    home.server.post(&path, &json!({ "settled": true }));
    assert_eq!(limit(&chat), Value::Null);
}

#[tokio::test]
async fn the_wait_should_survive_a_restart_but_not_a_copy() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("limit 3").await;
    chat.done().await;
    then(&mut chat, "wait").await;
    wait("it to wait", || {
        (limit(&chat)["waits"] == true).then_some(())
    })
    .await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    went_on(&chat, "You said: Go on where you stopped. A usage limit").await;
    drop(chat);

    // The data of another computer
    let mut chat = home.start("limit 3").await;
    chat.done().await;
    then(&mut chat, "wait").await;
    wait("it to wait", || {
        (limit(&chat)["waits"] == true).then_some(())
    })
    .await;
    let id = chat.id.clone();
    drop(chat);
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    conn.execute("UPDATE last_server SET file = 'another one'", [])
        .unwrap();
    drop(conn);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(limit(&chat)["waits"], false);
}

#[tokio::test]
async fn nobody_should_wait_for_ever_or_for_somebody_else() {
    let home = Home::new(&["--always-limit"]);
    set(&home, "after-limit", json!("go-on"));
    // Each time, it reaches the limit again at once. So it goes on twice, and then the user decides.
    let chat = home.start("limit 1").await;
    wait("it to give up", || {
        let page = chat.page();
        let rows = page["rows"].as_array().unwrap();
        let tries = rows.iter().filter(|row| row["from"] == "ade").count();
        let limit = &page["session"]["limit"];
        (tries == 2 && limit["waits"] == false).then_some(())
    })
    .await;
}

#[tokio::test]
async fn the_limit_of_ade_should_keep_a_session_waiting() {
    let mut home = Home::new(&[]);
    let cost = json!({
        "sessionUpdate": "usage_update", "used": 1, "size": 2,
        "cost": { "amount": 2, "currency": "USD" },
    });
    let usage = json!({ "updates": [cost], "usage": {} });
    let mut chat = home.start(&format!("usage {usage}")).await;
    chat.done().await;
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let id = chat.id.clone();
    drop(chat);
    let most = json!({ "hours": null, "cost": { "amount": 1, "currency": "USD" } });
    set(&home, "limits", most);
    set(&home, "after-limit", json!("go-on"));
    home.restart();
    let mut chat = home.watch(&id).await;
    let now = limit(&chat);
    assert_eq!(now["waits"], true);
    let days = (now["until"].as_i64().unwrap()
        - chat.page()["session"]["statusAt"].as_i64().unwrap()) as f64
        / 86_400_000.0;
    assert!((29.9..30.1).contains(&days), "{days}");
    // It never stops the user.
    then(&mut chat, "now").await;
    went_on(&chat, "You said: Go on where you stopped. A usage limit").await;
}
