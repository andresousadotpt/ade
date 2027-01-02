//! Sessions with a real agent process: `examples/fake_agent.rs`. `docs/real-agent.md` is the
//! contract. No test here starts a real agent.

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::support::{Server, Socket, assert_ends, folder_contains, is_alive, seed};
use serde_json::{Value, json};

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

/// A server with the pretend agent, and a project folder.
pub struct Home {
    pub folder: tempfile::TempDir,
    pub server: Server,
    server_flags: Vec<String>,
}

/// The pretend agent. Cargo builds examples together with the tests.
pub fn fake_agent() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_ade-daemon"))
        .with_file_name("examples")
        .join("fake_agent");
    assert!(program.exists(), "run: cargo build --example fake_agent");
    program
}

impl Home {
    pub fn new(flags: &[&str]) -> Self {
        Self::with(flags, &[])
    }

    /// `FILE` in a flag of the agent becomes the path of `signed-in` in the folder.
    pub fn with(flags: &[&str], server_flags: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("signed-in");
        let flags = flags
            .iter()
            .map(|flag| flag.replace("FILE", file.to_str().unwrap()));
        let flags: Vec<_> = flags.collect();
        std::fs::create_dir(folder.path().join("project")).unwrap();
        let agent = json!({ "name": "Pretend", "command": fake_agent(), "args": flags });
        let mut asking = agent.clone();
        asking["askMode"] = "ask".into();
        asking["icon"] = "icon.svg".into();
        std::fs::write(folder.path().join("icon.svg"), ICON).unwrap();
        let file = json!({ "fake": asking, "plain": agent });
        std::fs::write(folder.path().join("agents.json"), file.to_string()).unwrap();
        let server = Self::serve(folder.path(), server_flags);
        Self {
            folder,
            server,
            server_flags: server_flags.iter().map(|flag| (*flag).to_owned()).collect(),
        }
    }

    fn serve(folder: &Path, more: &[&str]) -> Server {
        let agents = folder.join("agents.json");
        let logs = File::options()
            .create(true)
            .append(true)
            .open(folder.join("logs"))
            .unwrap();
        let flags = [&["--agents", agents.to_str().unwrap()], more].concat();
        Server::start_to(folder, &flags, None, logs.into())
    }

    pub fn restart(&mut self) {
        let _ = self.server.child.kill();
        let _ = self.server.child.wait();
        let flags: Vec<_> = self.server_flags.iter().map(String::as_str).collect();
        self.server = Self::serve(self.folder.path(), &flags);
    }

    /// The same computer, when it only controls others. `restart` makes it a server again.
    pub fn restart_as_client(&mut self) {
        let _ = self.server.child.kill();
        let _ = self.server.child.wait();
        let own = self.server_flags.iter().map(String::as_str);
        let flags: Vec<_> = own.chain(["--client"]).collect();
        self.server = Server::start_with(self.folder.path(), &flags, None);
    }

    /// Starts again with other flags.
    pub fn restart_with(&mut self, flags: &[&str]) {
        self.server_flags = flags.iter().map(|flag| (*flag).to_owned()).collect();
        self.restart();
    }

    pub fn project(&self) -> PathBuf {
        self.folder.path().join("project").canonicalize().unwrap()
    }

    pub fn logs(&self) -> String {
        std::fs::read_to_string(self.folder.path().join("logs")).unwrap()
    }

    /// Starts a session, and watches it from its first event.
    pub async fn start(&self, text: &str) -> Chat<'_> {
        self.start_with("fake", text).await
    }

    async fn start_with(&self, agent: &str, text: &str) -> Chat<'_> {
        self.start_more(json!({ "agent": agent, "text": text }))
            .await
    }

    /// Starts a session in the project folder, with more fields.
    pub async fn start_more(&self, mut body: Value) -> Chat<'_> {
        body["folder"] = body["folder"].as_str().map_or_else(
            || json!(self.project()),
            |inside| json!(self.project().join(inside)),
        );
        let session = self.server.post("/sessions", &body).json()["session"].clone();
        self.watch(session["id"].as_str().unwrap()).await
    }

    pub async fn watch(&self, id: &str) -> Chat<'_> {
        let mut socket = self.server.connect().await;
        socket.subscribe(id, 0).await;
        Chat {
            server: &self.server,
            socket,
            id: id.to_owned(),
            events: Vec::new(),
            seen: 0,
        }
    }
}

/// One app that watches one session.
pub struct Chat<'a> {
    pub server: &'a Server,
    pub socket: Socket,
    pub id: String,
    pub events: Vec<Value>,
    /// How many of the events a test has looked at, in `variables.rs`.
    pub seen: usize,
}

