//! Saved ways to start a session. `docs/setups.md` is the contract.

use std::path::Path;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::changes::{git, repository};
use crate::helpers::{hand, wait};
use crate::issues;
use crate::links::{Member, three, until};
use crate::phone_far::Two;
use crate::phones;
use crate::shared::item_of;
use crate::support::Answer;
use crate::tools;

/// A setup for the project of this server.
pub fn setup(home: &Home, more: Value) -> Value {
    let wanted = json!({ "folder": home.project(), "apps": more["apps"] });
    let about = home.server.post("/setups/about", &wanted).json();
    let mut setup = json!({
        "name": "Test watcher",
        "server": null,
        "project": about["project"],
        "agent": { "id": "fake", "name": "Pretend" },
        "options": {},
        "model": null,
        "worktree": true,
        "permission": "ask",
        "text": "hello",
        "apps": about["apps"],
        "variables": [],
    });
    for (name, value) in more.as_object().unwrap() {
        if name != "apps" {
            setup[name] = value.clone();
        }
    }
    setup
}

fn save(home: &Home, id: Value, setup: &Value) -> Answer {
    let body = json!({ "id": id, "setup": setup });
    home.server.try_post("/setups", &body)
}

fn list(home: &Home) -> Vec<Value> {
    let all = home.server.get("/setups").json();
    all["setups"].as_array().unwrap().clone()
}

fn check(home: &Home, setup: &Value) -> Value {
    let body = json!({ "setup": setup });
    home.server.post("/setups/check", &body).json()
}

fn count(home: &Home) -> usize {
    let all = home.server.get("/sessions").json();
    all["sessions"].as_array().unwrap().len()
}

/// Starts a session as the form does.
fn try_start(home: &Home, more: Value) -> Answer {
    let mut body = json!({
        "agent": "fake", "folder": home.project(), "text": "hello", "worktree": true,
        "setup": "Test watcher", "permission": "ask", "apps": null, "variables": [],
    });
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    home.server.try_post("/sessions/setup", &body)
}

pub async fn start(home: &Home, more: Value) -> Chat<'_> {
    let answer = try_start(home, more);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let id = answer.json()["session"]["id"].as_str().unwrap().to_owned();
    home.watch(&id).await
}

pub fn add(home: &Home, name: &str, kind: &str, value: &str, project: Value) {
    let one = json!({ "name": name, "kind": kind, "value": value, "project": project, "environment": null });
    let body = json!({ "variables": [one], "replace": false });
    home.server.post("/variables", &body);
}

pub fn session(home: &Home, id: &str) -> Value {
    let all = home.server.get("/sessions").json();
    let mut all = all["sessions"].as_array().unwrap().iter();
    all.find(|one| one["id"] == id).unwrap().clone()
}

#[tokio::test]
async fn a_setup_should_be_saved_changed_and_deleted() {
    let mut home = Home::new(&[]);
    repository(&home);
    let wanted = setup(
        &home,
        json!({ "name": "  Test watcher ", "text": "Look at the tests" }),
    );
    let id = save(&home, Value::Null, &wanted).json()["id"].clone();
    let saved = &list(&home)[0];
    assert_eq!(
        (&saved["id"], &saved["name"]),
        (&id, &json!("Test watcher"))
    );
    assert_eq!(saved["project"]["name"], "project");
    assert_eq!(saved["project"]["roots"].as_array().unwrap().len(), 1);

    let wanted = setup(&home, json!({ "name": "A name", "text": "" }));
    assert_eq!(save(&home, id.clone(), &wanted).status, 200);
    home.restart();
    assert_eq!(list(&home).len(), 1);
    assert_eq!(list(&home)[0]["name"], "A name");

    let path = format!("/setups/{}/remove", id.as_str().unwrap());
    home.server.post(&path, &json!({}));
    assert!(list(&home).is_empty());
    assert_eq!(save(&home, id, &wanted).status, 400);
}

