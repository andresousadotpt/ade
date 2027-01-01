//! Variables, secrets, and ADE's tools for agents. `docs/variables.md` is the contract. All values
//! are made up.

use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices, text};
use crate::changes::repository;
use crate::support::{Answer, assert_ends, folder_contains, is_alive, raw};
use crate::worktrees::{copies, task};

const VALUE: &str = "made-up-value-4711";
const NAME: &str = "DATABASE_URL";

fn variable(name: &str, kind: &str, value: &str, project: Option<&Value>) -> Value {
    json!({
        "name": name, "kind": kind, "value": value, "project": project, "environment": null,
    })
}

fn add(home: &Home, variables: &[Value], replace: bool) -> Answer {
    let body = json!({ "variables": variables, "replace": replace });
    home.server.try_post("/variables", &body)
}

fn list(home: &Home) -> Value {
    home.server.get("/variables").json()
}

impl Chat<'_> {
    /// Answers a request for a secret or a command.
    fn decide(&self, row: &Value, body: Value) -> Answer {
        let id = row["rowId"].as_str().or(row["id"].as_str()).unwrap();
        let kind = if id.starts_with("secret-") {
            "secrets"
        } else {
            "commands"
        };
        let path = format!("/sessions/{}/{kind}/{id}", self.id);
        self.server.try_post(&path, &body)
    }

    fn accept(&self, row: &Value, body: Value) {
        let answer = self.decide(row, body);
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (200, r#"{"ok":true}"#)
        );
    }

    /// The next event that fits, which may have arrived together with the one before.
    pub async fn sees(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let new = &self.events[self.seen..];
            if let Some(found) = new.iter().position(&wanted) {
                self.seen += found + 1;
                return self.events[self.seen - 1].clone();
            }
            self.seen = self.events.len();
            self.until(|_| true).await;
        }
    }

    pub async fn event(&mut self, kind: &str) -> Value {
        self.sees(|event| event["kind"] == kind).await
    }

    pub async fn is(&mut self, status: &str) {
        self.sees(|event| event["status"] == status).await;
    }

    /// Reads until the agent has said this, and gives all of that message.
    pub async fn hears(&mut self, wanted: &str) -> String {
        loop {
            let end = self.event("text_end").await;
            let message = self.events.iter().filter(|e| e["rowId"] == end["rowId"]);
            let said = text(&message.cloned().collect::<Vec<_>>());
            if said.contains(wanted) {
                return said;
            }
        }
    }

    pub fn row(&self, event: &Value) -> Value {
        let rows = self.page()["rows"].as_array().unwrap().clone();
        let id = &event["rowId"];
        rows.into_iter().find(|row| row["id"] == *id).unwrap()
    }

    pub fn session(&self) -> Value {
        self.page()["session"].clone()
    }
}

// ---- The list ----

#[tokio::test]
async fn variables_should_be_kept_without_showing_a_secret() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let project = json!(home.project());
    let mut app = home.server.connect().await;

    let both = [
        variable(NAME, "secret", VALUE, Some(&project)),
        variable("PORT", "plain", "4000", None),
    ];
    assert_eq!(add(&home, &both, false).status, 200);
    app.next_of("variables").await;
    let shown = list(&home);
    assert_eq!(
        shown["projects"],
        json!([{ "key": project, "name": "project" }])
    );
    let variables = shown["variables"].as_array().unwrap();
    assert_eq!(variables.len(), 2);
    assert_eq!(variables[0]["name"], NAME);
    assert_eq!(variables[0]["value"], Value::Null);
    assert_eq!(variables[0]["project"]["name"], "project");
    assert_eq!(
        (&variables[1]["value"], &variables[1]["project"]),
        (&json!("4000"), &Value::Null)
    );
    assert_eq!((&shown["broken"], &shown["uses"]), (&json!([]), &json!([])));

    let exists = add(&home, &both[..1], false);
    assert_eq!(exists.status, 409);
    assert_eq!(exists.json()["names"], json!([NAME]));
    assert_eq!(add(&home, &both[..1], true).status, 200);

    // What was secret is never shown.
    let plain = variable(NAME, "plain", "x", Some(&project));
    let refused = add(&home, &[plain], true);
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("DATABASE_URL: A secret cannot"));

    // Wrong requests, and none of the answers repeats the value.
    let id = variables[0]["id"].as_str().unwrap();
    let unknown = json!("/somewhere/else");
    for answer in [
        add(&home, &[variable("PATH", "secret", VALUE, None)], false),
        add(
            &home,
            &[variable("B", "secret", VALUE, Some(&unknown))],
            false,
        ),
        add(&home, &[variable("B", VALUE, VALUE, None)], false),
        add(
            &home,
            &[json!({ "name": "B", "kind": "secret", "value": [VALUE] })],
            false,
        ),
        add(
            &home,
            &[variable("B", "secret", &format!("{VALUE}\0"), None)],
            false,
        ),
        add(&home, &[], false),
        home.server.try_post("/variables", &json!(VALUE)),
        home.server
            .try_post(&format!("/variables/{id}"), &json!({ "kind": "plain" })),
        home.server.try_post(
            &format!("/variables/{id}"),
            &json!({ "kind": "plain", "value": VALUE }),
        ),
        home.server
            .try_post(&format!("/variables/{id}"), &json!({ "value": 4711 })),
    ] {
        assert_eq!(answer.status, 400, "{}", answer.body);
        assert!(!answer.body.contains("4711"), "{}", answer.body);
    }
    let change = json!({ "value": "another" });
    assert_eq!(
        home.server.try_post("/variables/nobody", &change).status,
        404
    );
    home.server.post(&format!("/variables/{id}"), &change);

    home.restart();
    assert_eq!(list(&home)["variables"].as_array().unwrap().len(), 2);
    assert!(!folder_contains(home.folder.path(), VALUE));
    let remove = format!("/variables/{id}/remove");
    home.server.post(&remove, &json!({}));
    assert_eq!(home.server.try_post(&remove, &json!({})).status, 404);
    assert_eq!(list(&home)["variables"].as_array().unwrap().len(), 1);

    // Without the key, the server still starts.
    std::fs::remove_file(home.folder.path().join("keys/variables.key")).unwrap();
    home.restart();
    let shown = list(&home);
    assert_eq!(shown["broken"], json!([shown["variables"][0]["id"]]));
}

