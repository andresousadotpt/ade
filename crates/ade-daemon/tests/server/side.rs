//! Questions about a session, beside its chat. `docs/beside-the-chat.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices, text};
use crate::helpers::wait;
use crate::issues;
use crate::support::{Answer, assert_ends, is_alive};

fn try_side(home: &Home, main: &str, text: &str) -> Answer {
    let path = format!("/sessions/{main}/side");
    home.server.try_post(&path, &json!({ "text": text }))
}

impl Home {
    /// Asks, and gives the id of the side chat.
    fn side(&self, main: &str, text: &str) -> String {
        let answer = try_side(self, main, text);
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()["session"]["id"].as_str().unwrap().to_owned()
    }

    async fn all_done(&self, id: &str) {
        let is_done = || self.page(id)["session"]["status"] == "done";
        wait("end", || is_done().then_some(())).await;
    }

    fn page(&self, id: &str) -> Value {
        let path = format!("/sessions/{id}/rows?limit=200");
        self.server.get(&path).json()
    }

    /// The last text of the agent.
    async fn says(&self, id: &str) -> String {
        self.all_done(id).await;
        let page = self.page(id);
        let rows = page["rows"].as_array().unwrap();
        let last = rows.iter().rev().find(|row| row["type"] == "text");
        last.unwrap()["text"].as_str().unwrap().to_owned()
    }

    async fn asks_side(&self, main: &str, text: &str) -> String {
        let id = self.side(main, text);
        self.says(&id).await
    }

    fn has(&self, id: &str) -> bool {
        let all = self.server.get("/sessions").json();
        let all = all["sessions"].as_array().unwrap().clone();
        all.iter().any(|session| session["id"] == id)
    }
}

async fn main_chat(home: &Home) -> Chat<'_> {
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat
}

#[tokio::test]
async fn a_side_chat_should_hear_what_is_new() {
    let home = Home::new(&[]);
    let mut chat = main_chat(&home).await;
    chat.say("tools").await;

    let side = home.side(&chat.id, "blocks What is this?");
    let heard = home.says(&side).await;
    for part in [
        "What is this?",
        "here is a side chat",
        "User:\nhello\n",
        "Agent:\nI will look at the file first.",
        "Tool: Edit src/main.rs",
        "The file is changed.",
    ] {
        assert!(heard.contains(part), "no {part:?} in {heard}");
    }
    // No output, and nothing of what was in a file.
    assert!(!heard.contains("println"), "{heard}");
    let session = home.page(&side)["session"].clone();
    assert_eq!(session["asker"], *chat.id);
    assert_eq!(
        (&session["side"], &session["title"]),
        (&json!(true), &json!("Side chat"))
    );
    assert_eq!(chat.page()["session"]["side"], false);

    let again = home.asks_side(&chat.id, "blocks And now?").await;
    assert!(again.contains("Nothing new was said"), "{again}");
    assert!(!again.contains("hello"), "{again}");

    chat.say("messages").await;
    assert_eq!(home.side(&chat.id, "blocks more"), side);
    let new = home.says(&side).await;
    assert!(new.contains("User:\nmessages"), "{new}");
    assert!(new.contains("first") && !new.contains("hello"), "{new}");
}

#[tokio::test]
async fn the_end_of_a_long_chat_should_be_told() {
    let home = Home::new(&[]);
    let mut chat = main_chat(&home).await;
    for name in ["one", "two", "three", "four", "five"] {
        let long = format!("blocks {}{name}", "long words ".repeat(1_500));
        chat.say(&long).await;
    }
    let heard = home.asks_side(&chat.id, "blocks What?").await;
    assert!(heard.len() < 62_000, "{}", heard.len());
    assert!(heard.contains("what was said before this is left out"));
    assert!(heard.contains("words five") && !heard.contains("words one"));
}

#[tokio::test]
async fn a_side_chat_should_only_read() {
    let home = Home::new(&[]);
    let chat = main_chat(&home).await;
    let side = home.side(&chat.id, "ask");
    let mut watched = home.watch(&side).await;
    let events = watched.done().await;
    assert!(
        !events.iter().any(|event| event["kind"] == "ask"),
        "{events:#?}"
    );
    assert_eq!(
        notices(&events),
        ["A side chat can only read, so ADE refused what the agent asked for"]
    );
    let statuses = events.iter().filter(|event| event["status"] == "needs_you");
    assert_eq!(statuses.count(), 0);
    watched.closed_rows();

    // A question to the user is one, too.
    let side = home.side(&chat.id, "question");
    let events = watched.done().await;
    assert_eq!(side, watched.id);
    assert!(
        !events.iter().any(|event| event["kind"] == "question"),
        "{events:#?}"
    );

    // And it has to stay in the mode that asks.
    home.side(&chat.id, "switch");
    let events = watched.done().await;
    assert!(
        notices(&events)[0].contains("left the mode that asks"),
        "{events:#?}"
    );
    assert_eq!(home.asks_side(&chat.id, "mode").await, "ask");
}

#[tokio::test]
async fn a_side_chat_should_get_no_tools_and_no_values() {
    let home = Home::new(&[]);
    let plain = json!({ "variables": [{ "name": "PLACE", "value": "lisbon", "kind": "plain" }],
        "allProjects": true });
    let saved = home.server.try_post("/variables", &plain);
    assert_eq!(saved.status, 200, "{}", saved.body);
    let mut chat = main_chat(&home).await;
    let main = text(&chat.say("printenv").await);
    assert!(main.contains("PLACE=lisbon"), "{main}");
    let side = home.asks_side(&chat.id, "printenv").await;
    assert!(!side.contains("PLACE"), "{side}");
    assert!(text(&chat.say("tool-token").await).contains("/mcp"));
    // The pretend agent ends when it wants ADE's tools and has none.
    let side = home.side(&chat.id, "tool-token");
    home.all_done(&side).await;
    let page = home.page(&side);
    let last = page["rows"].as_array().unwrap().last().unwrap().clone();
    let ended = last["text"].as_str().unwrap();
    assert!(
        ended.starts_with("The agent stopped unexpectedly"),
        "{last}"
    );
}

