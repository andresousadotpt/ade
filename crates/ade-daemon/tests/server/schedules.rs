//! Setups that start at set times, with a pretend clock. `docs/schedules.md` is the contract.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::changes::{git, repository};
use crate::helpers::wait;
use crate::phones;
use crate::setups::{add, session, setup};
use crate::support::Answer;

pub const MINUTE: i64 = 60 * 1_000;
pub const HOUR: i64 = 60 * MINUTE;
/// Monday 4 January 2027, 00:00 UTC.
const MONDAY: i64 = 1_799_020_800_000;

/// A server with a pretend clock.
pub struct Timed {
    pub home: Home,
    clock: PathBuf,
    _clock: tempfile::TempDir,
}

impl Timed {
    pub fn new() -> Self {
        Self::with(&[], &[])
    }

    pub fn with(flags: &[&str], more: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let clock = folder.path().join("clock");
        std::fs::write(&clock, MONDAY.to_string()).unwrap();
        let flags_here = [&["--schedule-clock", clock.to_str().unwrap()], more].concat();
        let home = Home::with(flags, &flags_here);
        repository(&home);
        Self {
            home,
            clock,
            _clock: folder,
        }
    }

    /// So long after Monday, 00:00.
    pub fn set(&self, time: i64) {
        let new = self.clock.with_extension("new");
        std::fs::write(&new, (MONDAY + time).to_string()).unwrap();
        std::fs::rename(new, &self.clock).unwrap();
    }

    /// Every 2 hours, with this task.
    pub fn schedule(&self, task: &str, more: Value) -> Value {
        let mut schedule = json!({
            "name": "Test watcher",
            "setup": setup(&self.home, json!({ "text": task })),
            "when": { "kind": "hours", "every": 2, "minute": 0 },
            "zone": "UTC",
            "missed": "skip",
            "commands": [],
            "minutes": 30,
            "dayRuns": 24,
            "dayMinutes": 60,
            "ends": null,
        });
        for (name, value) in more.as_object().unwrap() {
            schedule[name] = value.clone();
        }
        schedule
    }

    pub fn try_save(&self, id: Value, schedule: &Value) -> Answer {
        let body = json!({ "id": id, "schedule": schedule });
        self.home.server.try_post("/schedules", &body)
    }

    pub fn save(&self, schedule: &Value) -> String {
        let answer = self.try_save(Value::Null, schedule);
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()["id"].as_str().unwrap().to_owned()
    }

    /// Changes the task, and maybe more.
    pub fn change(&self, id: &str, schedule: &Value) {
        let answer = self.try_save(id.into(), schedule);
        assert_eq!(answer.status, 200, "{}", answer.body);
    }

    pub fn list(&self) -> Vec<Value> {
        let all = self.home.server.get("/schedules").json();
        all["schedules"].as_array().unwrap().clone()
    }

    pub fn one(&self, id: &str) -> Value {
        let mut all = self.list().into_iter();
        all.find(|one| one["id"] == id).unwrap()
    }

    /// The newest first.
    pub fn runs(&self, id: &str) -> Vec<Value> {
        let runs = self.home.server.get(&format!("/schedules/{id}/runs"));
        runs.json()["runs"].as_array().unwrap().clone()
    }

    pub fn act(&self, id: &str, what: &str, body: Value) -> Answer {
        let path = format!("/schedules/{id}/{what}");
        self.home.server.try_post(&path, &body)
    }

    /// Waits until there are so many lines, and the newest one has ended.
    pub async fn ended(&self, id: &str, count: usize) -> Value {
        let found = || {
            let runs = self.runs(id);
            let is_over = runs.len() == count && runs[0]["state"] != "working";
            is_over.then(|| runs[0].clone())
        };
        wait("end of the run", found).await
    }

    /// Runs it now, and waits for its end.
    pub async fn by_hand(&self, id: &str) -> Value {
        let count = self.runs(id).len();
        let answer = self.act(id, "run", json!({}));
        assert_eq!(answer.status, 200, "{}", answer.body);
        self.ended(id, count + 1).await
    }

    pub fn session_of(&self, run: &Value) -> Value {
        session(&self.home, run["session"].as_str().unwrap())
    }

    pub async fn chat_of(&self, run: &Value) -> Chat<'_> {
        self.home.watch(run["session"].as_str().unwrap()).await
    }
}

pub fn finish(result: &str, line: &str) -> String {
    let call = json!({ "result": result, "line": line });
    format!("tool finish_run {call}")
}