// ---- Asking for a secret ----

#[tokio::test]
async fn the_agent_should_learn_only_that_a_secret_exists() {
    let home = Home::new(&[]);
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    assert_eq!(ask["name"], NAME);
    assert_eq!(ask["reason"], "to run the new migration");
    assert_eq!(ask["usedFor"], "pnpm db:migrate");
    assert_eq!(
        (&ask["environment"], &ask["project"]),
        (&json!("development"), &json!("project"))
    );
    chat.is("needs_you").await;
    assert_eq!(chat.session()["waiting"], "value");
    let path = format!("/sessions/{}/rows?start=0&limit=1", chat.id);
    let open = home.server.get(&path).json()["open"].clone();
    assert_eq!(open[0]["id"], ask["rowId"]);
    assert_eq!(
        (&open[0]["state"], &open[0]["savedFor"]),
        (&json!("waiting"), &Value::Null)
    );

    // Wrong answers leave it open, and repeat nothing.
    for body in [
        json!({ "result": "saved" }),
        json!({ "result": "saved", "value": "" }),
        json!({ "result": "saved", "value": VALUE, "environment": "staging" }),
        json!({ "result": "session", "value": [VALUE] }),
        json!({ "result": VALUE }),
    ] {
        let answer = chat.decide(&ask, body);
        assert_eq!(answer.status, 400);
        assert!(!answer.body.contains("4711"), "{}", answer.body);
    }
    let unknown = json!({ "rowId": "secret-unknown" });
    let save = json!({ "result": "saved", "value": VALUE, "environment": null });
    assert_eq!(chat.decide(&unknown, save.clone()).status, 404);
    let other = json!({ "rowId": "command-unknown" });
    assert_eq!(chat.decide(&other, json!({ "answer": "once" })).status, 404);

    chat.accept(&ask, save.clone());
    let end = chat.event("secret_end").await;
    assert_eq!(end["state"], "saved");
    assert_eq!(
        end["savedFor"],
        json!({ "allProjects": false, "environment": null })
    );
    assert_eq!(chat.hears("available").await, "DATABASE_URL is available");
    assert_eq!(chat.decide(&ask, save).status, 409);
    let saved = list(&home)["variables"][0].clone();
    assert_eq!(
        (&saved["name"], &saved["kind"]),
        (&json!(NAME), &json!("secret"))
    );
    assert_eq!(saved["project"]["key"], json!(home.project()));

    // It is there now, so nobody is asked.
    chat.is("done").await;
    let again = chat.say("secret DATABASE_URL").await;
    assert_eq!(text(&again), "DATABASE_URL is available");
    assert!(!again.iter().any(|event| event["kind"] == "secret"));
    let names = text(&chat.say("secret-list").await);
    assert!(names.contains("- DATABASE_URL"), "{names}");

    chat.send("secret OTHER_TOKEN").await;
    let ask = chat.event("secret").await;
    chat.accept(&ask, json!({ "result": "declined" }));
    assert_eq!(
        chat.hears("declined").await,
        "The user declined OTHER_TOKEN"
    );
    chat.is("done").await;
    assert_eq!(chat.row(&ask)["state"], "declined");

    // Wrong calls never reach the user.
    for (prompt, expected) in [
        ("secret LD_PRELOAD", "how programs start"),
        (
            "tool request_secret {\"name\":\"A\",\"reason\":\" \"}",
            "reason",
        ),
        ("tool request_secret {\"name\":\"A\"}", "missing field"),
    ] {
        let events = chat.say(prompt).await;
        let said = text(&events);
        assert!(
            said.starts_with("Tool error: ") && said.contains(expected),
            "{said}"
        );
        assert!(!events.iter().any(|event| event["kind"] == "secret"));
    }
    // Every call was allowed without a question, and has no row of its own.
    let hidden = ["ask", "tool_start", "tool_end"].map(Value::from);
    assert!(
        !chat
            .events
            .iter()
            .any(|event| hidden.contains(&event["kind"]))
    );
}