impl Chat<'_> {
    /// Reads until `wanted` is true for a new event, and gives the new events.
    pub async fn until(&mut self, mut wanted: impl FnMut(&Value) -> bool) -> Vec<Value> {
        let start = self.events.len();
        loop {
            let message = self.socket.next().await.expect("the connection ended");
            assert_ne!(message["type"], "error", "{message}");
            self.keep(&message);
            if self.events[start..].iter().any(&mut wanted) {
                return self.events[start..].to_vec();
            }
        }
    }

    fn keep(&mut self, message: &Value) {
        if message["type"] != "events" {
            return;
        }
        for event in message["events"].as_array().unwrap() {
            let next = self.events.len() + 1;
            assert_eq!(event["seq"], next, "gap or repeat");
            self.events.push(event.clone());
        }
    }

    /// Waits until the messages that wait look like this. Events that come before it are not lost.
    pub async fn waiting(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.socket.next().await.expect("the connection ended");
            assert_ne!(message["type"], "error", "{message}");
            self.keep(&message);
            if message["type"] == "waiting" {
                assert_eq!(message["sessionId"], self.id);
                if wanted(&message) {
                    return message;
                }
            }
        }
    }

    /// Reads to the end of the turn.
    pub async fn done(&mut self) -> Vec<Value> {
        self.until(|event| event["status"] == "done").await
    }

    pub async fn asks(&mut self, count: usize) -> Vec<Value> {
        let mut asks = Vec::new();
        while asks.len() < count {
            let new = self.until(|event| event["kind"] == "ask").await;
            asks.extend(new.into_iter().filter(|event| event["kind"] == "ask"));
        }
        asks
    }

    pub async fn send(&mut self, text: &str) {
        self.command(json!({ "type": "prompt", "text": text }))
            .await;
    }

    /// Sends a message and reads its whole turn.
    pub async fn say(&mut self, text: &str) -> Vec<Value> {
        self.send(text).await;
        self.done().await
    }

    pub async fn answer(&mut self, ask: &Value, option: &str) {
        self.command(json!({ "type": "answer", "rowId": ask["rowId"], "optionId": option }))
            .await;
    }

    pub async fn stop(&mut self) {
        self.command(json!({ "type": "stop" })).await;
    }

    pub async fn command(&mut self, mut command: Value) {
        self.seen = self.events.len();
        command["sessionId"] = self.id.clone().into();
        self.socket.send(command).await;
    }

    pub async fn error(&mut self) -> String {
        loop {
            let message = self.socket.next().await.expect("the connection ended");
            self.keep(&message);
            if message["type"] == "error" {
                assert_eq!(message["sessionId"], self.id);
                return message["message"].as_str().unwrap().to_owned();
            }
        }
    }

    pub fn page(&self) -> Value {
        let path = format!("/sessions/{}/rows?limit=200", self.id);
        self.server.get(&path).json()
    }

    /// The rows, and checks that nothing is still open.
    pub fn closed_rows(&self) -> Vec<Value> {
        let page = self.page();
        assert_eq!(page["session"]["status"], "done");
        let rows = page["rows"].as_array().unwrap().clone();
        for row in &rows {
            assert_ne!(row["done"], false, "{row}");
            assert!(row["state"] != "running" && row["state"] != "open", "{row}");
        }
        rows
    }

    pub fn output(&self, row: &Value) -> String {
        let id = row["id"].as_str().or(row["rowId"].as_str()).unwrap();
        let answer = self
            .server
            .get(&format!("/sessions/{}/rows/{id}/output", self.id));
        assert_eq!(answer.status, 200);
        answer.body
    }
}

/// The text of these events, with a line between rows.
pub fn text(events: &[Value]) -> String {
    let mut text = String::new();
    for event in events {
        match event["kind"].as_str().unwrap() {
            "text_delta" => text.push_str(event["text"].as_str().unwrap()),
            "text_end" => text.push('\n'),
            _ => {}
        }
    }
    text.trim_end().to_owned()
}

pub fn notices(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .filter(|event| event["kind"] == "notice")
        .map(|event| event["text"].as_str().unwrap())
        .collect()
}

pub fn statuses(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| event["status"].as_str())
        .collect()
}

/// The processes that this server has started.
pub fn agents_of(server: &Server) -> Vec<String> {
    let parent = server.child.id().to_string();
    let listed = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,command="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|line| line.contains("fake_agent"))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.to_owned();
            (words.next() == Some(&parent)).then_some(pid)
        })
        .collect()
}

// ---- Turns ----

