//! Attacks on schedules that an event starts, from a security review by somebody who didn't write
//! them. Each test says what `docs/schedules.md` promises.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::text;
use crate::helpers::wait;
use crate::schedule_requests::{Door, on_request};
use crate::schedules::{HOUR, Timed, finish};

/// A request whose body comes later.
struct Slow(TcpStream);

impl Slow {
    fn new(door: &Door, length: usize) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", door.port)).unwrap();
        let (path, key) = (&door.path, &door.key);
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Authorization: Bearer {key}\r\nContent-Length: {length}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        Self(stream)
    }

    fn end(mut self, body: &str) -> u16 {
        self.0.write_all(body.as_bytes()).unwrap();
        let mut answer = String::new();
        self.0.read_to_string(&mut answer).unwrap();
        answer.split(' ').nth(1).unwrap().parse().unwrap()
    }
}

/// So that the server has read the head of a request.
async fn rest() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// "A question ends the run, but the agent waits": others can make it ask as often as they like, and
/// that must not keep the user and all other schedules from their agents.
#[tokio::test]
async fn questions_of_events_should_not_take_the_place_of_all_agents() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("ask", on_request()));
    let door = Door::of(&timed, &id).await;
    for count in 1..=4 {
        assert_eq!(door.send("x").status, 202);
        let run = timed.ended(&id, count).await;
        assert_eq!(run["state"], "needs_you", "{run:#}");
    }
    let other = timed.save(&timed.schedule(&finish("nothing_new", "Fine"), json!({})));
    let run = timed.by_hand(&other).await;
    assert_eq!(run["state"], "nothing_new", "{run:#}");
}

/// "The old one stops at once."
#[tokio::test]
async fn an_old_key_should_not_count_in_a_request_that_is_on_its_way() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks x", on_request()));
    let door = Door::of(&timed, &id).await;
    let slow = Slow::new(&door, 2);
    rest().await;
    assert_eq!(timed.act(&id, "key", json!({})).status, 200);
    assert_eq!(slow.end("{}"), 401);
}

/// The same for everything else that the user can do in the meantime.
#[tokio::test]
async fn a_request_on_its_way_should_meet_the_schedule_as_it_is_then() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks x", on_request()));
    let door = Door::of(&timed, &id).await;
    let slow = Slow::new(&door, 2);
    rest().await;
    timed.act(&id, "pause", json!({ "paused": true }));
    assert_eq!(slow.end("{}"), 409);
    timed.act(&id, "pause", json!({ "paused": false }));

    // Another task now needs something that is not in it.
    let slow = Slow::new(&door, 2);
    rest().await;
    timed.change(&id, &timed.schedule("blocks {{branch}}", on_request()));
    assert_eq!(slow.end("{}"), 400);

    // Keeps the port open.
    timed.save(&timed.schedule("hello", on_request()));
    for what in ["times", "gone"] {
        timed.change(&id, &timed.schedule("blocks x", on_request()));
        let door = Door::of(&timed, &id).await;
        let slow = Slow::new(&door, 2);
        rest().await;
        match what {
            "times" => timed.change(&id, &timed.schedule("blocks x", json!({}))),
            _ => assert_eq!(timed.act(&id, "remove", json!({})).status, 200),
        }
        assert_eq!(slow.end("{}"), 404, "{what}");
    }
}

/// "Every request needs the key": whoever has none should not stop those that have one.
#[tokio::test]
async fn requests_without_the_key_should_not_use_up_the_minute() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks x", on_request()));
    let door = Door::of(&timed, &id).await;
    for _ in 0..60 {
        let stranger = Door {
            path: "/events/nobody".to_owned(),
            key: "none".to_owned(),
            ..door
        };
        stranger.send("");
    }
    assert_eq!(door.send("x").status, 202);
}

/// "A request has at most 1 MiB."
#[tokio::test]
async fn a_small_request_should_not_need_much_memory() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks x", on_request()));
    let door = Door::of(&timed, &id).await;
    let most = || -> u64 {
        let about = format!("/proc/{}/status", timed.home.server.child.id());
        let about = std::fs::read_to_string(about).unwrap_or_default();
        let line = about.lines().find_map(|line| line.strip_prefix("VmHWM:"));
        line.map_or(0, |line| {
            line.trim().trim_end_matches(" kB").parse().unwrap()
        })
    };
    let before = most();
    let (open, close) = ("[".repeat(120), "]".repeat(120));
    let body = format!("{open}{}1{close}", "1,".repeat(500_000));
    assert_eq!(door.send(&body).status, 202);
    let more = (most() - before) / 1024;
    assert!(more < 100, "{more} MiB for a request of 1 MiB");
}

