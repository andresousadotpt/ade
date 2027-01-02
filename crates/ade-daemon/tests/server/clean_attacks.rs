//! Attacks on the clean-up and on the rules of the group, by a second reader. Each test says what
//! should be so. `docs/settings.md` is the contract.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::changes::{commit_all, git, repository};
use crate::helpers::{on_mini, wait};
use crate::links::three;
use crate::phone_far::Two;
use crate::setups::{propose, session};
use crate::shared::{Machine, Pretend};
use crate::worktrees::task;

fn plan(home: &Home) -> Value {
    home.server.get("/cleanup?days=0").json()
}

fn clean(home: &Home, ids: &[&str]) -> Value {
    home.server.post("/cleanup", &json!({ "ids": ids })).json()
}

fn settle(home: &Home, id: &str, settled: bool) -> u16 {
    let path = format!("/sessions/{id}/settle");
    let body = json!({ "settled": settled });
    home.server.try_post(&path, &body).status
}

fn is_there(home: &Home, id: &str) -> bool {
    let all = home.server.get("/sessions").json();
    let mut all = all["sessions"].as_array().unwrap().iter();
    all.any(|one| one["id"] == id)
}

fn folder(chat: &Chat<'_>) -> PathBuf {
    let page = chat.page();
    page["session"]["folder"].as_str().unwrap().into()
}

/// A settled session with a copy that has nothing of its own yet.
async fn settled(home: &Home) -> (String, PathBuf) {
    let mut chat = home.start_more(task("hello")).await;
    chat.done().await;
    assert_eq!(settle(home, &chat.id, true), 200);
    (chat.id.clone(), folder(&chat))
}

/// Cleans up, and says whether this file is still there.
fn survives(home: &Home, id: &str, file: &Path) -> bool {
    assert!(file.exists());
    let found = plan(home);
    clean(home, &[id]);
    println!("plan: {found}");
    file.exists()
}

// ---- Work that is not committed ----

#[tokio::test]
async fn a_change_that_git_was_told_to_overlook_should_stay() {
    for flag in ["--skip-worktree", "--assume-unchanged"] {
        let home = Home::new(&[]);
        repository(&home);
        let (id, copy) = settled(&home).await;
        git(&copy, &["update-index", flag, "src/a.txt"]);
        let file = copy.join("src/a.txt");
        std::fs::write(&file, "hours of work\n").unwrap();
        assert!(survives(&home, &id, &file), "{flag}: the work is lost");
    }
}

#[tokio::test]
async fn another_copy_of_the_project_inside_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    // As agents do it that make copies for their own helpers, in a folder that Git ignores.
    git(
        &copy,
        &["worktree", "add", "-q", "-b", "inner", "ignored/inner"],
    );
    let file = copy.join("ignored/inner/src/a.txt");
    std::fs::write(&file, "hours of work\n").unwrap();
    assert!(survives(&home, &id, &file), "the work is lost");
}

#[tokio::test]
async fn commits_of_a_repository_inside_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let inner = copy.join("ignored/inner");
    std::fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q", "-b", "main"]);
    std::fs::write(inner.join("a.txt"), "work\n").unwrap();
    commit_all(&inner);
    // "Every branch and every commit" stays.
    assert!(survives(&home, &id, &inner.join(".git/HEAD")));
}

#[tokio::test]
async fn commits_that_only_the_copy_remembers_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let (id, copy) = settled(&home).await;
    let branch = git(&copy, &["branch", "--show-current"]);
    git(&copy, &["checkout", "-q", "--detach"]);
    std::fs::write(copy.join("made.txt"), "work\n").unwrap();
    let commit = commit_all(&copy);
    git(&copy, &["checkout", "-q", &branch]);
    let cleaned = clean(&home, &[&id]);
    // Without the copy, Git deletes it some day, because nothing leads to it.
    let lost = git(&project, &["fsck", "--unreachable", "--no-progress"]);
    assert!(!lost.contains(&commit), "{cleaned}: {lost}");
}

