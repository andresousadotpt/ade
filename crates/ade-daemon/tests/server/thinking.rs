//! What the agent thinks. `docs/chat.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::helpers::wait;

fn chunk(text: &str) -> Value {
    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": text } })
}

fn answer(text: &str) -> Value {
    json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } })
}

fn read(id: &str) -> [Value; 1] {
    [
        json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "Read src/main.rs",
        "kind": "read", "status": "completed" }),
    ]
}

/// A message after which the pretend agent sends these updates.
fn says(updates: &[Value]) -> String {
    format!("usage {}", json!({ "updates": updates }))
}

fn thoughts(chat: &Chat<'_>) -> Vec<Value> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter(|row| row["thought"] == true).cloned().collect()
}

fn turn(chat: &Chat<'_>) -> Value {
    let path = format!("/sessions/{}/turns", chat.id);
    chat.server.get(&path).json()["turns"][0].clone()
}

#[tokio::test]
async fn it_should_be_one_closed_line_with_its_text_apart() {
    let home = Home::new(&[]);
    let updates = [
        chunk(""),
        chunk("Is it the cookie? "),
        chunk("Or the clock?"),
        answer("It is the cookie."),
        chunk("Now the test."),
    ];
    let mut chat = home.start(&says(&updates)).await;
    let events = chat.done().await;
    let rows = thoughts(&chat);
    let [first, second] = &rows[..] else {
        panic!("{rows:?}")
    };
    assert_eq!(
        (&first["type"], &first["verb"], &first["target"]),
        (&json!("tool"), &json!("Think"), &json!(""))
    );
    assert_eq!(
        (&first["state"], &first["result"], &first["preview"]),
        (&json!("ok"), &json!(""), &json!(""))
    );
    assert!(first["ms"].is_i64(), "{first}");
    assert_eq!(first["outputBytes"], 31);
    assert_eq!(chat.output(first), "Is it the cookie? Or the clock?");
    assert_eq!(chat.output(second), "Now the test.");
    // The text comes only to those who ask for it.
    let events = serde_json::to_string(&events[1..]).unwrap();
    let message = events.find("\"tool_start\"").unwrap();
    assert!(!events[message..].contains("cookie? "), "{events}");
    chat.closed_rows();
    assert_eq!(turn(&chat)["steps"], 0);
}

#[tokio::test]
async fn it_can_be_read_while_it_goes_on_and_ends_with_a_stop() {
    let home = Home::new(&[]);
    let mut chat = home.start("think 600").await;
    let started = chat.until(|event| event["kind"] == "tool_start").await;
    let row = started.last().unwrap().clone();
    assert_eq!(row["thought"], true);
    let early = wait("the start of it", || {
        let text = chat.output(&row);
        text.contains("thought 2").then_some(text)
    })
    .await;
    assert!(early.starts_with("thought 1\n\nthought 2"));
    wait("more of it", || {
        (chat.output(&row).len() > early.len()).then_some(())
    })
    .await;
    assert_eq!(thoughts(&chat)[0]["state"], "running");
    chat.stop().await;
    chat.done().await;
    let rows = thoughts(&chat);
    assert_eq!(rows[0]["state"], "ok");
    let whole = chat.output(&row);
    assert!(whole.starts_with(&early));
    assert_eq!(rows[0]["outputBytes"], whole.len());
    // The next one is not mixed up with it.
    chat.send("think 2").await;
    chat.done().await;
    assert_eq!(
        chat.output(&thoughts(&chat)[1]),
        "thought 1\n\nthought 2\n\n"
    );
    assert_eq!(chat.output(&row), whole);
}

#[tokio::test]
async fn a_restart_should_close_it_without_its_text() {
    let mut home = Home::new(&["--no-continue"]);
    let mut chat = home.start("think 600").await;
    chat.until(|event| event["kind"] == "tool_start").await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    let rows = thoughts(&chat);
    assert_eq!(
        (&rows[0]["state"], &rows[0]["outputBytes"]),
        (&json!("ok"), &json!(0))
    );
}

#[tokio::test]
async fn a_long_one_should_end_with_a_note() {
    let home = Home::new(&[]);
    let text = "ü".repeat(100 * 1024);
    let updates = [chunk(&text), chunk(&text), chunk(&text), answer("Done")];
    let mut chat = home.start(&says(&updates)).await;
    chat.done().await;
    let kept = chat.output(&thoughts(&chat)[0]);
    let (kept, note) = kept.split_at(256 * 1024);
    assert!(kept.chars().all(|letter| letter == 'ü'));
    assert_eq!(note, "\n\n[ADE keeps the first 256 KiB of this]");
}

#[tokio::test]
async fn it_should_be_a_small_step_and_no_tool_call() {
    let home = Home::new(&[]);
    let mut updates = vec![chunk("Hm")];
    updates.extend(read("a"));
    updates.push(chunk("Hm, hm"));
    updates.extend(read("b"));
    updates.push(answer("Done"));
    let mut chat = home.start(&says(&updates)).await;
    chat.done().await;
    let turn = turn(&chat);
    assert_eq!(turn["steps"], 2);
    let small = &turn["small"][0];
    assert_eq!(
        (&small["start"], &small["end"], &small["thoughts"]),
        (&json!(2), &json!(5), &json!(2)),
        "{turn}"
    );
}

#[tokio::test]
async fn the_search_should_leave_it_out() {
    let home = Home::new(&[]);
    let updates = [chunk("marabou"), answer("Done")];
    // The message of the user has the word, too. So look only after it.
    let mut chat = home.start(&says(&updates)).await;
    chat.done().await;
    let found = chat
        .server
        .get(&format!("/sessions/{}/search?q=marabou", chat.id))
        .json();
    let rows: Vec<_> = found["finds"]
        .as_array()
        .unwrap_or_else(|| panic!("{found}"))
        .iter()
        .map(|find| &find["row"])
        .collect();
    assert_eq!(rows, [&json!(0)], "{found}");
}