/// A task that wants to run something, as an agent asks about it.
pub fn wants(more: Value) -> String {
    let wanted = json!({ "kind": "execute", "first": {}, "then": more });
    format!("propose {wanted}")
}

#[tokio::test]
async fn schedules_should_wait_while_a_computer_only_controls_others() {
    let mut timed = Timed::new();
    let id = timed.save(&timed.schedule("hello", json!({})));
    timed.set(2 * HOUR);
    timed.home.restart_as_client();
    let all = timed.home.server.get("/schedules").json();
    assert_eq!(all["checkedAt"], Value::Null, "{all:#}");
    timed.home.restart();
    // The first one that there is. Without agents, it would have failed before.
    let run = timed.ended(&id, 1).await;
    assert_eq!(run["state"], "news", "{run:#}");
}

#[tokio::test]
async fn a_run_should_start_by_itself_and_leave_nothing_when_it_found_nothing() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule(&finish("nothing_new", "All tests pass"), json!({})));
    let one = timed.one(&id);
    assert_eq!(
        (&one["next"], &one["agent"], &one["last"], &one["working"]),
        (
            &json!(MONDAY + 2 * HOUR),
            &json!("fake"),
            &Value::Null,
            &json!(false)
        )
    );
    timed.set(2 * HOUR + 10_000);
    let run = timed.ended(&id, 1).await;
    assert_eq!(
        (&run["state"], &run["note"], &run["planned"], &run["byHand"]),
        (
            &json!("nothing_new"),
            &json!("All tests pass"),
            &json!(MONDAY + 2 * HOUR),
            &json!(false)
        )
    );
    assert!(run["ms"].is_i64());
    let session = timed.session_of(&run);
    assert_eq!(
        (
            &session["settled"],
            &session["status"],
            &session["schedule"]["waits"]
        ),
        (&json!(true), &json!("done"), &json!(false))
    );
    assert_eq!(session["schedule"]["name"], "Test watcher");
    let branch = session["branch"].as_str().unwrap();
    let folder = PathBuf::from(session["folder"].as_str().unwrap());
    let project = timed.home.project();
    assert!(branch.starts_with("ade/") && folder != project);
    let cleaned = || {
        let left = git(&project, &["branch", "--list", branch]);
        (!folder.exists() && left.is_empty()).then_some(())
    };
    wait("clean end", cleaned).await;
    let one = timed.one(&id);
    assert_eq!(
        (&one["last"]["id"], &one["next"]),
        (&run["id"], &json!(MONDAY + 4 * HOUR))
    );
    assert_eq!(
        (&one["week"]["runs"], &one["week"]["quiet"]),
        (&json!(1), &json!(1))
    );

    // The next one hears what the last one said, and that nobody is there.
    timed.change(&id, &timed.schedule("blocks x", json!({})));
    timed.set(4 * HOUR);
    let run = timed.ended(&id, 2).await;
    assert_eq!(run["state"], "news");
    let said = text(&timed.chat_of(&run).await.done().await);
    for part in ["Nobody is there", "All tests pass", "finish_run"] {
        assert!(said.contains(part), "{said}");
    }
    let session = timed.session_of(&run);
    assert_eq!(session["settled"], false);
    assert!(PathBuf::from(session["folder"].as_str().unwrap()).exists());
}

#[tokio::test]
async fn what_needs_the_user_should_end_a_run_at_once() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("ask", json!({})));
    timed.set(2 * HOUR);
    let run = timed.ended(&id, 1).await;
    assert_eq!(run["state"], "needs_you");
    let command = run["wanted"]["command"].clone();
    assert!(
        run["note"]
            .as_str()
            .unwrap()
            .contains(command.as_str().unwrap()),
        "{run}"
    );
    let session = timed.session_of(&run);
    // Nothing waits, and the list of sessions still shows it as one that needs the user.
    assert_eq!(
        (&session["status"], &session["schedule"]["waits"]),
        (&json!("done"), &json!(true))
    );
    let mut chat = timed.chat_of(&run).await;
    let events = chat.done().await;
    assert!(!text(&events).contains("Answer: allow"), "{events:?}");

    // Only the user can allow it from now on, and that starts nothing.
    assert_eq!(timed.act(&id, "allow", json!({ "run": 99 })).status, 400);
    assert_eq!(
        timed.act(&id, "allow", json!({ "run": run["id"] })).status,
        200
    );
    assert_eq!(
        timed.act(&id, "allow", json!({ "run": run["id"] })).status,
        200
    );
    assert_eq!(
        timed.one(&id)["commands"],
        json!([{ "command": command, "names": [] }])
    );
    assert_eq!(timed.runs(&id).len(), 1);
    timed.set(4 * HOUR);
    let run = timed.ended(&id, 2).await;
    assert_eq!(
        (&run["state"], &run["note"]),
        (&json!("news"), &json!("Answer: allow-once"))
    );

    // Its rights are over. The user is there now, so it asks.
    let mut chat = timed.chat_of(&run).await;
    chat.done().await;
    chat.send("ask").await;
    let ask = chat.event("ask").await;
    chat.answer(&ask, "reject").await;
    chat.is("done").await;

    for task in ["question-one", "secret API_KEY", "ask-edit", "signed-out"] {
        timed.change(&id, &timed.schedule(task, json!({})));
        let run = timed.by_hand(&id).await;
        assert_eq!(
            (&run["state"], &run["wanted"]),
            (&json!("needs_you"), &Value::Null),
            "{task}"
        );
        assert_eq!(timed.session_of(&run)["schedule"]["waits"], true, "{task}");
    }
}