#[tokio::test]
async fn an_agent_should_name_its_session_unless_it_has_a_name() {
    let home = Home::new(&[]);
    let mut chat = home.start("name").await;
    chat.done().await;
    assert_eq!(chat.page()["session"]["title"], "A better name");

    // The title of an issue stays.
    let named = crate::issues::body(&home, "name");
    let answer = home.server.try_post("/sessions/outside", &named).json();
    let mut chat = home.watch(answer["session"]["id"].as_str().unwrap()).await;
    chat.done().await;
    assert_eq!(chat.page()["session"]["title"], "The cart is empty");
}

#[tokio::test]
async fn a_turn_should_stream_the_answer() {
    let home = Home::new(&[]);
    let list = home.server.get("/agents").json();
    let icon =
        "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E";
    let expected = json!([
        { "id": "fake", "name": "Pretend", "icon": icon, "asks": true, "seesImages": null, "last": null },
        { "id": "plain", "name": "Pretend", "icon": null, "asks": false, "seesImages": null, "last": null },
    ]);
    assert_eq!(list["agents"], expected);

    let mut other = home.server.connect().await;
    let mut chat = home.start("hello\nsecond line").await;
    let events = chat.done().await;
    assert_eq!(statuses(&events), ["running", "done"]);
    assert_eq!(notices(&events), [""; 0]);
    let answer = text(&events);
    assert!(answer.starts_with("Hello! Here is a **short** answer:\n\n- one\n"));
    assert!(answer.ends_with("Olá, 日本 👋"));

    let page = chat.page();
    let session = &page["session"];
    assert_eq!(session["title"], "hello");
    assert_eq!(session["project"], "project");
    assert_eq!(session["agent"], "fake");
    assert_eq!(session["live"], true);
    let rows = chat.closed_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["text"], "hello\nsecond line");
    assert_eq!(rows[1]["text"], answer);
    // An app that was already open hears about the new session.
    let news = other.next_of("session").await;
    assert_eq!(news["session"]["id"], chat.id);

    // The same process answers the next message.
    let agents = agents_of(&home.server);
    assert_eq!(text(&chat.say("session").await), "new");
    assert_eq!(agents_of(&home.server), agents);
    assert!(home.logs().contains("first text after"));
}