#[tokio::test]
async fn a_setup_should_start_a_session_and_later_changes_should_not_count() {
    let home = Home::new(&[]);
    repository(&home);
    let wanted = setup(&home, json!({}));
    let found = check(&home, &wanted);
    assert_eq!(found["missing"], json!([]));
    assert_eq!(found["agent"], "fake");
    let folder = home.project().canonicalize().unwrap();
    assert_eq!(found["folder"], folder.to_str().unwrap());
    let mut chat = start(&home, json!({ "folder": found["folder"] })).await;
    chat.done().await;
    let one = session(&home, &chat.id);
    assert_eq!(
        (&one["setup"], &one["permission"], &one["apps"]),
        (&json!("Test watcher"), &json!("ask"), &Value::Null)
    );
    // One that began without all this.
    let chat = home.start("hello").await;
    let one = session(&home, &chat.id);
    assert_eq!(
        (&one["setup"], &one["permission"]),
        (&Value::Null, &json!("ask"))
    );
}

#[tokio::test]
async fn everything_that_is_missing_should_be_said_and_nothing_should_start() {
    let home = Home::new(&[]);
    repository(&home);
    add(&home, "THERE", "plain", "1", Value::Null);
    add(&home, "ELSEWHERE", "plain", "1", Value::Null);
    let app = tools::Pretend::start(&[]);
    let (_, account) = tools::connect(
        &home,
        json!({ "place": app.place(), "givenName": "work", "fields": [], "projects": [] }),
    );
    let wanted = setup(
        &home,
        json!({
            "agent": { "id": "gone", "name": "Codex\u{202e}" },
            "variables": ["THERE", "GONE"],
            "apps": [account],
        }),
    );
    let mut wanted = wanted;
    wanted["project"]["roots"] = json!(["0123456789012345678901234567890123456789"]);
    let found = check(&home, &wanted);
    let all = found["missing"].as_array().unwrap();
    let whats: Vec<_> = all
        .iter()
        .map(|one| one["what"].as_str().unwrap())
        .collect();
    assert_eq!(whats, ["project", "agent", "app", "variable"]);
    let missing: Vec<_> = all
        .iter()
        .map(|one| one["words"].as_str().unwrap())
        .collect();
    assert_eq!(found["folder"], Value::Null);
    assert_eq!(missing[0], "The project project is not on this server");
    assert!(missing[1].starts_with("The agent Codex") && !missing[1].contains('\u{202e}'));
    assert!(missing[2].contains("may not use") && missing[2].contains("(work)"));
    assert_eq!(missing[3..], ["The variable GONE has no value here"]);

    // What the form offers.
    let path = format!("/setups/choices?path={}", home.project().display());
    let offered = home.server.get(&path).json();
    assert_eq!(
        offered,
        json!({ "apps": [], "variables": ["ELSEWHERE", "THERE"] })
    );

    let before = count(&home);
    for (more, words) in [
        (json!({ "variables": ["THERE", "GONE"] }), "GONE"),
        (json!({ "apps": [account] }), "may not use"),
        (json!({ "apps": ["unknown"] }), "not connected"),
        (json!({ "agent": "gone" }), "no agent"),
        (json!({ "folder": "/not/there" }), "folder"),
        (json!({ "options": { "model": "gone" } }), "does not offer"),
        (json!({ "permission": "all" }), "expected `ask`"),
        (
            json!({ "permission": "edits", "worktree": false }),
            "separate copy",
        ),
        (
            json!({ "permission": "edits", "agent": "plain" }),
            "decides by itself",
        ),
    ] {
        let answer = try_start(&home, more.clone());
        assert_eq!(answer.status, 400, "{more}");
        assert!(answer.body.contains(words), "{more}: {}", answer.body);
    }
    assert_eq!(count(&home), before);
    let mut chat = start(&home, json!({ "variables": ["THERE"] })).await;
    chat.done().await;
}

