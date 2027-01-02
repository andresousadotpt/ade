//! Signing in, with the pretend agent. No test here signs in anywhere.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::agents::{Home, agents_of, notices, statuses, text};
use crate::support::{Socket, assert_ends, folder_contains, is_alive};

const FILE: &str = "--signed-in=FILE";
const REFUSED: &str = "Pretend is not signed in";

/// The dialog of one app.
struct Dialog {
    socket: Socket,
    /// What the terminal has shown.
    output: String,
}

impl Dialog {
    async fn open(home: &Home) -> Self {
        let mut dialog = Self::connect(home).await;
        dialog.send("sign_in_open", json!({})).await;
        assert_eq!(dialog.state().await["step"], "starting");
        dialog
    }

    async fn connect(home: &Home) -> Self {
        Self {
            socket: home.server.connect().await,
            output: String::new(),
        }
    }

    async fn send(&mut self, kind: &str, mut message: Value) {
        message["type"] = kind.into();
        message["agent"] = "fake".into();
        self.socket.send(message).await;
    }

    /// The next message about signing in, an error, or the end of the terminal.
    async fn next(&mut self) -> Value {
        loop {
            match self.socket.message().await.expect("the connection ended") {
                Message::Binary(bytes) => {
                    assert_eq!(bytes[..4], 7_u32.to_le_bytes());
                    self.output.push_str(&String::from_utf8_lossy(&bytes[4..]));
                }
                Message::Text(text) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if ["sign_in", "error", "term_exit"]
                        .contains(&message["type"].as_str().unwrap())
                    {
                        return message;
                    }
                }
                _ => {}
            }
        }
    }

    async fn state(&mut self) -> Value {
        let message = self.next().await;
        assert_eq!(message["type"], "sign_in", "{message}");
        assert_eq!(message["agent"], "fake");
        message["state"].clone()
    }

    async fn step(&mut self, step: &str) -> Value {
        let state = self.state().await;
        assert_eq!(state["step"], step, "{state}");
        state
    }

    async fn error(&mut self) -> String {
        self.error_about(Value::Null).await
    }

    /// Every error about a sign-in names the agent, and the terminal if it is about that.
    async fn error_about(&mut self, term_id: Value) -> String {
        let message = self.next().await;
        assert_eq!(message["type"], "error", "{message}");
        assert_eq!(
            (&message["agent"], &message["termId"]),
            (&json!("fake"), &term_id)
        );
        message["message"].as_str().unwrap().to_owned()
    }

    async fn start(&mut self, method: &str) {
        self.send("sign_in_start", json!({ "methodId": method }))
            .await;
    }

    async fn start_terminal(&mut self, method: &str) {
        let place = json!({ "methodId": method, "termId": 7, "cols": 80, "rows": 24 });
        // The one before also asked for a code.
        self.output.clear();
        self.send("sign_in_start", place).await;
        let working = self.step("working").await;
        assert_eq!(
            working,
            json!({ "step": "working", "methodId": method, "link": null })
        );
        self.read_until("Paste the code:").await;
    }

    async fn type_line(&mut self, line: &str) {
        self.output.clear();
        self.socket.type_text(7, &format!("{line}\r")).await;
    }

    async fn read_until(&mut self, text: &str) {
        while !self.output.contains(text) {
            if let Message::Binary(bytes) = self.socket.message().await.unwrap() {
                self.output.push_str(&String::from_utf8_lossy(&bytes[4..]));
            }
        }
    }

    /// Starts the stubborn program in the terminal, and gives its number.
    async fn start_child(&mut self) -> String {
        self.type_line("child").await;
        self.read_until("Paste the code:").await;
        let (_, rest) = self.output.split_once("child ").unwrap();
        // The first one is what was typed.
        let rest = rest.split_once("child ").map_or(rest, |(_, rest)| rest);
        rest.split_whitespace().next().unwrap().to_owned()
    }

    async fn exit(&mut self) -> Value {
        let message = self.next().await;
        assert_eq!(message["type"], "term_exit", "{message}");
        assert_eq!(message["termId"], 7);
        message["code"].clone()
    }
}