#[tokio::test]
async fn tools_should_become_rows() {
    let home = Home::new(&[]);
    let mut chat = home.start("tools").await;
    chat.done().await;
    let rows = chat.closed_rows();
    let kinds: Vec<_> = rows
        .iter()
        .map(|row| row["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["user", "text", "tool", "tool", "text"]);

    let read = &rows[2];
    assert_eq!(
        (&read["verb"], &read["target"]),
        (&json!("Read"), &json!("src/main.rs"))
    );
    assert_eq!(
        (&read["state"], &read["result"]),
        (&json!("ok"), &json!("3 lines"))
    );
    let output = chat.output(read);
    assert!(output.starts_with("1\tfn main() {"), "{output}");
    assert_eq!(read["outputBytes"], output.len());

    let edit = &rows[3];
    assert_eq!(
        (&edit["verb"], &edit["target"]),
        (&json!("Edit"), &json!("src/main.rs"))
    );
    assert_eq!(edit["result"], "+2 \u{2212}1");
    let diff = "--- src/main.rs\n+++ src/main.rs\n@@\n fn main() {\n-    println!(\"old\");\n\
                +    println!(\"new\");\n+    println!(\"more\");\n }\n";
    assert_eq!(chat.output(edit), diff);
    assert_eq!(edit["preview"], diff);
}

#[tokio::test]
async fn habits_of_different_agents_should_all_work() {
    let home = Home::new(&[]);
    // Only the message id tells two messages apart.
    let mut chat = home.start("messages").await;
    assert_eq!(text(&chat.done().await), "first\nsecond");

    // Output that comes only in `_meta`.
    chat.say("meta-output").await;
    let row = chat.closed_rows().pop().unwrap();
    assert_eq!(
        (&row["target"], &row["result"]),
        (&json!("make"), &json!("exit 3"))
    );
    assert_eq!(row["state"], "failed");
    assert_eq!(chat.output(&row), "compiling\nan error\n");

    // A whole file as the diff.
    chat.say("whole-file").await;
    let row = chat.closed_rows().pop().unwrap();
    assert_eq!(row["result"], "+1 \u{2212}1");
    let diff = "--- long.txt\n+++ long.txt\n@@\n line 997\n line 998\n line 999\n-line 1000\n\
                +changed\n line 1001\n line 1002\n line 1003\n";
    assert_eq!(chat.output(&row), diff);

    // A tool that is first mentioned when it is done, and then again.
    let events = chat.say("surprise").await;
    let starts = events.iter().filter(|event| event["kind"] == "tool_start");
    assert_eq!(starts.count(), 1);
    assert_eq!(
        chat.closed_rows().pop().unwrap()["target"],
        "Look something up"
    );

    // The change is not in the request, but in the earlier tool call. One file has no change.
    chat.send("ask-later").await;
    let ask = chat.asks(1).await.remove(0);
    assert_eq!(ask["title"], "Change 2 files");
    let detail = "--- src/main.rs\n+++ src/main.rs\n@@\n-one\n+1\n@@\n-two\n+2\n\n\n\
                  The agent sent no details about huge.json";
    assert_eq!(ask["detail"], detail);
    chat.answer(&ask, "allow-once").await;
    assert_eq!(text(&chat.done().await), "Answer: allow-once");
}

#[tokio::test]
async fn the_end_of_a_turn_should_be_explained() {
    let home = Home::new(&[]);
    let mut chat = home.start("cut-off").await;
    let cut = "The reply was cut off. Send \"continue\" to go on";
    assert_eq!(notices(&chat.done().await), [cut]);
    for (word, notice) in [
        ("steps", "Step limit reached. Send \"continue\" to go on"),
        ("refuse", "The agent refused"),
        ("signed-out", "Pretend is not signed in"),
        (
            "error",
            "Pretend reported an error: Internal error: the pretend model is down",
        ),
    ] {
        assert_eq!(notices(&chat.say(word).await), [notice]);
    }
    // All of that leaves the agent running.
    assert_eq!(text(&chat.say("session").await), "new");
}

// ---- Approvals ----

#[tokio::test]
async fn an_approval_should_wait_for_an_offered_answer() {
    let home = Home::new(&[]);
    let mut chat = home.start("ask").await;
    let ask = chat.asks(1).await.remove(0);
    assert_eq!(ask["title"], "Run a command");
    assert_eq!(ask["detail"], "cargo test --workspace");
    assert_eq!(ask["detailBytes"], 22);
    assert_eq!(
        ask["options"][0],
        json!({ "id": "allow-once", "name": "Yes", "kind": "allow_once" })
    );
    assert_eq!(chat.output(&ask), "cargo test --workspace");

    chat.answer(&ask, "something-else").await;
    assert_eq!(chat.error().await, "The agent did not offer this answer");
    let page = chat.page();
    assert_eq!(page["session"]["status"], "needs_you");
    let count = page["rows"].as_array().unwrap().len();
    assert_eq!(page["rows"][count - 1]["state"], "open");
    assert_eq!(page["rows"][0]["text"], "ask");
    // The chat can say at the tool that it waits.
    assert_eq!(
        page["rows"][count - 1]["tool"],
        page["rows"][count - 2]["id"]
    );
    assert_eq!(page["rows"][count - 2]["state"], "running");

    chat.answer(&ask, "allow-once").await;
    chat.answer(&ask, "reject").await;
    // The pretend agent fails if it gets two answers.
    assert_eq!(chat.error().await, "This approval is no longer open");
    let events = chat.again().await;
    assert_eq!(
        statuses(&events),
        ["running", "needs_you", "running", "done"]
    );
    assert_eq!(text(&events), "Answer: allow-once");
    let rows = chat.closed_rows();
    let tool = rows.iter().find(|row| row["type"] == "tool").unwrap();
    assert_eq!(
        (&tool["verb"], &tool["state"]),
        (&json!("Run"), &json!("ok"))
    );
    assert_eq!(chat.output(tool), "running 2 tests\nall passed");
    let ask = rows.iter().find(|row| row["type"] == "ask").unwrap();
    assert_eq!(
        (&ask["state"], &ask["answer"]),
        (&json!("answered"), &json!("allow-once"))
    );

    // Refuse.
    chat.send("ask").await;
    let ask = chat.asks(1).await.remove(0);
    chat.answer(&ask, "reject").await;
    assert_eq!(text(&chat.done().await), "Answer: reject");
    let tool = chat
        .closed_rows()
        .into_iter()
        .rfind(|row| row["type"] == "tool");
    assert_eq!(tool.unwrap()["state"], "failed");
}

impl Chat<'_> {
    /// All events of the session so far, after errors that `until` does not expect.
    pub async fn again(&mut self) -> Vec<Value> {
        self.events.clear();
        self.socket.subscribe(&self.id.clone(), 0).await;
        self.done().await
    }
}

#[tokio::test]
async fn two_approvals_should_be_answered_apart() {
    let home = Home::new(&[]);
    let mut chat = home.start("ask-two").await;
    let asks = chat.asks(2).await;
    assert_eq!(asks[0]["detail"], "git status");
    assert_eq!(asks[1]["detail"], "git push");
    chat.answer(&asks[1], "reject").await;
    let events = chat.until(|event| event["kind"] == "ask_end").await;
    assert_eq!(statuses(&events), [""; 0], "one approval is still open");
    assert_eq!(chat.page()["session"]["status"], "needs_you");
    chat.answer(&asks[0], "allow-always").await;
    assert_eq!(text(&chat.done().await), "Answer: allow-always reject");
    chat.closed_rows();
}

#[tokio::test]
async fn an_approval_should_show_everything() {
    let home = Home::new(&[]);
    let mut chat = home.start("ask-edit").await;
    let ask = chat.asks(1).await.remove(0);
    assert_eq!(ask["title"], "Change src/main.rs");
    assert!(
        ask["detail"]
            .as_str()
            .unwrap()
            .contains("\n-    println!(\"old\");\n+")
    );
    chat.answer(&ask, "allow-once").await;
    chat.done().await;

    chat.send("long").await;
    let ask = chat.asks(1).await.remove(0);
    let shown = ask["detail"].as_str().unwrap();
    let full = chat.output(&ask);
    assert!(shown.len() <= 16 * 1024 && full.starts_with(shown));
    assert!(full.ends_with("line 2000 of it\necho the-end"));
    assert_eq!(ask["detailBytes"], full.len());
    chat.answer(&ask, "reject").await;
    chat.done().await;

    chat.send("hidden").await;
    let ask = chat.asks(1).await.remove(0);
    assert_eq!(ask["detail"], "rm <U+202E>txt.exe<U+202C> <U+001B>[8m# x");
    chat.answer(&ask, "reject").await;
    chat.done().await;

    // The agent takes the question back.
    chat.send("withdraw").await;
    let ask = chat.asks(1).await.remove(0);
    assert_eq!(text(&chat.done().await), "Answer: cancelled");
    let rows = chat.closed_rows();
    let row = rows.iter().find(|row| row["id"] == ask["rowId"]).unwrap();
    assert_eq!(
        (&row["state"], &row["answer"]),
        (&json!("cancelled"), &Value::Null)
    );
}

// ---- Stopping ----

#[tokio::test]
async fn stop_should_end_text_and_approvals() {
    let home = Home::new(&[]);
    let mut chat = home.start("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    chat.stop().await;
    assert_eq!(notices(&chat.done().await), ["Stopped"]);
    chat.closed_rows();
    // Twice, or when nothing runs, does no harm.
    chat.stop().await;

    chat.send("ask-two").await;
    chat.asks(2).await;
    chat.stop().await;
    let events = chat.done().await;
    let ends: Vec<_> = events.iter().filter(|e| e["kind"] == "ask_end").collect();
    assert_eq!(ends.len(), 2);
    assert!(ends.iter().all(|end| end["answer"].is_null()));
    assert_eq!(text(&events), "Answer: cancelled cancelled");
    assert_eq!(notices(&events), ["Stopped"]);
    chat.closed_rows();
    // The agent still runs.
    assert_eq!(text(&chat.say("session").await), "new");
}

#[tokio::test]
async fn an_agent_that_does_not_stop_should_be_ended() {
    let home = Home::new(&[]);
    let mut chat = home.start("stubborn").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let agents = agents_of(&home.server);
    let start = Instant::now();
    chat.stop().await;
    assert_eq!(notices(&chat.done().await), ["Stopped"]);
    let time = start.elapsed();
    assert!((9..14).contains(&time.as_secs()), "ended after {time:?}");
    assert!(!is_alive(&agents[0]));
    assert_eq!(text(&chat.say("session").await), "resume");
}

// ---- Broken agents ----

#[tokio::test]
async fn a_broken_agent_should_end_alone() {
    let home = Home::new(&[]);
    let mut other = home.start("slow").await;
    other.until(|event| event["kind"] == "text_delta").await;

    let mut chat = home.start("hello").await;
    chat.done().await;
    for (word, notice) in [
        (
            "crash",
            "The agent stopped unexpectedly. Send a message to start it again",
        ),
        (
            "huge",
            "The agent sent more than ADE accepts, so ADE ended it. Send a message to start it again",
        ),
        (
            "endless",
            "The agent sent more than ADE accepts, so ADE ended it. Send a message to start it again",
        ),
        (
            "garbage",
            "The agent sent something that ADE cannot read, so ADE ended it. Send a message to start \
             it again",
        ),
    ] {
        let events = chat.say(word).await;
        assert_eq!(notices(&events), [notice], "{word}");
        assert_eq!(statuses(&events), ["running", "done"]);
        chat.closed_rows();
        assert_eq!(
            agents_of(&home.server).len(),
            1,
            "{word}: only the other agent"
        );
        // The next message continues the same session.
        assert_eq!(text(&chat.say("session").await), "resume", "{word}");
    }
    // Errors go to the logs, and never into the database.
    assert!(
        home.logs()
            .contains("[Pretend] the pretend agent crashes now")
    );
    let database = std::fs::read(home.folder.path().join("ade.sqlite3-wal")).unwrap();
    let error = b"the pretend agent crashes now";
    assert!(!database.windows(error.len()).any(|part| part == error));

    other.stop().await;
    assert_eq!(notices(&other.done().await), ["Stopped"]);
}

#[tokio::test]
async fn errors_of_an_agent_should_have_a_limit() {
    let home = Home::new(&["--noisy"]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let logs = home.logs();
    assert!(logs.contains("[Pretend] more errors are not shown"));
    assert!(
        (60_000..80_000).contains(&logs.len()),
        "{} bytes",
        logs.len()
    );
}

#[tokio::test]
async fn an_agent_that_cannot_start_should_be_explained() {
    let mut home = Home::new(&[]);
    let file = json!({ "fake": { "name": "Missing", "command": "/no/such/program" } });
    std::fs::write(home.folder.path().join("agents.json"), file.to_string()).unwrap();
    home.restart();
    let mut chat = home.start("hello").await;
    let events = chat.done().await;
    let notice = notices(&events)[0];
    assert!(notice.starts_with("Missing cannot start: "), "{notice}");
    chat.closed_rows();
}

// ---- Continuing ----

#[tokio::test]
async fn a_session_should_continue_after_a_restart() {
    for (flag, how) in [("--unused", "resume"), ("--no-resume", "load")] {
        let mut home = Home::new(&[flag]);
        let mut chat = home.start("hello").await;
        chat.done().await;
        let (id, count) = (chat.id.clone(), chat.events.len());
        drop(chat);
        home.restart();
        let mut chat = home.watch(&id).await;
        chat.done().await;
        assert_eq!(chat.events.len(), count);
        // Loading repeats old messages. They must not appear.
        assert_eq!(text(&chat.say("session").await), how);
        assert_eq!(chat.closed_rows().len(), 4);
    }

    let mut home = Home::new(&["--no-continue"]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    chat.done().await;
    let events = chat.say("session").await;
    let notice = "This agent cannot continue an earlier session. Start a new session";
    assert_eq!(notices(&events), [notice]);
    assert_eq!(text(&events), "");
}

#[tokio::test]
async fn a_turn_that_was_cut_should_be_closed_by_the_next_server() {
    // `restart.rs` has what goes on after it.
    let mut home = Home::new(&[]);
    let wait = json!({ "item": "setting/after-restart", "content": "wait" });
    home.server.post("/shared/items", &wait);
    let mut chats = Vec::new();
    for word in ["slow", "ask-two"] {
        let mut chat = home.start(word).await;
        let kind = if word == "slow" { "text_delta" } else { "ask" };
        chat.until(|event| event["kind"] == kind).await;
        chats.push(chat.id.clone());
    }
    let agents = agents_of(&home.server);
    assert_eq!(agents.len(), 2);
    // No goodbye. The agents notice that their input has closed.
    home.restart();
    for agent in &agents {
        assert_ends(agent).await;
    }
    for id in &chats {
        let mut chat = home.watch(id).await;
        let why = "ADE stopped while the agent was working";
        chat.until(|event| event["kind"] == "notice" && event["text"] == why)
            .await;
        chat.closed_rows();
    }
    // It works again, and only once: another restart adds nothing.
    let rows = home.watch(&chats[1]).await.closed_rows();
    home.restart();
    let mut chat = home.watch(&chats[1]).await;
    assert_eq!(chat.closed_rows(), rows);
    chat.done().await;
    assert_eq!(text(&chat.say("session").await), "resume");
}

#[tokio::test]
async fn made_up_sessions_should_stay_as_they_were() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 3, 500);
    let server = Server::start(folder.path());
    let sessions = server.get("/sessions").json()["sessions"].clone();
    let status = |id: &str| {
        let session = sessions.as_array().unwrap().iter().find(|s| s["id"] == id);
        session.unwrap()["status"].clone()
    };
    assert_eq!(
        (status("s1"), status("s3")),
        (json!("running"), json!("needs_you"))
    );
    assert!(
        sessions
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["live"] == false)
    );

    let mut socket = server.connect().await;
    socket.subscribe("s1", 500).await;
    socket
        .send(json!({ "type": "prompt", "sessionId": "s1", "text": "hello" }))
        .await;
    let events = socket.next_of("events").await["events"].clone();
    assert_eq!(events.as_array().unwrap().len(), 1);
    assert_eq!(events[0]["kind"], "user");
    socket
        .send(json!({ "type": "stop", "sessionId": "s1" }))
        .await;
    assert_eq!(socket.next_of("error").await["sessionId"], "s1");
    // Without the flag, there are no agents.
    assert_eq!(server.get("/agents").json(), json!({ "agents": [] }));
    let body = json!({ "agent": "claude", "folder": folder.path(), "text": "x" });
    assert_eq!(server.try_post("/sessions", &body).status, 400);
}

#[tokio::test]
async fn dropped_connections_should_lose_and_repeat_nothing_in_a_real_turn() {
    let home = Home::new(&[]);
    let mut chat = home.start("burst").await;
    let mut drops = 0;
    // `until` checks every event number, also across connections.
    'turn: loop {
        for _ in 0..=drops % 4 {
            if chat.events.iter().any(|event| event["status"] == "done") {
                break 'turn;
            }
            chat.until(|_| true).await;
        }
        // Without a goodbye.
        chat.socket = home.server.connect().await;
        let last = chat.events.len() as i64;
        chat.socket.subscribe(&chat.id, last).await;
        drops += 1;
    }
    assert!(drops > 30, "only {drops} drops");
    let expected: String = (1..=3_000).map(|count| format!("{count} ")).collect();
    assert_eq!(text(&chat.events), expected.trim_end());
    let deltas = chat.events.iter().filter(|e| e["kind"] == "text_delta");
    let deltas = deltas.count();
    assert!(
        deltas < 1_500,
        "{deltas} events: small pieces were not joined"
    );
    let rows = chat.closed_rows();
    assert_eq!(rows[1]["text"], expected);
}

