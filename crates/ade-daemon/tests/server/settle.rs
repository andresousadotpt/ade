//! What the list of sessions knows, and databases from before. `docs/sessions.md` is the contract.

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::Home;
use crate::support::{Server, seed};

fn settle(server: &Server, id: &str, settled: bool) -> (u16, Value) {
    let path = format!("/sessions/{id}/settle");
    let answer = server.try_post(&path, &json!({ "settled": settled }));
    (answer.status, answer.json())
}

#[tokio::test]
async fn only_a_session_that_is_done_should_settle() {
    let home = Home::new(&[]);
    let mut chat = home.start("ask").await;
    let ask = chat.asks(1).await.remove(0);
    let waiting = chat.page()["session"].clone();
    assert_eq!(waiting["waiting"], "approval");
    assert_eq!(settle(&home.server, &chat.id, true).0, 409);
    chat.answer(&ask, "reject").await;
    chat.done().await;
    let done = chat.page()["session"].clone();
    assert_eq!(
        (&done["waiting"], &done["settled"]),
        (&Value::Null, &json!(false))
    );
    assert!(done["statusAt"].as_i64() >= waiting["statusAt"].as_i64());

    let (status, answer) = settle(&home.server, &chat.id, true);
    assert_eq!((status, &answer["session"]["settled"]), (200, &json!(true)));
    // The time is that of the work, not of this.
    assert_eq!(answer["session"]["statusAt"], done["statusAt"]);
    chat.say("hello").await;
    assert_eq!(chat.page()["session"]["settled"], false);
    settle(&home.server, &chat.id, true);
    let (status, answer) = settle(&home.server, &chat.id, false);
    assert_eq!(
        (status, &answer["session"]["settled"]),
        (200, &json!(false))
    );
    assert_eq!(settle(&home.server, "nobody", true).0, 404);
    let path = format!("/sessions/{}/settle", chat.id);
    assert_eq!(home.server.try_post(&path, &json!({})).status, 400);
}

#[tokio::test]
async fn an_older_database_should_keep_its_sessions() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("session").await;
    chat.done().await;
    let (id, before) = (chat.id.clone(), chat.page());
    drop(chat);
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    for (table, columns) in [
        (
            "sessions",
            &[
                "status_at",
                "waiting",
                "settled",
                "branch",
                "worktree",
                "changes",
                "model",
                "steers",
                "sees_images",
            ][..],
        ),
        (
            "live",
            &[
                "base",
                "rev",
                "digest",
                "offers",
                "chosen",
                "queue",
                "project_key",
                "tool_server",
            ],
        ),
    ] {
        for column in columns {
            conn.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
                .unwrap();
        }
    }
    for table in [
        "offers",
        "abilities",
        "turns",
        "images",
        "image_uses",
        "copies",
        "variables",
        "uses",
    ] {
        conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
    }
    drop(conn);
    home.restart();
    let mut chat = home.watch(&id).await;
    let after = chat.page();
    assert_eq!(after["rows"], before["rows"]);
    let session = &after["session"];
    assert_eq!(session["statusAt"], session["updatedAt"]);
    assert_eq!(session["folder"], before["session"]["folder"]);
    assert_eq!(
        home.server.get(&format!("/sessions/{id}/changes")).json(),
        json!({ "git": false })
    );
    chat.done().await;
    assert_eq!(crate::agents::text(&chat.say("session").await), "resume");
    // Its project is known from now on, and the agent can use the tools.
    let projects = home.server.get("/variables").json()["projects"].clone();
    assert_eq!(projects[0]["key"], json!(home.project()));
    let answer = chat.say("secret-list").await;
    assert!(crate::agents::text(&answer).contains("no variables"));
}

#[test]
fn a_made_up_session_should_have_no_folder() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 3, 100);
    let server = Server::start(folder.path());
    let sessions = server.get("/sessions").json()["sessions"].clone();
    for session in sessions.as_array().unwrap() {
        assert_eq!(
            (&session["folder"], &session["changes"], &session["branch"]),
            (&Value::Null, &Value::Null, &Value::Null)
        );
        let waits = session["status"] == "needs_you";
        assert_eq!(
            session["waiting"],
            if waits {
                json!("approval")
            } else {
                Value::Null
            }
        );
    }
    assert_eq!(
        server.get("/sessions/s1/changes").json(),
        json!({ "git": false })
    );
    assert_eq!(
        server.get("/sessions/s1/options").json(),
        json!({ "options": [] })
    );
    assert_eq!(server.get("/diff/bench").status, 200);
}