/// The program that the method `wait` started.
async fn waiting_child(home: &Home) -> String {
    let file = home.folder.path().join("signed-in.child");
    for _ in 0..200 {
        if let Ok(pid) = std::fs::read_to_string(&file)
            && !pid.is_empty()
        {
            std::fs::remove_file(&file).unwrap();
            assert!(is_alive(&pid));
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the method did not start");
}

/// The program has ended already. The system may need a moment to forget its number.
async fn assert_ended(pid: &str) {
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!is_alive(pid), "still running: {pid}");
}

fn assert_no_folder_left(home: &Home) {
    let left = std::fs::read_dir(home.folder.path()).unwrap();
    let mut names = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    assert_eq!(names.find(|name| name.starts_with("ade-sign-in")), None);
}

#[tokio::test]
async fn the_methods_should_be_shown_and_checked() {
    let home = Home::with(
        &["--methods=browser,terminal,proxy,hidden,unknown,link"],
        &[],
    );
    let mut dialog = Dialog::open(&home).await;
    let choice = dialog.step("choose").await;
    assert_eq!(choice["status"], "unknown");
    assert_eq!(choice["accounts"], json!([]));
    assert_eq!(
        (&choice["canSignOut"], &choice["error"]),
        (&json!(false), &Value::Null)
    );
    let methods = choice["methods"].as_array().unwrap();
    let ids: Vec<_> = methods.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["browser", "terminal", "proxy", "hidden", "link"]);
    let expected = json!({
        "id": "browser",
        "name": "Pretend browser",
        "description": "Signs in with browser",
        "type": "agent",
        "command": [],
        "env": {},
        "refused": null,
    });
    assert_eq!(methods[0], expected);
    let terminal = &methods[1];
    assert_eq!(terminal["type"], "terminal");
    let command = terminal["command"].as_array().unwrap();
    assert!(command[0].as_str().unwrap().ends_with("/fake_agent"));
    assert_eq!(command.last().unwrap(), "--sign-in");
    assert_eq!(terminal["env"], json!({ "FAKE_SIGN_IN": "1" }));
    assert_eq!(terminal["refused"], Value::Null);
    assert!(
        methods[2]["refused"]
            .as_str()
            .unwrap()
            .contains("https_proxy")
    );
    assert_eq!(methods[3]["name"], "Pretend <U+202E>neddih");
    assert!(methods[3]["command"].to_string().contains("<U+001B>[8m"));

    // What the app must not start does not start, whatever it sends.
    let place = json!({ "methodId": "proxy", "termId": 7, "cols": 80, "rows": 24 });
    dialog.send("sign_in_start", place).await;
    assert!(dialog.error_about(json!(7)).await.contains("https_proxy"));
    let place = json!({ "methodId": "hidden", "termId": 7, "cols": 80, "rows": 24 });
    dialog.send("sign_in_start", place).await;
    assert!(
        dialog
            .error_about(json!(7))
            .await
            .contains("hidden characters")
    );
    for method in ["unknown", "nothing"] {
        dialog.start(method).await;
        assert!(dialog.error().await.contains("does not offer"));
    }
    dialog.start("terminal").await;
    assert!(dialog.error().await.contains("terminal"));
    dialog.send("sign_out", json!({})).await;
    assert!(dialog.error().await.contains("cannot sign out"));
    // Still open. Cancel answers with the choice when nothing runs.
    dialog.send("sign_in_cancel", json!({})).await;
    assert_eq!(dialog.step("choose").await, choice);

    // A session supports questions, and nothing for signing in.
    let mut chat = home.start("client").await;
    let declared = concat!(
        r#"{"_meta":{"terminal_output":true},"elicitation":{"form":{}},"#,
        r#""session":{"compaction":{},"cursors":{},"tokenUsage":{}}}"#
    );
    assert_eq!(text(&chat.done().await), declared);
}