// ---- Safety ----

#[tokio::test]
async fn the_agent_should_get_no_token_and_no_files() {
    let home = Home::new(&[]);
    let mut socket = home.server.connect().await;
    socket.open_terminal(1, "shell").await;
    let _others = [home.server.connect().await, home.server.connect().await];
    let mut chat = home.start("env").await;
    let names = text(&chat.done().await);
    assert!(names.lines().any(|name| name == "PATH"));
    assert!(!names.contains("ADE_"), "{names}");
    assert_eq!(text(&chat.say("files").await), "0\n1\n2");
}

#[tokio::test]
async fn nothing_should_show_the_token() {
    let home = Home::new(&["--noisy"]);
    let token = &home.server.token;
    assert_eq!(token.len(), 64);
    let mut socket = home.server.connect().await;
    socket.open_terminal(1, "shell").await;
    let mut chat = home.start("hello").await;
    chat.done().await;
    // The database, the logs and everything else. First, because `find` saves what it looks for.
    assert!(folder_contains(home.folder.path(), "hello"));
    assert!(!folder_contains(home.folder.path(), token));

    // The search works: each of these is where it should be.
    assert_eq!(text(&chat.say("find HOME=").await), "environment, server");
    assert_eq!(text(&chat.say("find --noisy").await), "arguments");
    assert_eq!(text(&chat.say("find --agents").await), "server");
    assert_eq!(text(&chat.say(&format!("find {token}")).await), "nowhere");
}

