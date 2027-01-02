//! An agent makes the context of its model smaller. `docs/chat.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices};

const SUMMARY: &str = "The task is to stop the login redirect loop";

fn update(id: &str, more: Value) -> Value {
    let mut update = json!({ "sessionUpdate": "compaction_update", "compactionId": id });
    for (name, value) in more.as_object().unwrap() {
        update[name] = value.clone();
    }
    update
}

fn chunk(id: &str, text: &str) -> Value {
    json!({ "sessionUpdate": "compaction_summary_chunk", "compactionId": id,
        "content": { "type": "text", "text": text } })
}

fn used(tokens: i64) -> Value {
    json!({ "sessionUpdate": "usage_update", "used": tokens, "size": 1_000_000 })
}

/// A message after which the pretend agent sends these updates.
fn says(updates: &[Value]) -> String {
    format!("usage {}", json!({ "updates": updates }))
}

/// The rows about it, without what is different each time.
fn rows(chat: &Chat<'_>) -> Vec<Value> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter(|row| !row["compaction"].is_null())
        .cloned()
        .collect()
}

fn output(chat: &Chat<'_>, row: &Value) -> String {
    let path = format!(
        "/sessions/{}/rows/{}/output",
        chat.id,
        row["id"].as_str().unwrap()
    );
    chat.server.get(&path).body
}

#[tokio::test]
async fn it_should_be_one_row_with_its_sizes_and_the_summary() {
    let home = Home::new(&[]);
    let mut chat = home.start("compact").await;
    let events = chat.done().await;
    let rows = rows(&chat);
    let [row] = &rows[..] else { panic!("{rows:?}") };
    assert_eq!(
        (&row["type"], &row["verb"], &row["target"]),
        (&json!("tool"), &json!("Compact"), &json!("context"))
    );
    assert_eq!(
        (&row["state"], &row["result"]),
        (&json!("ok"), &json!("367K → 19.9K"))
    );
    assert_eq!(
        row["compaction"],
        json!({ "before": 367_000, "after": 19_900 })
    );
    assert!(row["ms"].as_i64().unwrap() >= 100, "{row}");
    let text = output(&chat, row);
    assert!(text.starts_with(SUMMARY) && text.ends_with("`db/migrations`."));
    assert_eq!(row["outputBytes"], text.len());
    assert!(events.iter().any(|event| event["kind"] == "tool_start"
        && event["compaction"] == json!({ "before": 367_000 })));
    // It is no step of the work, and it stays when the turn is folded.
    let turns = chat
        .server
        .get(&format!("/sessions/{}/turns", chat.id))
        .json();
    let turn = &turns["turns"][0];
    assert_eq!(turn["steps"], 0);
    assert!(turn["keep"].as_array().unwrap().contains(&row["index"]));
    assert_eq!(turn["changed"], false);
}

#[tokio::test]
async fn each_end_should_be_told() {
    let home = Home::new(&[]);
    let mut chat = home.start("compact bare").await;
    chat.done().await;
    chat.say("compact fails").await;
    chat.say("compact cancels").await;
    let rows = rows(&chat);
    let ends: Vec<_> = rows
        .iter()
        .map(|row| (&row["state"], &row["result"], &row["outputBytes"]))
        .collect();
    let (ok, failed, zero) = (json!("ok"), json!("failed"), json!(0));
    assert_eq!(
        ends,
        [
            (&ok, &json!(""), &zero),
            (&failed, &json!("Request too large (413)"), &zero),
            (&failed, &json!("stopped"), &zero),
        ]
    );
    assert_eq!(rows[0]["compaction"], json!({}));
    assert_eq!(rows[2]["compaction"]["stopped"], true);
}

#[tokio::test]
async fn what_comes_later_should_count_too() {
    let home = Home::new(&[]);
    let done = json!({ "status": "completed" });
    let mut chat = home
        .start(&says(&[
            used(200_000),
            // Nobody has to say that it begins, and a summary can be there at once.
            update(
                "a",
                json!({ "summary": [{ "type": "text", "text": "one " }, { "type": "image" }] }),
            ),
            chunk("a", "two "),
            update("a", json!({ "status": "something_new" })),
            update("a", done.clone()),
            // After its end.
            chunk("a", "three "),
            chunk("a", "four"),
            // Some agents say 0 when they don't know it.
            used(0),
        ]))
        .await;
    chat.done().await;
    let before = rows(&chat);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0]["compaction"], json!({ "before": 200_000 }));
    assert_eq!(output(&chat, &before[0]), "one two three four");
    // The size comes with the next answer, and only the first one counts.
    chat.say(&says(&[used(30_500), used(40_000)])).await;
    assert_eq!(rows(&chat)[0]["result"], "200K → 30.5K");
    // A new one, without an end for it. And a late word about the old one, which changes nothing.
    chat.say(&says(&[
        update("b", json!({ "status": "in_progress" })),
        update("c", json!({ "status": "in_progress" })),
        update("b", done.clone()),
        update("a", json!({ "summary": null })),
        update(
            "c",
            json!({ "summary": [{ "type": "text", "text": "gone" }] }),
        ),
        update("c", json!({ "summary": null, "status": "completed" })),
        // It didn't get smaller.
        used(40_000),
        used(5_000),
        // Broken ones are left out.
        update("d", json!({ "summary": 5 })),
        json!({ "sessionUpdate": "compaction_update" }),
    ]))
    .await;
    let after = rows(&chat);
    let all: Vec<_> = after
        .iter()
        .map(|row| (row["state"].as_str().unwrap(), &row["outputBytes"]))
        .collect();
    assert_eq!(
        all,
        [("ok", &json!(18)), ("failed", &json!(0)), ("ok", &json!(0))]
    );
    assert_eq!(after[1]["compaction"]["stopped"], true);
    assert_eq!(after[2]["compaction"], json!({ "before": 40_000 }));
}

#[tokio::test]
async fn a_stop_should_close_it() {
    let home = Home::new(&[]);
    let mut chat = home.start("compact slow").await;
    chat.until(|event| event["verb"] == "Compact").await;
    chat.stop().await;
    assert_eq!(notices(&chat.done().await), ["Stopped"]);
    assert_eq!(rows(&chat)[0]["compaction"]["stopped"], true);
}

#[tokio::test]
async fn it_should_go_on_between_turns() {
    let home = Home::new(&[]);
    let file = home.folder.path().join("background");
    let named = |end: &str| format!("{}.{end}", file.display());
    let mut chat = home
        .start(&format!("background {} compact hello", file.display()))
        .await;
    chat.done().await;
    std::fs::write(named("go"), "").unwrap();
    chat.until(|event| event["status"] == "running").await;
    assert_eq!(rows(&chat)[0]["state"], "running");
    std::fs::write(named("end"), "").unwrap();
    assert!(notices(&chat.done().await).is_empty());
    let row = &rows(&chat)[0];
    assert_eq!(row["state"], "ok");
    assert!(output(&chat, row).starts_with(SUMMARY));
}

#[tokio::test]
async fn a_server_that_dies_should_close_it() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("compact slow").await;
    chat.until(|event| event["verb"] == "Compact").await;
    let id = chat.id.clone();
    drop(chat);
    home.server.signal("-KILL");
    let _ = home.server.child.wait();
    home.restart();
    let page = home.server.get(&format!("/sessions/{id}/rows")).json();
    let rows = page["rows"].as_array().unwrap();
    let row = rows
        .iter()
        .find(|row| !row["compaction"].is_null())
        .unwrap();
    assert_eq!(
        (&row["state"], &row["compaction"]["stopped"]),
        (&json!("failed"), &json!(true))
    );
}