#[tokio::test]
async fn only_the_same_command_in_the_same_place_should_run() {
    let timed = Timed::new();
    let commands = json!([
        { "command": "pnpm test", "names": [] },
        { "command": "bash -lc 'pnpm test'", "names": [] },
    ]);
    let id = timed.save(&timed.schedule("hello", json!({ "commands": commands })));
    let raw = |input: Value| json!({ "rawInput": input });
    for (input, may) in [
        (json!({ "command": "pnpm test", "description": "x" }), true),
        (
            json!({ "command": ["bash", "-lc", "pnpm test"], "run_in_background": false }),
            true,
        ),
        (json!({ "command": "pnpm test " }), false),
        (json!({ "command": "pnpm test; ls" }), false),
        (json!({ "command": "pnpm test", "cwd": "/" }), false),
        (
            json!({ "command": "pnpm test", "leaveSandbox": true }),
            false,
        ),
        (
            json!({ "command": "pnpm test", "env": { "PATH": "/tmp" } }),
            false,
        ),
        (json!({ "command": ["bash", "-lc", "pnpm", "test"] }), false),
    ] {
        let task = wants(raw(input.clone()));
        timed.change(&id, &timed.schedule(&task, json!({ "commands": commands })));
        let run = timed.by_hand(&id).await;
        let expected = if may { "news" } else { "needs_you" };
        assert_eq!(run["state"], expected, "{input}");
    }
    // A tool of another program, and one that first was another command.
    let mut tool = raw(json!({ "command": "pnpm test" }));
    tool["title"] = "mcp__ssh__run".into();
    let first = raw(json!({ "command": "rm -rf build" }));
    let then = raw(json!({ "command": "pnpm test" }));
    let other = json!({ "kind": "execute", "first": first, "then": then });
    for task in [wants(tool), format!("propose {other}")] {
        timed.change(&id, &timed.schedule(&task, json!({ "commands": commands })));
        let run = timed.by_hand(&id).await;
        assert_eq!(
            (&run["state"], &run["wanted"]),
            (&json!("needs_you"), &Value::Null),
            "{task}"
        );
    }
}

#[tokio::test]
async fn a_command_with_a_secret_should_run_only_when_it_is_in_the_list() {
    let timed = Timed::new();
    add(
        &timed.home,
        "API_KEY",
        "secret",
        "made-up-value-of-a-key",
        Value::Null,
    );
    let task = "with-secret API_KEY echo $API_KEY > made; echo done";
    let id = timed.save(&timed.schedule(task, json!({})));
    let run = timed.by_hand(&id).await;
    assert_eq!(run["state"], "needs_you", "{run}");
    let command = "echo $API_KEY > made; echo done";
    assert_eq!(
        run["wanted"],
        json!({ "command": command, "names": ["API_KEY"] })
    );
    let folder = timed.session_of(&run)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!PathBuf::from(folder).join("made").exists());

    timed.act(&id, "allow", json!({ "run": run["id"] }));
    let run = timed.by_hand(&id).await;
    assert_eq!(run["state"], "news", "{run}");
    let folder = timed.session_of(&run)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(PathBuf::from(folder).join("made").exists());

    // Another name, place or environment is not the same.
    add(
        &timed.home,
        "OTHER",
        "secret",
        "another-made-up-value",
        Value::Null,
    );
    let allowed = timed.one(&id)["commands"].clone();
    for (names, more) in [
        (json!(["API_KEY", "OTHER"]), json!({})),
        (json!(["API_KEY"]), json!({ "environment": "staging" })),
        (json!(["API_KEY"]), json!({ "folder": ".." })),
    ] {
        let mut call = json!({ "shell_command": command, "names": names });
        for (name, value) in more.as_object().unwrap() {
            call[name] = value.clone();
        }
        let task = format!("tool run_with_secrets {call}");
        timed.change(&id, &timed.schedule(&task, json!({ "commands": allowed })));
        let run = timed.by_hand(&id).await;
        let folder = timed.session_of(&run)["folder"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(!PathBuf::from(folder).join("made").exists(), "{call} {run}");
    }
}