/// Waits until the list of agents says this about the last use of the first one.
async fn last_use(home: &Home, how: &str) {
    for _ in 0..500 {
        let agents = home.server.get("/agents").json();
        let last = &agents["agents"][0]["last"];
        if last["how"] == how && last["at"].as_i64().unwrap() > 1_700_000_000_000 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the last use is not {how}");
}

#[tokio::test]
async fn the_list_should_say_how_the_last_use_of_an_agent_went() {
    let mut home = Home::with(&[FILE, "--methods=browser", "--logout"], &[]);
    let agents = home.server.get("/agents").json();
    assert_eq!(agents["agents"][0]["last"], Value::Null);
    let mut app = home.server.connect().await;
    let mut chat = home.start("session").await;
    chat.done().await;
    last_use(&home, "signed_out").await;
    while app.next().await.unwrap()["type"] != "market" {}

    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("browser").await;
    dialog.step("working").await;
    dialog.step("done").await;
    last_use(&home, "signed_in").await;
    chat.command(json!({ "type": "retry" })).await;
    chat.done().await;
    last_use(&home, "answered").await;
    // Also after a restart.
    drop((app, chat, dialog));
    home.restart();
    last_use(&home, "answered").await;

    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.send("sign_out", json!({})).await;
    dialog.step("choose").await;
    last_use(&home, "signed_out").await;
}

#[tokio::test]
async fn another_program_with_the_same_id_was_never_used() {
    let mut home = Home::new(&[]);
    home.start("hello").await.done().await;
    last_use(&home, "answered").await;
    let file = home.folder.path().join("agents.json");
    let agents = std::fs::read_to_string(&file).unwrap();
    let other = agents.replace("examples/fake_agent", "examples/another");
    assert_ne!(agents, other);
    std::fs::write(&file, other).unwrap();
    home.restart();
    // "Not used here yet", and not "Ready".
    let agents = home.server.get("/agents").json();
    assert_eq!(agents["agents"][0]["last"], Value::Null);
}

#[tokio::test]
async fn an_agent_that_does_not_start_should_be_known() {
    let home = Home::with(&["--other-version"], &[]);
    let mut chat = home.start("session").await;
    assert!(notices(&chat.done().await)[0].contains("another version"));
    last_use(&home, "failed").await;
}

#[tokio::test]
async fn success_should_let_the_waiting_message_go() {
    let mut home = Home::with(&[FILE, "--methods=browser"], &[]);
    let mut chat = home.start("mode").await;
    let events = chat.done().await;
    assert_eq!(notices(&events), [REFUSED]);
    let notice = events.iter().find(|e| e["kind"] == "notice").unwrap();
    assert_eq!(notice["action"], "sign_in");
    assert_eq!(chat.closed_rows()[1]["action"], "sign_in");
    let id = chat.id.clone();
    // Still signed out, it ends the same way, and can be sent again.
    chat.command(json!({ "type": "retry" })).await;
    assert_eq!(notices(&chat.done().await), [REFUSED]);
    assert_eq!(agents_of(&home.server).len(), 1);

    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("browser").await;
    let working = json!({ "step": "working", "methodId": "browser", "link": null });
    assert_eq!(dialog.step("working").await, working);
    assert_eq!(dialog.step("done").await, json!({ "step": "done" }));
    assert_no_folder_left(&home);

    // The process of the session looked for the file before the sign-in. It must be a new one.
    chat.command(json!({ "type": "retry" })).await;
    let events = chat.done().await;
    assert_eq!(statuses(&events), ["running", "done"]);
    // Also in the mode that asks.
    assert_eq!((text(&events).as_str(), notices(&events)), ("ask", vec![]));
    assert!(events.iter().all(|event| event["kind"] != "user"));
    let users = chat
        .closed_rows()
        .into_iter()
        .filter(|r| r["type"] == "user");
    assert_eq!(users.count(), 1);
    // Only once.
    chat.command(json!({ "type": "retry" })).await;
    assert!(chat.error().await.contains("no message waits"));

    // After a restart as well.
    std::fs::remove_file(home.folder.path().join("signed-in")).unwrap();
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    chat.catch_up().await;
    assert_eq!(notices(&chat.say("session").await), [REFUSED]);
    drop(chat);
    home.restart();
    std::fs::write(home.folder.path().join("signed-in"), "yes").unwrap();
    let mut chat = home.watch(&id).await;
    chat.catch_up().await;
    chat.command(json!({ "type": "retry" })).await;
    assert_eq!(text(&chat.done().await), "resume");
}

impl crate::agents::Chat<'_> {
    /// Reads everything that happened before.
    async fn catch_up(&mut self) {
        let last = self.page()["session"]["lastSeq"].as_u64().unwrap();
        while (self.events.len() as u64) < last {
            self.until(|_| true).await;
        }
    }
}

