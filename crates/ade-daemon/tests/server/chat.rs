//! Images, messages that wait, the plan, and turns. `docs/chat.md` is the contract.

use std::os::unix::fs::symlink;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::changes::repository;

/// A PNG file as far as the server looks at it.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    file.extend(width.to_be_bytes());
    file.extend(height.to_be_bytes());
    file
}

impl Chat<'_> {
    /// Waits until the messages that wait look like this.
    pub async fn waiting(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.socket.next_of("waiting").await;
            assert_eq!(message["sessionId"], self.id);
            if wanted(&message) {
                return message;
            }
        }
    }

    async fn send_when(&mut self, text: &str, when: &str) {
        self.command(json!({ "type": "prompt", "text": text, "when": when }))
            .await;
    }

    fn turns(&self) -> Vec<Value> {
        let path = format!("/sessions/{}/turns", self.id);
        let turns = self.server.get(&path).json()["turns"].clone();
        turns.as_array().unwrap().clone()
    }

    /// Waits until this many turns have ended, and no other one runs.
    async fn turns_end(&mut self, count: usize) {
        for _ in 0..600 {
            let turns = self.turns();
            assert!(turns.len() <= count, "{turns:?}");
            if turns.len() == count && !turns[count - 1]["end"].is_null() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("{count} turns did not end: {:?}", self.turns());
    }

    /// The text of the rows of this type.
    fn texts(&self, kind: &str) -> Vec<String> {
        let page = self.page();
        let rows = page["rows"].as_array().unwrap().iter();
        rows.filter(|row| row["type"] == kind)
            .map(|row| row["text"].as_str().unwrap().to_owned())
            .collect()
    }
}

pub fn messages(waiting: &Value) -> Vec<&str> {
    let messages = waiting["messages"].as_array().unwrap().iter();
    messages.map(|m| m["text"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn checks_should_come_from_exit_codes() {
    let home = Home::new(&[]);
    let mut chat = home.start("All my tests passed").await;
    chat.done().await;
    chat.say("runs\n1 pnpm test\n2 pnpm typecheck\n- pnpm lint\nedit x\n0 pnpm test\n0 ls\n0 pnpm build | tail")
        .await;
    let turns = chat.turns();
    // The agent only wrote so.
    assert!(turns[0].get("checks").is_none());
    let start = turns[1]["start"].as_i64().unwrap();
    let check = |at: i64, kind: &str, command: &str, state: &str, code: Value, since: bool| json!({ "row": start + at, "kinds": [kind], "command": command, "state": state, "exitCode": code, "changedSince": since });
    assert_eq!(
        turns[1]["checks"],
        json!([
            check(2, "types", "pnpm typecheck", "failed", json!(2), true),
            check(3, "lint", "pnpm lint", "unknown", json!(null), true),
            check(5, "tests", "pnpm test", "passed", json!(0), false),
            check(7, "build", "pnpm build | tail", "unknown", json!(0), false),
        ])
    );
    let rows = chat.closed_rows();
    let tools: Vec<_> = rows.iter().filter(|row| row["type"] == "tool").collect();
    assert_eq!(tools[0]["exitCode"], 1);
    assert!(tools[2].get("exitCode").is_none());
}

// ---- Images ----

#[tokio::test]
async fn images_of_the_user_should_reach_the_agent() {
    let home = Home::new(&[]);
    let server = &home.server;
    let file = png(300, 200);
    let answer = server.upload("/images?name=%2Fa%2Fshot%201.png", &file);
    let image = answer.json()["image"].clone();
    let id = image["id"].as_str().unwrap();
    assert_eq!(
        image,
        json!({
            "id": id, "type": "image/png", "width": 300, "height": 200, "bytes": 24,
            "name": "shot 1.png",
        })
    );
    let given = server.get(&format!("/images/{id}"));
    assert_eq!(given.bytes, file);
    for header in [
        "content-type: image/png",
        "x-content-type-options: nosniff",
        "cache-control: private, max-age=31536000, immutable",
    ] {
        assert!(given.head.contains(header), "{}", given.head);
    }
    assert_eq!(server.get("/images/..%2Fade.sqlite3").status, 404);

    for bad in [
        b"".to_vec(),
        b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        png(0, 1),
        png(10_001, 5_000),
        [png(1, 1), vec![0; 10 * 1024 * 1024]].concat(),
    ] {
        let refused = server.upload("/images", &bad);
        assert_eq!(refused.status, 400);
        assert!(refused.json()["error"].is_string());
    }

    // Without text, the image gives the session its name.
    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "", "images": [id] }))
        .await;
    assert_eq!(text(&chat.done().await), "[image/png, 24 bytes]");
    let page = chat.page();
    assert_eq!(page["session"]["title"], "shot 1.png");
    assert_eq!(page["session"]["seesImages"], true);
    assert_eq!(page["rows"][0]["images"], json!([image]));
    let all = server.get(&format!("/sessions/{}/images", chat.id)).json();
    assert_eq!(all, json!({ "images": [{ "row": 0, "image": image }] }));
    assert_eq!(
        server.get("/agents").json()["agents"][0]["seesImages"],
        true
    );

    // Nothing is sent when one of them is unknown, or when there are too many.
    for images in [json!([id, "0".repeat(64)]), json!(vec![id; 11])] {
        chat.command(json!({ "type": "prompt", "text": "x", "images": images }))
            .await;
        chat.error().await;
    }
    chat.command(json!({ "type": "prompt", "text": " " })).await;
    assert_eq!(chat.error().await, "write a message first");
    assert_eq!(chat.turns().len(), 1);
}