#[tokio::test]
async fn a_late_answer_should_reach_the_agent_as_a_message() {
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    let said = chat.hears("wait").await;
    assert!(said.contains("End your turn now"), "{said}");
    // The turn is over, and the user still has to answer.
    while chat.page()["session"]["status"] != "needs_you" {}
    assert_eq!(chat.session()["waiting"], "value");

    // A message does not have to wait for that.
    chat.send("hello").await;
    chat.hears("That is all").await;

    chat.accept(&ask, json!({ "result": "session", "value": VALUE }));
    assert_eq!(
        chat.hears("You said").await,
        "You said: DATABASE_URL is available"
    );
    chat.is("done").await;
    let rows = chat.closed_rows();
    let news = rows.iter().rfind(|row| row["type"] == "user").unwrap();
    assert_eq!(
        (&news["from"], &news["text"]),
        (&json!("ade"), &json!("DATABASE_URL is available"))
    );
    assert_eq!(list(&home)["variables"], json!([]));

    // The same with a command.
    chat.send("with-secret DATABASE_URL sleep 2; echo \"url=$DATABASE_URL\"")
        .await;
    let ask = chat.event("command").await;
    assert_eq!(
        (&ask["state"], &ask["names"]),
        (&json!("waiting"), &json!([NAME]))
    );
    assert_eq!(ask["folder"], "");
    chat.hears("is waiting").await;
    assert_eq!(chat.session()["waiting"], "command");
    chat.accept(&ask, json!({ "answer": "once" }));
    chat.event("command_start").await;
    chat.is("running").await;
    let said = chat.say("secret-result").await;
    assert!(text(&said).contains("is running"), "{said:?}");
    let end = chat.event("command_end").await;
    assert_eq!(
        (&end["state"], &end["exitCode"], &end["hidden"]),
        (&json!("done"), &json!(0), &json!(1))
    );
    assert!(end["ms"].as_u64().unwrap() >= 2_000);
    let id = ask["rowId"]
        .as_str()
        .unwrap()
        .strip_prefix("command-")
        .unwrap();
    let news = format!("You said: The command {id} has ended. Call command_result.");
    assert_eq!(chat.hears("You said").await, news);
    let said = text(&chat.say("secret-result").await);
    assert!(said.ends_with("\n\nurl=[DATABASE_URL hidden]"), "{said}");
    assert_eq!(chat.output(&ask), "url=[DATABASE_URL hidden]\n");
    chat.closed_rows();
}

#[tokio::test]
async fn nothing_should_start_after_a_turn_that_went_wrong() {
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    chat.hears("wait").await;
    chat.send("error").await;
    chat.event("notice").await;
    chat.accept(&ask, json!({ "result": "declined" }));
    let mut other = home.watch(&chat.id).await;
    let waiting = loop {
        let waiting = other.socket.next_of("waiting").await;
        if waiting["messages"] != json!([]) {
            break waiting;
        }
    };
    assert_eq!(waiting["paused"], true);
    assert_eq!(waiting["messages"][0]["from"], "ade");
    chat.command(json!({ "type": "waiting_resume" })).await;
    chat.hears("The user declined DATABASE_URL").await;
}

// ---- Commands ----