#[tokio::test]
async fn retry_should_work_after_a_sign_in_somewhere_else() {
    let home = Home::with(&[FILE], &[]);
    let mut chat = home.start("session").await;
    assert_eq!(notices(&chat.done().await), [REFUSED]);
    let old = agents_of(&home.server);
    assert_eq!(old.len(), 1);
    // The process that runs looked for this file only once, before it was there.
    std::fs::write(home.folder.path().join("signed-in"), "yes").unwrap();
    assert_eq!(notices(&chat.say("session").await), [REFUSED]);
    assert_eq!(agents_of(&home.server), old);
    chat.command(json!({ "type": "retry" })).await;
    assert_eq!(text(&chat.done().await), "new");
    assert_ne!(agents_of(&home.server), old);
}

#[tokio::test]
async fn retry_should_get_the_place_of_the_sign_in() {
    for order in ["after done", "before close", "without close"] {
        let home = Home::with(&[FILE, "--methods=browser,wait"], &[]);
        let file = home.folder.path().join("signed-in");
        let mut waiting = home.start("session").await;
        assert_eq!(notices(&waiting.done().await), [REFUSED]);
        std::fs::write(&file, "yes").unwrap();
        let mut busy = Vec::new();
        for _ in 0..3 {
            let mut chat = home.start("slow").await;
            chat.until(|event| event["kind"] == "text_delta").await;
            busy.push(chat);
        }
        // The process of the waiting session makes room for the sign-in.
        let mut dialog = Dialog::open(&home).await;
        dialog.step("choose").await;
        assert_eq!(agents_of(&home.server).len(), 4);
        if order == "after done" {
            dialog.start("browser").await;
            dialog.step("working").await;
            dialog.step("done").await;
            waiting.command(json!({ "type": "retry" })).await;
        } else {
            waiting.command(json!({ "type": "retry" })).await;
            if order == "before close" {
                dialog.send("sign_in_close", json!({})).await;
            }
            assert_eq!(dialog.step("closed").await["error"], Value::Null);
        }
        let events = waiting.done().await;
        assert_eq!(
            (text(&events).as_str(), notices(&events)),
            ("new", vec![]),
            "{order}"
        );
        assert_eq!(agents_of(&home.server).len(), 4);
        for chat in &mut busy {
            chat.until(|event| event["kind"] == "text_delta").await;
        }
    }
}

#[tokio::test]
async fn retry_should_only_end_a_sign_in_that_rests() {
    let home = Home::with(&[FILE, "--methods=wait"], &[]);
    let mut waiting = home.start("session").await;
    waiting.done().await;
    std::fs::write(home.folder.path().join("signed-in"), "yes").unwrap();
    let mut busy = Vec::new();
    for _ in 0..3 {
        let mut chat = home.start("slow").await;
        chat.until(|event| event["kind"] == "text_delta").await;
        busy.push(chat);
    }
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    // An ordinary message does not end the dialog.
    let other = home.start("hello").await.done().await;
    assert!(notices(&other)[0].starts_with("4 agents"));
    dialog.start("wait").await;
    dialog.step("working").await;
    let child = waiting_child(&home).await;
    waiting.command(json!({ "type": "retry" })).await;
    assert!(notices(&waiting.done().await)[0].starts_with("4 agents"));
    assert!(is_alive(&child));
    dialog.send("sign_in_cancel", json!({})).await;
    dialog.step("starting").await;
    dialog.step("choose").await;
}

#[tokio::test]
async fn failures_should_go_back_to_the_choice() {
    let home = Home::with(&[FILE, "--methods=fail,crash,browser", "--status"], &[]);
    let mut dialog = Dialog::open(&home).await;
    assert_eq!(dialog.step("choose").await["status"], "signed_out");
    dialog.start("fail").await;
    dialog.step("working").await;
    let choice = dialog.step("choose").await;
    assert_eq!(
        choice["error"],
        "Pretend reported an error: The pretend login failed"
    );
    dialog.start("crash").await;
    dialog.step("working").await;
    // It needs a new process.
    dialog.step("starting").await;
    let choice = dialog.step("choose").await;
    assert_eq!(choice["error"], "Pretend stopped unexpectedly");
    dialog.start("browser").await;
    dialog.step("working").await;
    dialog.step("done").await;
    assert_eq!(agents_of(&home.server).len(), 0);
}

