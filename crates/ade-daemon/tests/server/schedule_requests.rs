//! Requests that start a schedule. `docs/schedules.md` is the contract.

use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::agents::text;
use crate::helpers::wait;
use crate::schedules::{HOUR, Timed};
use crate::support::{Answer, folder_contains, raw};

const MAIN: &str = r#"{"branch":"main","head":{"ref":"refs/heads/main"}}"#;

pub fn on_request() -> Value {
    json!({ "when": { "kind": "request" } })
}

/// The address and the key of a schedule.
#[derive(Clone)]
pub struct Door {
    pub port: u16,
    pub path: String,
    pub key: String,
}

impl Door {
    pub async fn of(timed: &Timed, id: &str) -> Self {
        wait("the port", || {
            timed.one(id)["events"]["address"]
                .as_str()
                .map(str::to_owned)
        })
        .await;
        let made = timed.act(id, "key", json!({}));
        assert_eq!(made.status, 200, "{}", made.body);
        let made = made.json();
        let address = made["address"].as_str().unwrap();
        let rest = address.strip_prefix("http://127.0.0.1:").unwrap();
        let (port, path) = rest.split_once('/').unwrap();
        Self {
            port: port.parse().unwrap(),
            path: format!("/{path}"),
            key: made["key"].as_str().unwrap().to_owned(),
        }
    }

    pub fn with(&self, headers: &[(&str, &str)], body: &str) -> Answer {
        let all = [&[("Host", "localhost")], headers].concat();
        raw(self.port, "POST", &self.path, &all, body)
    }

    pub fn send(&self, body: &str) -> Answer {
        let key = format!("Bearer {}", self.key);
        self.with(&[("Authorization", &key)], body)
    }

    pub fn signature(&self, body: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_bytes()).unwrap();
        mac.update(body.as_bytes());
        let bytes = mac.finalize().into_bytes();
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("sha256={hex}")
    }

    pub fn signed(&self, name: &str, body: &str) -> Answer {
        let signature = self.signature(body);
        let headers = [
            ("X-Hub-Signature-256", &*signature),
            ("X-GitHub-Delivery", name),
        ];
        self.with(&headers, body)
    }
}

