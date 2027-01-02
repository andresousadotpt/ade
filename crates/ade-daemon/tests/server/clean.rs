//! Deleting settled sessions. `docs/settings.md` is the contract.

use std::path::PathBuf;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::changes::{git, repository};
use crate::phone_far::Two;
use crate::worktrees::task;

fn plan(home: &Home, days: u32) -> Value {
    home.server.get(&format!("/cleanup?days={days}")).json()
}

fn clean(home: &Home, ids: &[&str]) -> Value {
    home.server.post("/cleanup", &json!({ "ids": ids })).json()
}

fn settle(home: &Home, id: &str) {
    let path = format!("/sessions/{id}/settle");
    home.server.post(&path, &json!({ "settled": true }));
}

fn ids(list: &Value) -> Vec<&str> {
    let list = list.as_array().unwrap().iter();
    list.map(|one| one["id"].as_str().unwrap()).collect()
}

fn known(home: &Home) -> Vec<String> {
    let all = home.server.get("/sessions").json();
    let all = ids(&all["sessions"]).into_iter().map(str::to_owned);
    let mut all: Vec<_> = all.collect();
    all.sort();
    all
}

fn folder(chat: &Chat<'_>) -> PathBuf {
    let page = chat.page();
    page["session"]["folder"].as_str().unwrap().into()
}

fn database(home: &Home) -> Connection {
    Connection::open(home.folder.path().join("ade.sqlite3")).unwrap()
}