#[tokio::test]
async fn an_agent_that_sees_no_images_should_get_the_path() {
    let home = Home::new(&["--no-images"]);
    let answer = home.server.upload("/images?name=a.png", &png(3, 2));
    let id = answer.json()["image"]["id"].clone();
    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "blocks", "images": [id] }))
        .await;
    let said = text(&chat.done().await);
    let path = said.strip_prefix("blocks The user added an image: ");
    assert_eq!(std::fs::read(path.unwrap()).unwrap(), png(3, 2));
    assert_eq!(chat.page()["session"]["seesImages"], false);
}

#[tokio::test]
async fn comments_should_reach_the_agent_after_their_image() {
    let home = Home::new(&[]);
    let upload = |name: &str, file: &[u8]| {
        let answer = home.server.upload(&format!("/images?name={name}"), file);
        answer.json()["image"]["id"].as_str().unwrap().to_owned()
    };
    let (one, two) = (
        upload("one.png", &png(400, 200)),
        upload("two.png", &png(50, 60)),
    );
    let mut chat = home.start("hello").await;
    chat.done().await;
    let comment = |image: &str, x: i64, text: &str| json!({ "image": image, "x": x, "y": 0, "width": 0, "height": 0, "text": text });
    let prompt = |text: &str, comments: Value| json!({ "type": "prompt", "text": text, "images": [one, two], "comments": comments });

    let comments = json!([
        comment(&two, 1_000, "Blue"),
        comment(&one, 5, "Larger"),
        comment(&two, 0, "Red")
    ]);
    chat.command(prompt("", comments.clone())).await;
    let said = text(&chat.done().await);
    let parts = [
        "[image/png, 24 bytes]",
        "\"one.png\" (400 × 200 pixels)",
        "1. The point at the top left, 0.5% across and 0% down: Larger",
        "[image/png, 24 bytes]",
        "\"two.png\" (50 × 60 pixels)",
        "1. The point at the top right, 100% across and 0% down: Blue",
        "2. The point at the top left, 0% across and 0% down: Red",
    ];
    let mut rest = &*said;
    for part in parts {
        rest = rest.split_once(part).unwrap_or_else(|| panic!("{said}")).1;
    }
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap();
    let row = rows.iter().rfind(|row| row["type"] == "user").unwrap();
    assert_eq!(row["comments"], comments);
    assert!(rows[0].get("comments").is_none());

    // Nothing is sent when one of them is wrong.
    let count = rows.len();
    for bad in [
        comment(&one, 1_001, "x"),
        comment("other", 0, "x"),
        comment(&one, 0, " "),
    ] {
        chat.command(prompt("x", json!([bad]))).await;
        chat.error().await;
    }
    assert_eq!(chat.page()["rows"].as_array().unwrap().len(), count);

    // A message that waits keeps them.
    chat.command(json!({ "type": "prompt", "text": "slow 300" }))
        .await;
    chat.command(prompt("later", comments.clone())).await;
    let waiting = chat.waiting(|w| messages(w) == ["later"]).await;
    assert_eq!(waiting["messages"][0]["comments"], comments);
    chat.turns_end(4).await;
}