/// "A server that starts again never does the same one twice", and nothing goes on alone.
#[tokio::test]
async fn a_restart_in_the_middle_should_end_the_run_of_an_event() {
    let mut timed = Timed::new();
    let id = timed.save(&timed.schedule("slow 20000", on_request()));
    let door = Door::of(&timed, &id).await;
    let body = r#"{"branch":"main"}"#;
    assert_eq!(door.signed("one", body).status, 202);
    let session = || timed.runs(&id)[0]["session"].as_str().map(str::to_owned);
    wait("its session", || {
        timed.runs(&id).first()?;
        session()
    })
    .await;
    rest().await;
    timed.home.restart();
    let run = timed.ended(&id, 1).await;
    assert_eq!(run["state"], "failed", "{run:#}");
    wait("the port", || {
        timed.one(&id)["events"]["address"].as_str().map(|_| ())
    })
    .await;
    assert_eq!(door.signed("two", body).json()["again"], true);
    rest().await;
    let session = timed.session_of(&run);
    assert_eq!(
        (
            &session["status"],
            &session["guarded"],
            &session["permission"]
        ),
        (&json!("done"), &json!(true), &json!("ask")),
        "{session:#}"
    );
    assert_eq!(timed.runs(&id).len(), 1);
}

/// "A schedule with times" has the rights of its list again, but what others wrote has none of them,
/// also when its question was open during the change.
#[tokio::test]
async fn an_open_question_should_get_nothing_from_a_later_change() {
    let timed = Timed::new();
    let mut schedule = timed.schedule("ask", on_request());
    schedule["setup"]["permission"] = json!("edits");
    let id = timed.save(&schedule);
    let door = Door::of(&timed, &id).await;
    assert_eq!(door.send("x").status, 202);
    let run = timed.ended(&id, 1).await;
    let mut later = timed.schedule("ask", json!({}));
    later["setup"]["permission"] = json!("edits");
    later["commands"] = json!([{ "command": "cargo test --workspace", "names": [] }]);
    timed.change(&id, &later);
    timed.set(2 * HOUR);
    timed.ended(&id, 2).await;
    let session = timed.session_of(&run);
    assert_eq!(
        (
            &session["status"],
            &session["permission"],
            &session["guarded"]
        ),
        (&json!("needs_you"), &json!("ask"), &json!(true)),
        "{session:#}"
    );
    let allow = timed.act(&id, "allow", json!({ "run": run["id"] }));
    assert_eq!(allow.status, 400, "{}", allow.body);
}

/// "The title or the text of somebody else never fits."
#[tokio::test]
async fn names_in_a_value_should_stay_text() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks {{a}} {{b}} {{{a}}", on_request()));
    let door = Door::of(&timed, &id).await;
    for body in [
        json!({ "a": "{{b}}", "b": "x" }),
        json!({ "a": "x\u{200b}", "b": "x" }),
        json!({ "a": "x;y", "b": "x" }),
        json!({ "a": "$(id)", "b": "x" }),
        json!({ "a": ["x"], "b": "x" }),
        json!({ "a": null, "b": "x" }),
        json!({ "a": "", "b": "x" }),
    ] {
        assert_eq!(door.send(&body.to_string()).status, 400, "{body}");
    }
    let twice = r#"{"a":"one","a":"two","b":true}"#;
    assert_eq!(door.send(twice).status, 202);
    let run = wait("the run", || {
        timed
            .runs(&id)
            .into_iter()
            .find(|run| run["state"] == "news")
    })
    .await;
    let said = text(&timed.chat_of(&run).await.done().await);
    assert!(said.contains("two true {{{a}}"), "{said}");
    assert_ne!(run["session"], Value::Null);
}

/// The run is over and its question still open when the server starts again. What goes on then has
/// to ask like before.
#[tokio::test]
async fn a_restart_with_an_open_question_should_give_nothing() {
    let mut timed = Timed::new();
    let mut schedule = timed.schedule("ask", on_request());
    schedule["setup"]["permission"] = json!("edits");
    let id = timed.save(&schedule);
    let door = Door::of(&timed, &id).await;
    assert_eq!(door.send("x").status, 202);
    let run = timed.ended(&id, 1).await;
    timed.home.restart();
    for _ in 0..20 {
        rest().await;
        let session = timed.session_of(&run);
        assert_eq!(
            (
                &session["guarded"],
                &session["permission"],
                &session["schedule"]["over"]
            ),
            (&json!(true), &json!("ask"), &json!(true)),
            "{session:#}"
        );
    }
    assert_eq!(timed.runs(&id).len(), 1);
    let rows = timed.home.server.get(&format!(
        "/sessions/{}/rows?limit=50",
        run["session"].as_str().unwrap()
    ));
    assert!(!rows.body.contains("Answer: allow"), "{}", rows.body);
}