#[tokio::test]
async fn a_side_chat_should_end_with_its_session() {
    let home = Home::new(&[]);
    let mut chat = main_chat(&home).await;
    let side = home.side(&chat.id, "slow");
    // One question at a time.
    let answer = try_side(&home, &chat.id, "hello");
    assert_eq!(answer.status, 409);
    assert!(answer.body.contains("still answers"), "{}", answer.body);
    // Who stops the session means this, too.
    chat.stop().await;
    home.all_done(&side).await;

    home.side(&chat.id, "child");
    let child = || {
        let page = home.page(&side);
        let mut rows = page["rows"].as_array()?.iter().rev();
        let said = rows.find_map(|row| row["text"].as_str()?.strip_prefix("child "));
        Some(said?.split_once(' ')?.0.to_owned())
    };
    let child = &wait("child", child).await;
    assert!(is_alive(child));
    let settled = home.server.post(
        &format!("/sessions/{}/settle", chat.id),
        &json!({ "settled": true }),
    );
    assert_eq!(settled.json()["session"]["settled"], true);
    home.all_done(&side).await;
    assert_ends(child).await;
    // It is still there, and answers again.
    assert!(!home.asks_side(&chat.id, "hello").await.is_empty());
    assert_eq!(chat.page()["session"]["settled"], true);

    let gone = home
        .server
        .post("/cleanup", &json!({ "ids": [chat.id] }))
        .json();
    assert_eq!(gone["stay"], json!([]), "{gone}");
    assert!(!home.has(&side) && !home.has(&chat.id));
    assert_eq!(try_side(&home, &chat.id, "hello").status, 404);
}

#[tokio::test]
async fn starting_over_should_make_an_empty_one() {
    let home = Home::new(&[]);
    let chat = main_chat(&home).await;
    let path = format!("/sessions/{}/side/end", chat.id);
    // Without one, there is nothing to do.
    assert_eq!(home.server.try_post(&path, &json!({})).status, 200);
    let first = home.side(&chat.id, "slow");
    assert_eq!(home.server.try_post(&path, &json!({})).status, 200);
    assert!(!home.has(&first) && home.has(&chat.id));
    let second = home.side(&chat.id, "blocks hm");
    assert_ne!(first, second);
    assert!(home.says(&second).await.contains("User:\nhello"));
}

#[tokio::test]
async fn a_side_chat_should_go_on_after_a_restart() {
    let mut home = Home::new(&[]);
    let chat = main_chat(&home).await;
    let main = chat.id.clone();
    let side = home.side(&main, "hello");
    home.all_done(&side).await;
    drop(chat);
    home.restart();
    assert_eq!(home.side(&main, "blocks hm"), side);
    assert!(home.says(&side).await.contains("Nothing new was said"));
}

/// The user went back to an earlier message, and the server ended right after that.
#[tokio::test]
async fn a_side_chat_that_knows_what_is_gone_should_end_at_the_start() {
    let mut home = Home::new(&[]);
    let chat = main_chat(&home).await;
    let main = chat.id.clone();
    let side = home.side(&main, "hello");
    home.all_done(&side).await;
    drop(chat);
    home.restart();
    assert!(home.has(&side));
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    let changed = conn.execute(
        "UPDATE sessions SET back = last_seq + 1 WHERE id = ?1",
        [&main],
    );
    assert_eq!(changed.unwrap(), 1);
    home.restart();
    assert!(!home.has(&side));
    let again = home.side(&main, "hello");
    home.all_done(&again).await;
}

#[tokio::test]
async fn not_every_session_should_have_a_side_chat() {
    let home = Home::new(&[]);
    let mut plain = home
        .start_more(json!({ "agent": "plain", "text": "hello" }))
        .await;
    plain.done().await;
    let answer = try_side(&home, &plain.id, "hello");
    assert_eq!(answer.status, 409);
    assert!(answer.body.contains("decides by itself"), "{}", answer.body);
    assert_eq!(try_side(&home, "nobody", "hello").status, 404);

    let chat = main_chat(&home).await;
    assert_eq!(try_side(&home, &chat.id, " \n").status, 409);
    let side = home.side(&chat.id, "hello");
    home.all_done(&side).await;
    assert_eq!(try_side(&home, &side, "hello").status, 409);
}

#[tokio::test]
async fn text_of_other_people_should_come_with_its_mark() {
    let home = Home::new(&[]);
    let chat = main_chat(&home).await;
    let side = home.side(&chat.id, "hello");
    home.all_done(&side).await;
    assert_eq!(home.page(&side)["session"]["guarded"], false);
    chat_with_issue(&home, &chat.id).await;
    let heard = home.asks_side(&chat.id, "blocks What?").await;
    assert_eq!(home.page(&side)["session"]["guarded"], true);
    assert!(
        heard.contains("[with a text that other people wrote]"),
        "{heard}"
    );
}

async fn chat_with_issue(home: &Home, id: &str) {
    let mut chat = home.watch(id).await;
    let mut message = issues::body(home, "Look at this");
    message["type"] = "prompt".into();
    chat.command(message).await;
    chat.until(|event| event["text"] == "Look at this").await;
    chat.done().await;
}