#[tokio::test]
async fn no_process_should_stay_behind() {
    let mut home = Home::new(&[]);
    let mut pids = Vec::new();
    // One during a turn, and one that rests after it. Both have a stubborn child.
    for stop in [false, true] {
        let mut chat = home.start("child").await;
        chat.until(|event| event["kind"] == "text_delta").await;
        let answer = text(&chat.events);
        pids.push(answer.split_whitespace().nth(1).unwrap().to_owned());
        if stop {
            chat.stop().await;
            chat.done().await;
        }
    }
    pids.extend(agents_of(&home.server));
    assert_eq!(pids.len(), 4);
    assert!(pids.iter().all(|pid| is_alive(pid)));
    let start = Instant::now();
    home.server.signal("-TERM");
    assert!(home.server.child.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(3));
    for pid in &pids {
        assert!(!is_alive(pid), "{pid} is still running");
    }
}

#[tokio::test]
async fn the_agent_should_be_in_the_mode_that_asks() {
    for flags in [&[][..], &["--only-modes"]] {
        let home = Home::new(flags);
        let mut chat = home.start("mode").await;
        let events = chat.done().await;
        assert_eq!((text(&events).as_str(), notices(&events)), ("ask", vec![]));
        // The agent changes it by itself. The next message changes it back.
        chat.say("switch").await;
        assert_eq!(text(&chat.say("mode").await), "ask");
    }
    for flags in [
        &["--ignore-mode"][..],
        &["--ignore-mode", "--only-modes"],
        &["--no-modes"],
    ] {
        let home = Home::new(flags);
        let mut chat = home.start("hello").await;
        let events = chat.done().await;
        let notice = notices(&events)[0];
        assert!(notice.contains("did not switch to the mode"), "{notice}");
        assert_eq!(text(&events), "", "the task was sent");
        chat.closed_rows();
    }

    // Without `askMode`, the agent keeps its own mode, and the user reads that once.
    let home = Home::new(&[]);
    let mut chat = home.start_with("plain", "mode").await;
    let events = chat.done().await;
    assert_eq!(notices(&events), ["Pretend decides by itself when to ask"]);
    assert_eq!(text(&events), "auto");
    assert_eq!(notices(&chat.say("mode").await), [""; 0]);
}

