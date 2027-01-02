//! What the user wrote in a session, for the up key. `docs/chat.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::changes::repository;
use crate::helpers::{hand, wait};
use crate::support::{Server, seed};

fn written(chat: &Chat<'_>, more: &str) -> Value {
    let path = format!("/sessions/{}/written{more}", chat.id);
    let answer = chat.server.get(&path);
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

fn texts(written: &Value) -> Vec<&str> {
    let messages = written["messages"].as_array().unwrap().iter();
    messages.map(|one| one["text"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn what_the_user_wrote_should_come_back_the_newest_first() {
    let home = Home::new(&[]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    chat.say("plan").await;
    std::fs::write(home.project().join("orders.ts"), "").unwrap();
    let text = "Look at @orders.ts with @Haiku";
    let named = json!([{ "text": "Haiku", "agent": "fake" }]);
    chat.command(json!({ "type": "prompt", "text": text, "files": ["orders.ts"], "named": named }))
        .await;
    chat.done().await;

    let all = written(&chat, "");
    assert_eq!(texts(&all), [text, "plan", "The first one"]);
    assert_eq!(all["more"], false);
    let last = &all["messages"][0];
    assert_eq!(last["files"], json!(["orders.ts"]));
    assert_eq!(last["named"], named);
    assert!(all["messages"][1].get("files").is_none());
    let before = format!("?before={}", last["row"]);
    assert_eq!(texts(&written(&chat, &before)), ["plan", "The first one"]);
    assert_eq!(texts(&written(&chat, "?before=0")), [""; 0]);

    for (path, status) in [
        ("/sessions/unknown/written".to_owned(), 404),
        (format!("/sessions/{}/written?before=x", chat.id), 400),
    ] {
        assert_eq!(chat.server.get(&path).status, status, "{path}");
    }
}

#[tokio::test]
async fn what_ade_and_other_agents_said_should_not_be_in_it() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("Begin").await;
    chat.done().await;
    chat.hands("Helper", "Do the small part", json!({})).await;
    let helper = wait("helper", || {
        let all = home.server.get("/sessions").json();
        let mut all = all["sessions"].as_array().unwrap().iter();
        let helper = all.find(|one| one["asker"] == chat.id && one["rowCount"] != 0)?;
        Some(helper["id"].as_str().unwrap().to_owned())
    })
    .await;
    let helper = home.watch(&helper).await;
    assert_eq!(texts(&written(&helper, "")), [""; 0]);
    let own = written(&chat, "");
    let words = hand("Helper", "Do the small part", json!({}));
    assert_eq!(texts(&own), [words.as_str(), "Begin"]);
}

#[test]
fn many_messages_should_come_in_parts() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 20_000);
    let server = Server::start(folder.path());
    let sessions = server.get("/sessions").json();
    let path = format!(
        "/sessions/{}/written",
        sessions["sessions"][0]["id"].as_str().unwrap()
    );
    let rows = |answer: &Value| {
        let messages = answer["messages"].as_array().unwrap().iter();
        messages
            .map(|one| one["row"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    let first = server.get(&path).json();
    assert_eq!(first["more"], true);
    let first = rows(&first);
    assert_eq!(first.len(), 20);
    assert!(first.is_sorted_by(|a, b| a > b));
    let next = server.get(&format!("{path}?before={}", first[19])).json();
    assert!(rows(&next)[0] < first[19]);
}