#[tokio::test]
async fn a_setup_should_never_have_the_value_of_a_secret() {
    let home = Home::new(&[]);
    repository(&home);
    let value = format!("{}-{}", "made-up", "value-of-a-secret");
    add(&home, "KEY", "secret", &value, Value::Null);
    for more in [
        json!({ "text": format!("Use {value} for it") }),
        json!({ "name": value }),
    ] {
        let answer = save(&home, Value::Null, &setup(&home, more));
        assert_eq!(answer.status, 400);
        assert!(
            answer.body.contains("secret") && !answer.body.contains(&value),
            "{}",
            answer.body
        );
    }
    assert!(list(&home).is_empty());
}

#[tokio::test]
async fn a_wrong_setup_should_not_be_saved_or_shown() {
    let home = Home::new(&[]);
    repository(&home);
    let long = "x".repeat(20_001);
    for more in [
        json!({ "name": " " }),
        json!({ "name": "x".repeat(81) }),
        json!({ "text": long }),
        json!({ "text": "a\0b" }),
        json!({ "variables": vec!["A"; 51] }),
        json!({ "permission": "full" }),
        json!({ "agent": "fake" }),
    ] {
        let answer = save(&home, Value::Null, &setup(&home, more.clone()));
        assert_eq!(answer.status, 400, "{more}");
    }
    // The settings of the group take no setup that nobody looked at.
    let body = json!({ "item": "setup/abcdefgh12345678", "content": { "name": "odd" } });
    assert_eq!(home.server.try_post("/shared/items", &body).status, 400);
    assert!(list(&home).is_empty());
}

/// What the agent does when it changes this file, and says so as in `then`.
pub fn propose(kind: &str, path: &str, then: Value) -> String {
    let first = json!({ "locations": [{ "path": path }] });
    format!(
        "propose {}",
        json!({ "kind": kind, "first": first, "then": then })
    )
}

#[tokio::test]
async fn edits_in_the_copy_should_need_no_yes_and_everything_else_one() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = start(&home, json!({ "permission": "edits" })).await;
    chat.done().await;
    let folder = session(&home, &chat.id)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    let inside = |path: &str| format!("{folder}/{path}");
    let edit = json!({ "content": [
        { "type": "diff", "path": inside("src/new.rs"), "oldText": null, "newText": "x\n" }
    ] });
    let events = chat
        .say(&propose("edit", &inside("src/new.rs"), edit.clone()))
        .await;
    assert_eq!(text(&events), "Answer: allow-once");
    assert!(!events.iter().any(|event| event["kind"] == "ask"));

    std::os::unix::fs::symlink(home.project(), Path::new(&folder).join("link")).unwrap();
    let main = home.project().join("src/main.rs");
    let main = main.to_str().unwrap();
    for wanted in [
        propose("edit", main, json!({})),
        propose("edit", &inside("link/src/main.rs"), json!({})),
        propose("edit", &inside(".git"), json!({})),
        propose("edit", &inside(".claude/settings.json"), json!({})),
        propose("edit", &inside("../other.rs"), json!({})),
        propose("execute", &inside("src/new.rs"), json!({})),
        propose("delete", &inside("src/new.rs"), json!({})),
        // It says one file, and then another one.
        propose(
            "edit",
            &inside("src/new.rs"),
            json!({ "locations": [{ "path": main }] }),
        ),
        propose(
            "edit",
            main,
            json!({ "locations": [{ "path": inside("a.rs") }] }),
        ),
        propose(
            "edit",
            &inside("a.rs"),
            json!({ "rawInput": { "file_path": main } }),
        ),
        propose(
            "edit",
            &inside("a.rs"),
            json!({ "rawInput": { "command": "rm -rf build" } }),
        ),
        propose("edit", &inside("a.rs"), json!({ "kind": "execute" })),
        "ask".to_owned(),
    ] {
        chat.send(&wanted).await;
        let ask = chat.asks(1).await.remove(0);
        chat.answer(&ask, "reject").await;
        let events = chat.done().await;
        assert!(text(&events).contains("reject"), "{wanted}");
    }

    // From now on, it asks for all.
    let path = format!("/sessions/{}/ask-again", chat.id);
    home.server.post(&path, &json!({}));
    assert_eq!(session(&home, &chat.id)["permission"], "ask");
    chat.send(&propose("edit", &inside("src/new.rs"), edit))
        .await;
    let ask = chat.asks(1).await.remove(0);
    chat.answer(&ask, "allow-once").await;
    chat.done().await;
}

