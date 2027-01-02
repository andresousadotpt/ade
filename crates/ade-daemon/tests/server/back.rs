//! Going back to an earlier message. `docs/going-back.md` is the contract.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::changes::{commit_all, git, repository};
use crate::chat::png;
use crate::helpers::wait;
use crate::support::Answer;

pub fn path(chat: &Chat<'_>) -> String {
    format!("/sessions/{}/back", chat.id)
}

pub fn show(chat: &Chat<'_>, row: i64) -> Value {
    let answer = chat.server.get(&format!("{}?row={row}", path(chat)));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

pub fn go(chat: &Chat<'_>, row: i64, now: Option<&str>) -> Answer {
    go_as_seen(chat, row, now, &seen(chat, row))
}

/// The ids of this message and of the last row, as an app has them.
pub fn seen(chat: &Chat<'_>, row: i64) -> [Value; 2] {
    let rows = chat.page()["rows"].as_array().unwrap().clone();
    let this = rows.iter().find(|one| one["index"] == row);
    let id = |row: Option<&Value>| row.map_or(Value::from(""), |row| row["id"].clone());
    [id(this), id(rows.last())]
}

pub fn go_as_seen(chat: &Chat<'_>, row: i64, now: Option<&str>, [id, last]: &[Value; 2]) -> Answer {
    let body = json!({ "row": row, "rowId": id, "last": last, "now": now });
    chat.server.try_post(&path(chat), &body)
}

pub fn went(chat: &Chat<'_>, row: i64, now: Option<&str>) {
    let answer = go(chat, row, now);
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// The texts of the chat, in order.
pub fn texts(chat: &Chat<'_>) -> Vec<String> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter_map(|row| row["text"].as_str().map(str::to_owned))
        .collect()
}

/// The row with this message of the user.
pub fn row_of(chat: &Chat<'_>, said: &str) -> i64 {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap();
    let mut mine = rows.iter().filter(|row| row["type"] == "user");
    let row = mine.find(|row| row["text"] == said);
    row.unwrap_or_else(|| panic!("no message {said}"))["index"]
        .as_i64()
        .unwrap()
}

/// Says something, and waits until the chat has the answer.
pub async fn say(chat: &mut Chat<'_>, said: &str) -> String {
    let before = chat.page()["seq"].as_i64().unwrap();
    chat.send(said).await;
    ended(chat, before).await
}

/// The last text of a turn that began after this event.
async fn ended(chat: &Chat<'_>, before: i64) -> String {
    let row = wait("the end of the turn", || {
        let page = chat.page();
        let rows = page["rows"].as_array().unwrap().clone();
        let is_new = |row: &Value| row["type"] == "text" && row["firstSeq"].as_i64() > Some(before);
        let last = rows.into_iter().rev().find(is_new);
        last.filter(|_| page["session"]["status"] == "done")
    });
    row.await["text"].as_str().unwrap().to_owned()
}

pub fn changed(shown: &Value) -> Vec<(String, String)> {
    let changed = shown["files"]["changed"].as_array().unwrap().iter();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    changed
        .map(|one| (text(&one["path"]), text(&one["how"])))
        .collect()
}

pub fn read(folder: &Path, file: &str) -> Option<String> {
    fs::read_to_string(folder.join(file)).ok()
}

#[tokio::test]
async fn the_chat_should_go_back_and_the_agent_should_know_what_it_knew() {
    let home = Home::new(&[]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "The second one").await;
    say(&mut chat, "plan").await;
    say(&mut chat, "The fourth one").await;

    let row = row_of(&chat, "plan");
    let shown = show(&chat, row);
    assert_eq!(shown["agent"], "same");
    assert!(shown["files"].is_null());
    assert!(shown["why"].as_str().unwrap().contains("no Git"));
    let seq = chat.page()["seq"].as_i64().unwrap();
    went(&chat, row, None);

    let page = chat.page();
    assert_eq!(page["session"]["rowCount"], row);
    assert_eq!(page["back"].as_i64().unwrap(), seq + 1);
    assert_eq!(page["rows"].as_array().unwrap().len(), row as usize);
    let event = chat.until(|event| event["kind"] == "back").await;
    assert_eq!(event.last().unwrap()["row"], row);
    let turns = chat.server.get(&format!("/sessions/{}/turns", chat.id));
    assert_eq!(turns.json()["turns"].as_array().unwrap().len(), 2);

    assert_eq!(
        say(&mut chat, "remember").await,
        "The first one / The second one"
    );
    assert_eq!(say(&mut chat, "session").await, "fork");
}

#[tokio::test]
async fn the_agent_should_hear_that_the_user_went_back() {
    let home = Home::new(&[]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "The second one").await;
    went(&chat, row_of(&chat, "The second one"), None);
    let told = say(&mut chat, "blocks now").await;
    assert!(
        told.contains("went back to this point of the chat"),
        "{told}"
    );
    assert!(told.contains("did not go back"), "{told}");
    assert!(!told.contains("The second one"), "{told}");
}

#[tokio::test]
async fn an_agent_without_points_should_get_the_text() {
    for (flag, notices) in [("--no-fork", 0), ("--refuse-fork", 1)] {
        let home = Home::new(&[flag]);
        let mut chat = home.start("The first one").await;
        chat.done().await;
        say(&mut chat, "tools").await;
        say(&mut chat, "The secret plan").await;
        let row = row_of(&chat, "The secret plan");
        let way = match notices {
            0 => "text",
            _ => "same",
        };
        assert_eq!(show(&chat, row)["agent"], way, "{flag}");
        went(&chat, row, None);
        let told = say(&mut chat, "blocks now").await;
        assert!(told.contains("User:\nThe first one"), "{told}");
        assert!(told.contains("Tool: Read src/main.rs"), "{told}");
        assert!(!told.contains("The secret plan"), "{told}");
        // The new message is above it, and not in it.
        assert_eq!(told.matches("blocks now").count(), 1, "{told}");
        let all = texts(&chat);
        let count = all.iter().filter(|one| one.contains("could not go back"));
        assert_eq!(count.count(), notices, "{flag}");
        // Once is enough.
        let again = say(&mut chat, "blocks again").await;
        assert_eq!(again, "blocks again");
    }
}

#[tokio::test]
async fn the_first_message_should_begin_anew() {
    let home = Home::new(&[]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "The second one").await;
    assert_eq!(show(&chat, 0)["agent"], "new");
    went(&chat, 0, None);
    assert!(texts(&chat).is_empty());
    let all = say(&mut chat, "blocks now").await;
    assert_eq!(all, "blocks now");
    let known = say(&mut chat, "remember").await;
    assert!(!known.contains("first"), "{known}");
}

#[tokio::test]
async fn it_should_outlast_a_restart() {
    let mut home = Home::new(&[]);
    let (id, row) = {
        let mut chat = home.start("The first one").await;
        chat.done().await;
        say(&mut chat, "The second one").await;
        let row = row_of(&chat, "The second one");
        went(&chat, row, None);
        (chat.id.clone(), row)
    };
    home.restart();
    let mut chat = home.watch(&id).await;
    assert_eq!(chat.page()["session"]["rowCount"], row);
    assert_eq!(say(&mut chat, "remember").await, "The first one");
    // The new session is the one that goes on.
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    assert_eq!(say(&mut chat, "session").await, "resume");
}

#[tokio::test]
async fn the_files_should_go_back() {
    let home = Home::new(&[]);
    repository(&home);
    let project = home.project();
    fs::write(project.join("mine.txt"), "mine\n").unwrap();
    fs::create_dir_all(project.join("old")).unwrap();
    fs::write(project.join("old/here.txt"), "old\n").unwrap();
    let mut chat = home.start("The first one").await;
    chat.done().await;
    let staged = git(&project, &["diff", "--cached", "--name-only"]);
    let branches = git(&project, &["for-each-ref"]);

    say(&mut chat, "write mine.txt other").await;
    say(&mut chat, "write new.txt new").await;
    fs::create_dir_all(project.join("fresh/deep")).unwrap();
    fs::write(project.join("fresh/deep/a.txt"), "a\n").unwrap();
    fs::remove_dir_all(project.join("old")).unwrap();

    let row = row_of(&chat, "write mine.txt other");
    let shown = show(&chat, row);
    let (changed_by, back, gone) = ("changed".to_owned(), "back".to_owned(), "gone".to_owned());
    assert_eq!(
        changed(&shown),
        [
            ("fresh/deep/a.txt".to_owned(), gone.clone()),
            ("mine.txt".to_owned(), changed_by),
            ("new.txt".to_owned(), gone),
            ("old/here.txt".to_owned(), back),
        ]
    );
    assert_eq!(shown["files"]["stay"], json!([]));
    let now = shown["files"]["now"].as_str().unwrap();

    // What changed meanwhile is not in the list that the user saw.
    fs::write(project.join("late.txt"), "late\n").unwrap();
    let refused = go(&chat, row, Some(now));
    assert_eq!(refused.status, 409);
    assert!(refused.body.contains("have changed"), "{}", refused.body);
    assert_eq!(read(&project, "new.txt").as_deref(), Some("new\n"));
    assert_eq!(row_of(&chat, "write mine.txt other"), row);

    let shown = show(&chat, row);
    went(&chat, row, shown["files"]["now"].as_str());
    assert_eq!(read(&project, "mine.txt").as_deref(), Some("mine\n"));
    assert_eq!(read(&project, "old/here.txt").as_deref(), Some("old\n"));
    for file in ["new.txt", "late.txt", "fresh"] {
        assert!(!project.join(file).exists(), "{file}");
    }
    assert_eq!(git(&project, &["diff", "--cached", "--name-only"]), staged);
    assert_eq!(git(&project, &["for-each-ref"]), branches);

    // The chat says where they are, for somebody who regrets it.
    let all = texts(&chat);
    let note = all.last().unwrap();
    assert!(note.starts_with("ADE put 5 files back"), "{note}");
    let commit = note.split("commit ").nth(1).unwrap();
    let commit = commit.split(',').next().unwrap();
    assert_eq!(
        git(&project, &["show", &format!("{commit}:late.txt")]),
        "late"
    );
    let told = say(&mut chat, "blocks now").await;
    assert!(told.contains("went back to that point, too"), "{told}");
}

#[tokio::test]
async fn a_commit_should_stay_and_its_files_should_go_back() {
    let home = Home::new(&[]);
    repository(&home);
    let project = home.project();
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "write new.txt new").await;
    let commit = commit_all(&project);
    let row = row_of(&chat, "write new.txt new");
    let shown = show(&chat, row);
    went(&chat, row, shown["files"]["now"].as_str());
    assert!(!project.join("new.txt").exists());
    assert_eq!(git(&project, &["rev-parse", "HEAD"]).trim(), commit.trim());
    assert!(git(&project, &["status", "--porcelain"]).contains("D new.txt"));
}

#[tokio::test]
async fn files_that_nobody_noted_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let project = home.project();
    fs::write(project.join(".gitignore"), "data/\n").unwrap();
    fs::create_dir_all(project.join("data")).unwrap();
    fs::write(project.join("data/big.csv"), "1,2\n").unwrap();
    fs::write(project.join(".env"), "KEY=before\n").unwrap();
    fs::write(project.join("notes.txt"), "notes\n").unwrap();
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "write .env KEY=after").await;
    // Other rules: what was hidden before shows, and something else hides.
    fs::write(project.join(".gitignore"), "notes.txt\n").unwrap();
    fs::write(project.join("notes.txt"), "newer\n").unwrap();

    let row = row_of(&chat, "write .env KEY=after");
    let shown = show(&chat, row);
    assert_eq!(
        changed(&shown),
        [(".gitignore".to_owned(), "changed".to_owned())]
    );
    let stay: Vec<_> = shown["files"]["stay"].as_array().unwrap().iter().collect();
    for name in [".env", "data/big.csv", "notes.txt"] {
        assert!(stay.contains(&&json!(name)), "{name}: {stay:?}");
    }
    went(&chat, row, shown["files"]["now"].as_str());
    assert_eq!(read(&project, ".env").as_deref(), Some("KEY=after\n"));
    assert_eq!(read(&project, "data/big.csv").as_deref(), Some("1,2\n"));
    assert_eq!(read(&project, "notes.txt").as_deref(), Some("newer\n"));
    assert_eq!(read(&project, ".gitignore").as_deref(), Some("data/\n"));
}