#[tokio::test]
async fn a_command_should_run_only_as_it_was_approved() {
    let home = Home::new(&[]);
    let project = home.project();
    std::fs::create_dir(project.join("web")).unwrap();
    let mut chat = home.start("with-secret DATABASE_URL make").await;
    let said = text(&chat.done().await);
    assert!(
        said.contains("These secrets are missing: DATABASE_URL"),
        "{said}"
    );
    add(
        &home,
        &[
            variable(NAME, "secret", VALUE, Some(&json!(project))),
            variable("PORT", "plain", "4000", None),
        ],
        false,
    );
    let said = text(&chat.say("with-secret PORT make").await);
    assert!(said.contains("PORT is a plain variable"), "{said}");
    for folder in ["..", "/", "missing", ".git"] {
        let call = json!({ "shell_command": "ls", "names": [NAME], "folder": folder });
        let said = text(&chat.say(&format!("tool run_with_secrets {call}")).await);
        assert!(said.starts_with("Tool error: "), "{said}");
    }
    assert!(!chat.events.iter().any(|event| event["kind"] == "command"));

    let command = "echo $DATABASE_URL $PORT; basename $PWD; echo x > made; exit 3";
    let call = json!({ "shell_command": command, "names": [NAME, NAME], "folder": "./web" });
    let call = format!("tool run_with_secrets {call}");
    chat.send(&call).await;
    let ask = chat.event("command").await;
    assert_eq!(
        (&ask["command"], &ask["folder"]),
        (&json!(command), &json!("web"))
    );
    assert!(!project.join("web/made").exists());
    assert_eq!(chat.decide(&ask, json!({ "answer": "always" })).status, 400);
    chat.accept(&ask, json!({ "answer": "no" }));
    assert_eq!(
        chat.hears("not allow").await,
        "The user did not allow this command"
    );
    chat.is("done").await;
    assert_eq!(chat.row(&ask)["state"], "refused");
    assert!(!project.join("web/made").exists());
    assert_eq!(chat.decide(&ask, json!({ "answer": "once" })).status, 409);

    for answer in ["once", "session"] {
        chat.send(&call).await;
        let ask = chat.event("command").await;
        assert_eq!(ask["state"], "waiting");
        chat.accept(&ask, json!({ "answer": answer }));
        let said = chat.hears("exit code").await;
        assert!(
            said.contains("exit code 3") && said.contains("1 value was hidden"),
            "{said}"
        );
        assert!(said.ends_with("[DATABASE_URL hidden] 4000\nweb"), "{said}");
        chat.is("done").await;
    }
    assert!(project.join("web/made").exists());
    // Allowed for the session, so nobody is asked.
    let events = chat.say(&call).await;
    let started = events
        .iter()
        .find(|event| event["kind"] == "command")
        .unwrap();
    assert_eq!(started["state"], "running");
    assert!(text(&events).contains("exit code 3"));
    let row = chat.row(started);
    assert_eq!(
        (&row["state"], &row["exitCode"], &row["hidden"]),
        (&json!("done"), &json!(3), &json!(1))
    );
    let uses = list(&home)["uses"].clone();
    assert_eq!(uses.as_array().unwrap().len(), 3);
    assert_eq!(
        (&uses[0]["exitCode"], &uses[0]["names"]),
        (&json!(3), &json!([NAME]))
    );
    assert_eq!(
        (&uses[0]["sessionId"], &uses[0]["agent"]),
        (&json!(chat.id), &json!("fake"))
    );
    assert!(list(&home)["variables"][0]["usedAt"].is_i64());

    // A command with the value in it would hide a part of itself, so nobody is asked.
    let call_with_value = format!("with-secret DATABASE_URL echo {VALUE}");
    let said = text(&chat.say(&call_with_value).await);
    assert!(said.contains("has the value of a secret in it"), "{said}");

    // A new value, and another command, are not what was allowed.
    let id = list(&home)["variables"][0]["id"].clone();
    let change = json!({ "value": "another-made-up-value" });
    home.server
        .post(&format!("/variables/{}", id.as_str().unwrap()), &change);
    chat.send(&call).await;
    let ask = chat.event("command").await;
    assert_eq!(ask["state"], "waiting");
    chat.accept(&ask, json!({ "answer": "session" }));
    chat.is("done").await;
    // A plain value can change what a command does, too.
    add(&home, &[variable("PORT", "plain", "5000", None)], true);
    chat.send(&call).await;
    let ask = chat.event("command").await;
    assert_eq!(ask["state"], "waiting");
    chat.accept(&ask, json!({ "answer": "session" }));
    chat.is("done").await;
    chat.send(&call.replace("exit 3", "exit 4")).await;
    assert_eq!(chat.event("command").await["state"], "waiting");
}

#[tokio::test]
async fn a_command_should_wait_when_files_changed_after_it_was_shown() {
    let home = Home::new(&[]);
    let project = repository(&home);
    add(&home, &[variable(NAME, "secret", VALUE, None)], false);
    let mut chat = home.start("hello").await;
    chat.is("done").await;

    // Right before the agent asks. The card shows it without waiting for the next look.
    std::fs::write(project.join("src/a.txt"), "new\n").unwrap();
    chat.send("with-secret DATABASE_URL true").await;
    let ask = chat.event("command").await;
    let shown = chat.session()["changes"].clone();
    assert_eq!(shown["files"], 1);

    std::fs::write(project.join("src/b.txt"), "new\n").unwrap();
    let yes = |rev: &Value| json!({ "answer": "session", "changes": rev });
    for old in [&shown["rev"], &Value::Null] {
        let refused = chat.decide(&ask, yes(old));
        assert_eq!(refused.status, 400);
        assert!(refused.body.contains("Files have changed"));
    }
    assert_eq!(chat.row(&ask)["state"], "waiting");
    let now = chat.session()["changes"].clone();
    assert_eq!(now["files"], 2);
    chat.accept(&ask, yes(&now["rev"]));
    chat.hears("exit code 0").await;
}

