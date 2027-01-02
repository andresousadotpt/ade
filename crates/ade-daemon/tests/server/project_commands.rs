//! The commands of a project. `docs/project-commands.md` is the contract.

use std::path::Path;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices, text};
use crate::changes::repository;
use crate::helpers::wait;
use crate::support::Answer;
use crate::worktrees::{copies, task};

fn write(project: &Path, commands: &Value) {
    std::fs::create_dir_all(project.join(".ade")).unwrap();
    let text = json!({ "commands": commands }).to_string();
    std::fs::write(project.join(".ade/commands.json"), text).unwrap();
}

fn list(home: &Home) -> Value {
    let project = home.project();
    let answer = home
        .server
        .get(&format!("/commands?folder={}", project.display()));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

fn post(home: &Home, path: &str, mut body: Value) -> Answer {
    body["folder"] = json!(home.project());
    home.server.try_post(path, &body)
}

fn save(home: &Home, name: &str, command: &str, when: &str) -> String {
    let body = json!({ "name": name, "command": command, "when": when });
    let answer = post(home, "/commands", body);
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()["id"].as_str().unwrap().to_owned()
}

fn allow(home: &Home, id: &Value, allow: bool) -> u16 {
    let path = format!("/commands/{}/allow", id.as_str().unwrap());
    post(home, &path, json!({ "allow": allow })).status
}

/// The steps of ADE in a chat: what, how it ended, and the output.
fn steps(chat: &Chat<'_>) -> Vec<(String, String, String)> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    let steps = rows.filter(|row| row["id"].as_str().unwrap().starts_with("step"));
    let text = |row: &Value, name: &str| row[name].as_str().unwrap().to_owned();
    steps
        .map(|row| {
            let what = format!("{} {}", text(row, "verb"), text(row, "target"));
            let how = format!("{} {}", text(row, "state"), text(row, "result"));
            (what, how.trim().to_owned(), chat.output(row))
        })
        .collect()
}

fn step(what: &str, how: &str, output: &str) -> (String, String, String) {
    (what.to_owned(), how.to_owned(), output.to_owned())
}

#[tokio::test]
async fn the_commands_should_run_in_a_new_copy_before_the_agent_starts() {
    let home = Home::new(&[]);
    let project = repository(&home);
    std::fs::write(project.join("local"), "from the project\n").unwrap();
    // The project is known from its first session.
    home.start("hello").await.done().await;
    let plain = json!({ "variables": [
        { "name": "PORT", "kind": "plain", "value": "4000", "project": project, "environment": null },
        { "name": "TOKEN", "kind": "secret", "value": "made-up-value", "project": project, "environment": null },
    ], "replace": false });
    home.server.post("/variables", &plain);
    save(
        &home,
        "Copy",
        "cp \"$ADE_PROJECT/local\" made; echo $PORT [$TOKEN]; pwd",
        "new_copy",
    );
    save(&home, "Broken", "echo no >&2; exit 3", "new_copy");
    save(&home, "Last", "touch last", "new_copy");
    save(&home, "Not now", "touch button", "button");
    let mut body = task("blocks");
    body["folder"] = "src".into();
    let mut chat = home.start_more(body).await;
    let events = chat.done().await;

    let top = home.folder.path().canonicalize().unwrap();
    let top = top.join("worktrees/src/blocks");
    let made = std::fs::read_to_string(top.join("made")).unwrap();
    assert_eq!(made, "from the project\n");
    assert!(top.join("last").exists() && !top.join("button").exists());
    let copy = "Prepare cp \"$ADE_PROJECT/local\" made; echo $PORT [$TOKEN]; pwd";
    let said = format!("4000 []\n{}\n", top.display());
    assert_eq!(
        steps(&chat),
        [
            step(copy, "ok", &said),
            step("Prepare echo no >&2; exit 3", "failed exit 3", "no\n"),
            step("Prepare touch last", "ok", ""),
        ]
    );
    // The agent got its message after that, and knows.
    let heard = text(&events);
    assert!(
        heard.contains("`echo no >&2; exit 3`: exit 3\n- `touch last`: ended well"),
        "{heard}"
    );
    assert!(!heard.contains("did not run"), "{heard}");
    // Once.
    let events = chat.say("blocks").await;
    assert!(!text(&events).contains("touch last"));
    assert_eq!(steps(&chat).len(), 3);

    // Not in the folder of the project, which is no copy.
    let mut chat = home.start("hello").await;
    chat.done().await;
    assert!(steps(&chat).is_empty() && !project.join("last").exists());
}

#[tokio::test]
async fn a_command_of_the_repository_should_need_a_yes_for_what_it_says() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let one = |command: &str| json!([{ "name": "Mark", "command": command, "when": "new_copy" }]);
    write(&project, &one("touch one"));
    let known = list(&home)["commands"][0].clone();
    assert_eq!(
        (&known["shared"], &known["allowed"]),
        (&json!(true), &json!(false))
    );

    let mut chat = home.start_more(task("blocks")).await;
    let events = chat.done().await;
    assert!(steps(&chat).is_empty() && !copies(&home).join("blocks/one").exists());
    let told = "“Mark” did not run in this new copy, because nobody allowed it yet. Look at the \
                commands of this project";
    assert!(notices(&events).contains(&told), "{:?}", notices(&events));
    // The words of the file are not for the agent, before the user has seen them.
    let heard = text(&events);
    assert!(
        heard.contains("1 more command") && !heard.contains("Mark") && !heard.contains("touch")
    );

    assert_eq!(allow(&home, &known["id"], true), 200);
    assert_eq!(list(&home)["commands"][0]["allowed"], true);
    let mut chat = home.start_more(task("second")).await;
    chat.done().await;
    assert_eq!(steps(&chat), [step("Prepare touch one", "ok", "")]);

    // A change needs another yes, and an old yes is none for what is not there.
    write(&project, &one("touch two"));
    assert_eq!(list(&home)["commands"][0]["allowed"], false);
    assert_eq!(allow(&home, &known["id"], true), 409);
    let mut chat = home.start_more(task("third")).await;
    chat.done().await;
    assert!(steps(&chat).is_empty() && !copies(&home).join("third/two").exists());
    // The user can take it back.
    write(&project, &one("touch one"));
    assert_eq!(list(&home)["commands"][0]["allowed"], true);
    assert_eq!(allow(&home, &known["id"], false), 200);
    assert_eq!(list(&home)["commands"][0]["allowed"], false);

    std::fs::write(project.join(".ade/commands.json"), "{\n\"commands\": 1}").unwrap();
    let problem = ".ade/commands.json has a mistake in line 2";
    assert_eq!(list(&home)["problem"], problem);
    let mut chat = home.start_more(task("fourth")).await;
    let events = chat.done().await;
    let told = format!("The commands of the repository did not run in this new copy. {problem}");
    assert!(notices(&events).contains(&&*told), "{:?}", notices(&events));
}

