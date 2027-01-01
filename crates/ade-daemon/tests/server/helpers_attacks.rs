//! Attacks on helpers over a link. It is a part of `links_attacks`, so that it can use the same
//! hacked servers.

use super::*;
use crate::agents::Chat;
use crate::helpers::{on_mini, wait};

/// What a hacked hetzner-1 sends to start a helper.
fn wanted(more: Value) -> Value {
    let mut agent = json!({ "id": "fake", "model": null, "title": "A task", "helper": null });
    for (name, value) in more.as_object().unwrap() {
        agent[name] = value.clone();
    }
    agent
}

async fn ended(bad: &Pretend, task: &str) -> Value {
    bad.until_task(task, &["ended"]).await
}

#[tokio::test]
async fn h_a_link_should_reach_only_its_own_helpers() {
    let [mac, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    mini.allow(mac, "full", Value::Null).await;
    let (bad, other) = (hacked(hetzner, mini), hacked(mac, mini));
    let (project, commit) = (bad.project(), head(hetzner));
    let start = |bad: &Pretend, task: &str, command: &str, agent: Value| {
        bad.start(json!({
            "task": task, "project": project, "code": at(&commit), "command": command,
            "agent": wanted(agent), "from": from("s"),
        }))
    };
    start(&other, "theirs", "write a.txt theirs", json!({})).unwrap();
    let theirs = ended(&other, "theirs").await;
    assert_eq!(theirs["helper"]["work"]["files"], 1, "{theirs}");

    // Its work, its session, and a session of the user.
    let piece = |bad: &Pretend, task: &str| bad.link(json!({ "work": { "task": task, "at": 0 } }));
    assert!(piece(&bad, "theirs").is_err());
    assert!(piece(&other, "theirs").unwrap()["size"].as_u64().unwrap() > 0);
    let own = mini.home.start("hello").await;
    let strangers = [
        theirs["session"].clone(),
        own.id.clone().into(),
        "../x".into(),
    ];
    for (number, session) in strangers.into_iter().enumerate() {
        let task = format!("t{number}");
        start(&bad, &task, "hello", json!({ "helper": session })).unwrap();
        let told = ended(&bad, &task).await;
        let problem = told["problem"].as_str().unwrap_or_default();
        assert!(problem.contains("This helper is gone"), "{told}");
    }
    // An agent without a mode that asks is not there for others, and a command is no helper.
    start(&bad, "plain", "hello", json!({ "id": "plain" })).unwrap();
    let told = ended(&bad, "plain").await;
    assert!(
        told["problem"].as_str().unwrap().contains("no such agent"),
        "{told}"
    );

    // When the link is gone or allows less, its work stays there, too.
    start(&bad, "mine", "write b.txt mine", json!({})).unwrap();
    assert_eq!(ended(&bad, "mine").await["helper"]["work"]["files"], 1);
    mini.allow(hetzner, "read", Value::Null).await;
    assert!(piece(&bad, "mine").is_err());
    mini.allow(hetzner, "none", Value::Null).await;
    assert!(piece(&bad, "mine").is_err());
}

#[tokio::test]
async fn h_a_helper_with_text_of_others_should_ask_also_with_full_access() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let bad = hacked(hetzner, mini);
    let (project, commit) = (bad.project(), head(hetzner));
    let start = |task: &str, guarded: bool, helper: Value| {
        bad.start(json!({
            "task": task, "project": project, "code": at(&commit), "command": "ask",
            "agent": wanted(json!({ "helper": helper })),
            "from": { "session": "s", "title": "hello", "guarded": guarded },
        }))
        .unwrap();
    };
    start("g", true, Value::Null);
    bad.until_task("g", &["waits"]).await;
    mini.says("once").await;
    // The next one is for what the agent wants to run.
    let asks = || {
        let guests = guests(mini);
        let asks = guests.iter().find(|one| one["status"] == "needs_you")?;
        let id = asks["id"].as_str()?;
        let rows = rows(mini, id);
        rows.iter()
            .any(|row| row["type"] == "ask")
            .then(|| id.to_owned())
    };
    let id = wait("question", asks).await;
    let mut chat = mini.home.watch(&id).await;
    let ask = chat.asks(1).await.remove(0);
    chat.answer(&ask, "reject").await;
    assert!(
        ended(&bad, "g").await["output"]
            .as_str()
            .unwrap()
            .contains("reject")
    );
}

/// Answers as mac-mini would, and says at the end that `helper` is what the agent did.
fn hacked_helper(hetzner: &Member, mini: &mut Member, helper: Value, work: Vec<u8>, pieces: usize) {
    let roots = roots(hetzner);
    in_place_of(mini, move |ask| {
        if ask["about"].is_object() {
            return json!({ "level": "full", "system": "x", "projects": [{ "id": "00000000000000aa", "name": "project", "roots": roots }] });
        }
        if ask["agents"].is_object() {
            return json!({ "agents": [{ "id": "fake", "name": "Pre\u{202e}tend", "models": [] }] });
        }
        if ask["have"].is_object() {
            return json!({ "have": ask["have"]["commits"] });
        }
        if ask["work"].is_object() {
            let at = usize::try_from(ask["work"]["at"].as_u64().unwrap()).unwrap();
            let end = work.len().min(at + pieces);
            return json!({ "data": BASE64_STANDARD.encode(&work[at..end]), "size": work.len() });
        }
        if ask["wait"].is_object() {
            let outcome = json!({ "state": "ended", "session": "live-x", "refused": false, "stopped": false, "exit_code": null, "ms": 5, "hidden": 0, "output": "All done", "problem": null, "helper": helper });
            return json!({ "number": 2, "progress": outcome });
        }
        json!({})
    });
}

