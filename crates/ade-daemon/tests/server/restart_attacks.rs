//! Attacks on what goes on after a restart. `docs/chat.md` is the contract.

use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, agents_of, text};
use crate::changes::repository;
use crate::helpers::wait;
use crate::issues;
use crate::support::{Server, is_alive};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ade-daemon");

/// Changes the file of `--agents`, for the next start.
fn change_agent(home: &Home, change: impl Fn(&mut Value)) {
    let file = home.folder.path().join("agents.json");
    let mut agents: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    change(&mut agents["fake"]);
    std::fs::write(file, agents.to_string()).unwrap();
}

fn kill(home: &mut Home) {
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
}

fn rows(chat: &Chat<'_>, kind: &str) -> Vec<String> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter(|row| row["type"] == kind)
        .map(|row| row["text"].as_str().unwrap().to_owned())
        .collect()
}

fn goes_on(chat: &Chat<'_>) -> bool {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap();
    rows.iter()
        .any(|row| row["type"] == "user" && row["from"] == "ade")
}

fn status(chat: &Chat<'_>) -> Value {
    chat.page()["session"]["status"].clone()
}

/// A session in the middle of a turn, after one that ended.
async fn at_work(home: &Home, task: &str) -> String {
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.send(task).await;
    chat.until(|event| event["kind"] == "text_delta").await;
    chat.id.clone()
}

// ---- 1: nothing without a yes ----

/// A message of the user to this agent is refused, because ADE gives text of other people only to
/// agents that ask. So the turn must not go on by itself.
#[tokio::test]
async fn a_guarded_session_should_not_go_on_with_an_agent_that_never_asks() {
    let mut home = Home::new(&[]);
    let body = issues::body(&home, "slow");
    let made = home.server.post("/sessions/outside", &body).json();
    let id = made["session"]["id"].as_str().unwrap().to_owned();
    let mut chat = home.watch(&id).await;
    chat.until(|event| event["kind"] == "text_delta").await;
    drop(chat);
    change_agent(&home, |agent| {
        agent.as_object_mut().unwrap().remove("askMode");
    });
    home.restart();
    let mut chat = home.watch(&id).await;
    let went_on = goes_on(&chat);
    wait("the end", || (status(&chat) == "done").then_some(())).await;
    chat.send("hello").await;
    chat.until(|event| event["status"] == "done").await;
    assert!(chat.error().await.contains("decides by itself when to ask"));
    assert!(!went_on, "ADE gave it to the agent without a word");
}

// ---- 2: a stopped turn ----

/// "Send now" ends the turn, as a stop does. The agent is slow to end.
#[tokio::test]
async fn a_turn_that_was_stopped_for_a_message_should_stay_stopped() {
    let mut home = Home::new(&["--no-steering"]);
    let id = at_work(&home, "stubborn").await;
    let mut chat = home.watch(&id).await;
    chat.send("model").await;
    chat.send("mode").await;
    let waiting = chat
        .waiting(|waiting| waiting["messages"].as_array().unwrap().len() == 2)
        .await;
    let last = waiting["messages"][1]["id"].clone();
    chat.command(json!({ "type": "waiting_now", "id": last }))
        .await;
    chat.waiting(|waiting| waiting["messages"][0]["id"] == last)
        .await;
    // Time for the stop to be on disk.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let now = home.server.get("/working").json();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert!(!goes_on(&chat), "{now}");
}

// ---- 4: no endless loop ----

/// The turn that goes on ends well, and its helper ends. ADE tells the agent, and that turn brings
/// the server down. Nobody does anything in between.
#[tokio::test]
async fn a_turn_that_ade_began_itself_should_count_too() {
    let mut home = Home::new(&["--hands-again"]);
    repository(&home);
    let id = at_work(&home, "slow").await;
    for count in 1..=5 {
        home.restart();
        let chat = home.watch(&id).await;
        let told = || {
            rows(&chat, "user")
                .iter()
                .filter(|t| t.starts_with("The helper"))
                .count()
        };
        if status(&chat) == "done" {
            return;
        }
        assert!(
            count < 5,
            "ADE went on {count} times in a row: {:#?}",
            rows(&chat, "user")
        );
        wait("the news of the helper", || (told() >= count).then_some(())).await;
        wait("the agent at work with it", || {
            rows(&chat, "text")
                .last()?
                .starts_with("piece")
                .then_some(())
        })
        .await;
    }
}