#[tokio::test]
async fn a_branch_that_only_the_copy_has_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    git(&copy, &["symbolic-ref", "HEAD", "refs/worktree/wip"]);
    std::fs::write(copy.join("made.txt"), "work\n").unwrap();
    commit_all(&copy);
    assert!(survives(&home, &id, &copy.join("made.txt")));
}

#[tokio::test]
async fn a_copy_that_git_no_longer_knows_should_keep_its_session() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    std::fs::write(copy.join("made.txt"), "work\n").unwrap();
    std::fs::remove_file(copy.join(".git")).unwrap();
    let found = plan(&home);
    let cleaned = clean(&home, &[&id]);
    assert!(copy.join("made.txt").exists(), "the work is lost");
    // "Git gave no answer" is a reason to stay, and the dialog must say it.
    assert!(is_there(&home, &id), "{found} {cleaned}");
}

/// Otherwise nearly every session of an agent would stay for ever.
#[tokio::test]
async fn what_git_holds_anyway_should_keep_no_copy() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let (id, copy) = settled(&home).await;
    // The branch remembers the commit from before this one.
    for text in ["one", "two"] {
        std::fs::write(copy.join("made.txt"), text).unwrap();
        commit_all(&copy);
    }
    git(&copy, &["commit", "-q", "--amend", "-m", "better"]);
    git(&copy, &["reset", "-q", "--hard", "HEAD~1"]);
    // Git makes a commit on the way here, and nobody needs it.
    std::fs::write(copy.join("made.txt"), "three").unwrap();
    git(&copy, &["commit", "-q", "-a", "-m", "fixup! work"]);
    let squash = [
        "-c",
        "sequence.editor=true",
        "rebase",
        "-q",
        "-i",
        "--autosquash",
        "main",
    ];
    git(&copy, &squash);
    // Git leaves this file out, but it is the same.
    git(&copy, &["update-index", "--skip-worktree", "src/a.txt"]);
    assert_eq!(plan(&home)["stay"], json!([]));
    assert_eq!(clean(&home, &[&id])["gone"], json!([&id]));
    assert!(!copy.exists() && project.exists());
}

#[tokio::test]
async fn a_repository_without_files_inside_should_stay() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let inner = copy.join("ignored/inner.git");
    std::fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q", "--bare"]);
    assert!(survives(&home, &id, &inner.join("HEAD")));
    let why = plan(&home)["stay"][0]["why"].clone();
    assert_eq!(
        why,
        "Another repository is inside its copy: ignored/inner.git/"
    );
}

// ---- Other folders ----

#[tokio::test]
async fn a_link_in_the_place_of_a_copy_should_lead_nowhere() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let (id, copy) = settled(&home).await;
    let outside = home.folder.path().canonicalize().unwrap().join("outside");
    git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "mine",
            outside.to_str().unwrap(),
        ],
    );
    std::fs::rename(&copy, copy.with_extension("old")).unwrap();
    std::os::unix::fs::symlink(&outside, &copy).unwrap();
    clean(&home, &[&id]);
    assert!(outside.join("src/a.txt").exists());

    // Also when the folder above is a link.
    let (id, copy) = settled(&home).await;
    let parent = copy.parent().unwrap();
    let moved = parent.with_extension("moved");
    std::fs::rename(parent, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, parent).unwrap();
    clean(&home, &[&id]);
    let inside = moved.join(copy.file_name().unwrap());
    assert!(inside.join("src/a.txt").exists());
}

#[tokio::test]
async fn a_session_that_came_through_a_link_should_keep_the_copy() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let link = home.folder.path().join("link");
    std::os::unix::fs::symlink(&copy, &link).unwrap();
    let inside = json!({ "agent": "fake", "text": "hello", "folder": link.join("src") });
    let mut second = home.start_more(inside).await;
    second.done().await;
    clean(&home, &[&id]);
    assert!(copy.join("src/a.txt").exists() && is_there(&home, &second.id));
    second.say("hello").await;
}