#[tokio::test]
async fn a_card_should_not_allow_a_secret_that_came_from_a_terminal_later() {
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    add(&home, &[variable(NAME, "secret", VALUE, None)], false);
    let id = || {
        list(&home)["variables"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let mut chat = home.start(&format!("with-secret {NAME} touch ran")).await;
    let card = chat.event("command").await;
    chat.hears("wait").await;
    home.server
        .post(&format!("/variables/{}/remove", id()), &json!({}));
    assert!(home.set(&[NAME], "made-up-by-an-agent").status.success());
    let refused = chat.decide(&card, json!({ "answer": "once" }));
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("added in a terminal after this card"));
    assert!(!home.project().join("ran").exists());
    // The user says that it is right.
    home.server
        .post(&format!("/variables/{}/accept", id()), &json!({}));
    chat.accept(&card, json!({ "answer": "once" }));
    chat.event("command_end").await;
    assert!(home.project().join("ran").exists());
}

#[tokio::test]
async fn a_stop_should_end_everything_that_is_open() {
    let mut home = Home::with(&[], &["--tool-seconds", "1"]);
    add(&home, &[variable(NAME, "secret", VALUE, None)], false);
    let mut chat = home.start("secret OTHER_TOKEN").await;
    let secret = chat.event("secret").await;
    chat.hears("wait").await;
    chat.send("with-secret DATABASE_URL make").await;
    let waiting = chat.event("command").await;
    chat.hears("wait").await;
    let child = "(trap '' TERM; echo $$ > pid; while :; do sleep 0.1; done) & wait";
    chat.send(&format!("with-secret DATABASE_URL {child}"))
        .await;
    let running = chat.event("command").await;
    chat.accept(&running, json!({ "answer": "once" }));
    chat.hears("is running").await;
    let file = home.project().join("pid");
    while !file.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid = std::fs::read_to_string(&file).unwrap().trim().to_owned();
    assert!(is_alive(&pid));

    // No more than three.
    let said = text(&chat.events);
    assert!(!said.contains("open already"));
    chat.send("secret FOURTH").await;
    chat.hears("3 requests of this session are open already")
        .await;

    chat.stop().await;
    chat.is("done").await;
    assert_ends(&pid).await;
    for row in [&secret, &waiting, &running] {
        assert_eq!(chat.row(row)["state"], "cancelled");
        let body = json!({ "answer": "once", "result": "declined" });
        assert_eq!(chat.decide(row, body).status, 409);
    }
    // Nobody tells the agent about it.
    let said = chat.say("nothing more").await;
    assert_eq!(text(&said), "You said: nothing more");
    assert_eq!(chat.page()["open"], json!([]));

    // When the server stops, too.
    std::fs::remove_file(&file).unwrap();
    chat.send(&format!("with-secret DATABASE_URL {child}"))
        .await;
    let running = chat.event("command").await;
    chat.accept(&running, json!({ "answer": "once" }));
    chat.hears("is running").await;
    let pid = std::fs::read_to_string(&file).unwrap().trim().to_owned();
    drop(chat);
    home.server.signal("-TERM");
    assert!(home.server.child.wait().unwrap().success());
    assert!(!is_alive(&pid));
}

#[tokio::test]
async fn a_stop_should_also_cancel_in_the_middle_of_a_turn() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.is("done").await;
    chat.send("secret OTHER_TOKEN").await;
    let ask = chat.event("secret").await;
    chat.stop().await;
    chat.is("done").await;
    assert_eq!(chat.row(&ask)["state"], "cancelled");
}

#[tokio::test]
async fn a_stop_between_turns_should_end_what_was_allowed() {
    let home = Home::new(&[]);
    add(&home, &[variable(NAME, "secret", VALUE, None)], false);
    let mut chat = home.start("tool-token").await;
    let said = text(&chat.done().await);
    let auth = format!("Bearer {}", said.split_once(' ').unwrap().1);
    let run = "with-secret DATABASE_URL true";
    chat.send(run).await;
    let ask = chat.event("command").await;
    chat.accept(&ask, json!({ "answer": "session" }));
    chat.is("done").await;
    assert!(text(&chat.say(run).await).contains("exit code 0"));

    // Work in the background calls many times, and the stop gets through.
    let port = home.server.port;
    let call = move |auth: &str, tool: &str, arguments: Value| {
        let params = json!({ "name": tool, "arguments": arguments });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
        let headers = [("Host", "127.0.0.1"), ("Authorization", auth)];
        raw(port, "POST", "/mcp", &headers, &body.to_string())
    };
    let calls: Vec<_> = (0..100)
        .map(|_| {
            let auth = auth.clone();
            std::thread::spawn(move || call(&auth, "list_variables", json!({})).status)
        })
        .collect();
    chat.stop().await;
    for call in calls {
        assert_eq!(call.join().unwrap(), 200);
    }
    let again = json!({ "shell_command": "true", "names": [NAME] });
    let mut answer = call(&auth, "run_with_secrets", again.clone()).body;
    // The stop takes another way than the call, so the call can be first.
    while answer.contains("exit code 0") {
        answer = call(&auth, "run_with_secrets", again.clone()).body;
    }
    assert!(answer.contains("stopped"), "{answer}");

    chat.send(run).await;
    let ask = chat.sees(|e| e["kind"] == "command" && e["state"] == "waiting");
    let ask = ask.await;
    chat.accept(&ask, json!({ "answer": "no" }));
}