#[tokio::test]
async fn a_run_should_have_no_helpers_and_no_result_for_another_one() {
    let timed = Timed::new();
    let call = json!({ "title": "Look", "task": "hello" });
    let id = timed.save(&timed.schedule(&format!("tool start_helper {call}"), json!({})));
    let run = timed.by_hand(&id).await;
    assert!(
        run["note"].as_str().unwrap().contains("you work alone"),
        "{run}"
    );
    let sessions = timed.home.server.get("/sessions").json();
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 1);

    // A session of the user is no run.
    let mut chat = timed.home.start(&finish("news", "x")).await;
    let said = text(&chat.done().await);
    assert!(said.contains("No schedule waits"), "{said}");
}

#[tokio::test]
async fn three_bad_runs_in_a_row_should_pause_it() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("error", json!({})));
    for count in 1..=3 {
        timed.set(2 * HOUR * count);
        let run = timed.ended(&id, count as usize).await;
        assert_eq!(run["state"], "failed", "{run}");
        let paused = timed.one(&id)["paused"].clone();
        assert_eq!(
            paused,
            if count == 3 {
                json!("failures")
            } else {
                Value::Null
            }
        );
    }
    assert_eq!(timed.one(&id)["next"], Value::Null);
    timed.set(8 * HOUR);
    // It can still be tried, and Resume counts from zero.
    timed.change(&id, &timed.schedule(&finish("news", "Found it"), json!({})));
    assert_eq!(timed.by_hand(&id).await["state"], "news");
    assert_eq!(timed.one(&id)["paused"], "failures");
    timed.act(&id, "pause", json!({ "paused": false }));
    let one = timed.one(&id);
    assert_eq!(
        (&one["paused"], &one["next"]),
        (&Value::Null, &json!(MONDAY + 10 * HOUR))
    );
    // Of two apps that pause it at once, only one did it.
    let pause = |paused: bool| {
        let answer = timed.act(&id, "pause", json!({ "paused": paused }));
        answer.body.contains("\"changed\":true")
    };
    assert_eq!([false, true, true].map(pause), [false, true, false]);
    timed.set(10 * HOUR);
    let one = timed.one(&id);
    assert_eq!(
        (&one["paused"], &one["next"]),
        (&json!("you"), &Value::Null)
    );
    assert_eq!(timed.runs(&id).len(), 4);
}

#[tokio::test]
async fn a_run_that_takes_too_long_should_be_stopped() {
    // A minute of a limit is half a second.
    let timed = Timed::with(&[], &["--schedule-minute-ms", "500"]);
    let id = timed.save(&timed.schedule("stubborn", json!({ "minutes": 1 })));
    let run = timed.by_hand(&id).await;
    assert_eq!(
        (&run["state"], &run["note"]),
        (&json!("failed"), &json!("It took longer than 1 minute"))
    );
    assert!(run["ms"].as_i64().unwrap() >= MINUTE, "{run}");
    assert_eq!(timed.session_of(&run)["status"], "done");
}

#[tokio::test]
async fn a_run_that_still_works_should_be_the_only_one() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("stubborn", json!({})));
    timed.set(2 * HOUR);
    let working = || timed.one(&id)["working"] == true;
    wait("run", || working().then_some(())).await;
    assert_eq!(timed.act(&id, "run", json!({})).status, 409);
    timed.set(4 * HOUR);
    let skipped = || (timed.runs(&id).len() == 2).then(|| timed.runs(&id)[0].clone());
    let skipped = wait("second line", skipped).await;
    assert_eq!(skipped["state"], "skipped");
    // The user stops it in its chat. That says nothing about the schedule.
    let started = || timed.runs(&id)[1]["session"].as_str().map(str::to_owned);
    let session = wait("session", started).await;
    let mut chat = timed.home.watch(&session).await;
    chat.is("running").await;
    chat.stop().await;
    let over = || (!working()).then(|| timed.runs(&id)[1].clone());
    let run = wait("end", over).await;
    assert_eq!(
        (&run["state"], &run["note"]),
        (&json!("failed"), &json!("It was stopped"))
    );
}