/// How many lines of each table still know this session.
fn lines(home: &Home, num: i64) -> i64 {
    let tables = ["events", "rows", "outputs", "live", "turns", "usage_costs"];
    let conn = database(home);
    let count = |table: &&str| {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE session = ?1");
        conn.query_row(&sql, [num], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    tables.iter().map(count).sum()
}

fn num(home: &Home, id: &str) -> i64 {
    let sql = "SELECT num FROM sessions WHERE id = ?1";
    database(home)
        .query_row(sql, [id], |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn a_settled_session_should_go_with_its_copy_and_keep_its_branch() {
    let mut home = Home::new(&[]);
    let project = repository(&home);
    let mut chat = home.start_more(task("hello")).await;
    chat.done().await;
    let id = chat.id.clone();
    let copy = folder(&chat);
    let branch = git(&copy, &["branch", "--show-current"]);
    let number = num(&home, &id);
    assert!(lines(&home, number) > 0);

    // Only what the user has settled.
    assert_eq!(plan(&home, 0)["go"], json!([]));
    assert_eq!(clean(&home, &[&id]), json!({ "gone": [], "stay": [] }));
    settle(&home, &id);
    let found = plan(&home, 0);
    assert_eq!(found["settled"], 1);
    assert_eq!(found["go"][0]["id"], id.as_str());
    assert_eq!(found["go"][0]["copy"], true);
    // It is not that old.
    let later = plan(&home, 7);
    assert_eq!((&later["settled"], &later["go"]), (&json!(1), &json!([])));
    assert_eq!(home.server.get("/cleanup?days=3").status, 400);

    let mut app = home.server.connect().await;
    drop(chat);
    assert_eq!(clean(&home, &[&id]), json!({ "gone": [&id], "stay": [] }));
    assert_eq!(app.next_of("gone").await["sessionIds"], json!([&id]));
    assert!(!copy.exists());
    assert!(git(&project, &["branch", "--list", &branch]).contains(&branch));
    assert!(known(&home).is_empty());
    assert_eq!(lines(&home, number), 0);
    let gone = home.server.get(&format!("/sessions/{id}/rows"));
    assert_eq!(gone.status, 404);
    let used = "SELECT COUNT(*) FROM usage_turns WHERE session = ?1";
    let used: i64 = database(&home)
        .query_row(used, [number], |row| row.get(0))
        .unwrap();
    assert_eq!(used, 1);

    // No other session gets its number, also after a restart.
    home.restart();
    assert!(known(&home).is_empty());
    let mut next = home.start("hello").await;
    next.done().await;
    assert!(num(&home, &next.id) > number);
}

#[tokio::test]
async fn work_that_is_not_committed_should_keep_its_session() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start_more(task("write made.txt not saved")).await;
    chat.done().await;
    settle(&home, &chat.id);
    let found = plan(&home, 0);
    assert_eq!(found["go"], json!([]));
    assert_eq!(
        found["stay"][0]["why"],
        "1 file in its copy is not committed"
    );
    let cleaned = clean(&home, &[&chat.id]);
    assert_eq!(cleaned["gone"], json!([]));
    assert_eq!(ids(&cleaned["stay"]), [chat.id.as_str()]);
    assert!(folder(&chat).join("made.txt").exists());

    // Commits that no branch has are no less.
    let copy = folder(&chat);
    git(&copy, &["checkout", "-q", "--detach"]);
    git(&copy, &["add", "-A"]);
    git(&copy, &["commit", "-qm", "On no branch"]);
    assert_eq!(
        plan(&home, 0)["stay"][0]["why"],
        "Its copy has commits that are on no branch"
    );
    git(&copy, &["checkout", "-q", "-b", "kept"]);
    assert_eq!(ids(&plan(&home, 0)["go"]), [chat.id.as_str()]);
}

#[tokio::test]
async fn a_copy_that_another_session_uses_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let mut first = home.start_more(task("hello")).await;
    first.done().await;
    let copy = folder(&first);
    let inside = json!({ "agent": "fake", "text": "hello", "folder": &copy });
    let mut second = home.start_more(inside).await;
    second.done().await;
    settle(&home, &first.id);
    let found = plan(&home, 0);
    assert_eq!(found["go"][0]["copy"], false);
    assert_eq!(
        clean(&home, &[&first.id])["gone"],
        json!([first.id.as_str()])
    );
    assert!(copy.join(".git").exists());
    assert_eq!(known(&home), [second.id.clone()]);
    second.say("hello").await;
}

#[tokio::test]
async fn an_agent_and_its_helpers_should_go_or_stay_together() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let helper = chat.hands("Look", "hello", json!({})).await;
    chat.learns(&helper).await;
    chat.done().await;
    let below = known(&home).into_iter().find(|id| *id != chat.id).unwrap();
    // Not without the one that asked it.
    settle(&home, &below);
    assert_eq!(plan(&home, 0)["settled"], 0);
    settle(&home, &chat.id);
    let copy: PathBuf = {
        let page = home.server.get(&format!("/sessions/{below}/rows")).json();
        page["session"]["folder"].as_str().unwrap().into()
    };
    std::fs::write(copy.join("new.txt"), "not committed").unwrap();
    let found = plan(&home, 0);
    assert_eq!(ids(&found["stay"]), [chat.id.as_str()]);
    assert_eq!(clean(&home, &[&chat.id])["gone"], json!([]));
    assert_eq!(known(&home).len(), 2);

    std::fs::remove_file(copy.join("new.txt")).unwrap();
    let cleaned = clean(&home, &[&chat.id]);
    assert_eq!(cleaned["gone"], json!([chat.id.as_str(), below.as_str()]));
    assert!(!copy.exists() && known(&home).is_empty());
}

#[tokio::test]
async fn a_session_that_goes_on_should_stay() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    settle(&home, &chat.id);
    assert_eq!(ids(&plan(&home, 0)["go"]), [chat.id.as_str()]);
    chat.say("hello").await;
    assert_eq!(clean(&home, &[&chat.id]), json!({ "gone": [], "stay": [] }));
    assert_eq!(known(&home), [chat.id.clone()]);
}

#[test]
fn phones_and_other_servers_should_not_clean_up() {
    let two = Two::new(true, &[]);
    for path in ["/cleanup?days=0", &two.at("/cleanup?days=0")] {
        assert_eq!(two.phone.get(path).status, 404, "{path}");
    }
    let body = json!({ "ids": [] });
    assert_eq!(two.phone.post("/cleanup", &body).status, 405);
    let far = two.at("/cleanup");
    assert_eq!(two.phone.post(&far, &body).status, 404);
}