#[tokio::test]
async fn only_safe_links_should_be_shown() {
    let home = Home::with(&[FILE, "--methods=link,bad-link"], &[]);
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;

    dialog.start("bad-link").await;
    assert_eq!(dialog.step("working").await["link"], Value::Null);
    let error = dialog.step("choose").await["error"].clone();
    assert_eq!(
        error,
        "ADE did not open the link of Pretend, because it does not start with https://"
    );

    dialog.start("link").await;
    assert_eq!(dialog.step("working").await["link"], Value::Null);
    let link = dialog.step("working").await["link"].clone();
    assert_eq!(link["url"], "https://example.com/device?from=ade");
    assert_eq!(link["message"], "Enter the code ABCD-1234");
    let refuse = json!({ "linkId": link["id"], "accept": false });
    dialog.send("sign_in_link", refuse.clone()).await;
    assert_eq!(dialog.step("working").await["link"], Value::Null);
    let error = dialog.step("choose").await["error"].clone();
    assert_eq!(error, "Pretend reported an error: Sign-in did not complete");

    dialog.start("link").await;
    dialog.step("working").await;
    let second = dialog.step("working").await["link"].clone();
    assert_ne!(second["id"], link["id"]);
    // An answer to the old link does nothing.
    dialog.send("sign_in_link", refuse).await;
    let accept = json!({ "linkId": second["id"], "accept": true });
    dialog.send("sign_in_link", accept.clone()).await;
    // The code is still needed after the page has opened.
    assert_eq!(dialog.step("working").await["link"], second);
    dialog.send("sign_in_link", accept).await;
    assert_eq!(dialog.step("working").await["link"], Value::Null);
    dialog.step("done").await;
}

#[tokio::test]
async fn cancel_and_close_should_end_everything() {
    let home = Home::with(&[FILE, "--methods=wait,terminal"], &[]);
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("wait").await;
    dialog.step("working").await;
    let child = waiting_child(&home).await;
    dialog.start("wait").await;
    assert!(dialog.error().await.contains("already running"));
    dialog.send("sign_in_cancel", json!({})).await;
    dialog.step("starting").await;
    assert_ended(&child).await;
    assert_eq!(dialog.step("choose").await["error"], Value::Null);

    dialog.start_terminal("terminal").await;
    let child = dialog.start_child().await;
    assert!(is_alive(&child));
    dialog.send("sign_in_cancel", json!({})).await;
    // The end of the terminal comes before the choice.
    dialog.exit().await;
    assert_eq!(dialog.step("choose").await["error"], Value::Null);
    assert_ended(&child).await;

    // Closing only the terminal is a cancel too: no login goes on without a screen.
    dialog.start_terminal("terminal").await;
    let child = dialog.start_child().await;
    let resize = json!({ "type": "term_resize", "termId": 7, "cols": 0, "rows": 0 });
    dialog.socket.send(resize).await;
    assert!(
        dialog
            .error_about(json!(7))
            .await
            .contains("at least 1 column")
    );
    let close = json!({ "type": "term_close", "termId": 7 });
    dialog.socket.send(close).await;
    assert_eq!(dialog.step("choose").await["error"], Value::Null);
    assert_ended(&child).await;

    // The same terminal number can be used again.
    dialog.start_terminal("terminal").await;
    let child = dialog.start_child().await;
    dialog.send("sign_in_close", json!({})).await;
    dialog.send("sign_in_open", json!({})).await;
    dialog.exit().await;
    assert_eq!(dialog.step("closed").await["error"], Value::Null);
    assert_ends(&child).await;
    dialog.step("starting").await;
    dialog.step("choose").await;

    dialog.start("wait").await;
    dialog.step("working").await;
    let child = waiting_child(&home).await;
    dialog.send("sign_in_close", json!({})).await;
    dialog.step("closed").await;
    assert_ends(&child).await;
    assert_eq!(agents_of(&home.server).len(), 0);
    assert_no_folder_left(&home);
    dialog.start("wait").await;
    assert!(dialog.error().await.contains("no sign-in"));
}

#[tokio::test]
async fn a_terminal_method_should_need_exit_code_0() {
    let home = Home::with(&[FILE, "--methods=terminal"], &[]);
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start_terminal("terminal").await;
    let child = dialog.start_child().await;
    dialog.type_line("bad").await;
    assert_eq!(dialog.exit().await, 1);
    assert!(dialog.output.contains("Wrong code"));
    let choice = dialog.step("choose").await;
    assert!(choice["error"].as_str().unwrap().contains("code 1"));
    assert_ended(&child).await;

    dialog.start_terminal("terminal").await;
    dialog.type_line("env").await;
    dialog.read_until("own variables: 0").await;
    let resize = json!({ "type": "term_resize", "termId": 7, "cols": 90, "rows": 30 });
    dialog.socket.send(resize).await;
    dialog.type_line("good").await;
    assert_eq!(dialog.exit().await, 0);
    assert!(dialog.output.contains("Signed in"));
    dialog.step("done").await;
    let mut chat = home.start("hello").await;
    assert_eq!(notices(&chat.done().await), [""; 0]);
}