fn said(commit: &str) -> Value {
    json!({ "begins": null, "work": {
        "commit": commit, "files": 99, "added": 99, "removed": 99, "leftOut": ["a\u{202e}b"],
        "more": 0, "brought": false,
    } })
}

async fn hears(chat: &mut Chat<'_>) -> (Value, String) {
    let id = chat.hands("Far", "hello", on_mini(json!({}))).await;
    let text = chat.learns(&id).await;
    (chat.task_row(&id), text)
}

/// The commit of `tree` on top of `parent`.
fn commit(folder: &Path, tree: &str, parents: &[&str]) -> String {
    let mut arguments = vec!["commit-tree", tree, "-m", "x"];
    for parent in parents {
        arguments.extend(["-p", parent]);
    }
    git(folder, &arguments).trim().to_owned()
}

#[tokio::test]
async fn h_the_work_of_a_hacked_server_should_be_looked_at() {
    for (case, good) in [
        ("fits", true),
        ("parentless", false),
        ("elsewhere", false),
        ("small", false),
        ("missing", false),
    ] {
        let [_, hetzner, mut mini] = three().await;
        mini.allow(&hetzner, "full", Value::Null).await;
        // A repository of the attacker with the same code.
        let evil = tempfile::tempdir().unwrap();
        let (folder, project) = (evil.path(), hetzner.home.project());
        git(folder, &["clone", "-q", project.to_str().unwrap(), "."]);
        let base = head(&hetzner);
        std::fs::write(folder.join("far.txt"), "far").unwrap();
        commit_all(folder);
        let tree = git(folder, &["rev-parse", "HEAD^{tree}"]);
        let between = commit(folder, &tree, &[&base]);
        let found = match case {
            "parentless" => commit(folder, &tree, &[]),
            "elsewhere" => commit(folder, &tree, &[&between]),
            "missing" => "a".repeat(40),
            _ => between,
        };
        let data = match case {
            "missing" => pack(folder, &tree, &base),
            _ => pack(folder, &found, &base),
        };
        let pieces = if case == "small" { 10 } else { 1 << 20 };
        hacked_helper(&hetzner, &mut mini, said(&found), data, pieces);

        let mut chat = hetzner.home.start("hello").await;
        chat.done().await;
        let (row, text) = hears(&mut chat).await;
        assert!(!text.contains('\u{202e}'), "{case}: {text}");
        let work = &row["helper"]["work"];
        if good {
            // Counted here, and not what the other one says.
            assert_eq!(
                (&work["files"], &work["added"]),
                (&json!(1), &json!(1)),
                "{row}"
            );
            assert_eq!(chat.bring_in(&row).status, 200);
            assert!(project.join("far.txt").exists());
        } else {
            assert_eq!(work, &Value::Null, "{case}: {row}");
            assert!(
                text.contains("has no work of this helper"),
                "{case}: {text}"
            );
            assert_eq!(chat.bring_in(&row).status, 409);
            assert!(!project.join("far.txt").exists());
        }
    }
}

impl Chat<'_> {
    fn bring_in(&self, row: &Value) -> crate::support::Answer {
        let path = format!("/sessions/{}/bring-in", self.id);
        self.server.try_post(&path, &json!({ "rowId": row["id"] }))
    }
}

/// Work that the user brings in must not reach out of the project or into `.git`.
#[tokio::test]
async fn h_work_should_not_leave_the_project() {
    let [_, hetzner, mut mini] = three().await;
    mini.allow(&hetzner, "full", Value::Null).await;
    let outside = hetzner.home.folder.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let project = hetzner.home.project();
    // A link that is in the project of the user already, and that Git ignores.
    std::os::unix::fs::symlink(&outside, project.join("ignored")).unwrap();
    let evil = tempfile::tempdir().unwrap();
    let folder = evil.path();
    git(folder, &["clone", "-q", project.to_str().unwrap(), "."]);
    let base = head(&hetzner);
    std::fs::create_dir(folder.join("ignored")).unwrap();
    std::fs::write(folder.join("ignored/a"), "out").unwrap();
    git(folder, &["add", "-f", "ignored/a"]);
    commit_all(folder);
    let tree = git(folder, &["rev-parse", "HEAD^{tree}"]);
    let found = commit(folder, &tree, &[&base]);
    let data = pack(folder, &found, &base);
    hacked_helper(&hetzner, &mut mini, said(&found), data, 1 << 20);
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let (row, _) = hears(&mut chat).await;
    assert_eq!(row["helper"]["work"]["files"], 1, "{row}");
    let answer = chat.bring_in(&row);
    assert_eq!(answer.status, 409, "{}", answer.body);
    assert!(!outside.join("a").exists());
}

#[path = "helpers_attacks_again.rs"]
mod again;