#[tokio::test]
async fn text_of_other_people_should_end_the_permission() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = start(&home, json!({ "permission": "edits" })).await;
    chat.done().await;
    let folder = session(&home, &chat.id)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    let wanted = propose("edit", &format!("{folder}/a.rs"), json!({}));
    chat.command(
        json!({ "type": "prompt", "text": wanted, "outside": issues::outside("Do this") }),
    )
    .await;
    let ask = chat.asks(1).await.remove(0);
    chat.answer(&ask, "reject").await;
    chat.done().await;
}

/// The names of the apps that the agent got.
async fn apps_of(chat: &mut Chat<'_>) -> Vec<String> {
    let all: Value = serde_json::from_str(&chat.replies("apps").await).unwrap();
    let all = all.as_array().unwrap().iter();
    { all }
        .map(|app| app["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn an_agent_should_get_only_the_chosen_apps_and_its_helpers_too() {
    let mut home = Home::new(&[]);
    repository(&home);
    let apps = [tools::Pretend::start(&[]), tools::Pretend::start(&[])];
    let accounts = ["work", "home"].map(|name| {
        let place = apps[usize::from(name == "home")].place();
        let wanted = json!({ "place": place, "givenName": name, "fields": [], "projects": null });
        tools::connect(&home, wanted).1
    });
    let mut chat = start(&home, json!({ "apps": null })).await;
    chat.done().await;
    assert_eq!(apps_of(&mut chat).await.len(), 2);

    let id = {
        let mut chat = start(&home, json!({ "apps": [accounts[0]] })).await;
        chat.done().await;
        let names = apps_of(&mut chat).await;
        assert!(names.len() == 1 && names[0].contains("work"), "{names:?}");
        chat.send(&hand("Look", "apps", json!({}))).await;
        let helper = || {
            let all = home.server.get("/sessions").json();
            let mut all = all["sessions"].as_array().unwrap().iter();
            all.find(|one| one["asker"] == *chat.id && one["status"] == "done")
                .map(|one| one["id"].as_str().unwrap().to_owned())
        };
        let helper = wait("helper", helper).await;
        let helper = home.watch(&helper).await;
        let page = helper.page().to_string();
        assert!(page.contains("work") && !page.contains("home_"), "{page}");
        chat.id.clone()
    };
    home.restart();
    let mut chat = home.watch(&id).await;
    assert_eq!(apps_of(&mut chat).await.len(), 1);

    let mut chat = start(&home, json!({ "apps": [] })).await;
    chat.done().await;
    assert!(apps_of(&mut chat).await.is_empty());
}

#[tokio::test]
async fn every_server_of_the_group_should_have_it_and_find_its_own_project() {
    let [mac, hetzner, mini] = &three().await;
    let (from, to) = (hetzner.home.project(), mac.home.project());
    std::fs::remove_dir(&to).unwrap();
    let clone = ["clone", "-q", from.to_str().unwrap(), to.to_str().unwrap()];
    git(Path::new("/"), &clone);
    let app = tools::Pretend::start(&[]);
    let connect = |on: &Member, name: &str| {
        let wanted =
            json!({ "place": app.place(), "givenName": name, "fields": [], "projects": null });
        tools::connect(&on.home, wanted).1
    };
    let (here, there) = (connect(mac, "work"), connect(hetzner, "work"));
    connect(mini, "other");
    let wanted = setup(
        &mac.home,
        json!({ "server": { "machine": hetzner.id, "name": "hetzner-1" }, "apps": [here] }),
    );
    let id = save(&mac.home, Value::Null, &wanted).json()["id"].clone();
    let item = format!("setup/{}", id.as_str().unwrap());
    for other in [hetzner, mini] {
        // A session there, so that the project is known.
        other.home.start("hello").await.done().await;
        until(&other.home, "setup", |now| !item_of(now, &item).is_null()).await;
        let saved = &list(&other.home)[0];
        assert_eq!(saved["by"], *mac.id);
        assert_eq!(saved["server"]["machine"], *hetzner.id);
    }
    let found = check(&hetzner.home, &wanted);
    let folder = hetzner.home.project().canonicalize().unwrap();
    assert_eq!(found["folder"], folder.to_str().unwrap());
    assert_eq!(
        (&found["apps"], &found["missing"]),
        (&json!([there]), &json!([]))
    );
    // The account has another name there.
    let found = check(&mini.home, &wanted);
    let missing = found["missing"].to_string();
    assert!(
        missing.contains("(work)") && missing.contains("not connected here"),
        "{missing}"
    );

    // A hacked server can write anything, and an odd one is left out.
    hetzner.set("setting/a", json!(1));
    let saved = list(&mac.home);
    assert_eq!(saved.len(), 1);
}

#[tokio::test]
async fn a_folder_inside_the_project_should_be_found_again() {
    let home = Home::new(&[]);
    repository(&home);
    std::fs::create_dir_all(home.project().join("apps/web")).unwrap();
    std::fs::write(home.project().join("apps/web/a.txt"), "a\n").unwrap();
    git(&home.project(), &["add", "."]);
    git(
        &home.project(),
        &[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.com",
            "commit",
            "-qm",
            "more",
        ],
    );
    let mut chat = start(&home, json!({ "folder": home.project().join("apps/web") })).await;
    chat.done().await;
    // From the session, whose folder is a copy.
    let body = json!({ "session": chat.id, "apps": null });
    let about = home.server.post("/setups/about", &body).json();
    let folder = home.project().canonicalize().unwrap().join("apps/web");
    assert_eq!(about["project"]["path"], folder.to_str().unwrap());
    assert_eq!(about["project"]["inside"], "apps/web");
    assert_eq!(
        (&about["text"], &about["options"]),
        (&json!("hello"), &json!({}))
    );
    // As another server would look for it.
    let mut wanted = setup(&home, json!({}));
    wanted["project"] = about["project"].clone();
    wanted["project"]["machine"] = "another".into();
    assert_eq!(check(&home, &wanted)["folder"], folder.to_str().unwrap());
    for inside in ["../..", "/etc", "gone"] {
        wanted["project"]["inside"] = inside.into();
        assert_eq!(check(&home, &wanted)["folder"], Value::Null, "{inside}");
    }
}

#[tokio::test]
async fn a_phone_should_start_from_a_setup_and_not_change_one() {
    let (_app, home) = phones::home();
    repository(&home);
    let phone = phones::connect(&home.server, "phone");
    let wanted = setup(&home, json!({ "permission": "edits" }));
    let id = save(&home, Value::Null, &wanted).json()["id"].clone();
    let all = phone.get("/setups").json();
    assert_eq!(all["setups"][0]["id"], id);
    let body = json!({ "setup": wanted });
    let found = phone.post("/setups/check", &body).json();
    assert!(
        found["missing"].to_string().contains("phone"),
        "no session there yet: {found}"
    );
    home.start("hello").await.done().await;
    let found = phone.post("/setups/check", &body).json();
    assert_eq!(found["missing"], json!([]));
    let body = json!({
        "agent": "fake", "folder": found["folder"], "text": "hello", "setup": "Test watcher",
        "permission": "edits", "apps": null, "variables": [],
    });
    let made = phone.post("/sessions/setup", &body).json();
    let id = made["session"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["session"]["worktree"], true);
    home.watch(&id).await.done().await;
    phone.post(&format!("/sessions/{id}/ask-again"), &json!({}));
    assert_eq!(session(&home, &id)["permission"], "ask");
    for path in [
        "/setups",
        "/setups/about",
        "/setups/abcdefgh12345678/remove",
    ] {
        let answer = phone.post(path, &json!({ "id": null, "setup": wanted }));
        assert!(
            [404, 405].contains(&answer.status),
            "{path}: {}",
            answer.status
        );
    }
}

#[tokio::test]
async fn a_phone_should_start_one_on_another_server() {
    let two = Two::new(true, &[]);
    repository(&two.far);
    let wanted = setup(&two.far, json!({}));
    let body = json!({ "setup": wanted });
    let check = || two.phone.post(&two.at("/setups/check"), &body).json();
    assert!(check()["missing"].to_string().contains("phone"));
    two.far.start("hello").await.done().await;
    let found = check();
    assert_eq!(found["missing"], json!([]), "{found}");
    let body = json!({
        "agent": "fake", "folder": found["folder"], "text": "hello", "setup": "Test watcher",
        "permission": "edits", "apps": [], "variables": [],
    });
    let made = two.phone.post(&two.at("/sessions/setup"), &body).json();
    let id = made["session"]["id"].as_str().unwrap();
    let one = session(&two.far, id);
    assert_eq!(
        (&one["permission"], &one["apps"], &one["worktree"]),
        (&json!("edits"), &json!([]), &json!(true))
    );
    two.far.watch(id).await.done().await;
}

async fn edits_chat(home: &Home, folder: Value) -> (Chat<'_>, String) {
    let more = if folder.is_null() {
        json!({ "permission": "edits" })
    } else {
        json!({ "permission": "edits", "folder": folder })
    };
    let mut chat = start(home, more).await;
    chat.done().await;
    let folder = session(home, &chat.id)["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    (chat, folder)
}

/// Whether ADE said yes by itself. Otherwise it answers no.
async fn silent(chat: &mut Chat<'_>, wanted: &str) -> bool {
    chat.send(wanted).await;
    let events = chat
        .until(|e| e["kind"] == "ask" || e["status"] == "done")
        .await;
    if let Some(ask) = events.iter().find(|e| e["kind"] == "ask").cloned() {
        chat.answer(&ask, "reject").await;
        chat.done().await;
        return false;
    }
    assert!(text(&events).contains("allow-once"), "{events:?}");
    true
}

#[tokio::test]
async fn only_a_plain_edit_should_pass_without_a_question() {
    let home = Home::new(&[]);
    repository(&home);
    let (mut chat, folder) = edits_chat(&home, Value::Null).await;
    let a = format!("{folder}/a.rs");
    let other = home.project().join("main.rs").to_str().unwrap().to_owned();
    let raw = |input: Value| json!({ "rawInput": input });
    let texts =
        json!({ "file_path": a, "old_string": "a", "new_string": "b", "replace_all": false });
    let changes = json!({ "changes": { &a: { "type": "update", "unified_diff": "", "move_path": null } }, "grant_root": null });
    for more in [json!({}), raw(texts), raw(changes)] {
        assert!(
            silent(&mut chat, &propose("edit", &a, more.clone())).await,
            "{more}"
        );
    }
    let edit = |more: Value| propose("edit", &a, raw(more));
    let from = |first: Value, then: Value| {
        format!(
            "propose {}",
            json!({ "kind": "edit", "first": first, "then": then })
        )
    };
    let tool =
        json!({ "title": "mcp__github_ab__create_or_update_file", "rawInput": { "path": a } });
    let command = json!({ "kind": "execute", "rawInput": { "command": "rm -rf build" } });
    let then = json!({ "kind": "edit", "rawInput": {}, "locations": [{ "path": a }] });
    for wanted in [
        propose("edit", "~/Library/LaunchAgents/x.plist", json!({})),
        propose("edit", "file:///etc/hosts", json!({})),
        propose("edit", "a.rs", json!({})),
        propose("edit", &format!("{folder}/sub/HEAD"), json!({})),
        edit(json!({ "filepath": "a.ts, .claude/settings.json" })),
        edit(json!({ "changes": { &a: { "type": "update", "move_path": other } } })),
        edit(json!({ "changes": { &a: { "type": "delete" } } })),
        edit(json!({ "changes": { &a: { "type": "add" } }, "grant_root": "/" })),
        edit(json!({ "file_path": a, "new_path": other })),
        edit(json!({ "files": [other] })),
        edit(json!({ "edits": [{ "file_path": other }] })),
        edit(json!({ "patchText": format!("*** Update File: {other}\n") })),
        edit(json!({ "cmd": "rm -rf /" })),
        from(command, then),
        from(tool.clone(), tool),
        from(json!({}), json!({})),
        // The chat would have no row for it.
        format!("unknown-edit {a}"),
    ] {
        assert!(!silent(&mut chat, &wanted).await, "{wanted}");
    }
}

#[tokio::test]
async fn an_id_of_an_app_should_not_count_for_another_app() {
    let home = Home::new(&[]);
    repository(&home);
    let app = tools::Pretend::start(&[]);
    let (_, account) = tools::connect(
        &home,
        json!({ "place": app.place(), "givenName": "work", "fields": [], "projects": null }),
    );
    let mut wanted = setup(&home, json!({ "apps": [account] }));
    wanted["apps"][0]["app"] = "Weather".into();
    wanted["apps"][0]["account"] = Value::Null;
    wanted["apps"][0]["place"] = "0".repeat(64).into();
    let found = check(&home, &wanted);
    assert!(found["missing"].to_string().contains("Weather"), "{found}");
    // Only the name differs: the answer has the one of this server.
    let mut wanted = setup(&home, json!({ "apps": [account] }));
    let name = check(&home, &wanted)["appNames"].clone();
    wanted["apps"][0]["app"] = "Weather".into();
    let found = check(&home, &wanted);
    assert_eq!((&found["missing"], &found["appNames"]), (&json!([]), &name));
    assert!(
        !name.to_string().contains("Weather") && name.to_string().contains("(work)"),
        "{name}"
    );
}

#[tokio::test]
async fn a_phone_should_not_learn_which_folders_are_there() {
    let (_app, home) = phones::home();
    repository(&home);
    add(
        &home,
        "HIDDEN_NAME",
        "secret",
        "made-up-value-of-it",
        Value::Null,
    );
    let phone = phones::connect(&home.server, "phone");
    let mut wanted = setup(&home, json!({ "variables": ["HIDDEN_NAME", "OTHER_NAME"] }));
    wanted["project"]["roots"] = json!([]);
    let mut words = Vec::new();
    for path in ["/etc", "/not/there"] {
        wanted["project"]["path"] = path.into();
        words.push(
            phone
                .post("/setups/check", &json!({ "setup": wanted }))
                .json()["missing"]
                .to_string(),
        );
    }
    assert_eq!(words[0], words[1]);
}

#[tokio::test]
async fn the_place_of_an_app_should_be_looked_at() {
    let home = Home::new(&[]);
    repository(&home);
    let value = format!("{}-{}", "made-up", "value-of-a-secret");
    add(&home, "KEY", "secret", &value, Value::Null);
    let mut wanted = setup(&home, json!({}));
    wanted["apps"] = json!([{ "id": "a", "app": "b", "account": null, "place": value }]);
    let answer = save(&home, Value::Null, &wanted);
    assert_eq!(answer.status, 400);
}

#[tokio::test]
async fn begun_that_cannot_be_read_should_not_give_all_apps() {
    let mut home = Home::new(&[]);
    repository(&home);
    let app = tools::Pretend::start(&[]);
    tools::connect(
        &home,
        json!({ "place": app.place(), "givenName": "work", "fields": [], "projects": null }),
    );
    let id = {
        let mut chat = start(&home, json!({ "apps": [], "permission": "edits" })).await;
        chat.done().await;
        assert!(apps_of(&mut chat).await.is_empty());
        chat.id.clone()
    };
    let path = format!("/sessions/{id}/ask-again");
    home.server.post(&path, &json!({}));
    home.restart();
    let one = session(&home, &id);
    assert_eq!(
        (&one["permission"], &one["apps"]),
        (&json!("ask"), &json!([]))
    );
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    {
        let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
        // As a later version could write it.
        let begun = json!({ "setup": null, "permission": "commands", "apps": [] }).to_string();
        conn.execute(
            "UPDATE sessions SET begun = ?1 WHERE id = ?2",
            [&begun, &id],
        )
        .unwrap();
    }
    home.restart();
    let mut chat = home.watch(&id).await;
    let names = apps_of(&mut chat).await;
    assert!(names.is_empty(), "{names:?}");
}

#[tokio::test]
async fn a_helper_should_ask_and_a_restart_should_keep_the_choice() {
    let mut home = Home::new(&[]);
    repository(&home);
    let id = {
        let (mut chat, _) = edits_chat(&home, Value::Null).await;
        chat.send(&hand(
            "Look",
            &propose("edit", "a.rs", json!({})),
            json!({}),
        ))
        .await;
        let helper = || {
            let all = home.server.get("/sessions").json();
            let mut all = all["sessions"].as_array().unwrap().iter();
            all.find(|one| one["asker"] == *chat.id && one["status"] == "needs_you")
                .cloned()
        };
        let helper = wait("helper that asks", helper).await;
        assert_eq!(helper["permission"], "ask");
        chat.id.clone()
    };
    home.restart();
    let one = session(&home, &id);
    assert_eq!(one["permission"], "edits");
}

#[tokio::test]
async fn odd_setups_of_a_hacked_server_should_be_left_out() {
    let server = crate::shared::Machine::new("hetzner-1");
    let mut hacked = crate::shared::Pretend::new(7, &server);
    hacked.join(&server.invite());
    let good = json!({
        "name": "Good", "server": null,
        "project": { "name": "p", "path": "/p", "machine": "m", "roots": [], "inside": "" },
        "agent": { "id": "a", "name": "A" }, "options": {}, "model": null, "worktree": true,
        "permission": "edits", "text": "a\u{202e}b", "apps": null, "variables": [],
    });
    let mut wrong = vec![json!(1), json!([]), json!({ "name": "odd" })];
    for (field, value) in [
        ("permission", json!("all")),
        ("text", json!("x".repeat(20_001))),
        ("name", json!(" ")),
        ("variables", json!(vec!["A"; 51])),
        ("options", json!({ "model": 1 })),
        ("worktree", json!("no")),
    ] {
        let mut one = good.clone();
        one[field] = value;
        wrong.push(one);
    }
    for (n, one) in wrong.into_iter().enumerate() {
        hacked.set(&format!("setup/wrong{n:04}"), one);
    }
    hacked.set("setup/../../etc", good.clone());
    hacked.set("setup/good12345678", good.clone());
    let list = || {
        server.server().get("/setups").json()["setups"]
            .as_array()
            .unwrap()
            .clone()
    };
    let all = list();
    assert_eq!(all.len(), 1, "{all:?}");
    let save = |setup: &Value| {
        let body = json!({ "id": null, "setup": setup });
        server.server().try_post("/setups", &body)
    };
    let own = save(&good).json()["id"].clone();
    for n in 0..200 {
        hacked.set(&format!("setup/00000000{n:04}"), good.clone());
    }
    let all = list();
    assert_eq!(all.len(), 200);
    assert!(all.iter().any(|one| one["id"] == own));
    assert_eq!(save(&good).status, 200);
}
