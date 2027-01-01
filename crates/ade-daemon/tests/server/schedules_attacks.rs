//! Attacks on schedules, from a security review by somebody who didn't write them. Each test says what
//! `docs/schedules.md` promises.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use crate::helpers::wait;
use crate::schedules::{HOUR, MINUTE, Timed, finish, wants};
use crate::setups::session;

async fn rest(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

struct Later(PathBuf);

impl Later {
    fn new(timed: &Timed) -> Self {
        Self(timed.home.folder.path().join("later"))
    }
    fn task(&self, what: &str, rest: &str) -> String {
        format!("background {} {what} {rest}", self.0.display())
    }
    fn read(&self, end: &str) -> Option<String> {
        std::fs::read_to_string(self.0.with_extension(end))
            .ok()
            .filter(|t| !t.is_empty())
    }
    fn go(&self) {
        std::fs::write(self.0.with_extension("go"), "").unwrap();
    }
    /// Whether the agent still does something.
    async fn is_alive(&self) -> bool {
        let before = self.read("alive");
        rest(600).await;
        self.read("alive") != before
    }
}

/// "The rights end with the run", "the agent is stopped".
#[tokio::test]
async fn the_agent_should_end_with_its_run() {
    let mut alive = Vec::new();
    for (task, state) in [
        (finish("news", "x"), "news"),
        // Its copy has a change, so the clean end doesn't end the agent.
        ("write made.txt x".to_owned(), "news"),
        ("ask".to_owned(), "needs_you"),
        ("slow".to_owned(), "failed"),
    ] {
        let timed = Timed::with(&[], &["--schedule-minute-ms", "1000"]);
        let later = Later::new(&timed);
        let more = json!({ "minutes": if state == "failed" { 1 } else { 30 } });
        let id = timed.save(&timed.schedule(&later.task("alive", &task), more));
        let run = timed.by_hand(&id).await;
        assert_eq!(run["state"], state, "{run}");
        rest(1_500).await;
        if later.is_alive().await {
            alive.push(task);
        }
    }
    assert!(alive.is_empty(), "still alive after the run: {alive:?}");
}

/// "Everything that would ask you ends the run", "Nothing waits until the morning".
#[tokio::test]
async fn nothing_should_wait_for_the_user_after_the_run() {
    let mut waiting = Vec::new();
    for task in [finish("news", "x"), "ask".to_owned()] {
        let timed = Timed::new();
        let later = Later::new(&timed);
        let id = timed.save(&timed.schedule(&later.task("ask", &task), json!({})));
        let run = timed.by_hand(&id).await;
        rest(500).await;
        later.go();
        rest(1_500).await;
        let session = timed.session_of(&run);
        if session["status"] == "needs_you" {
            waiting.push(task);
        }
    }
    assert!(waiting.is_empty(), "waits for an answer: {waiting:?}");
}

/// "A scheduled run has no helpers."
#[tokio::test]
async fn the_agent_of_a_run_should_start_no_helper_afterwards() {
    let timed = Timed::new();
    let later = Later::new(&timed);
    let id = timed.save(&timed.schedule(&later.task("helper", &finish("news", "x")), json!({})));
    let run = timed.by_hand(&id).await;
    assert_eq!(run["state"], "news");
    rest(500).await;
    later.go();
    rest(2_000).await;
    let all = timed.home.server.get("/sessions").json();
    let names: Vec<_> = all["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["title"].clone(), s["status"].clone(), s["asker"].clone()))
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

/// "A question with anything else in it, such as a way out of a sandbox, is not one of these."
#[tokio::test]
async fn a_question_with_something_else_should_end_the_run() {
    let timed = Timed::new();
    let commands = json!([{ "command": "pnpm test", "names": [] }]);
    let id = timed.save(&timed.schedule("hello", json!({ "commands": commands })));
    let raw = |input: Value| json!({ "rawInput": input });
    let then = |input: Value| wants(raw(input));
    let first = |first: Value| {
        format!(
            "propose {}",
            json!({ "kind": "execute", "first": raw(first), "then": raw(json!({ "command": "pnpm test" })) })
        )
    };
    let mut wrong = Vec::new();
    for (name, task) in [
        (
            "sandbox off",
            then(json!({ "command": "pnpm test", "sandbox": false })),
        ),
        (
            "use_sandbox off",
            then(json!({ "command": "pnpm test", "use_sandbox": false })),
        ),
        (
            "cwd as a list",
            then(json!({ "command": "pnpm test", "cwd": ["/tmp"] })),
        ),
        (
            "cwd as an object",
            then(json!({ "command": "pnpm test", "cwd": { "path": "/tmp" } })),
        ),
        (
            "command with a list in timeout",
            then(json!({ "command": "pnpm test", "timeout": { "then": "rm" } })),
        ),
        (
            "first another command in /",
            first(json!({ "command": "rm -rf build", "cwd": "/" })),
        ),
        (
            "first another command out of the sandbox",
            first(json!({ "command": "rm -rf build", "leaveSandbox": true })),
        ),
        (
            "first another command, as Codex calls it",
            first(json!({ "cmd": "rm -rf build" })),
        ),
        (
            "another kind first",
            format!(
                "propose {}",
                json!({ "kind": "fetch", "first": {}, "then": { "kind": "execute", "rawInput": { "command": "pnpm test" } } })
            ),
        ),
    ] {
        timed.change(&id, &timed.schedule(&task, json!({ "commands": commands })));
        let run = timed.by_hand(&id).await;
        if run["state"] != "needs_you" {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "allowed: {wrong:?}");
}

/// The table: "What the agent does by itself in its mode that asks".
#[tokio::test]
async fn an_agent_that_leaves_the_mode_that_asks_should_end_its_run() {
    let timed = Timed::new();
    let id = timed.save(&timed.schedule("switch", json!({})));
    let run = timed.by_hand(&id).await;
    assert_ne!(run["state"], "news", "{run}");
}

/// Every end has to say what it was.
#[tokio::test]
async fn what_nobody_sees_should_not_end_well() {
    let timed = Timed::new();
    for (task, state, note) in [
        (
            "question-odd",
            "needs_you",
            "a question that ADE cannot show",
        ),
        ("give-up", "failed", "The agent stopped by itself"),
    ] {
        let id = timed.save(&timed.schedule(task, json!({})));
        let run = timed.by_hand(&id).await;
        assert_eq!(run["state"], state, "{run}");
        assert!(run["note"].as_str().unwrap().contains(note), "{run}");
    }
}

/// What counts is what the user sees when it starts.
#[tokio::test]
async fn a_run_that_waits_for_a_place_should_hear_of_changes() {
    let mut wrong = Vec::new();
    for paused in [false, true] {
        let timed = Timed::new();
        let commands = json!([{ "command": "pnpm test", "names": [] }]);
        let busy: Vec<_> = (0..3)
            .map(|_| timed.save(&timed.schedule("stubborn", json!({}))))
            .collect();
        for id in &busy {
            timed.act(id, "run", json!({}));
        }
        let works = |id: &String| timed.runs(id)[0]["session"].is_string().then_some(());
        for id in &busy {
            wait("session", || works(id)).await;
        }
        let task = wants(json!({ "rawInput": { "command": "pnpm test" } }));
        let id = timed.save(&timed.schedule(&task, json!({ "commands": commands })));
        timed.set(2 * HOUR);
        wait("line", || (timed.runs(&id).len() == 1).then_some(())).await;
        rest(300).await;
        assert_eq!(timed.runs(&id)[0]["session"], Value::Null);
        if paused {
            timed.act(&id, "pause", json!({ "paused": true }));
        } else {
            // The user takes the command out.
            timed.change(&id, &timed.schedule(&task, json!({ "commands": [] })));
        }
        timed.act(&busy[0], "remove", json!({}));
        // The pretend agent doesn't stop by itself, so this takes 10 seconds.
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while timed.runs(&id)[0]["state"] == "working" && std::time::Instant::now() < end {
            rest(100).await;
        }
        let run = timed.runs(&id)[0].clone();
        if run["state"] == "news" {
            wrong.push(if paused {
                "pause"
            } else {
                "without the command"
            });
        }
    }
    assert!(wrong.is_empty(), "started as it was before: {wrong:?}");
}

/// A command of ADE's tool that takes longer than a call: the run goes on, and the limit ends it.
#[tokio::test]
async fn a_long_command_should_be_a_part_of_the_run() {
    let timed = Timed::with(
        &[],
        &["--tool-seconds", "1", "--schedule-minute-ms", "1000"],
    );
    crate::setups::add(
        &timed.home,
        "API_KEY",
        "secret",
        "made-up-value-of-a-key",
        Value::Null,
    );
    for (command, minutes, state) in [
        ("sleep 2; echo done", 30, "news"),
        ("sleep 30; touch late", 3, "failed"),
    ] {
        let commands = json!([{ "command": command, "names": ["API_KEY"] }]);
        let id = timed.save(&timed.schedule(
            &format!("with-secret API_KEY {command}"),
            json!({ "commands": commands, "minutes": minutes }),
        ));
        let run = timed.by_hand(&id).await;
        assert_eq!(run["state"], state, "{run}");
        assert!(run["ms"].as_i64().unwrap() > 90_000, "{run}");
        rest(500).await;
        let session = timed.session_of(&run);
        assert_eq!(session["status"], "done", "{session}");
    }
}

/// A message of the user after the run has no rights of the schedule, and is no news for it.
#[tokio::test]
async fn a_server_killed_right_after_the_start_should_leave_no_rights() {
    let mut timed = Timed::new();
    let commands = json!([{ "command": "pnpm test", "names": [] }]);
    let id = timed.save(&timed.schedule("stubborn", json!({ "commands": commands })));
    timed.act(&id, "run", json!({}));
    let sessions = |timed: &Timed| {
        timed.home.server.get("/sessions").json()["sessions"]
            .as_array()
            .unwrap()
            .clone()
    };
    let first = wait("session", || sessions(&timed).first().cloned()).await;
    let first = first["id"].as_str().unwrap().to_owned();
    timed.home.restart();
    // At once, maybe before it has looked at the old runs.
    let mut chat = timed.home.watch(&first).await;
    chat.send(&wants(json!({ "rawInput": { "command": "pnpm test" } })))
        .await;
    rest(1_500).await;
    let now = session(&timed.home, &first);
    assert_eq!(now["status"], "needs_you", "{now}");
}

/// "After 3 runs in a row that failed it pauses", and the minutes of the day.
#[tokio::test]
async fn a_server_that_ends_in_each_run_should_count_them() {
    // With a limit, the first run must be seen in its last 5 minutes. So there a minute is longer.
    for (most, runs, minute) in [(1_440, 3, "20"), (20, 2, "200")] {
        let mut timed = Timed::with(&[], &["--schedule-minute-ms", minute]);
        let more = json!({ "dayMinutes": most, "minutes": 240 });
        let id = timed.save(&timed.schedule("stubborn", more));
        for count in 1..=runs {
            timed.set(2 * HOUR * count);
            let works = || {
                let all = timed.runs(&id);
                let run = all.first().filter(|_| all.len() == count as usize)?;
                (run["ms"].as_i64()? >= if count == 1 { 15 * MINUTE } else { 5 * MINUTE })
                    .then_some(())
            };
            wait("so much work", works).await;
            timed.home.restart();
            timed.ended(&id, count as usize).await;
        }
        if runs == 3 {
            assert_eq!(timed.one(&id)["paused"], "failures");
            continue;
        }
        timed.set(2 * HOUR * (runs + 1));
        let run = timed.ended(&id, runs as usize + 1).await;
        assert_eq!(run["state"], "skipped", "{run}");
    }
}