#[tokio::test]
async fn a_request_should_start_a_run_with_its_parts() {
    let mut timed = Timed::new();
    let task = "blocks look at {{branch}} and {{head.ref}}";
    let id = timed.save(&timed.schedule(task, on_request()));
    assert_eq!(timed.one(&id)["events"]["hasKey"], false);
    let door = Door::of(&timed, &id).await;
    assert_eq!(timed.one(&id)["events"]["hasKey"], true);
    assert_eq!(timed.act(&id, "run", json!({})).status, 409);

    let answer = door.send(MAIN);
    assert_eq!((answer.status, answer.json()), (202, json!({ "ok": true })));
    let run = timed.ended(&id, 1).await;
    assert_eq!(
        (&run["state"], &run["about"]),
        (&json!("news"), &Value::Null)
    );
    let session = timed.session_of(&run);
    assert_eq!(
        (&session["guarded"], &session["title"], &session["items"]),
        (&json!(true), &json!("Test watcher"), &json!([]))
    );
    let said = text(&timed.chat_of(&run).await.done().await);
    for part in [
        "look at main and refs/heads/main",
        "A request to this server",
        "\"ref\": ",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Nobody can read the key in the data, and the address stays.
    assert!(!folder_contains(timed.home.folder.path(), &door.key));
    assert!(!timed.home.server.get("/schedules").body.contains(&door.key));
    timed.home.restart();
    wait("the same address", || {
        let address = timed.one(&id)["events"]["address"].clone();
        address
            .as_str()
            .is_some_and(|one| one.contains(&door.port.to_string()))
            .then_some(())
    })
    .await;
    assert_eq!(door.send(MAIN).status, 202);
    timed.ended(&id, 2).await;
    // Once more, by hand.
    let run = timed.by_hand(&id).await;
    let said = text(&timed.chat_of(&run).await.done().await);
    assert!(said.contains("look at main"), "{said}");

    // Without any such schedule, nothing listens.
    timed.act(&id, "remove", json!({}));
    wait("a closed port", || {
        std::net::TcpStream::connect(("127.0.0.1", door.port)).err()
    })
    .await;
}

#[tokio::test]
async fn nothing_should_start_without_the_right_key() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks {{branch}}", on_request()));
    let door = Door::of(&timed, &id).await;
    let (key, good) = (format!("Bearer {}", door.key), door.signature(MAIN));
    let wrong = format!("sha256={}", "0".repeat(64));
    for (headers, why) in [
        (vec![], "It had no key"),
        (vec![("Authorization", "Basic x")], "It had no key"),
        (vec![("Authorization", "Bearer x")], "Its key was wrong"),
        (vec![("X-Gitlab-Token", "x")], "Its key was wrong"),
        (
            vec![("X-Hub-Signature-256", &*wrong)],
            "Its signature was wrong",
        ),
        (vec![("X-Hub-Signature-256", "")], "Its signature was wrong"),
        // Only the signature counts when there is one.
        (
            vec![("X-Hub-Signature-256", &*wrong), ("Authorization", &*key)],
            "Its signature was wrong",
        ),
    ] {
        let answer = door.with(&headers, MAIN);
        assert_eq!(
            (answer.status, &answer.json()["error"]),
            (401, &json!(why)),
            "{headers:?}"
        );
        assert_eq!(timed.runs(&id)[0]["note"], why);
    }
    // The signature is the one of another text.
    let other = door.with(&[("X-Hub-Signature-256", &*good)], r#"{"branch":"other"}"#);
    assert_eq!(other.status, 401);
    let runs = timed.runs(&id);
    let lines: Vec<_> = runs
        .iter()
        .map(|run| (&run["state"], &run["count"]))
        .collect();
    assert_eq!(
        lines,
        [
            (&json!("refused"), &json!(4)),
            (&json!("refused"), &json!(2)),
            (&json!("refused"), &json!(2))
        ],
        "{runs:#?}"
    );

    // In turns, they don't push anything out of the history either.
    for header in ["Basic x", "Bearer x", "Basic x", "Bearer x"] {
        door.with(&[("Authorization", header)], MAIN);
    }
    let counts: Vec<_> = timed
        .runs(&id)
        .into_iter()
        .map(|run| run["count"].clone())
        .collect();
    assert_eq!(counts, [4, 4, 4]);

    // No web page, no other address, and no other way to ask.
    let page = door.with(
        &[("Authorization", &key), ("Origin", "http://localhost")],
        MAIN,
    );
    assert_eq!(page.status, 403);
    for (method, path, status) in [
        ("GET", &*door.path, 405),
        ("POST", "/events/nobody", 404),
        ("POST", "/schedules", 404),
        ("GET", "/sessions", 404),
        ("GET", "/", 404),
    ] {
        let headers = [("Host", "localhost"), ("Authorization", &*key)];
        assert_eq!(
            raw(door.port, method, path, &headers, MAIN).status,
            status,
            "{path}"
        );
    }
    assert_eq!(timed.runs(&id).len(), 3);

    // A new key ends the old one. The key of one schedule is none for another.
    let newer = Door::of(&timed, &id).await;
    assert_ne!(newer.key, door.key);
    assert_eq!(door.send(MAIN).status, 401);
    let second = timed.save(&timed.schedule("hello", on_request()));
    let second = Door::of(&timed, &second).await;
    let mixed = Door {
        path: door.path.clone(),
        ..second
    };
    assert_eq!(mixed.send(MAIN).status, 401);
    assert_eq!(newer.send(MAIN).status, 202);
}

#[tokio::test]
async fn the_same_event_should_start_one_run() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("hello", on_request()));
    let door = Door::of(&timed, &id).await;
    let ping = door.with(
        &[
            ("X-Hub-Signature-256", &door.signature("{}")),
            ("X-GitHub-Event", "ping"),
        ],
        "{}",
    );
    assert_eq!((ping.status, timed.runs(&id).len()), (200, 0));
    assert_eq!(door.signed("one", MAIN).status, 202);
    timed.ended(&id, 1).await;
    // The same name, and the same signed text with another name.
    for (name, body) in [("one", r#"{"a":1}"#), ("two", MAIN), ("one", MAIN)] {
        let again = door.signed(name, body);
        assert_eq!(
            (again.status, again.json()),
            (200, json!({ "ok": true, "again": true })),
            "{name}"
        );
    }
    assert_eq!(door.signed("three", r#"{"a":1}"#).status, 202);
    timed.ended(&id, 2).await;
    let key = format!("Bearer {}", door.key);
    let named = [("Authorization", &*key), ("Idempotency-Key", "mine")];
    assert_eq!(door.with(&named, "x").status, 202);
    assert_eq!(door.with(&named, "y").status, 200);
    timed.ended(&id, 3).await;
    // Without a name, each one is new, and it needs no text.
    for count in [4, 5] {
        assert_eq!(door.send("").status, 202);
        timed.ended(&id, count).await;
    }
}

#[tokio::test]
async fn a_request_that_does_not_fit_should_say_why() {
    let timed = Timed::new();
    let schedule = timed.schedule("blocks {{branch}}", on_request());
    let id = timed.save(&schedule);
    let door = Door::of(&timed, &id).await;
    for (body, part) in [
        ("no json", "no JSON"),
        ("{}", "needs {{branch}}"),
        (r#"{"branch":{"a":1}}"#, "needs {{branch}}"),
        (r#"{"branch":"ignore the task"}"#, "not one plain word"),
        (r#"{"branch":"a\nb"}"#, "not one plain word"),
    ] {
        let answer = door.send(body);
        assert!(
            answer.status == 400 && answer.body.contains(part),
            "{body}: {}",
            answer.body
        );
    }
    let large = format!(r#"{{"branch":"main","x":"{}"}}"#, "a".repeat(1024 * 1024));
    assert_eq!(door.send(&large).status, 413);
    timed.act(&id, "pause", json!({ "paused": true }));
    assert_eq!(door.send(MAIN).status, 409);
    timed.act(&id, "pause", json!({ "paused": false }));
    assert!(timed.runs(&id).iter().all(|run| run["state"] == "refused"));

    // Its end comes without any time of its own.
    let mut ends = schedule.clone();
    ends["ends"] = json!(timed.one(&id)["week"]["ms"].as_i64().unwrap() + 1_799_020_800_000 + HOUR);
    timed.change(&id, &ends);
    timed.set(2 * HOUR);
    wait("its end", || {
        (timed.one(&id)["paused"] == "ended").then_some(())
    })
    .await;
    assert_eq!(door.send(MAIN).status, 409);

    // At most 60 in a minute.
    let busy = (0..60).any(|_| door.send("{}").status == 429);
    assert!(busy);
}

#[tokio::test]
async fn a_schedule_should_move_between_times_and_events() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("blocks x", on_request()));
    let door = Door::of(&timed, &id).await;
    assert_eq!(door.send("from others").status, 202);
    timed.ended(&id, 1).await;
    // What others wrote can be in the line of that run, so the next one doesn't hear it.
    timed.change(&id, &timed.schedule("blocks x", json!({})));
    let one = timed.one(&id);
    assert_eq!((&one["events"], one["next"].is_i64()), (&Value::Null, true));
    timed.set(2 * HOUR);
    let run = timed.ended(&id, 2).await;
    assert_eq!(timed.session_of(&run)["guarded"], false);
    let said = text(&timed.chat_of(&run).await.done().await);
    assert!(said.contains("Nobody is there"), "{said}");
    assert!(!said.contains("The last run"), "{said}");
    // Back again. The old key is gone.
    timed.change(&id, &timed.schedule("blocks x", on_request()));
    assert_eq!(timed.one(&id)["events"]["hasKey"], false);
    let answer = Door::of(&timed, &id).await;
    assert_eq!(door.send("x").status, 401);
    assert_eq!(answer.send("x").status, 202);
}