#[tokio::test]
async fn images_of_the_agent_should_be_shown_or_named() {
    let home = Home::new(&[]);
    let mut chat = home.start("image 3").await;
    let events = chat.done().await;
    let images: Vec<_> = events.iter().filter(|e| e["kind"] == "image").collect();
    assert_eq!(images.len(), 3);
    for event in &images {
        assert_eq!(event["rowId"], images[0]["rowId"]);
        assert_eq!(event["index"], 1);
    }
    let rows = chat.closed_rows();
    assert_eq!(rows[1]["type"], "images");
    assert_eq!(rows[1]["images"][2], images[2]["image"]);
    assert_eq!(rows[1]["images"][1]["height"], 640);

    chat.say("tool-image").await;
    let rows = chat.closed_rows();
    let tool = rows.iter().find(|row| row["type"] == "tool").unwrap();
    assert_eq!(tool["images"].as_array().unwrap().len(), 2);
    assert_eq!(tool["images"][1]["name"], "second.png");
    let id = tool["images"][0]["id"].as_str().unwrap();
    assert_eq!(home.server.get(&format!("/images/{id}")).status, 200);
    let turns = chat.turns();
    assert_eq!(
        (&turns[0]["images"], &turns[1]["images"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(turns[0]["keep"], json!([0, 1, 2]));

    // Only real image files inside the folder, and never through a link.
    assert_eq!(text(&chat.say("image-bad").await), "[image: chart.png]");
    let project = home.project();
    let outside = home.folder.path().canonicalize().unwrap().join("out");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.png"), png(9, 9)).unwrap();
    std::fs::write(project.join("a b.png"), png(5, 4)).unwrap();
    std::fs::write(project.join("text.png"), "no image").unwrap();
    symlink(outside.join("secret.png"), project.join("file-link.png")).unwrap();
    symlink(&outside, project.join("link")).unwrap();
    let folder = project.to_str().unwrap();
    for uri in [
        format!("{folder}/a b.png"),
        format!("file://{folder}/a%20b.png"),
        "a b.png".to_owned(),
    ] {
        let events = chat.say(&format!("image-link {uri}")).await;
        let image = events.iter().find(|e| e["kind"] == "image").unwrap();
        assert_eq!(image["image"]["width"], 5, "{uri}");
    }
    for uri in [
        format!("{}/secret.png", outside.display()),
        "../out/secret.png".to_owned(),
        "link/secret.png".to_owned(),
        "file-link.png".to_owned(),
        "text.png".to_owned(),
        "missing.png".to_owned(),
        format!("http://127.0.0.1:{}/secret.png", home.server.port),
    ] {
        let events = chat.say(&format!("image-link {uri}")).await;
        let name = uri.rsplit('/').next().unwrap();
        assert_eq!(text(&events), format!("[image: {name}]"), "{uri}");
    }
}

#[tokio::test]
async fn unused_images_should_go_after_a_day() {
    let mut home = Home::new(&[]);
    let add = |home: &Home, width| {
        let image = home.server.upload("/images", &png(width, 1)).json()["image"].clone();
        image["id"].as_str().unwrap().to_owned()
    };
    let (used, waits, old, new) = (add(&home, 1), add(&home, 2), add(&home, 3), add(&home, 4));
    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "slow", "images": [used] }))
        .await;
    chat.command(json!({ "type": "prompt", "text": "later", "images": [waits] }))
        .await;
    chat.waiting(|w| messages(w) == ["later"]).await;
    drop(chat);
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    let day = 24 * 60 * 60 * 1000;
    conn.execute(
        "UPDATE images SET added_at = added_at - ?1 WHERE id != ?2",
        rusqlite::params![day + 1, new],
    )
    .unwrap();
    drop(conn);
    let images = home.folder.path().join("images");
    let file = images.join(format!("{old}.png"));
    let time = std::time::SystemTime::now() - Duration::from_millis(day as u64 + 1);
    std::fs::File::open(&file)
        .unwrap()
        .set_modified(time)
        .unwrap();
    home.restart();
    for (id, status) in [(&used, 200), (&waits, 200), (&old, 404), (&new, 200)] {
        assert_eq!(home.server.get(&format!("/images/{id}")).status, status);
    }
    assert!(!file.exists());
    assert_eq!(std::fs::read_dir(images).unwrap().count(), 3);
}