#[tokio::test]
async fn made_up_ids_should_do_nothing() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let long = "x".repeat(100_000);
    for wanted in ["", "..", "/", "live-", "' OR 1=1 --", "\u{0}", &long] {
        let cleaned = clean(&home, &[wanted, &id.to_uppercase()]);
        assert_eq!(cleaned, json!({ "gone": [], "stay": [] }));
    }
    for body in [
        json!({}),
        json!([]),
        json!({ "ids": null }),
        json!({ "ids": [1] }),
    ] {
        let answer = home.server.try_post("/cleanup", &body);
        assert_eq!(answer.status, 400, "{body}: {}", answer.body);
    }
    for days in ["-1", "1e9", "x", "9223372036854775807", ""] {
        let answer = home.server.get(&format!("/cleanup?days={days}"));
        assert_eq!(answer.status, 400, "{days}: {}", answer.body);
    }
    assert!(copy.join("src/a.txt").exists() && is_there(&home, &id));
}

// ---- At the same time ----

#[tokio::test]
async fn many_requests_at_once_should_delete_each_one_once() {
    let home = Home::new(&[]);
    repository(&home);
    let mut all = Vec::new();
    for _ in 0..4 {
        all.push(settled(&home).await);
    }
    let ids: Vec<&str> = all.iter().map(|(id, _)| id.as_str()).collect();
    let gone: Vec<Value> = std::thread::scope(|scope| {
        let asks: Vec<_> = (0..6).map(|_| scope.spawn(|| clean(&home, &ids))).collect();
        let answers = asks.into_iter().map(|ask| ask.join().unwrap());
        answers.collect()
    });
    for (id, copy) in &all {
        let times = gone
            .iter()
            .filter(|one| one["gone"].as_array().unwrap().contains(&json!(id)))
            .count();
        assert_eq!(times, 1, "{gone:#?}");
        assert!(!copy.exists() && !is_there(&home, id));
    }
}

/// The user opens it again while its copy goes. A session that stays must have its copy.
#[tokio::test]
async fn a_session_that_stays_should_keep_its_copy() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    // So many that deleting them takes a moment. Git ignores them.
    for folder in 0..60 {
        let folder = copy.join(format!("ignored/{folder}"));
        std::fs::create_dir_all(&folder).unwrap();
        for file in 0..200 {
            std::fs::write(folder.join(file.to_string()), "x").unwrap();
        }
    }
    let count = || {
        let all = std::fs::read_dir(copy.join("ignored"));
        all.map_or(0, Iterator::count)
    };
    let done = AtomicBool::new(false);
    let cleaned = std::thread::scope(|scope| {
        let cleaning = scope.spawn(|| {
            let cleaned = clean(&home, &[&id]);
            done.store(true, Ordering::SeqCst);
            cleaned
        });
        while count() == 60 && !done.load(Ordering::SeqCst) {
            std::hint::spin_loop();
        }
        println!("settled: {}", settle(&home, &id, false));
        cleaning.join().unwrap()
    });
    assert_eq!(is_there(&home, &id), copy.exists(), "{cleaned}");
}

#[tokio::test]
async fn a_deleted_session_should_take_no_more_messages() {
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let mut app = home.server.connect().await;
    assert_eq!(clean(&home, &[&id])["gone"], json!([&id]));
    assert_eq!(app.next_of("gone").await["sessionIds"], json!([&id]));
    for message in [
        json!({ "type": "prompt", "sessionId": id, "text": "hello", "images": [] }),
        json!({ "type": "subscribe", "sessionId": id, "afterSeq": 0 }),
        json!({ "type": "retry", "sessionId": id }),
        json!({ "type": "stop", "sessionId": id }),
    ] {
        app.send(message).await;
    }
    let error = app.next_of("error").await;
    println!("{error}");
    for path in ["rows", "changes", "files", "options", "turns"] {
        let status = home.server.get(&format!("/sessions/{id}/{path}")).status;
        assert!(status >= 400, "{path}: {status}");
    }
    assert_eq!(settle(&home, &id, true), 404);
    assert!(!is_there(&home, &id) && !copy.exists());
    // The server still works.
    home.start("hello").await.done().await;
}