#[tokio::test]
async fn the_time_should_be_limited() {
    let home = Home::with(
        &[FILE, "--methods=wait,terminal"],
        &["--sign-in-seconds", "2"],
    );
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("wait").await;
    dialog.step("working").await;
    let child = waiting_child(&home).await;
    dialog.step("starting").await;
    assert_ended(&child).await;
    let error = "Signing in took too long, so ADE stopped it";
    assert_eq!(dialog.step("choose").await["error"], error);
    dialog.start_terminal("terminal").await;
    dialog.exit().await;
    assert_eq!(dialog.step("choose").await["error"], error);
    // An open dialog also takes a place of the four.
    let closed = dialog.step("closed").await;
    assert!(closed["error"].as_str().unwrap().contains("nobody used it"));
    assert_eq!(agents_of(&home.server).len(), 0);
}

#[tokio::test]
async fn a_dropped_connection_should_end_the_sign_in() {
    let home = Home::with(&[FILE, "--methods=wait,terminal"], &[]);
    for method in ["wait", "terminal"] {
        let mut dialog = Dialog::open(&home).await;
        dialog.step("choose").await;
        // Only one for each agent, in all apps.
        let mut second = Dialog::connect(&home).await;
        second.send("sign_in_open", json!({})).await;
        assert!(second.error().await.contains("already open"));

        let child = if method == "wait" {
            dialog.start("wait").await;
            dialog.step("working").await;
            waiting_child(&home).await
        } else {
            dialog.start_terminal("terminal").await;
            dialog.start_child().await
        };
        let agents = agents_of(&home.server);
        // Without a goodbye.
        drop(dialog);
        for pid in agents.iter().chain([&child]) {
            assert_ends(pid).await;
        }
        // It is free again.
        second.send("sign_in_open", json!({})).await;
        second.step("starting").await;
        second.step("choose").await;
        second.send("sign_in_close", json!({})).await;
        second.step("closed").await;
    }
    assert_no_folder_left(&home);
}

#[tokio::test]
async fn the_end_of_the_server_should_end_the_sign_in() {
    for method in ["wait", "terminal"] {
        let mut home = Home::with(&[FILE, "--methods=wait,terminal"], &[]);
        let mut dialog = Dialog::open(&home).await;
        dialog.step("choose").await;
        let child = if method == "wait" {
            dialog.start("wait").await;
            waiting_child(&home).await
        } else {
            dialog.start_terminal("terminal").await;
            dialog.start_child().await
        };
        let agents = agents_of(&home.server);
        let start = Instant::now();
        home.server.signal("-TERM");
        assert!(home.server.child.wait().unwrap().success());
        assert!(start.elapsed() < Duration::from_secs(3));
        for pid in agents.iter().chain([&child]) {
            assert_ends(pid).await;
        }
        assert_no_folder_left(&home);
    }
}

#[tokio::test]
async fn signing_out_should_end_idle_agents_and_leave_working_ones() {
    let home = Home::with(&[FILE, "--status", "--logout", "--methods=browser"], &[]);
    std::fs::write(home.folder.path().join("signed-in"), "yes").unwrap();
    let mut idle = home.start("hello").await;
    idle.done().await;
    let mut busy = home.start("slow").await;
    busy.until(|event| event["kind"] == "text_delta").await;
    assert_eq!(agents_of(&home.server).len(), 2);

    let mut dialog = Dialog::open(&home).await;
    let choice = dialog.step("choose").await;
    assert_eq!(choice["status"], "signed_in");
    assert_eq!(
        choice["accounts"],
        json!(["Pretend Plan, person@example.com, Example Org"])
    );
    assert_eq!(choice["canSignOut"], true);
    dialog.send("sign_out", json!({})).await;
    let choice = dialog.step("choose").await;
    assert_eq!(
        (&choice["status"], &choice["accounts"]),
        (&json!("signed_out"), &json!([]))
    );
    assert_eq!(notices(&idle.say("hello").await), [REFUSED]);
    busy.until(|event| event["kind"] == "text_delta").await;
    dialog.send("sign_in_close", json!({})).await;
    dialog.step("closed").await;

    for (state, shown) in [("not_required", "not_needed"), ("something-new", "unknown")] {
        let home = Home::with(&[&format!("--status={state}")], &[]);
        let mut dialog = Dialog::open(&home).await;
        assert_eq!(dialog.step("choose").await["status"], shown);
    }
}