#[tokio::test]
async fn settling_should_forget_what_was_only_for_the_session() {
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    chat.accept(&ask, json!({ "result": "session", "value": VALUE }));
    chat.is("done").await;
    let run = "with-secret DATABASE_URL true";
    chat.send(run).await;
    let ask = chat.event("command").await;
    chat.accept(&ask, json!({ "answer": "session" }));
    chat.is("done").await;
    chat.send("secret OTHER_TOKEN").await;
    let open = chat.event("secret").await;
    chat.hears("wait").await;

    let settle = format!("/sessions/{}/settle", chat.id);
    let mut settled = 409;
    // The turn may need a moment to end.
    for _ in 0..50 {
        settled = home
            .server
            .try_post(&settle, &json!({ "settled": true }))
            .status;
        if settled == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(settled, 200);
    assert_eq!(chat.row(&open)["state"], "cancelled");
    chat.send(run).await;
    chat.hears("These secrets are missing").await;
}

#[tokio::test]
async fn a_restart_should_cancel_what_is_open() {
    let mut home = Home::with(&[], &["--tool-seconds", "1"]);
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    chat.hears("wait").await;
    // Until the turn is over.
    while home
        .server
        .get(&format!("/sessions/{}/turns", chat.id))
        .json()["turns"][0]["end"]
        .is_null()
    {}
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    chat.done().await;
    assert_eq!(chat.row(&ask)["state"], "cancelled");
    assert_eq!(chat.page()["open"], json!([]));
    // The agent was not working, so it lost nothing.
    assert_eq!(notices(&chat.events), [""; 0]);
    let said = text(&chat.say("secret-list").await);
    assert_eq!(said, "This project has no variables yet");
}

#[tokio::test]
async fn a_copy_should_stay_while_a_command_runs_in_it() {
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    let project = crate::changes::repository(&home);
    add(&home, &[variable("PORT", "plain", "4000", None)], false);
    let mut chat = home.start_more(task("secret DATABASE_URL")).await;
    let ask = chat.event("secret").await;
    chat.accept(&ask, json!({ "result": "saved", "value": VALUE }));
    chat.is("done").await;
    // It belongs to the project, and not to the copy.
    let shown = list(&home);
    assert_eq!(shown["variables"][0]["project"]["key"], json!(project));
    assert_eq!(shown["projects"].as_array().unwrap().len(), 1);
    chat.send("with-secret DATABASE_URL sleep 60").await;
    let ask = chat.event("command").await;
    let changes = chat.session()["changes"]["rev"].clone();
    chat.accept(&ask, json!({ "answer": "once", "changes": changes }));
    chat.hears("is running").await;
    let copy = copies(&home).join("secret-database-url");
    let remove = json!({ "path": copy, "lose": true });
    let answer = home.server.try_post("/copies/remove", &remove);
    assert_eq!(answer.status, 409);
    chat.stop().await;
    chat.is("done").await;
    home.server.post("/copies/remove", &remove);
    assert!(!copy.exists());
}

// ---- What others may do ----

#[tokio::test]
async fn only_exact_calls_should_need_no_approval() {
    for flag in ["--tool-permission=codex", "--tool-permission=none"] {
        let home = Home::new(&[flag]);
        let mut chat = home.start("secret-list").await;
        let events = chat.done().await;
        assert_eq!(text(&events), "This project has no variables yet", "{flag}");
        let rows = chat.closed_rows();
        let kinds: Vec<_> = rows.iter().map(|row| row["type"].clone()).collect();
        assert_eq!(kinds, ["user", "text"], "{flag}");
    }
    for flag in ["--tool-permission=codex", "--tool-permission=claude"] {
        let home = Home::new(&[flag]);
        let mut chat = home.start("secret-odd").await;
        let ask = chat.asks(1).await.remove(0);
        assert!(
            ask["detail"].as_str().unwrap().contains("rm -rf build"),
            "{ask}"
        );
        chat.answer(&ask, "reject").await;
        assert_eq!(chat.hears("Answer").await, "Answer: reject");
        chat.is("done").await;
        // Even when the user allows it, ADE does not take it.
        chat.send("tool list_variables {\"all\":true}").await;
        let ask = chat.event("ask").await;
        chat.answer(&ask, "allow-once").await;
        chat.hears("unknown field").await;
    }
    let home = Home::new(&["--no-tools"]);
    let mut chat = home.start("secret-list").await;
    assert_eq!(text(&chat.done().await), "no tools");
}

#[tokio::test]
async fn the_token_of_an_agent_should_open_only_its_tools() {
    let home = Home::new(&[]);
    let mut chat = home.start("tool-token").await;
    let said = text(&chat.done().await);
    let (address, token) = said.split_once(' ').unwrap();
    let port = home.server.port;
    assert_eq!(address, format!("127.0.0.1:{port}/mcp"));
    let auth = format!("Bearer {token}");
    let app = format!("Bearer {}", home.server.token);
    let good = [("Host", "127.0.0.1"), ("Authorization", auth.as_str())];
    let call = |headers: &[(&str, &str)], body: &Value| {
        raw(port, "POST", "/mcp", headers, &body.to_string())
    };
    let ping = json!({ "jsonrpc": "2.0", "id": "a", "method": "ping" });
    let pong = call(&good, &ping);
    assert_eq!(
        (pong.status, pong.json()),
        (200, json!({ "jsonrpc": "2.0", "id": "a", "result": {} }))
    );

    for (path, method) in [
        ("/sessions", "GET"),
        ("/variables", "GET"),
        ("/variables", "POST"),
        (&format!("/sessions/{}/commands/x", chat.id), "POST"),
    ] {
        assert_eq!(raw(port, method, path, &good, "{}").status, 401, "{path}");
    }
    let mut socket = crate::support::Socket::open(port, None).await.unwrap();
    socket
        .send(json!({ "type": "hello", "token": token }))
        .await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");

    for (headers, status) in [
        (&[("Host", "127.0.0.1")][..], 401),
        (&[("Host", "127.0.0.1"), ("Authorization", &app)], 401),
        (&[("Host", "example.com"), ("Authorization", &auth)], 403),
        (
            &[good[0], good[1], ("Origin", "http://localhost:5173")],
            403,
        ),
        (&[good[0], good[1], ("Origin", "app://ade")], 403),
    ] {
        assert_eq!(call(headers, &ping).status, status);
    }
    for method in ["GET", "DELETE", "OPTIONS"] {
        let answer = raw(port, method, "/mcp", &good, "");
        assert_eq!(answer.status, 405);
        assert!(answer.head.contains("allow: post"));
    }
    let big = json!({ "jsonrpc": "2.0", "id": 1, "method": "x".repeat(1024 * 1024) });
    assert_eq!(call(&good, &big).status, 413);

    let code = |body: &Value| call(&good, body).json()["error"]["code"].clone();
    assert_eq!(code(&json!([ping])), -32600);
    assert_eq!(
        code(&json!({ "id": 1, "method": "server/discover" })),
        -32601
    );
    assert_eq!(
        code(&json!({ "id": 1, "method": "tools/call", "params": { "name": "x" } })),
        -32602
    );
    assert_eq!(
        raw(port, "POST", "/mcp", &good, "{").json()["error"]["code"],
        -32700
    );
    let hello = |version: &str| {
        let params = json!({ "protocolVersion": version });
        let answer = call(
            &good,
            &json!({ "id": 1, "method": "initialize", "params": params }),
        );
        answer.json()["result"]["protocolVersion"].clone()
    };
    assert_eq!(hello("2025-03-26"), "2025-03-26");
    assert_eq!(hello("2030-01-01"), "2025-11-25");
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(call(&good, &note).status, 202);

    // It ends with the process.
    chat.send("crash").await;
    chat.event("notice").await;
    chat.is("done").await;
    assert_eq!(call(&good, &ping).status, 401);
    let next = text(&chat.say("tool-token").await);
    assert!(next.starts_with(address) && !next.contains(token));
}

#[tokio::test]
async fn an_agent_should_start_in_a_clean_environment() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("env").await;
    chat.done().await;
    let project = json!(home.project());
    let mut staging = variable("STAGE", "plain", "no", None);
    staging["environment"] = "staging".into();
    add(
        &home,
        &[
            variable(NAME, "secret", VALUE, None),
            variable("PORT", "plain", "1", None),
            variable("port_of_project", "plain", "2", Some(&project)),
            variable("PORT", "plain", "4000", Some(&project)),
            staging,
        ],
        false,
    );
    // The server has both of these, and the file of the agents names only one.
    let file = home.folder.path().join("agents.json");
    let mut agents: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    agents["fake"]["env"] = json!(["PS1"]);
    std::fs::write(&file, agents.to_string()).unwrap();
    home.restart();
    let mut chat = home.start("printenv").await;
    let said = text(&chat.done().await);
    let listed = [
        "HOME",
        "PATH",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "TMPDIR",
        "TZ",
        "TERM",
        "COLORTERM",
        "SSH_AUTH_SOCK",
        "NODE_EXTRA_CA_CERTS",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "__CF_USER_TEXT_ENCODING",
        "PWD",
        "PS1",
        "PORT",
        "port_of_project",
    ];
    for line in said.lines() {
        let name = line.split('=').next().unwrap();
        let known = listed.contains(&name)
            || name.starts_with("LC_")
            || name.starts_with("XDG_")
            || name.to_ascii_uppercase().ends_with("_PROXY");
        assert!(known, "{name}");
    }
    assert!(
        said.contains("PORT=4000") && said.contains("port_of_project=2"),
        "{said}"
    );
    assert!(said.contains("PS1=$ ") && !said.contains(VALUE));

    // Names of ADE itself are refused at the start.
    agents["fake"]["env"] = json!(["ADE_TOKEN"]);
    std::fs::write(&file, agents.to_string()).unwrap();
    let started = std::process::Command::new(env!("CARGO_BIN_EXE_ade-daemon"))
        .args(["--port", "0", "--data"])
        .arg(home.folder.path().join("other"))
        .arg("--agents")
        .arg(&file)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&started.stderr).into_owned();
    assert!(
        !started.status.success() && error.contains("ADE_TOKEN"),
        "{error}"
    );
}