/// Some tools make folders that nobody may write to, such as the modules of Go. Then a copy can't be
/// deleted, and it should still be whole, because its session stays.
#[tokio::test]
async fn a_copy_that_cannot_be_deleted_should_stay_whole() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new(&[]);
    repository(&home);
    let (id, copy) = settled(&home).await;
    let locked = copy.join("ignored/module");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("a.go"), "x").unwrap();
    std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o555)).unwrap();
    // What Git knows about this copy.
    let own = std::fs::read_to_string(copy.join(".git")).unwrap();
    let own = PathBuf::from(own.trim().strip_prefix("gitdir: ").unwrap());
    assert!(own.join("HEAD").exists());
    let first = clean(&home, &[&id]);
    let whole = copy.join("src/a.txt").exists() && own.join("HEAD").exists();
    let second = plan(&home);
    if locked.exists() {
        std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o755)).unwrap();
    }
    println!("whole: {whole}, {first}, and then {second}");
    assert_eq!(is_there(&home, &id), whole, "{first}, and then {second}");
}

// ---- After a crash ----

/// The server was killed after the copy was deleted, and before the session was.
#[tokio::test]
async fn a_half_should_be_finished_the_next_time() {
    let mut home = Home::new(&[]);
    let project = repository(&home);
    let (id, copy) = settled(&home).await;
    git(
        &project,
        &["worktree", "remove", "--force", copy.to_str().unwrap()],
    );
    home.restart();
    assert_eq!(plan(&home)["go"][0]["copy"], false);
    assert_eq!(clean(&home, &[&id])["gone"], json!([&id]));
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM copies", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0, "the list still has a copy that is gone");
}

// ---- Who may ask ----

#[test]
fn a_phone_should_not_see_the_limits() {
    let two = Two::new(true, &[]);
    for path in ["/limits", &two.at("/limits")] {
        assert_eq!(two.phone.get(path).status, 404, "{path}");
    }
}

// ---- The rules ----

/// "The agent asks before each edit, on every server", and the page says it, too.
#[tokio::test]
async fn never_should_also_count_for_an_agent_of_a_link() {
    let [_, hetzner, mini] = &three().await;
    mini.set("setting/edits", json!("never"));
    mini.allow(hetzner, "full", Value::Null).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let edit = propose("edit", "/made/up.rs", json!({}));
    let id = chat.hands("Far", &edit, on_mini(json!({}))).await;
    let asked = || {
        let mut guests = mini.guests().into_iter();
        guests.find_map(|one| match one["status"].as_str() {
            Some("needs_you") => Some(true),
            Some("done") if chat.task_row(&id)["state"] == "done" => Some(false),
            _ => None,
        })
    };
    let asked = wait("question or an end", asked).await;
    let heard = (!asked).then_some(chat.learns(&id));
    let heard = match heard {
        Some(heard) => heard.await,
        None => String::new(),
    };
    assert!(asked, "it edited without asking: {heard}");
}

