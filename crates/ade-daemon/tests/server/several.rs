//! One task for several models. `docs/several-models.md` is the contract.

use std::fs;

use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::{git, repository};
use crate::chat::messages;
use crate::helpers::wait;
use crate::setups::session;
use crate::support::Answer;

const MODELS: [&str; 4] = ["small", "large", "small", "large"];

/// So many runs, all different.
fn runs(count: usize) -> Value {
    let run = |at: usize| {
        let effort = if at < 2 { "low" } else { "medium" };
        json!({ "agent": "fake", "options": { "model": MODELS[at], "effort": effort } })
    };
    (0..count).map(run).collect()
}

fn start(home: &Home, text: &str, more: Value) -> Answer {
    let mut body = json!({
        "folder": home.project(), "text": text, "setup": null, "permission": "ask", "apps": null,
        "variables": [],
    });
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    home.server.try_post("/sessions/several", &body)
}

/// Starts them, and gives their ids.
fn begin(home: &Home, text: &str, count: usize) -> Vec<String> {
    let answer = start(home, text, json!({ "runs": runs(count) }));
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = answer.json();
    let all = answer["sessions"].as_array().unwrap().iter();
    all.map(|one| one["id"].as_str().unwrap().to_owned())
        .collect()
}

/// A project with Git, and an agent that said which models it has.
async fn home() -> Home {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    drop(chat);
    home
}

async fn done(home: &Home, id: &str) {
    wait("the end of the turn", || {
        (session(home, id)["status"] == "done").then_some(())
    })
    .await;
}

fn count(home: &Home) -> usize {
    let all = home.server.get("/sessions").json();
    all["sessions"].as_array().unwrap().len()
}

fn branches(home: &Home) -> String {
    git(&home.project(), &["branch", "--format=%(refname:short)"])
}