// ---- 5: messages ----

/// The agent thinks about the first message when it gets a second one. Neither has an answer.
#[tokio::test]
async fn the_message_that_the_turn_began_with_should_not_get_lost() {
    let mut home = Home::new(&["--thinks"]);
    let mut chat = home.start("quiet please").await;
    chat.until(|event| event["status"] == "running").await;
    wait("the agent", || {
        home.server
            .get(&format!("/sessions/{}/commands", chat.id))
            .json()["commands"]
            .as_array()
            .filter(|all| !all.is_empty())
            .map(|_| ())
    })
    .await;
    chat.command(json!({ "type": "prompt", "text": "and this", "when": "next_step" }))
        .await;
    chat.until(|event| event["kind"] == "user" && event["text"] == "and this")
        .await;
    let id = chat.id.clone();
    drop(chat);
    change_agent(&home, |agent| agent["args"] = json!(["--not-quiet"]));
    home.restart();
    let chat = home.watch(&id).await;
    wait("the end", || (status(&chat) == "done").then_some(())).await;
    let heard = rows(&chat, "text").concat();
    assert!(
        heard.contains("quiet please"),
        "the agent got only: {heard}"
    );
}

/// Nobody knows whether the agent has it, so it must not go twice by itself. `chat.rs` says the same
/// for the end of a turn.
#[tokio::test]
async fn a_message_on_its_way_into_the_turn_should_not_go_twice() {
    let mut home = Home::new(&["--steering=silent"]);
    let id = at_work(&home, "slow").await;
    let mut chat = home.watch(&id).await;
    chat.command(json!({ "type": "prompt", "text": "note", "when": "next_step" }))
        .await;
    let waiting = chat
        .waiting(|waiting| waiting["messages"][0]["text"] == "note")
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    chat.command(json!({ "type": "waiting_remove", "id": waiting["messages"][0]["id"] }))
        .await;
    assert!(chat.error().await.contains("already getting"));
    drop(chat);
    change_agent(&home, |agent| agent["args"] = json!(["--no-steering"]));
    home.restart();
    let chat = home.watch(&id).await;
    wait("the end", || (status(&chat) == "done").then_some(())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        rows(&chat, "user").last().unwrap(),
        &rows(&chat, "user")[2],
        "{:?}",
        rows(&chat, "user")
    );
}

/// The disk is slow, so the note that the agent has the message is not there yet when the agent acts.
#[tokio::test]
async fn an_agent_should_get_no_message_before_that_is_on_disk() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let id = chat.id.clone();
    drop(chat);
    // So that the agent has to start again, which takes longer than the lock below.
    home.restart();
    let mut chat = home.watch(&id).await;
    chat.done().await;
    let file = home.project().join("made.txt");
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    conn.busy_timeout(Duration::from_secs(2)).unwrap();
    chat.send("write made.txt once").await;
    chat.until(|event| event["status"] == "running").await;
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    for _ in 0..100 {
        if file.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let acted = file.exists();
    drop(chat);
    kill(&mut home);
    conn.execute_batch("ROLLBACK").unwrap();
    drop(conn);
    home.restart();
    let chat = home.watch(&id).await;
    let again = rows(&chat, "notice")
        .iter()
        .any(|text| text.contains("sends this message again"));
    assert!(
        !(acted && again),
        "the agent did it already, and got it again"
    );
}

// ---- 7: the start ----