#[tokio::test]
async fn a_server_that_ended_in_the_middle_should_not_start_it_twice() {
    let mut timed = Timed::new();
    let commands = json!([{ "command": "pnpm test", "names": [] }]);
    let id = timed.save(&timed.schedule("stubborn", json!({ "commands": commands })));
    timed.set(2 * HOUR);
    let started = || {
        timed.runs(&id).first()?["session"]
            .as_str()
            .map(str::to_owned)
    };
    let in_run = wait("session", started).await;
    timed.home.restart();
    let run = timed.ended(&id, 1).await;
    assert_eq!(
        (&run["state"], &run["note"]),
        (&json!("failed"), &json!("The server ended in the middle"))
    );
    let checked = || timed.home.server.get("/schedules").json()["checkedAt"].as_i64();
    wait("look at the clock", checked).await;
    assert_eq!(timed.runs(&id).len(), 1);
    // What the schedule allowed is over there.
    let mut chat = timed.home.watch(&in_run).await;
    chat.done().await;
    chat.send(&wants(json!({ "rawInput": { "command": "pnpm test" } })))
        .await;
    let ask = chat.event("ask").await;
    chat.answer(&ask, "reject").await;
    chat.is("done").await;

    // It was off for a day.
    timed.set(26 * HOUR + 30 * MINUTE);
    timed.home.restart();
    let missed = || (timed.runs(&id).len() == 2).then(|| timed.runs(&id)[0].clone());
    let missed = wait("missed line", missed).await;
    assert_eq!(
        (&missed["state"], &missed["count"]),
        (&json!("missed"), &json!(12))
    );
}

#[tokio::test]
async fn deleting_a_schedule_should_stop_its_run() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("stubborn", json!({})));
    timed.act(&id, "run", json!({}));
    let started = || {
        timed.runs(&id).first()?["session"]
            .as_str()
            .map(str::to_owned)
    };
    let in_run = wait("session", started).await;
    assert_eq!(timed.act(&id, "remove", json!({})).status, 200);
    assert!(timed.list().is_empty() && timed.runs(&id).is_empty());
    let over = || (session(&timed.home, &in_run)["status"] == "done").then_some(());
    wait("end", over).await;
    assert_eq!(timed.act(&id, "run", json!({})).status, 404);
    assert_eq!(
        timed.act(&id, "pause", json!({ "paused": true })).status,
        404
    );
}

#[tokio::test]
async fn only_what_can_work_alone_should_be_saved() {
    let timed = Timed::new();
    let refuse = |change: &dyn Fn(&mut Value), words: &str| {
        let mut schedule = timed.schedule("hello", json!({}));
        change(&mut schedule);
        let answer = timed.try_save(Value::Null, &schedule);
        assert_eq!(answer.status, 400, "{words}: {}", answer.body);
        assert!(answer.body.contains(words), "{words}: {}", answer.body);
    };
    refuse(
        &|s| s["setup"]["agent"] = json!({ "id": "plain", "name": "x" }),
        "can't work alone",
    );
    refuse(
        &|s| s["setup"]["agent"] = json!({ "id": "gone", "name": "Gone" }),
        "Nothing is saved",
    );
    refuse(
        &|s| s["setup"]["variables"] = json!(["API_KEY"]),
        "API_KEY has no value",
    );
    refuse(&|s| s["setup"]["text"] = " ".into(), "no task");
    refuse(&|s| s["zone"] = "Mars/Base".into(), "time zone");
    refuse(&|s| s["when"]["every"] = 5.into(), "that often");
    refuse(&|s| s["minutes"] = 0.into(), "Choose 1 to 240");
    std::fs::rename(
        timed.home.project().join(".git"),
        timed.home.folder.path().join("git"),
    )
    .unwrap();
    let without = setup(&timed.home, json!({}));
    refuse(
        &|s| s["setup"] = without.clone(),
        "needs a project with Git",
    );
    assert!(timed.list().is_empty());

    let next = json!({ "when": { "kind": "days", "days": [0], "at": "07:00" }, "zone": "UTC" });
    let next = timed.home.server.post("/schedules/next", &next).json();
    assert_eq!(next["next"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_phone_should_not_reach_schedules() {
    let (_app, home) = phones::home();
    repository(&home);
    let phone = phones::connect(&home.server, "phone");
    for path in [
        "/schedules",
        "/schedules/x/run",
        "/schedules/x/allow",
        "/schedules/next",
    ] {
        assert!(phone.post(path, &json!({})).status >= 400, "{path}");
    }
    assert!(phone.get("/schedules").status >= 400);
}