#[tokio::test]
async fn a_session_that_never_started_should_retry_as_a_new_one() {
    let home = Home::with(&[FILE, "--refuse-session", "--methods=browser"], &[]);
    let mut chat = home.start("session").await;
    assert_eq!(notices(&chat.done().await), [REFUSED]);
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("browser").await;
    dialog.step("working").await;
    dialog.step("done").await;
    chat.command(json!({ "type": "retry" })).await;
    assert_eq!(text(&chat.done().await), "new");
}

#[tokio::test]
async fn a_sign_in_should_need_a_free_place_and_a_known_agent() {
    let home = Home::with(&["--methods=browser"], &[]);
    let mut dialog = Dialog::connect(&home).await;
    let open = json!({ "type": "sign_in_open", "agent": "nobody" });
    dialog.socket.send(open).await;
    let error = dialog.next().await;
    assert_eq!(
        (&error["type"], &error["agent"]),
        (&json!("error"), &json!("nobody"))
    );

    let mut chats = Vec::new();
    for _ in 0..4 {
        let mut chat = home.start("slow").await;
        chat.until(|event| event["kind"] == "text_delta").await;
        chats.push(chat);
    }
    let mut dialog = Dialog::open(&home).await;
    let closed = dialog.step("closed").await;
    assert!(closed["error"].as_str().unwrap().contains("4 agents"));
    // An idle one makes room.
    chats[0].command(json!({ "type": "stop" })).await;
    chats[0].done().await;
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    assert_eq!(agents_of(&home.server).len(), 4);
}

#[tokio::test]
async fn nothing_private_should_be_kept() {
    let home = Home::with(
        &[FILE, "--noisy", "--status", "--methods=link,terminal,fail"],
        &[],
    );
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start_terminal("terminal").await;
    dialog.type_line("typed-secret").await;
    dialog.exit().await;
    dialog.step("choose").await;
    dialog.start("fail").await;
    dialog.step("working").await;
    dialog.step("choose").await;
    dialog.start("link").await;
    dialog.step("working").await;
    let link = dialog.step("working").await["link"].clone();
    let accept = json!({ "linkId": link["id"], "accept": true });
    dialog.send("sign_in_link", accept).await;
    dialog.step("working").await;
    dialog.step("working").await;
    dialog.step("done").await;
    let mut dialog = Dialog::open(&home).await;
    assert_eq!(dialog.step("choose").await["status"], "signed_in");
    dialog.send("sign_in_close", json!({})).await;
    dialog.step("closed").await;

    assert!(
        folder_contains(home.folder.path(), "Pretend"),
        "the search works"
    );
    for private in [
        "typed-secret",
        "Wrong code",
        "Paste the code",
        "example.com",
        "ABCD-1234",
        "Pretend Plan",
        "Example Org",
        "pretend login failed",
        "noise",
    ] {
        assert!(!folder_contains(home.folder.path(), private), "{private}");
    }
    assert_eq!(home.logs(), "");
}

/// docs/chat.md: "A turn without any row has `end` one before `start`." The app has to read it.
#[tokio::test]
async fn a_retry_without_an_answer_should_give_a_turn_without_rows() {
    let home = Home::with(&[FILE, "--methods=browser"], &[]);
    // This one says nothing, like a command of an agent that only does something.
    let mut chat = home.start("own-commands").await;
    assert_eq!(notices(&chat.done().await), [REFUSED]);
    std::fs::write(home.folder.path().join("signed-in"), "yes").unwrap();
    let mut dialog = Dialog::open(&home).await;
    dialog.step("choose").await;
    dialog.start("browser").await;
    dialog.step("working").await;
    dialog.step("done").await;
    chat.command(json!({ "type": "retry" })).await;
    chat.done().await;
    let turns = home.server.get(&format!("/sessions/{}/turns", chat.id));
    let last = turns.json()["turns"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        last["end"].as_i64().unwrap(),
        last["start"].as_i64().unwrap() - 1
    );
}
