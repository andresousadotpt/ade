//! Attacks on one task for several models. `docs/several-models.md` is the contract.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::{commit_all, git, repository};
use crate::chat::messages;
use crate::helpers::{hand, wait};
use crate::setups::session;
use crate::support::Answer;
use crate::tools::{Pretend, connect};
use crate::worktrees::{copies, task};

const FULL: &str = "4 agents are already working";

fn runs(count: usize) -> Value {
    let run = |at: usize| {
        let model = if at.is_multiple_of(2) {
            "small"
        } else {
            "large"
        };
        let effort = if at < 2 { "low" } else { "medium" };
        json!({ "agent": "fake", "options": { "model": model, "effort": effort } })
    };
    (0..count).map(run).collect()
}

fn body(home: &Home, text: &str, more: Value) -> Value {
    let mut body = json!({
        "folder": home.project(), "text": text, "setup": null, "permission": "ask", "apps": null,
        "variables": [],
    });
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

fn start(home: &Home, text: &str, more: Value) -> Answer {
    let body = body(home, text, more);
    home.server.try_post("/sessions/several", &body)
}

fn ids(answer: &Answer) -> Vec<String> {
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = answer.json();
    let all = answer["sessions"].as_array().unwrap().iter();
    all.map(|one| one["id"].as_str().unwrap().to_owned())
        .collect()
}

fn begin(home: &Home, text: &str, count: usize) -> Vec<String> {
    ids(&start(home, text, json!({ "runs": runs(count) })))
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

fn all(home: &Home) -> Vec<Value> {
    let all = home.server.get("/sessions").json();
    all["sessions"].as_array().unwrap().clone()
}

fn rows(home: &Home, id: &str) -> Value {
    home.server
        .get(&format!("/sessions/{id}/rows?limit=50"))
        .json()
}

/// What can stay behind: the sessions of the task, its branches, its folders, and what Git knows.
fn rest(home: &Home) -> (usize, String, Vec<PathBuf>, usize) {
    let sessions = all(home).iter().filter(|s| !s["several"].is_null()).count();
    let branches = git(
        &home.project(),
        &["branch", "--list", "ade/*", "--format=%(refname:short)"],
    );
    let folders = fs::read_dir(copies(home)).map_or(Vec::new(), |found| {
        found.map(|entry| entry.unwrap().path()).collect()
    });
    let known = git(&home.project(), &["worktree", "list", "--porcelain"]);
    (
        sessions,
        branches,
        folders,
        known.matches("worktree ").count(),
    )
}

fn nothing() -> (usize, String, Vec<PathBuf>, usize) {
    (0, String::new(), Vec::new(), 1)
}

fn keep(home: &Home, id: &str) -> Answer {
    let path = format!("/sessions/{id}/keep");
    home.server.try_post(&path, &json!({}))
}

async fn is(home: &Home, id: &str, status: &str) {
    wait(status, || {
        (session(home, id)["status"] == status).then_some(())
    })
    .await;
}

/// Each new copy runs this, with the number of the copy in `$n`, from 1.
fn in_each_copy(home: &Home, script: &str) {
    let project = home.project();
    let count = home.folder.path().join("count");
    let file = home.folder.path().join("filter.sh");
    let script = format!(
        "echo x >> '{0}'\nn=$(wc -l < '{0}')\n{script}\nexec cat\n",
        count.display()
    );
    fs::write(&file, script).unwrap();
    // The home folder of the server is this folder, and only filters of the user run.
    let own = format!(
        "[filter \"slow\"]\n\tclean = cat\n\tsmudge = sh {}\n\trequired = true\n",
        file.display()
    );
    fs::write(home.folder.path().join(".gitconfig"), own).unwrap();
    fs::write(project.join("slow.txt"), "slow\n").unwrap();
    fs::write(project.join(".gitattributes"), "slow.txt filter=slow\n").unwrap();
    commit_all(&project);
    let _ = fs::remove_file(&count);
}

/// How many copies have begun.
fn begun(home: &Home) -> usize {
    let count = fs::read_to_string(home.folder.path().join("count"));
    count.map_or(0, |text| text.lines().count())
}

/// Waits as long as the file `hold` is there.
fn hold(home: &Home) -> PathBuf {
    let hold = home.folder.path().join("hold");
    fs::write(&hold, "").unwrap();
    hold
}

// ---- All or none ----

/// Each of the two sees four places, because nobody takes one before the copies are there.
#[tokio::test]
async fn two_at_the_same_time_should_not_start_more_than_have_room() {
    let home = home().await;
    let wanted = body(&home, "slow 60000", json!({ "runs": runs(3) }));
    let answers: Vec<Answer> = std::thread::scope(|scope| {
        let one = || home.server.try_post("/sessions/several", &wanted);
        let both = [scope.spawn(one), scope.spawn(one)];
        both.into_iter().map(|one| one.join().unwrap()).collect()
    });
    let started = all(&home);
    let started: Vec<_> = started.iter().filter(|s| !s["several"].is_null()).collect();
    let mut statuses: Vec<_> = answers.iter().map(|answer| answer.status).collect();
    statuses.sort_unstable();
    assert_eq!(
        (statuses.as_slice(), started.len()),
        ([200, 409].as_slice(), 3),
        "six agents can't work at the same time"
    );
}

/// The commands for a new copy run before the agent starts, and only the agent takes a place.
#[tokio::test]
async fn those_that_still_prepare_their_copy_should_count() {
    let home = home().await;
    let hold = hold(&home);
    let command = format!("while [ -e '{}' ]; do sleep 0.05; done", hold.display());
    let wanted = json!({ "folder": home.project(), "name": "Wait", "command": command,
        "when": "new_copy" });
    home.server.post("/commands", &wanted);
    let first = begin(&home, "slow 60000", 3);
    // One after the other: this one comes when all of the first have begun.
    let second = start(&home, "slow 60000", json!({ "runs": runs(3) }));
    fs::remove_file(hold).unwrap();
    if second.status == 200 {
        let second = ids(&second);
        let both = first.iter().chain(&second);
        let mut without = 0;
        for id in both {
            let full = wait("an agent, or no room", || {
                let rows = rows(&home, id).to_string();
                let works = rows.contains("\"type\":\"text\"");
                (works || rows.contains(FULL)).then(|| rows.contains(FULL))
            })
            .await;
            without += usize::from(full);
        }
        panic!("the server said yes to both tasks, and {without} of 6 models had no room");
    }
    assert_eq!(second.status, 409, "{}", second.body);
}

/// A session that begins while the copies are made. It gets no place, because all of them are taken.
#[tokio::test]
async fn nobody_should_get_their_places_while_the_copies_are_made() {
    let home = home().await;
    let hold = hold(&home);
    let wait_here = format!(
        "while [ $n -ge 2 ] && [ -e '{}' ]; do sleep 0.05; done",
        hold.display()
    );
    in_each_copy(&home, &wait_here);
    let wanted = body(&home, "slow 60000", json!({ "runs": runs(4) }));
    let (answer, alone) = std::thread::scope(|scope| {
        let several = scope.spawn(|| home.server.try_post("/sessions/several", &wanted));
        let end = Instant::now() + Duration::from_secs(20);
        while begun(&home) < 2 {
            assert!(Instant::now() < end, "no second copy");
            std::thread::sleep(Duration::from_millis(10));
        }
        let alone = json!({ "agent": "fake", "folder": home.project(), "text": "slow 60000" });
        let alone = home.server.post("/sessions", &alone).json();
        let alone = alone["session"]["id"].as_str().unwrap().to_owned();
        while !rows(&home, &alone).to_string().contains(FULL) {
            assert!(Instant::now() < end, "it does not say that all are taken");
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::remove_file(&hold).unwrap();
        (several.join().unwrap(), alone)
    });
    is(&home, &alone, "done").await;
    for id in ids(&answer) {
        wait("its agent", || {
            let rows = rows(&home, &id).to_string();
            assert!(!rows.contains(FULL), "{rows}");
            rows.contains("\"type\":\"text\"").then_some(())
        })
        .await;
    }
}

/// Saving the second session fails, such as with a full disk. The first one runs by then.
#[tokio::test]
async fn nothing_should_stay_when_the_second_one_cannot_be_saved() {
    let home = home().await;
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    conn.busy_timeout(Duration::from_secs(10)).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER no_room BEFORE INSERT ON sessions WHEN NEW.several ->> 'at' = 1
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    )
    .unwrap();
    let answer = start(&home, "slow 60000", json!({ "runs": runs(3) }));
    assert_eq!(answer.status, 500, "{}", answer.body);
    assert_eq!(rest(&home), nothing());
}

#[tokio::test]
async fn nothing_should_stay_when_the_last_copy_cannot_be_made() {
    let home = home().await;
    in_each_copy(&home, "if [ $n -eq 4 ]; then exit 1; fi");
    let answer = start(&home, "hello", json!({ "runs": runs(4) }));
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert!(answer.body.contains("separate copy"), "{}", answer.body);
    assert_eq!(begun(&home), 4);
    assert_eq!(rest(&home), nothing());
}

#[tokio::test]
async fn nothing_should_stay_when_the_server_stops_in_the_middle() {
    let mut home = home().await;
    let hold = hold(&home);
    let wait_here = format!(
        "while [ $n -ge 3 ] && [ -e '{}' ]; do sleep 0.05; done",
        hold.display()
    );
    in_each_copy(&home, &wait_here);
    let wanted = body(&home, "hello", json!({ "runs": runs(4) }));
    std::thread::scope(|scope| {
        // The server can go without an answer.
        let _asked = scope.spawn(|| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                home.server.try_post("/sessions/several", &wanted).status
            }))
        });
        let end = Instant::now() + Duration::from_secs(20);
        while begun(&home) < 3 {
            assert!(Instant::now() < end, "no third copy");
            std::thread::sleep(Duration::from_millis(10));
        }
        home.server.signal("-TERM");
    });
    let _ = home.server.child.wait();
    fs::remove_file(hold).unwrap();
    home.restart();
    assert_eq!(rest(&home), nothing());
}