/// The server opens its data, closes the turns, and then can't start. The next start must still
/// know of them, or say at least what happened.
#[tokio::test]
async fn a_start_that_fails_should_not_lose_the_turns() {
    let mut home = Home::new(&[]);
    let id = at_work(&home, "slow").await;
    kill(&mut home);
    let file = home.folder.path().join("agents.json");
    let right = std::fs::read(&file).unwrap();
    std::fs::write(&file, "{").unwrap();
    let failed = Command::new(PROGRAM)
        .args(["--port", "0", "--data"])
        .arg(home.folder.path())
        .arg("--agents")
        .arg(&file)
        .env("HOME", home.folder.path())
        .env_remove("ADE_TOKEN")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(!failed.success());
    std::fs::write(&file, right).unwrap();
    home.restart();
    let chat = home.watch(&id).await;
    let notices = rows(&chat, "notice");
    assert!(
        goes_on(&chat) || notices.iter().any(|text| text.starts_with("ADE stopped")),
        "it is {} without a word, and doesn't go on",
        status(&chat)
    );
}

/// An old copy of the data folder is back, or a copy runs beside the first one. What ran when the
/// copy was made is no work that was cut off now.
#[tokio::test]
async fn a_copied_folder_should_not_go_on_with_the_work_of_the_first_one() {
    let home = Home::new(&["--slow-again"]);
    let id = at_work(&home, "slow").await;
    let copy = tempfile::tempdir().unwrap();
    for file in std::fs::read_dir(home.folder.path()).unwrap().flatten() {
        if file.file_type().unwrap().is_file() {
            std::fs::copy(file.path(), copy.path().join(file.file_name())).unwrap();
        }
    }
    let agents = copy.path().join("agents.json");
    let second = Server::start_with(copy.path(), &["--agents", agents.to_str().unwrap()], None);
    let of = |server: &Server| {
        let all = server.get("/sessions").json();
        let all = all["sessions"].as_array().unwrap().clone();
        all.into_iter()
            .find(|one| one["id"] == id.as_str())
            .unwrap()
    };
    let (first, second) = (of(&home.server), of(&second));
    assert_eq!(first["folder"], second["folder"]);
    assert_eq!(first["status"], "running");
    assert_eq!(
        second["status"], "done",
        "two agents work in one folder, on one session"
    );
    // The copy knows the number of that agent, which is none of its own.
    assert_eq!(agents_of(&home.server).len(), 1);
}

// ---- 8: what the app says before it closes ----

#[tokio::test]
async fn the_app_should_not_promise_a_third_time() {
    let mut home = Home::new(&["--slow-again"]);
    let id = at_work(&home, "slow").await;
    for _ in 0..2 {
        home.restart();
        let chat = home.watch(&id).await;
        wait("the agent", || {
            rows(&chat, "text")
                .last()?
                .starts_with("piece")
                .then_some(())
        })
        .await;
    }
    let said = home.server.get("/working").json();
    home.restart();
    let chat = home.watch(&id).await;
    let did = usize::from(status(&chat) != "done");
    assert_eq!(said["goOn"], did, "ADE said {said}");
}

// ---- 9: two agents ----