// ---- Messages that wait ----

#[tokio::test]
async fn messages_should_wait_and_then_go_in_order() {
    let home = Home::new(&["--no-steering"]);
    let mut chat = home.start("slow 600").await;
    let empty = chat.waiting(|_| true).await;
    assert_eq!(
        (&empty["paused"], messages(&empty)),
        (&json!(false), vec![])
    );
    // This agent cannot read a message in the middle, so both wait for the end.
    chat.send_when("one", "next_step").await;
    chat.send("two").await;
    let waiting = chat.waiting(|w| messages(w).len() == 2).await;
    assert_eq!(waiting["messages"][0]["when"], "next_step");
    assert_eq!(waiting["messages"][1]["when"], "after_turn");
    assert_eq!(chat.texts("user"), ["slow 600"]);
    assert_eq!(chat.page()["session"]["steers"], false);

    // The message is in the chat before it is gone from here.
    let mut seen = false;
    loop {
        let message = chat.socket.next().await.unwrap();
        seen |= message.to_string().contains(r#""text":"one","#) && message["type"] == "events";
        if message["type"] == "waiting" && messages(&message) == ["two"] {
            assert!(seen);
            break;
        }
    }
    chat.turns_end(3).await;
    assert_eq!(chat.texts("user"), ["slow 600", "one", "two"]);
    assert_eq!(chat.texts("text")[1..], ["You said: one", "You said: two"]);
    assert_eq!(chat.texts("notice"), [""; 0]);
}

#[tokio::test]
async fn nothing_should_start_by_itself_after_a_stop() {
    let home = Home::new(&["--no-steering"]);
    let mut chat = home.start("slow").await;
    chat.send("one").await;
    chat.send("two").await;
    chat.waiting(|w| messages(w) == ["one", "two"]).await;
    chat.stop().await;
    let paused = chat.waiting(|w| w["paused"] == true).await;
    assert_eq!(messages(&paused), ["one", "two"]);
    chat.turns_end(1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(chat.turns().len(), 1);
    let settle = format!("/sessions/{}/settle", chat.id);
    let refused = home.server.try_post(&settle, &json!({ "settled": true }));
    assert_eq!(refused.status, 409);

    // What the user sends by hand goes first, and the others follow.
    chat.send("now").await;
    chat.turns_end(4).await;
    assert_eq!(chat.texts("user"), ["slow", "now", "one", "two"]);
    home.server.post(&settle, &json!({ "settled": true }));
}

#[tokio::test]
async fn nothing_should_start_by_itself_after_a_problem() {
    for problem in ["error", "crash", "signed-out", "refuse", "cut-off"] {
        let home = Home::new(&["--no-steering"]);
        let mut chat = home.start("slow 400").await;
        chat.send(problem).await;
        chat.send("later").await;
        chat.waiting(|w| messages(w).len() == 2).await;
        let paused = chat.waiting(|w| w["paused"] == true).await;
        assert_eq!(messages(&paused), ["later"], "{problem}");
        chat.turns_end(2).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(chat.turns().len(), 2, "{problem}");
        chat.command(json!({ "type": "waiting_resume" })).await;
        chat.turns_end(3).await;
        assert_eq!(chat.texts("text").last().unwrap(), "You said: later");
    }
}

#[tokio::test]
async fn messages_should_survive_a_restart_and_wait_for_the_user() {
    let mut home = Home::new(&["--no-steering"]);
    let wait = json!({ "item": "setting/after-restart", "content": "wait" });
    home.server.post("/shared/items", &wait);
    let mut chat = home.start("slow").await;
    chat.send("one").await;
    chat.waiting(|w| messages(w) == ["one"]).await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    let waiting = chat.waiting(|_| true).await;
    assert_eq!(
        (&waiting["paused"], messages(&waiting)),
        (&json!(true), vec!["one"])
    );
    chat.turns_end(1).await;
    // Something else wakes the session.
    chat.stop().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(chat.turns().len(), 1);
    chat.command(json!({ "type": "waiting_resume" })).await;
    chat.turns_end(2).await;
    assert_eq!(chat.texts("user"), ["slow", "one"]);
}

#[tokio::test]
async fn a_message_should_be_taken_back_or_sent_now() {
    let home = Home::new(&["--no-steering"]);
    let mut chat = home.start("slow").await;
    for number in 1..=20 {
        chat.send(&number.to_string()).await;
    }
    let all = chat.waiting(|w| messages(w).len() == 20).await;
    chat.send("21").await;
    assert_eq!(chat.error().await, "20 messages already wait");
    for message in &all["messages"].as_array().unwrap()[..18] {
        chat.command(json!({ "type": "waiting_remove", "id": message["id"] }))
            .await;
    }
    chat.waiting(|w| messages(w) == ["19", "20"]).await;
    chat.command(json!({ "type": "waiting_remove", "id": all["messages"][0]["id"] }))
        .await;
    assert_eq!(chat.error().await, "This message does not wait any more");

    // The turn stops for it, and the other one follows, because nothing went wrong.
    chat.command(json!({ "type": "waiting_now", "id": all["messages"][19]["id"] }))
        .await;
    chat.turns_end(3).await;
    assert_eq!(chat.texts("user"), ["slow", "20", "19"]);
    assert_eq!(chat.texts("notice"), ["Stopped"]);
}

#[tokio::test]
async fn an_agent_should_read_a_message_at_the_next_step() {
    let home = Home::new(&[]);
    let mut chat = home.start("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    assert_eq!(chat.page()["session"]["steers"], true);
    chat.send("after").await;
    chat.send_when("note", "next_step").await;
    // A busy server joins small pieces of text, so this can come with others around it.
    chat.until(|event| {
        let text = event["text"].as_str();
        text.is_some_and(|text| text.contains("Read: note\n"))
    })
    .await;
    assert_eq!(chat.texts("user"), ["slow", "note"]);
    // The other one goes into the turn too, when the user says so.
    chat.send("finish").await;
    let waiting = chat.waiting(|w| messages(w) == ["after", "finish"]).await;
    chat.command(json!({ "type": "waiting_now", "id": waiting["messages"][1]["id"] }))
        .await;
    chat.turns_end(2).await;
    assert_eq!(chat.texts("user"), ["slow", "note", "finish", "after"]);
    let turns = chat.turns();
    let turn = &turns[0];
    let rows = chat.page()["rows"].as_array().unwrap().clone();
    let position = |text| json!(rows.iter().position(|row| row["text"] == text).unwrap());
    for text in ["slow", "note", "finish"] {
        assert!(turn["keep"].as_array().unwrap().contains(&position(text)));
    }
    assert_eq!(turns[1]["start"], position("after"));
}

#[tokio::test]
async fn a_message_that_cannot_go_into_the_turn_should_not_get_lost() {
    let home = Home::new(&["--steering=fail"]);
    let mut chat = home.start("slow 500").await;
    chat.send_when("one", "next_step").await;
    chat.waiting(|w| w["messages"][0]["when"] == "after_turn")
        .await;
    chat.turns_end(2).await;
    assert_eq!(chat.texts("user"), ["slow 500", "one"]);

    let home = Home::new(&["--steering=late"]);
    let mut chat = home.start("slow 500").await;
    chat.send_when("one", "next_step").await;
    chat.turns_end(2).await;
    assert_eq!(chat.texts("user"), ["slow 500", "one"]);

    // Nobody knows whether the agent has it, so it must not go twice by itself.
    let home = Home::new(&["--steering=silent"]);
    let mut chat = home.start("slow 300").await;
    chat.send_when("one", "next_step").await;
    let waiting = chat.waiting(|w| messages(w) == ["one"]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    chat.command(json!({ "type": "waiting_remove", "id": waiting["messages"][0]["id"] }))
        .await;
    assert!(chat.error().await.contains("already getting"));
    chat.waiting(|w| w["paused"] == true).await;
    chat.turns_end(1).await;
}

// ---- Plan and turns ----

#[tokio::test]
async fn a_plan_should_have_one_row_for_each_turn() {
    let home = Home::new(&[]);
    let mut chat = home.start("plan-slow").await;
    let events = chat.until(|event| event["kind"] == "plan").await;
    let plan = events.iter().find(|event| event["kind"] == "plan").unwrap();
    assert_eq!(plan["index"], 1);
    assert_eq!(
        plan["entries"][2],
        json!({ "text": "Write the migration", "status": "in_progress" })
    );
    let page = chat.page();
    assert_eq!(page["plan"], plan["entries"]);
    assert_eq!(page["rows"][1]["entries"], plan["entries"]);
    chat.stop().await;
    chat.done().await;
    assert_eq!(chat.page()["plan"], Value::Null);

    let events = chat.say("plan").await;
    let plans: Vec<_> = events.iter().filter(|e| e["kind"] == "plan").collect();
    assert_eq!(plans.len(), 6, "a plan that is the same is no news");
    assert!(
        plans
            .iter()
            .all(|event| event["rowId"] == plans[0]["rowId"])
    );
    let rows = chat.closed_rows();
    assert_eq!(rows.iter().filter(|row| row["type"] == "plan").count(), 2);
    assert_eq!(rows.last().unwrap()["text"], "All steps are done.");
}

#[tokio::test]
async fn small_steps_should_fold_while_the_agent_works() {
    let home = Home::new(&[]);
    let mut chat = home.start("work 5 slow").await;
    // The message, the first text, five tools, and the text that goes on.
    let small = loop {
        let message = chat.socket.next_of("turn").await;
        let turn = &message["turn"];
        assert!(turn["end"].is_null(), "{turn}");
        if let Some(small) = turn.get("small")
            && small[0]["end"] == 6
        {
            break small.clone();
        }
    };
    assert_eq!(small.as_array().unwrap().len(), 1);
    assert_eq!(small[0]["start"], 2);
    assert!(small[0]["ms"].as_i64().unwrap() >= 0);
    assert_eq!(chat.turns()[0]["small"], small);
    chat.stop().await;
    chat.turns_end(1).await;
    assert_eq!(chat.turns()[0]["small"], small);

    // Two are too few, and a command or a change is no small step.
    for (say, turns) in [("work 2", 2), ("runs\n0 ls\n0 ls\nedit x\n0 ls", 3)] {
        chat.send(say).await;
        chat.turns_end(turns).await;
        assert!(chat.turns()[turns - 1].get("small").is_none(), "{say}");
    }
    let rows = chat.closed_rows();
    let tools: Vec<_> = rows.iter().filter(|row| row["type"] == "tool").collect();
    assert!(tools.iter().all(|row| row["ms"].is_i64()), "{tools:?}");
}

#[tokio::test]
async fn a_turn_should_know_what_stays_visible() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = home.start("work 4").await;
    let started = chat.socket.next_of("turn").await;
    assert_eq!(started["sessionId"], chat.id);
    chat.turns_end(1).await;
    let turn = chat.turns().remove(0);
    // The message, the first text, four tools, and the last text.
    assert_eq!(
        (
            &turn["start"],
            &turn["end"],
            &turn["steps"],
            &turn["images"]
        ),
        (&json!(0), &json!(6), &json!(4), &json!(0))
    );
    assert_eq!(
        (&turn["keep"], &turn["changed"]),
        (&json!([0, 6]), &json!(false))
    );
    assert!(turn["endedAt"].as_i64() >= turn["startedAt"].as_i64());

    // The app hears about it when the files have changed.
    chat.send("write b.txt Made up").await;
    loop {
        let message = chat.socket.next_of("turn").await;
        if message["turn"]["start"] == 7 && message["turn"]["changed"] == true {
            break;
        }
    }
    chat.turns_end(2).await;

    chat.send("ask").await;
    loop {
        let page = chat.page();
        let ask = page["rows"].as_array().unwrap().last().unwrap().clone();
        if ask["type"] == "ask" {
            chat.answer(&json!({ "rowId": ask["id"] }), "reject").await;
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    chat.turns_end(3).await;
    chat.send("error").await;
    chat.turns_end(4).await;
    let turns = chat.turns();
    let rows = chat.closed_rows();
    let kept = |turn: &Value| -> Vec<String> {
        let keep = turn["keep"].as_array().unwrap().iter();
        keep.map(|index| {
            rows[index.as_u64().unwrap() as usize]["type"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect()
    };
    assert_eq!(kept(&turns[2]), ["user", "ask", "text"]);
    assert_eq!(kept(&turns[3]), ["user", "notice"]);
    assert_eq!(turns[3]["changed"], false);
    assert!(Path::new(&home.project()).join("b.txt").exists());
}

/// Sends these steps as an agent says them, and gives the small steps of that turn.
async fn small_of(chat: &mut Chat<'_>, turns: usize, steps: &[Value]) -> Value {
    let updates: Vec<_> = steps
        .iter()
        .enumerate()
        .map(|(number, step)| {
            let mut update = json!({
                "sessionUpdate": "tool_call", "toolCallId": format!("step-{turns}-{number}"),
                "title": "Look at a file", "status": "completed",
            });
            for (name, value) in step.as_object().unwrap() {
                update[name] = value.clone();
            }
            update
        })
        .chain([json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Done." } })])
        .collect();
    chat.send(&format!(
        "usage {}",
        json!({ "updates": updates, "usage": {} })
    ))
    .await;
    chat.turns_end(turns).await;
    chat.turns()[turns - 1]["small"].clone()
}

#[tokio::test]
async fn a_command_should_not_hide_in_small_steps() {
    let home = Home::new(&[]);
    let mut chat = home.start("work 1").await;
    chat.turns_end(1).await;
    let read = json!({ "kind": "read" });
    let usual = small_of(&mut chat, 2, &[read.clone(), read.clone(), read.clone()]).await;
    assert!(usual.is_array(), "{usual}");
    let command = json!({ "kind": "read", "rawInput": { "command": "rm -rf build" } });
    let small = small_of(&mut chat, 3, &[read.clone(), command, read.clone()]).await;
    assert!(
        small.is_null(),
        "a command is one of the tool calls: {small}"
    );
}

#[tokio::test]
async fn a_change_should_not_hide_in_small_steps() {
    let home = Home::new(&[]);
    let mut chat = home.start("work 1").await;
    chat.turns_end(1).await;
    let read = json!({ "kind": "read" });
    let change = json!({ "kind": "think", "content": [{ "type": "diff", "path": "/p/a", "oldText": "a", "newText": "b" }] });
    let small = small_of(&mut chat, 2, &[read.clone(), change, read.clone()]).await;
    assert!(
        small.is_null(),
        "a change is one of the tool calls: {small}"
    );
}

#[tokio::test]
async fn a_step_that_ended_badly_should_not_hide_in_small_steps() {
    let home = Home::new(&[]);
    let mut chat = home.start("work 1").await;
    chat.turns_end(1).await;
    let read = json!({ "kind": "read" });
    let bad = json!({ "kind": "search", "_meta": { "terminal_exit": { "exit_code": 2 } } });
    let small = small_of(&mut chat, 2, &[read.clone(), bad, read.clone()]).await;
    let rows = chat.closed_rows();
    assert!(rows.iter().any(|row| row["result"] == "exit 2"), "{rows:?}");
    assert!(small.is_null(), "exit 2 is one of the tool calls: {small}");
}