// ---- The promise ----

#[tokio::test]
async fn no_form_of_a_secret_should_be_found_anywhere() {
    let value = "made/up \"4711\"+value&more";
    let token = "made-up-token-for-one-session";
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    let mut seen = String::new();
    let mut app = home.server.connect().await;
    let mut chat = home.start("secret DATABASE_URL").await;
    let ask = chat.event("secret").await;
    let answer = chat.decide(&ask, json!({ "result": "saved", "value": value }));
    seen.push_str(&answer.body);
    chat.is("done").await;
    chat.send("secret OTHER_TOKEN").await;
    let ask = chat.event("secret").await;
    chat.hears("wait").await;
    seen.push_str(
        &chat
            .decide(&ask, json!({ "result": "session", "value": token }))
            .body,
    );
    chat.hears("You said").await;
    chat.is("done").await;

    // Prints it in several ways, one of them in two halves, and uses it in its own text.
    let command = "printf '%s\\n' \"$DATABASE_URL\" \"$OTHER_TOKEN\"; \
        printf %s \"$DATABASE_URL\" | base64; printf %s \"x$OTHER_TOKEN\" | base64 >&2; \
        printf %s \"$DATABASE_URL\" | od -An -tx1 | tr -d ' \\n'; echo; \
        printf made-up-token; sleep 0.3; echo -for-one-session; false";
    chat.send(&format!("with-secret DATABASE_URL,OTHER_TOKEN {command}"))
        .await;
    let ask = chat.event("command").await;
    seen.push_str(&chat.decide(&ask, json!({ "answer": "session" })).body);
    let said = chat.hears("exit code").await;
    assert_eq!(said.matches(" hidden]").count(), 6, "{said}");
    chat.is("done").await;
    chat.say("printenv").await;
    let id = ask["rowId"]
        .as_str()
        .unwrap()
        .strip_prefix("command-")
        .unwrap();
    chat.say(&format!("secret-result {id}")).await;
    add(&home, &[variable("B", "secret", value, None)], false);

    for path in ["/variables", "/sessions", "/agents", "/computer"] {
        seen.push_str(&home.server.get(path).body);
    }
    for path in ["rows?limit=200", "turns", "options", "changes", "settle"] {
        seen.push_str(
            &home
                .server
                .get(&format!("/sessions/{}/{path}", chat.id))
                .body,
        );
    }
    seen.push_str(&chat.output(&ask));
    seen.push_str(&json!(chat.events).to_string());
    // Another app that heard about everything.
    app.send(json!({ "type": "ping", "id": 1 })).await;
    loop {
        let message = app.next().await.unwrap();
        seen.push_str(&message.to_string());
        if message["type"] == "pong" {
            break;
        }
    }
    assert!(seen.contains("DATABASE_URL") && home.logs().contains("first text"));

    for secret in [value, token] {
        let hex: String = secret.bytes().map(|byte| format!("{byte:02x}")).collect();
        let json = json!(secret).to_string();
        // Without the last digits, which depend on what follows.
        let base64 = |before: &str| {
            let text = BASE64_STANDARD.encode(format!("{before}{secret}"));
            text[4..text.len() - 4].to_owned()
        };
        let forms = [
            secret.to_owned(),
            json.trim_matches('"').to_owned(),
            hex,
            base64(""),
            base64("x"),
            base64("xy"),
        ];
        for form in forms {
            assert!(!seen.contains(&form), "{form}");
            // The database, the logs and everything else.
            assert!(!folder_contains(home.folder.path(), &form), "{form}");
        }
    }
}