/// The same when it gets no time to clean up, such as in a power cut.
#[tokio::test]
async fn nothing_should_stay_when_the_server_is_killed_in_the_middle() {
    let mut home = home().await;
    let hold = hold(&home);
    let wait_here = format!(
        "while [ $n -ge 3 ] && [ -e '{}' ]; do sleep 0.05; done",
        hold.display()
    );
    in_each_copy(&home, &wait_here);
    let wanted = body(&home, "hello", json!({ "runs": runs(4) }));
    std::thread::scope(|scope| {
        let _asked = scope.spawn(|| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                home.server.try_post("/sessions/several", &wanted).status
            }))
        });
        let end = Instant::now() + Duration::from_secs(20);
        while begun(&home) < 3 {
            assert!(Instant::now() < end, "no third copy");
            std::thread::sleep(Duration::from_millis(10));
        }
        home.server.signal("-KILL");
    });
    fs::remove_file(hold).unwrap();
    home.restart();
    assert_eq!(rest(&home), nothing());
}

/// Somebody commits, and even goes back behind that commit, while the copies are made.
#[tokio::test]
async fn all_copies_should_begin_with_the_same_commit() {
    let home = home().await;
    let hold = hold(&home);
    let wait_here = format!("while [ -e '{}' ]; do sleep 0.05; done", hold.display());
    in_each_copy(&home, &wait_here);
    let project = home.project();
    let base = git(&project, &["rev-parse", "HEAD"]);
    let wanted = body(&home, "session", json!({ "runs": runs(4) }));
    let answer = std::thread::scope(|scope| {
        let several = scope.spawn(|| home.server.try_post("/sessions/several", &wanted));
        let end = Instant::now() + Duration::from_secs(20);
        while begun(&home) < 1 {
            assert!(Instant::now() < end, "no copy");
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::write(project.join("later.txt"), "later\n").unwrap();
        git(&project, &["add", "later.txt"]);
        git(&project, &["commit", "-qm", "Somebody else"]);
        git(&project, &["checkout", "-q", "-b", "other"]);
        fs::remove_file(&hold).unwrap();
        several.join().unwrap()
    });
    for id in ids(&answer) {
        is(&home, &id, "done").await;
        let one = session(&home, &id);
        let folder = PathBuf::from(one["folder"].as_str().unwrap());
        assert_eq!(git(&folder, &["rev-parse", "HEAD"]), base);
        assert!(!folder.join("later.txt").exists());
        assert!(base.starts_with(one["several"]["base"].as_str().unwrap()));
    }
}

// ---- What they may do ----

/// `plain` decides by itself when to ask, and may not use the app.
#[tokio::test]
async fn what_one_of_them_may_not_have_should_stop_all() {
    let pretend = Pretend::start(&[]);
    let home = home().await;
    let (_, app) = connect(&home, json!({ "place": pretend.place() }));
    let path = format!("/tools/accounts/{app}/agents");
    let only = home.server.try_post(&path, &json!({ "agents": ["fake"] }));
    assert_eq!(only.status, 204, "{}", only.body);
    let fine = runs(1)[0].clone();
    let both = json!([fine, { "agent": "plain", "options": {} }]);
    let edits = json!({ "runs": both, "permission": "edits" });
    let answer = start(&home, "hello", edits);
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert!(
        answer.body.contains("decides by itself when to ask"),
        "{}",
        answer.body
    );
    let answer = start(&home, "hello", json!({ "runs": both, "apps": [app] }));
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert!(answer.body.contains("may not use"), "{}", answer.body);
    assert_eq!(rest(&home), nothing());

    // With all apps, each gets only what it may use.
    let sessions = ids(&start(&home, "apps", json!({ "runs": both })));
    for (id, has) in sessions.iter().zip([true, false]) {
        is(&home, id, "done").await;
        let rows = rows(&home, id).to_string();
        assert_eq!(rows.contains("list_issues"), has, "{rows}");
    }
}

/// The rule that agents always ask counts for each, and nothing in the request can turn it off.
#[tokio::test]
async fn the_server_should_not_take_over_more_than_the_contract_names() {
    let home = home().await;
    let more = json!({
        "runs": runs(2), "several": { "id": "x", "title": "x", "base": "x", "at": 0 },
        "worktree": false, "asker": "x", "link": { "helper": true }, "schedule": { "id": "x" },
    });
    for id in ids(&start(&home, "hello", more)) {
        is(&home, &id, "done").await;
        let one = session(&home, &id);
        assert_eq!(one["worktree"], true);
        assert!(one["several"]["id"] != "x" && one["asker"].is_null());
        assert!(one["link"].is_null() && one["schedule"].is_null(), "{one}");
    }
}

/// It is the same work twice: the second one names what the agent does without a choice.
#[tokio::test]
async fn the_same_model_should_come_once_however_it_is_written() {
    let home = home().await;
    let offers = home.server.get("/agents/fake/options").json();
    let offers = offers["options"].as_array().unwrap().iter();
    let usual = offers.map(|one| (one["id"].as_str().unwrap().to_owned(), one["value"].clone()));
    let usual: serde_json::Map<String, Value> = usual.collect();
    let same = json!([{ "agent": "fake", "options": {} }, { "agent": "fake", "options": usual }]);
    let answer = start(&home, "model", json!({ "runs": same }));
    assert_eq!(answer.status, 400, "{same} are the same");
}

/// The name of a model is one line with visible characters, also when the agent uses one that it
/// does not offer.
#[tokio::test]
async fn the_name_of_a_model_should_be_one_line() {
    let mut home = home().await;
    let file = home.folder.path().join("agents.json");
    let mut agents: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let command = agents["fake"]["command"].as_str().unwrap();
    let script = format!(
        r#"'{command}' | sed -u 's/"currentValue":"small"/"currentValue":"Large\\nOther\\u202e"/g'"#
    );
    agents["fake"]["command"] = "/bin/sh".into();
    agents["fake"]["args"] = json!(["-c", script]);
    fs::write(&file, agents.to_string()).unwrap();
    home.restart();
    let mut chat = home.start("hello").await;
    chat.done().await;
    let page = chat.page();
    let model = page["session"]["model"].as_str();
    let model = model.unwrap_or_else(|| panic!("{page}"));
    assert!(
        model.contains("Other") && !model.contains(['\n', '\u{202e}']),
        "{model:?}"
    );
}

// ---- Keeping one ----

/// Two windows, and each keeps another one. One of them has to win.
#[tokio::test]
async fn two_that_are_kept_at_the_same_time_should_not_end_all() {
    let home = home().await;
    let sessions = begin(&home, "slow 60000", 2);
    for id in &sessions {
        is(&home, id, "running").await;
    }
    std::thread::scope(|scope| {
        let (first, second) = (&sessions[0], &sessions[1]);
        scope.spawn(|| keep(&home, first));
        scope.spawn(|| keep(&home, second));
    });
    let settled = |id: &String| session(&home, id)["settled"] == true;
    let settled = sessions.iter().filter(|id| settled(id)).count();
    assert!(
        settled < 2,
        "both were kept, and both are stopped and settled"
    );
}

/// The page of another window still shows both, and its button comes later.
#[tokio::test]
async fn keeping_a_settled_one_should_not_end_the_one_that_was_kept() {
    let home = home().await;
    let sessions = begin(&home, "slow 60000", 2);
    assert_eq!(keep(&home, &sessions[0]).json(), json!({ "left": [] }));
    assert_eq!(session(&home, &sessions[1])["settled"], true);
    let late = keep(&home, &sessions[1]);
    let (kept, other) = (session(&home, &sessions[0]), session(&home, &sessions[1]));
    assert!(
        kept["settled"] == false || other["settled"] == false,
        "{}: nobody is left of this task: {} {}",
        late.status,
        kept["status"],
        other["status"]
    );
}

/// The kept one works on, with its message that waits. Another task with the same text has nothing to
/// do with it.
#[tokio::test]
async fn keeping_should_not_touch_anything_else() {
    let home = home().await;
    let sessions = begin(&home, "slow 60000", 2);
    let strangers = begin(&home, "slow 60000", 2);
    let mut chat = home.watch(&sessions[0]).await;
    chat.command(json!({ "type": "prompt", "text": "later", "when": "after_turn" }))
        .await;
    chat.waiting(|waiting| messages(waiting) == ["later"]).await;
    assert_eq!(keep(&home, &sessions[0]).json(), json!({ "left": [] }));
    assert_eq!(session(&home, &sessions[1])["settled"], true);
    for id in strangers.iter().chain([&sessions[0]]) {
        let one = session(&home, id);
        assert_eq!(
            (&one["status"], &one["settled"]),
            (&json!("running"), &json!(false)),
            "{one}"
        );
    }
    drop(chat);
    let mut again = home.watch(&sessions[0]).await;
    again
        .waiting(|waiting| messages(waiting) == ["later"])
        .await;
}

/// Right after the start, before there is an agent that can be stopped.
#[tokio::test]
async fn one_that_still_prepares_its_copy_should_never_start_after_it() {
    let home = home().await;
    let hold = hold(&home);
    let command = format!("while [ -e '{}' ]; do sleep 0.05; done", hold.display());
    let wanted = json!({ "folder": home.project(), "name": "Wait", "command": command,
        "when": "new_copy" });
    home.server.post("/commands", &wanted);
    let sessions = begin(&home, "write new.txt hello", 3);
    assert_eq!(keep(&home, &sessions[2]).json(), json!({ "left": [] }));
    fs::remove_file(hold).unwrap();
    is(&home, &sessions[2], "done").await;
    for (id, is_kept) in sessions.iter().zip([false, false, true]) {
        let one = session(&home, id);
        assert_eq!(one["settled"], !is_kept, "{one}");
        let folder = PathBuf::from(one["folder"].as_str().unwrap());
        assert_eq!(folder.join("new.txt").exists(), is_kept);
    }
}

/// A helper has a copy of its own, and is no part of the task that several got.
#[tokio::test]
async fn the_helper_of_the_kept_one_should_go_on() {
    let home = home().await;
    let text = hand("Look", "slow 60000", json!({}));
    let sessions = begin(&home, &text, 2);
    let helper = |id: &str| {
        let mut found = all(&home).into_iter();
        found.find(|one| one["asker"] == id && one["status"] == "running")
    };
    let of_kept = wait("the helper of the kept one", || helper(&sessions[0])).await;
    let of_other = wait("the other helper", || helper(&sessions[1])).await;
    assert!(of_kept["several"].is_null());
    assert_eq!(keep(&home, &sessions[0]).json(), json!({ "left": [] }));
    let now = |one: &Value| session(&home, one["id"].as_str().unwrap());
    assert_eq!(now(&of_kept)["status"], "running");
    is(&home, of_other["id"].as_str().unwrap(), "done").await;
    // And a helper can't be kept.
    assert_eq!(keep(&home, of_kept["id"].as_str().unwrap()).status, 409);
}

#[tokio::test]
async fn what_is_not_there_should_say_so() {
    let home = home().await;
    for id in ["gone", "live-gone", "%2e%2e", "several"] {
        assert_eq!(keep(&home, id).status, 404, "{id}");
        let answer = home.server.get(&format!("/sessions/{id}/result"));
        assert_eq!(answer.status, 404, "{id}");
    }
}

// ---- Room ----

/// Each of four idle agents gives its place to one other, again and again, and none is lost.
#[tokio::test]
async fn no_place_should_be_lost_when_idle_agents_give_way() {
    let home = home().await;
    for round in 0..4 {
        let sessions = begin(&home, "session", 4);
        for id in &sessions {
            is(&home, id, "done").await;
            let rows = rows(&home, id).to_string();
            assert!(!rows.contains(FULL), "round {round}: {rows}");
        }
        // The old ones come back at the same time, and push out the ones that came after them.
        let mut chats = Vec::new();
        for id in &sessions {
            chats.push(home.watch(id).await);
        }
        for chat in &mut chats {
            chat.send("session").await;
        }
        for id in &sessions {
            wait("the second answer", || {
                let page = rows(&home, id);
                let rows = page["rows"].as_array().unwrap();
                assert!(!page.to_string().contains(FULL), "round {round}: {page}");
                let texts = rows.iter().filter(|row| row["type"] == "text").count();
                (texts >= 2 && page["session"]["status"] == "done").then_some(())
            })
            .await;
        }
    }
}

// ---- Old data ----

#[tokio::test]
async fn a_database_from_before_should_open() {
    let mut home = home().await;
    let sessions = begin(&home, "hello", 2);
    for id in &sessions {
        is(&home, id, "done").await;
    }
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let file = home.folder.path().join("ade.sqlite3");
    let conn = Connection::open(&file).unwrap();
    let broken = "UPDATE sessions SET several = '{\"id\":7}' WHERE id = ?1";
    assert_eq!(conn.execute(broken, [&sessions[0]]).unwrap(), 1);
    drop(conn);
    home.restart();
    assert!(session(&home, &sessions[0])["several"].is_null());
    assert!(session(&home, &sessions[1])["several"].is_object());

    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch("ALTER TABLE sessions DROP COLUMN several")
        .unwrap();
    drop(conn);
    home.restart();
    for id in &sessions {
        assert!(session(&home, id)["several"].is_null());
    }
    let more = begin(&home, "hello", 2);
    assert!(session(&home, &more[1])["several"].is_object());
    // One that an older server made is like any other.
    let alone = home.start_more(task("hello")).await.id.clone();
    assert_eq!(keep(&home, &alone).status, 409);
}