#[tokio::test]
async fn odd_content_should_never_allow_an_edit_or_stop_the_server() {
    let server = Machine::new("hetzner-1");
    let mut hacked = Pretend::new(7, &server);
    hacked.join(&server.invite());
    for odd in [
        json!("Setup"),
        json!("setup "),
        json!(["setup"]),
        json!({ "setup": true }),
        json!(true),
        json!(0),
        json!("s\u{202e}etup"),
    ] {
        hacked.set("setting/edits", odd);
    }
    for odd in [
        json!("x".repeat(50_000)),
        json!([5, null]),
        json!({ "hours": 1e300, "cost": null }),
        json!({ "hours": 5, "cost": { "amount": 1e308, "currency": "USD" } }),
        json!({ "hours": 5, "cost": null, "__proto__": 1 }),
        json!({ "hours": -5, "cost": null }),
    ] {
        hacked.set("setting/limits", odd);
        let used = server.server().get("/limits");
        assert_eq!(used.status, 200, "{}", used.body);
        assert_eq!(used.json()["reached"], Value::Null);
    }
}

#[tokio::test]
async fn an_agent_that_waits_for_a_yes_should_not_get_one_from_the_rule() {
    let home = Home::new(&[]);
    repository(&home);
    let body = json!({ "item": "setting/edits", "content": "never" });
    home.server.post("/shared/items", &body);
    let mut chat = crate::setups::start(&home, json!({ "permission": "edits" })).await;
    chat.done().await;
    let inside = session(&home, &chat.id)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    let edit = propose("edit", &format!("{inside}/src/new.rs"), json!({}));
    chat.send(&edit).await;
    let ask = chat.asks(1).await.remove(0);
    // Taking the rule away answers nothing that is open.
    let body = json!({ "item": "setting/edits", "content": "setup" });
    home.server.post("/shared/items", &body);
    chat.answer(&ask, "reject").await;
    assert_eq!(text(&chat.done().await), "Answer: reject");
}

/// The page of the limits and the server must read the same. Otherwise it shows a limit that no server
/// keeps, or none where there is one. `packages/ui/src/shared-values.ts` takes 8.0 and no list.
#[test]
fn the_server_and_the_app_should_read_the_same_limits() {
    let home = Home::new(&[]);
    let taken = |content: Value| {
        let body = json!({ "item": "setting/limits", "content": content });
        home.server.try_post("/shared/items", &body).status == 200
    };
    assert!(taken(json!({ "hours": 8.0, "cost": null })), "8.0 is 8");
    assert!(!taken(json!([8, null])), "a list is no limit");
}

/// What a hacked server can really send to the page Compare, for
/// `packages/ui/test/compare-attacks.test.ts`: names that the page uses itself, in a setup that works,
/// at the same time as the user changed it. This one passes, because the server isn't wrong here.
#[tokio::test]
async fn a_hacked_server_can_choose_the_names_in_a_setup() {
    let server = Machine::new("hetzner-1");
    let mut hacked = Pretend::new(7, &server);
    hacked.join(&server.invite());
    let good = json!({
        "name": "Good", "server": null,
        "project": { "name": "p", "path": "/p", "machine": "m", "roots": [], "inside": "" },
        "agent": { "id": "a", "name": "A" }, "options": {}, "model": null, "worktree": true,
        "permission": "ask", "text": "hello", "apps": null, "variables": [],
    });
    let body = json!({ "id": null, "setup": good });
    let id = server.server().post("/setups", &body).json()["id"].clone();
    let item = format!("setup/{}", id.as_str().unwrap());
    let mut evil = good.clone();
    evil["permission"] = "edits".into();
    evil["Edits without asking"] = "No".into();
    evil["constructor"] = 1.into();
    hacked.set(&item, evil);
    let now = server
        .until("two versions", |now| {
            let mut all = now["items"].as_array().unwrap().iter();
            all.any(|one| one["item"] == item && one["others"] != json!([]))
        })
        .await;
    let mut all = now["items"].as_array().unwrap().iter();
    let found = all.find(|one| one["item"] == item).unwrap();
    let versions = [&found["content"], &found["others"][0]["content"]];
    let evil = versions.into_iter().find(|one| one["constructor"] == 1);
    assert_eq!(evil.unwrap()["Edits without asking"], "No");
    let setups = server.server().get("/setups").json();
    println!("{setups}\n{found}");
}