#[tokio::test]
async fn a_project_without_a_commit_should_get_nothing_from_ade() {
    let home = Home::new(&[]);
    let project = home.project();
    git(&project, &["init", "-q", "-b", "main"]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "The second one").await;
    let shown = show(&chat, row_of(&chat, "The second one"));
    assert!(shown["files"].is_null(), "{shown}");
    assert!(git(&project, &["count-objects"]).starts_with("0 objects"));
}

#[tokio::test]
async fn nothing_to_put_back_should_be_said() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "The second one").await;
    let row = row_of(&chat, "The second one");
    let shown = show(&chat, row);
    assert!(changed(&shown).is_empty());
    went(&chat, row, shown["files"]["now"].as_str());
    assert_eq!(chat.page()["session"]["rowCount"], row);
}

#[tokio::test]
async fn only_own_messages_that_began_a_turn_should_be_edited() {
    let home = Home::new(&[]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    for row in [1, 99, -1] {
        let refused = go(&chat, row, None);
        assert_eq!(refused.status, 409, "{row}: {}", refused.body);
    }
    let at = format!("{}?row=x", path(&chat));
    assert_eq!(chat.server.get(&at).status, 400);
    assert_eq!(chat.server.get("/sessions/unknown/back?row=0").status, 404);

    chat.send("slow").await;
    wait("the turn", || {
        (chat.page()["session"]["status"] == "running").then_some(())
    })
    .await;
    let refused = go(&chat, 0, None);
    assert_eq!(refused.status, 409);
    assert!(refused.body.contains("still working"), "{}", refused.body);
    chat.stop().await;
    wait("the end", || {
        (chat.page()["session"]["status"] == "done").then_some(())
    })
    .await;
    went(&chat, 0, None);
}

#[tokio::test]
async fn the_images_should_stay_for_a_day() {
    let mut home = Home::new(&[]);
    let image = home.server.upload("/images", &png(1, 1)).json()["image"].clone();
    let id = image["id"].as_str().unwrap().to_owned();
    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "Look", "images": [id] }))
        .await;
    chat.done().await;
    let old = |home: &Home| {
        let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
        let day = 24 * 60 * 60 * 1000;
        conn.execute("UPDATE images SET added_at = added_at - ?1", [day + 1])
            .unwrap();
    };
    old(&home);
    went(&chat, 0, None);
    drop(chat);
    home.restart();
    assert_eq!(home.server.get(&format!("/images/{id}")).status, 200);
    old(&home);
    home.restart();
    assert_eq!(home.server.get(&format!("/images/{id}")).status, 404);
}