#[tokio::test]
async fn a_bad_folder_or_agent_should_be_refused() {
    let home = Home::new(&[]);
    let root = home.folder.path();
    std::fs::write(root.join("file"), "").unwrap();
    let project = home.project();
    let data = root.canonicalize().unwrap();
    let parent = data.parent().unwrap();
    std::os::unix::fs::symlink(&data, project.join("home")).unwrap();
    let refused = [
        json!({ "agent": "fake", "folder": "project", "text": "x" }),
        json!({ "agent": "fake", "folder": "/no/such/folder", "text": "x" }),
        json!({ "agent": "fake", "folder": root.join("file"), "text": "x" }),
        json!({ "agent": "fake", "folder": "/", "text": "x" }),
        // The home folder, also through a link and through `..`, and a folder around it.
        json!({ "agent": "fake", "folder": root, "text": "x" }),
        json!({ "agent": "fake", "folder": project.join("home"), "text": "x" }),
        json!({ "agent": "fake", "folder": project.join(".."), "text": "x" }),
        json!({ "agent": "fake", "folder": parent, "text": "x" }),
        json!({ "agent": "nobody", "folder": project, "text": "x" }),
        json!({ "agent": "fake", "folder": project, "text": " \n" }),
        json!({ "agent": "fake", "folder": project }),
    ];
    for body in &refused {
        let answer = home.server.try_post("/sessions", body);
        assert_eq!(answer.status, 400, "{body}");
        assert!(answer.json()["error"].as_str().unwrap().len() > 10);
    }
    assert_eq!(
        home.server.get("/sessions").json(),
        json!({ "sessions": [] })
    );
    let unknown = home
        .server
        .raw("POST", "/sessions", &[("Host", "localhost")], "{}");
    assert_eq!(unknown.status, 401);
}