fn result(home: &Home, id: &str) -> Value {
    let answer = home.server.get(&format!("/sessions/{id}/result"));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

fn keep(home: &Home, id: &str) -> Answer {
    let path = format!("/sessions/{id}/keep");
    home.server.try_post(&path, &json!({}))
}

#[tokio::test]
async fn each_model_should_get_the_task_in_its_own_copy() {
    let mut home = home().await;
    let ids = begin(&home, "write new.txt hello", 3);
    let mut folders = Vec::new();
    let head = git(&home.project(), &["rev-parse", "HEAD"]);
    for (id, model) in ids.iter().zip(["Small", "Large", "Small"]) {
        done(&home, id).await;
        let one = session(&home, id);
        assert_eq!(one["worktree"], true);
        assert_eq!(one["model"], model, "{one}");
        let several = &one["several"];
        assert_eq!(several["id"], session(&home, &ids[0])["several"]["id"]);
        assert_eq!(several["title"], "write new.txt hello");
        assert_eq!(ids[several["at"].as_u64().unwrap() as usize], *id);
        assert!(head.starts_with(several["base"].as_str().unwrap()));
        folders.push(one["folder"].as_str().unwrap().to_owned());

        let done = result(&home, id);
        assert_eq!(done["files"][0]["path"], "new.txt", "{done}");
        assert_eq!(done["files"][0]["status"], "added");
        assert_eq!((&done["more"], &done["cut"]), (&json!(0), &json!(false)));
        assert_eq!(done["task"], "write new.txt hello");
        assert!(done["text"].is_string() && done["turn"]["end"].is_number());
        assert!(done["ms"].is_number() && done["problem"].is_null());
    }
    folders.sort();
    folders.dedup();
    assert_eq!(folders.len(), 3);
    assert!(!home.project().join("new.txt").exists());

    // It is still known after a restart, and a session of its own has nothing of it.
    let several = session(&home, &ids[1])["several"].clone();
    home.restart();
    assert_eq!(session(&home, &ids[1])["several"], several);
    let all = home.server.get("/sessions").json();
    let mut all = all["sessions"].as_array().unwrap().iter();
    let alone = all.find(|one| one["title"] == "hello").unwrap();
    assert!(alone["several"].is_null());
    let alone = alone["id"].as_str().unwrap();
    assert_eq!(keep(&home, alone).status, 409);
}

#[tokio::test]
async fn nothing_should_stay_when_one_of_them_cannot_start() {
    let home = home().await;
    let (before, had) = (branches(&home), count(&home));
    let wrong = |more: Value| {
        let mut runs = runs(2).as_array().unwrap().clone();
        runs.push(more);
        json!(runs)
    };
    let fine = &runs(2)[0];
    for (runs, said) in [
        (wrong(json!({ "agent": "gone" })), "has no agent"),
        (
            wrong(json!({ "agent": "fake", "options": { "model": "gone" } })),
            "does not offer",
        ),
        (wrong(fine.clone()), "twice"),
        (json!([fine]), "2 to 4 models"),
        (json!([]), "2 to 4 models"),
    ] {
        let answer = start(&home, "hello", json!({ "runs": runs }));
        assert_eq!(answer.status, 400, "{}", answer.body);
        assert!(answer.body.contains(said), "{}", answer.body);
    }
    for more in [
        json!({ "text": " " }),
        json!({ "apps": ["gone"] }),
        json!({ "variables": ["GONE"] }),
        json!({ "images": ["gone"] }),
    ] {
        let mut body = more.clone();
        body["runs"] = runs(2);
        assert_eq!(start(&home, "hello", body).status, 400, "{more}");
    }
    assert_eq!(branches(&home), before);
    assert_eq!(count(&home), had);

    // Without Git, there is no copy.
    fs::remove_dir_all(home.project().join(".git")).unwrap();
    let answer = start(&home, "hello", json!({ "runs": runs(2) }));
    assert_eq!(answer.status, 400);
    assert!(answer.body.contains("no Git"), "{}", answer.body);
    assert_eq!(count(&home), had);
}

#[tokio::test]
async fn it_should_start_only_with_room_for_all() {
    let home = home().await;
    // The agents that are idle make room, each one for another.
    let first = begin(&home, "hello", 3);
    for id in &first {
        done(&home, id).await;
    }
    let second = begin(&home, "slow 60000", 4);
    for id in &second {
        wait("its agent", || {
            let rows = home.server.get(&format!("/sessions/{id}/rows?limit=50"));
            rows.json()["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["type"] == "text")
                .then_some(())
        })
        .await;
    }
    let had = count(&home);
    let answer = start(&home, "hello", json!({ "runs": runs(2) }));
    assert_eq!(answer.status, 409);
    assert!(answer.body.contains("no agent has room"), "{}", answer.body);
    assert_eq!(count(&home), had);
}

#[tokio::test]
async fn keeping_one_should_stop_and_settle_the_others() {
    let home = home().await;
    let ids = begin(&home, "ask", 3);
    for id in &ids {
        wait("the question", || {
            (session(&home, id)["status"] == "needs_you").then_some(())
        })
        .await;
    }
    let answer = keep(&home, &ids[1]);
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.json(), json!({ "left": [] }));
    let settled = |at: usize| session(&home, &ids[at])["settled"].clone();
    assert_eq!((settled(0), settled(2)), (json!(true), json!(true)));
    // The one that stays still waits.
    let kept = session(&home, &ids[1]);
    assert_eq!(
        (&kept["settled"], &kept["status"]),
        (&json!(false), &json!("needs_you"))
    );
    // Their copies are still there.
    let folder = session(&home, &ids[0])["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(fs::exists(folder).unwrap());
    // Once more changes nothing.
    assert_eq!(keep(&home, &ids[1]).json(), json!({ "left": [] }));
}

#[tokio::test]
async fn one_with_a_waiting_message_should_stay_and_say_why() {
    let home = home().await;
    let ids = begin(&home, "slow 60000", 2);
    let mut chat = home.watch(&ids[0]).await;
    chat.command(json!({ "type": "prompt", "text": "later", "when": "after_turn" }))
        .await;
    chat.waiting(|waiting| messages(waiting) == ["later"]).await;
    let left = keep(&home, &ids[1]).json()["left"].clone();
    assert_eq!(left[0]["id"], *ids[0], "{left}");
    assert!(!left[0]["why"].as_str().unwrap().is_empty());
    assert_eq!(session(&home, &ids[0])["settled"], false);
}