/// The server is killed, and its agent does not notice that at once.
#[tokio::test]
async fn the_agent_of_the_last_server_should_end_before_the_next_one_begins() {
    let mut home = Home::new(&["--deaf"]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.send("quiet").await;
    chat.until(|event| event["status"] == "running").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let id = chat.id.clone();
    drop(chat);
    let old = agents_of(&home.server);
    assert_eq!(old.len(), 1);
    home.restart();
    let new = wait("the next agent", || agents_of(&home.server).pop()).await;
    let both = is_alive(&old[0]) && is_alive(&new);
    let chat = home.watch(&id).await;
    assert!(!both || !goes_on(&chat), "both work on {id}");
}

// ---- The asker of a helper ----

/// `docs/chat.md`: "Its asker does, hears that helpers have ended, and can ask again". Here its turn
/// was over, and it waited for the news.
#[tokio::test]
async fn an_asker_that_waited_for_its_helper_should_not_end_in_silence() {
    let mut home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.hands("Look", "slow", json!({})).await;
    let id = chat.id.clone();
    wait("the end of its turn", || {
        let turns = home.server.get(&format!("/sessions/{id}/turns")).json();
        let last = turns["turns"].as_array()?.last()?.clone();
        (!last["end"].is_null()).then_some(())
    })
    .await;
    assert_eq!(status(&chat), "running");
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert!(
        goes_on(&chat) || !rows(&chat, "notice").is_empty(),
        "{} without a word",
        status(&chat)
    );
}

// ---- What held ----

#[tokio::test]
async fn an_old_database_should_start_nothing_twice() {
    let mut home = Home::new(&[]);
    let id = at_work(&home, "slow").await;
    kill(&mut home);
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    for (table, column) in [
        ("live", "stage"),
        ("live", "tries"),
        ("live", "tried_at"),
        ("abilities", "continues"),
    ] {
        conn.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
            .unwrap();
    }
    drop(conn);
    home.restart();
    let mut chat = home.watch(&id).await;
    assert_eq!(status(&chat), "done");
    assert!(!goes_on(&chat));
    assert!(
        rows(&chat, "notice")
            .last()
            .unwrap()
            .starts_with("ADE stopped")
    );
    chat.done().await;
    assert_eq!(text(&chat.say("session").await), "resume");
}

#[tokio::test]
async fn a_guarded_session_should_keep_its_limits() {
    let mut home = Home::new(&[]);
    let body = issues::body(&home, "ask");
    let made = home.server.post("/sessions/outside", &body).json();
    let id = made["session"]["id"].as_str().unwrap().to_owned();
    let mut chat = home.watch(&id).await;
    chat.asks(1).await;
    chat.send("ask").await;
    chat.waiting(|waiting| waiting["messages"][0]["text"] == "ask")
        .await;
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    let ask = chat.asks(2).await.pop().unwrap();
    assert_eq!(chat.page()["session"]["guarded"], true);
    let options = ask["options"].as_array().unwrap();
    assert!(
        options.iter().all(|one| one["id"] != "allow-always"),
        "{options:?}"
    );
}

/// The user allowed edits in the copy. The rule came later, and counts after the restart, too.
#[tokio::test]
async fn edits_should_ask_after_a_restart_when_the_rule_says_so() {
    for (rule, asks) in [(false, 0), (true, 1)] {
        let mut home = Home::new(&["--no-steering"]);
        repository(&home);
        let body = json!({
            "agent": "fake", "text": "slow", "folder": home.project(),
            "worktree": true, "permission": "edits",
        });
        let made = home.server.post("/sessions/setup", &body).json();
        let id = made["session"]["id"].as_str().unwrap().to_owned();
        let mut chat = home.watch(&id).await;
        chat.until(|event| event["kind"] == "text_delta").await;
        chat.send("ask-edit").await;
        chat.waiting(|waiting| waiting["messages"][0]["text"] == "ask-edit")
            .await;
        if rule {
            let never = json!({ "item": "setting/edits", "content": "never" });
            home.server.post("/shared/items", &never);
        }
        drop(chat);
        home.restart();
        let chat = home.watch(&id).await;
        let open = wait("the edit", || {
            let page = chat.page();
            let rows = page["rows"].as_array().unwrap().clone();
            let asks = rows.iter().filter(|row| row["type"] == "ask").count();
            let told = rows.iter().any(|row| row["text"] == "Answer: allow-once");
            (told || asks > 0).then_some(asks)
        })
        .await;
        assert_eq!(open, asks, "rule: {rule}");
    }
}

#[tokio::test]
async fn only_the_app_should_learn_what_works() {
    let home = Home::with(&[], &["--machine-port", "0"]);
    let host = format!("127.0.0.1:{}", home.server.port);
    let key = format!("Bearer {}", home.server.token);
    let ask = |headers: &[(&str, &str)]| home.server.raw("GET", "/working", headers, "").status;
    assert_eq!(ask(&[("Host", &host)]), 401);
    assert_eq!(ask(&[("Host", &host), ("Authorization", "Bearer x")]), 401);
    assert_eq!(
        ask(&[("Host", "evil.example"), ("Authorization", &key)]),
        403
    );
    let page = ("Origin", "https://evil.example");
    assert_eq!(ask(&[("Host", &host), page, ("Authorization", &key)]), 403);
    assert_eq!(ask(&[("Host", &host), ("Authorization", &key)]), 200);
}