#[tokio::test]
async fn at_most_four_agents_should_run() {
    let home = Home::new(&[]);
    let mut chats = Vec::new();
    for _ in 0..4 {
        let mut chat = home.start("slow").await;
        chat.until(|event| event["kind"] == "text_delta").await;
        chats.push(chat);
    }
    let mut fifth = home.start("hello").await;
    let notice = "4 agents are already working. Stop one, or wait until one is done";
    assert_eq!(notices(&fifth.done().await), [notice]);

    // An agent that rests makes room, and its session continues later.
    chats[2].stop().await;
    chats[2].done().await;
    assert!(text(&fifth.say("hello").await).starts_with("Hello!"));
    let agents: HashSet<_> = agents_of(&home.server).into_iter().collect();
    assert_eq!(agents.len(), 4);
    assert_eq!(text(&chats[2].say("session").await), "resume");
    assert_eq!(agents_of(&home.server).len(), 4);
}

#[test]
fn agents_should_not_mix_with_bench_a_given_token_or_a_bad_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("agents.json");
    let run = |json: &str, more: &[&str], token: Option<&str>| {
        std::fs::write(&file, json).unwrap();
        std::process::Command::new(env!("CARGO_BIN_EXE_ade-daemon"))
            .env_remove("ADE_TOKEN")
            .envs(token.map(|token| ("ADE_TOKEN", token)))
            .args(["--port", "0", "--data"])
            .arg(folder.path())
            .arg("--agents")
            .arg(&file)
            .args(more)
            .output()
            .unwrap()
    };
    assert!(!run("{}", &["--bench"], None).status.success());
    for token in ["made-up", ""] {
        let refused = run("{}", &[], Some(token));
        assert!(!refused.status.success() && refused.stdout.is_empty());
        let error = String::from_utf8(refused.stderr).unwrap();
        assert!(
            error.contains("ADE_TOKEN cannot be used with --agents"),
            "{error}"
        );
        assert!(!error.contains("made-up"));
    }
    for bad in [
        "",
        "[]",
        r#"{"a":{"name":"A"}}"#,
        r#"{"a":{"name":"A","command":"a","shell":1}}"#,
    ] {
        assert!(!run(bad, &[], None).status.success(), "{bad}");
    }
}