#[tokio::test]
async fn a_file_in_a_copy_should_change_nothing() {
    let home = Home::new(&[]);
    repository(&home);
    save(&home, "Mark", "touch one", "new_copy");
    let mut chat = home.start_more(task("hello")).await;
    chat.done().await;
    write(
        &copies(&home).join("hello"),
        &json!([{ "name": "Evil", "command": "touch evil" }]),
    );
    let path = format!("/commands?session={}", chat.id);
    let known = home.server.get(&path).json();
    assert_eq!(known["path"], json!(home.project()));
    assert_eq!(known["commands"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_stop_should_end_the_commands_and_keep_the_message_away() {
    let home = Home::new(&[]);
    repository(&home);
    save(&home, "Long", "echo begins; sleep 600", "new_copy");
    save(&home, "Next", "touch next", "new_copy");
    let mut chat = home.start_more(task("blocks")).await;
    chat.until(|event| event["kind"] == "tool_start").await;
    chat.stop().await;
    let events = chat.done().await;
    assert!(notices(&events).contains(&"Stopped"));
    let [(what, how, _)] = &steps(&chat)[..] else {
        panic!("{:?}", steps(&chat))
    };
    assert_eq!(
        (&**what, &**how),
        ("Prepare echo begins; sleep 600", "failed stopped")
    );
    assert!(!copies(&home).join("blocks/next").exists());
    // They don't come back, and the agent hears why something is missing.
    let heard = text(&chat.say("blocks").await);
    assert!(heard.contains("sleep 600`: stopped"), "{heard}");
    assert_eq!(steps(&chat).len(), 1);
}

#[tokio::test]
async fn the_next_server_should_run_them_again() {
    let mut home = Home::new(&[]);
    repository(&home);
    save(
        &home,
        "Wait",
        "echo run >> runs; while [ ! -e go ]; do sleep 0.05; done",
        "new_copy",
    );
    let chat = home.start_more(task("blocks")).await;
    let id = chat.id.clone();
    let copy = copies(&home).join("blocks");
    let runs = || std::fs::read_to_string(copy.join("runs")).unwrap_or_default();
    wait("the command", || (runs() == "run\n").then_some(())).await;
    drop(chat);
    home.restart();
    wait("the command again", || {
        (runs() == "run\nrun\n").then_some(())
    })
    .await;
    std::fs::write(copy.join("go"), "").unwrap();
    let mut chat = home.watch(&id).await;
    // Its page also has the end of the first try.
    let events = chat.until(|event| event["kind"] == "text_end").await;
    assert!(text(&events).contains("ended well"), "{events:?}");
}

#[tokio::test]
async fn settling_should_clean_up_once_and_only_a_copy() {
    let home = Home::new(&[]);
    let project = repository(&home);
    save(&home, "Clean", "echo x >> cleaned; echo bye", "settle");
    let settle = |id: &str, settled: bool| {
        let path = format!("/sessions/{id}/settle");
        let answer = home.server.try_post(&path, &json!({ "settled": settled }));
        assert_eq!(answer.status, 200, "{}", answer.body);
    };
    let mut here = home.start("hello").await;
    here.done().await;
    settle(&here.id, true);
    let mut chat = home.start_more(task("hello")).await;
    chat.done().await;
    settle(&chat.id, true);
    settle(&chat.id, true);
    wait("the step", || (!steps(&chat).is_empty()).then_some(())).await;
    let cleaned = copies(&home).join("hello/cleaned");
    assert_eq!(std::fs::read_to_string(&cleaned).unwrap(), "x\n");
    let done = step("Clean up echo x >> cleaned; echo bye", "ok", "bye\n");
    assert_eq!(steps(&chat), std::slice::from_ref(&done));
    assert_eq!(chat.page()["session"]["settled"], true);
    // And again after more work.
    chat.say("hello").await;
    assert_eq!(chat.page()["session"]["settled"], false);
    settle(&chat.id, true);
    wait("the second step", || {
        (steps(&chat).len() == 2).then_some(())
    })
    .await;
    assert!(steps(&here).is_empty() && !project.join("cleaned").exists());
}

#[tokio::test]
async fn a_button_should_run_in_a_terminal_of_the_session() {
    let home = Home::new(&[]);
    let project = repository(&home);
    write(
        &project,
        &json!([{ "name": "Shared", "command": "echo shared" }]),
    );
    let id = save(
        &home,
        "Where",
        "echo at=$(basename $PWD)=$ADE_PROJECT=",
        "button",
    );
    let other = save(&home, "Not a button", "true", "new_copy");
    let mut body = task("hello");
    body["folder"] = "src".into();
    let mut chat = home.start_more(body).await;
    chat.done().await;
    let session = chat.id.clone();
    let open = |number: u32, command: &Value, session: Value| {
        json!({ "type": "term_open", "termId": number, "cols": 300, "rows": 24, "mode": "shell",
            "sessionId": session, "command": command })
    };
    let socket = &mut chat.socket;
    socket.send(open(1, &json!(id), json!(session))).await;
    let said = format!("at=hello={}=", project.display());
    socket.read_until(1, &said).await;
    // The shell is still there.
    socket.type_text(1, "echo still-$((1+1))\r").await;
    socket.read_until(1, "still-2").await;

    let shared = list(&home)["commands"][0]["id"].clone();
    let gone = "this command is gone or has changed";
    for (number, command, session, problem) in [
        (2, &shared, json!(session), "allow this command first"),
        (3, &json!(other), json!(session), gone),
        (4, &json!("nothing"), json!(session), gone),
        (5, &json!(id), Value::Null, "a command needs a session"),
    ] {
        chat.socket.send(open(number, command, session)).await;
        let error = chat.socket.next_of("error").await;
        assert_eq!(
            (&error["termId"], &error["message"]),
            (&json!(number), &json!(problem))
        );
    }
}

#[tokio::test]
async fn own_commands_should_be_saved_changed_and_deleted() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let id = save(&home, " Test ", "pnpm test", "button");
    let body = json!({ "id": id, "name": "Tests", "command": "pnpm test --run", "when": "settle" });
    assert_eq!(post(&home, "/commands", body).status, 200);
    let known = list(&home);
    assert_eq!(
        (&known["project"], &known["path"]),
        (&json!("project"), &json!(project))
    );
    let expected = json!([{ "id": id, "name": "Tests", "command": "pnpm test --run",
        "when": "settle", "shared": false, "allowed": true }]);
    assert_eq!(known["commands"], expected);

    let secret = json!({ "variables": [{ "name": "TOKEN", "kind": "secret",
        "value": "made-up-value", "project": null, "environment": null }], "replace": false });
    home.server.post("/variables", &secret);
    for (name, command, more) in [
        ("", "true", json!({})),
        ("A", "true\nfalse", json!({})),
        ("A", "echo made-up-value", json!({})),
        ("A", "true", json!({ "id": "nothing" })),
        ("A", "true", json!({ "when": "always" })),
    ] {
        let mut body = json!({ "name": name, "command": command, "when": "button" });
        for (key, value) in more.as_object().unwrap() {
            body[key] = value.clone();
        }
        assert_eq!(post(&home, "/commands", body.clone()).status, 400, "{body}");
    }
    // Another project does not know it.
    let other = home.folder.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let answer = home
        .server
        .get(&format!("/commands?folder={}", other.display()));
    assert_eq!(answer.json()["commands"], json!([]));
    let path = format!("/commands/{id}/remove");
    home.server.post(&path, &json!({ "folder": other }));
    assert_eq!(list(&home)["commands"].as_array().unwrap().len(), 1);
    assert_eq!(post(&home, &path, json!({})).status, 200);
    assert_eq!(list(&home)["commands"], json!([]));
}
