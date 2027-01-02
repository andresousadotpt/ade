//! Agents that use another server. `docs/links.md` is the contract. Everything runs on this
//! computer: three servers with pretend agents, each with its own folder.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::changes::{commit_all, git, repository};
use crate::issues;
use crate::shared::item_of;
use crate::support::{Answer, PATIENCE, assert_ends, lasting_port};

/// A server of the group, with the project.
pub struct Member {
    pub home: Home,
    pub id: String,
}

fn shared(home: &Home) -> Value {
    home.server.get("/shared").json()
}

pub async fn until(home: &Home, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + PATIENCE;
    loop {
        let now = shared(home);
        if is_so(&now) {
            return now;
        }
        assert!(Instant::now() < end, "no {what}: {now:#}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

impl Member {
    fn new(name: &str) -> Self {
        let port = lasting_port().to_string();
        let home = Home::with(&[], &["--machine-port", &port, "--tool-seconds", "20"]);
        let id = shared(&home)["me"].as_str().unwrap().to_owned();
        let about = json!({ "name": name, "addresses": [format!("http://127.0.0.1:{port}")] });
        let this = Self { home, id };
        this.set(&format!("machine/{}", this.id), about);
        this
    }

    pub fn set(&self, item: &str, content: Value) {
        let body = json!({ "item": item, "content": content });
        let answer = self.home.server.try_post("/shared/items", &body);
        assert_eq!(answer.status, 200, "{}", answer.body);
    }

    fn links(&self) -> Value {
        self.home.server.get("/links").json()
    }

    /// Opens this server up for another one, and waits until that one knows.
    pub async fn allow(&self, from: &Self, level: &str, projects: Value) {
        let item = format!("access/{}/{}", self.id, from.id);
        let right = json!({ "level": level, "projects": projects });
        self.set(&item, right.clone());
        let knows = |now: &Value| item_of(now, &item) == right;
        until(&from.home, "link", knows).await;
    }

    /// The sessions that others use.
    pub fn guests(&self) -> Vec<Value> {
        let all = self.home.server.get("/sessions").json();
        let all = all["sessions"].as_array().unwrap().iter();
        let linked = all.filter(|session| !session["link"].is_null());
        linked.cloned().collect()
    }

    /// The card that waits here.
    pub async fn card(&self) -> (String, Value) {
        let end = Instant::now() + PATIENCE;
        loop {
            for session in self.guests() {
                let id = session["id"].as_str().unwrap().to_owned();
                let waits = |row: &&Value| row["state"] == "waiting";
                if let Some(row) = self.rows(&id).iter().find(waits) {
                    return (id, row.clone());
                }
            }
            assert!(Instant::now() < end, "no card");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub fn rows(&self, session: &str) -> Vec<Value> {
        let path = format!("/sessions/{session}/rows?limit=200");
        let page = self.home.server.get(&path).json();
        page["rows"].as_array().unwrap().clone()
    }

    fn decide(&self, (session, row): &(String, Value), answer: &str) -> Answer {
        let path = format!(
            "/sessions/{session}/commands/{}",
            row["id"].as_str().unwrap()
        );
        let changes = self
            .home
            .server
            .get(&format!("/sessions/{session}/changes"));
        let body = json!({ "answer": answer, "changes": changes.json()["rev"] });
        self.home.server.try_post(&path, &body)
    }

    pub async fn says(&self, answer: &str) -> Value {
        let card = self.card().await;
        let taken = self.decide(&card, answer);
        assert_eq!(taken.status, 200, "{}", taken.body);
        card.1
    }
}

/// hetzner-1 and mac-mini have the same project, and This Mac is there too.
pub async fn three() -> [Member; 3] {
    let all = ["This Mac", "hetzner-1", "mac-mini"].map(Member::new);
    for member in &all[1..] {
        let made = all[0].home.server.post("/shared/invite", &json!({})).json();
        let body = json!({ "invitation": made["invitation"], "name": name_of(member) });
        let joined = member.home.server.try_post("/shared/join", &body);
        assert_eq!(joined.status, 200, "{}", joined.body);
    }
    for member in &all {
        let known = |now: &Value| {
            let all = now["machines"].as_array().unwrap();
            all.len() == 3 && all.iter().all(|one| one["addresses"] != json!([]))
        };
        until(&member.home, "three servers", known).await;
    }
    let project = repository(&all[1].home);
    let there = all[2].home.project();
    std::fs::remove_dir(&there).unwrap();
    let (from, to) = (project.to_str().unwrap(), there.to_str().unwrap());
    git(Path::new("/"), &["clone", "-q", from, to]);
    // A project is there after its first session.
    all[2].home.start("hello").await.done().await;
    all
}

fn name_of(member: &Member) -> String {
    let now = shared(&member.home);
    let mut all = now["machines"].as_array().unwrap().iter();
    let me = all.find(|one| one["id"] == now["me"]).unwrap();
    me["name"].as_str().unwrap().to_owned()
}

pub fn run(command: &str) -> String {
    let arguments = json!({ "server": "mac-mini", "shell_command": command });
    format!("tool run_on_server {arguments}")
}

fn write(path: &str, text: &str) -> String {
    let arguments = json!({ "server": "mac-mini", "path": path, "text": text });
    format!("tool write_on_server {arguments}")
}

fn look(arguments: Value) -> String {
    let mut arguments = arguments;
    arguments["server"] = "mac-mini".into();
    format!("tool look_on_server {arguments}")
}

/// The last thing that the agent heard.
pub fn heard(chat: &Chat<'_>) -> String {
    let rows = chat.page()["rows"].as_array().unwrap().clone();
    let last = rows.iter().rfind(|row| row["type"] == "text");
    let last = last.unwrap_or_else(|| panic!("nothing in {rows:#?}"));
    last["text"].as_str().unwrap().to_owned()
}

impl Chat<'_> {
    pub async fn does(&mut self, wanted: &str) -> String {
        self.say(wanted).await;
        heard(self)
    }
}

/// The copy of the only linked session.
pub fn copy_of(member: &Member) -> PathBuf {
    let guests = member.guests();
    assert_eq!(guests.len(), 1);
    guests[0]["folder"].as_str().unwrap().into()
}

#[tokio::test]
async fn each_rule_should_count_for_each_kind_of_action() {
    let [mac, hetzner, mini] = &three().await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;

    // Without a link, the agent has no such tools, and a call that comes anyway reaches nobody.
    let without = chat.does(&run("true")).await;
    assert!(
        without.contains("No link leads from this server"),
        "{without}"
    );
    // A link to hetzner-1 opens nothing in the other direction.
    hetzner.allow(mini, "full", Value::Null).await;
    let without = chat.does(&run("true")).await;
    assert!(
        without.contains("No link leads from this server"),
        "{without}"
    );

    let read = look(json!({ "path": "src/a.txt" }));
    let file = write("made.txt", "from hetzner-1");
    for (level, asks_for_file, asks_for_command) in [
        ("read", None, None),
        ("ask", Some(true), Some(true)),
        ("edit", Some(false), Some(true)),
        ("auto", Some(false), Some(true)),
        ("full", Some(false), Some(false)),
    ] {
        mini.allow(hetzner, level, Value::Null).await;
        let text = chat.does(&read).await;
        assert!(text.contains("line 40"), "{level}: {text}");
        // Each time another one, because a yes can count for the next time.
        let command = run(&format!("echo {level} >> log; cat log made.txt"));
        for (asks, wanted, good) in [
            (asks_for_file, &file, "ADE wrote made.txt"),
            (asks_for_command, &command, "from hetzner-1"),
        ] {
            let before = mini.guests().len();
            match asks {
                None => {
                    let text = chat.does(wanted).await;
                    assert!(text.contains("allows only reading"), "{level}: {text}");
                    assert_eq!(mini.guests().len(), before);
                }
                Some(true) => {
                    chat.send(wanted).await;
                    let row = mini.says("no").await;
                    assert_eq!(row["write"].is_null(), wanted != &file);
                    chat.done().await;
                    let text = heard(&chat);
                    assert!(text.contains("did not allow"), "{level}: {text}");
                    chat.send(wanted).await;
                    mini.says("once").await;
                    chat.done().await;
                    let text = heard(&chat);
                    assert!(text.contains(good), "{level}: {text}");
                }
                Some(false) => {
                    let text = chat.does(wanted).await;
                    assert!(text.contains(good), "{level}: {text}");
                }
            }
        }
    }
    // One session for all of it, which began with the first yes.
    let guests = mini.guests();
    assert_eq!(guests.len(), 1, "{guests:#?}");
    assert_eq!(guests[0]["title"], "hetzner-1: hello");
    assert_eq!(guests[0]["link"]["machine"], hetzner.id);
    assert_eq!(guests[0]["link"]["session"], chat.id);
    let log = std::fs::read_to_string(copy_of(mini).join("log")).unwrap();
    assert_eq!(log, "ask\nedit\nauto\nfull\n");
    // The project itself is as it was, and the third server saw nothing.
    assert_eq!(git(&mini.home.project(), &["status", "--porcelain"]), "");
    assert_eq!(git(&hetzner.home.project(), &["status", "--porcelain"]), "");
    assert!(mac.guests().is_empty() && hetzner.guests().is_empty());

    mini.allow(hetzner, "none", Value::Null).await;
    let text = chat.does(&read).await;
    assert!(text.contains("No link leads from this server"), "{text}");
}

#[tokio::test]
async fn the_code_should_arrive_as_it_is_without_secrets() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let project = hetzner.home.project();
    let value = "made-up-value-of-a-key";
    let variable = json!({
        "name": "API_KEY", "kind": "secret", "value": value, "project": null, "environment": null,
    });
    let added = json!({ "variables": [variable], "replace": false });
    hetzner.home.server.post("/variables", &added);
    let commit = commit_all(&project);
    std::fs::write(project.join("new.txt"), "new").unwrap();
    std::fs::write(project.join("src/a.txt"), "changed").unwrap();
    std::fs::write(project.join(".env"), "A=1").unwrap();
    std::fs::write(project.join("leak.txt"), format!("key {value}")).unwrap();
    std::fs::write(project.join("ignored"), "x").unwrap();

    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let text = chat
        .does(&run("ls -a; cat src/a.txt; git log --format=%H -2; pwd"))
        .await;
    assert!(text.contains("2 files that were not committed"), "{text}");
    assert!(text.contains("secrets: .env, leak.txt."), "{text}");
    assert!(
        text.contains("new.txt\n") && text.contains("changed"),
        "{text}"
    );
    assert!(text.contains(&commit), "{text}");
    let output = text.split_once("\n\n").unwrap().1;
    assert!(!output.contains(".env") && !output.contains("leak") && !output.contains("ignored"));

    // The row here says what was sent, and the one there has the output too.
    let rows = chat.closed_rows();
    let row = rows.iter().rfind(|row| row["type"] == "command").unwrap();
    assert_eq!(row["server"]["name"], "mac-mini");
    assert_eq!(row["code"]["uncommitted"], 2);
    assert_eq!(row["code"]["leftOut"], json!([".env", "leak.txt"]));
    let session = row["server"]["session"].as_str().unwrap();
    let there = mini.rows(session);
    assert_eq!((there.len(), &there[0]["code"]), (1, &row["code"]));
    assert_eq!(
        (&there[0]["exitCode"], &row["exitCode"]),
        (&json!(0), &json!(0))
    );
    assert!(chat.output(row).contains("new.txt"));
    // And none of it is on the branch of anybody.
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), commit);

    // A command with a secret in it doesn't leave.
    let text = chat.does(&run(&format!("echo {value}"))).await;
    assert!(text.contains("has the value of a secret"), "{text}");
    // The next one works on the new code, and with what the last one left behind.
    chat.does(&run(
        "mkdir ignored; echo built > ignored/app; echo no > src/a.txt",
    ))
    .await;
    std::fs::write(project.join("src/a.txt"), "again").unwrap();
    let text = chat.does(&run("cat ignored/app src/a.txt; false")).await;
    assert!(text.contains("built\nagain"), "{text}");
    assert!(text.contains("exit code 1"), "{text}");
}

#[tokio::test]
async fn a_link_should_count_only_for_its_projects() {
    let [_, hetzner, mini] = &three().await;
    let other = mini.home.folder.path().join("other");
    std::fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q"]);
    std::fs::write(other.join("plan.txt"), "secret plan").unwrap();
    commit_all(&other);
    let other = other.canonicalize().unwrap();
    let more = json!({ "agent": "fake", "text": "hello", "folder": other });
    let made = mini.home.server.post("/sessions", &more).json();
    let hidden = made["session"]["id"].as_str().unwrap().to_owned();
    mini.home.watch(&hidden).await.done().await;

    let projects = mini.links()["projects"].as_array().unwrap().clone();
    assert_eq!(projects.len(), 2);
    let find = |name: &str| projects.iter().find(|one| one["name"] == name).unwrap();
    mini.allow(hetzner, "full", json!([find("project")])).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let text = chat.does("tool linked_servers {}").await;
    assert!(
        text.contains("- project (id") && text.contains("the same as here"),
        "{text}"
    );
    assert!(!text.contains("other"), "{text}");
    for project in ["other", find("other")["id"].as_str().unwrap()] {
        let wanted = look(json!({ "project": project, "path": "plan.txt" }));
        let text = chat.does(&wanted).await;
        assert!(text.contains("no project with this name"), "{text}");
    }
    let text = chat.does(&look(json!({ "session": hidden }))).await;
    assert!(text.contains("no session with this id"), "{text}");
    for path in ["../other/plan.txt", "/etc/hosts", ".git/config"] {
        let text = chat.does(&look(json!({ "path": path }))).await;
        assert!(text.starts_with("Tool error"), "{path}: {text}");
    }
    let text = chat.does(&run("true")).await;
    assert!(text.contains("exit code 0"), "{text}");

    // For the other one only, the same project is not there.
    mini.allow(hetzner, "full", json!([find("other")])).await;
    let text = chat.does(&run("true")).await;
    assert!(text.contains("is not there"), "{text}");
    let arguments = json!({ "server": "mac-mini", "shell_command": "true", "project": "other" });
    let text = chat.does(&format!("tool run_on_server {arguments}")).await;
    assert!(text.contains("another first commit"), "{text}");
}

#[tokio::test]
async fn a_link_that_is_removed_should_end_its_task() {
    let [mac, hetzner, mini] = &three().await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let access = format!("access/{}/{}", mini.id, hetzner.id);
    // Each time another server takes it away, and the last one only makes it less.
    for (by, level) in [
        (mini, "none"),
        (mac, "none"),
        (hetzner, "none"),
        (mac, "edit"),
    ] {
        mini.allow(hetzner, "full", Value::Null).await;
        let pids = mini.home.folder.path().join("pids");
        let _ = std::fs::remove_file(&pids);
        let path = pids.to_str().unwrap();
        chat.send(&run(&format!("sleep 300 & echo $! $$ > {path}; wait")))
            .await;
        let end = Instant::now() + PATIENCE;
        let pids = loop {
            let text = std::fs::read_to_string(&pids).unwrap_or_default();
            if text.ends_with('\n') {
                break text;
            }
            assert!(Instant::now() < end, "it did not start");
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        by.set(&access, json!({ "level": level, "projects": null }));
        for pid in pids.split_whitespace() {
            assert_ends(pid).await;
        }
        chat.done().await;
        let text = heard(&chat);
        assert!(
            text.contains("The link was taken back, or allows less"),
            "{text}"
        );
        assert!(chat.closed_rows().last().unwrap()["type"] == "text");
    }
    // The same for a card that waits.
    mini.allow(hetzner, "ask", Value::Null).await;
    chat.send(&run("touch never")).await;
    let card = mini.card().await;
    mac.set(&access, json!({ "level": "read", "projects": null }));
    chat.done().await;
    assert!(heard(&chat).contains("The link was taken back"));
    assert_eq!(mini.decide(&card, "once").status, 409);
    assert!(!copy_of(mini).join("never").exists());
}

#[tokio::test]
async fn automatic_should_ask_once_for_each_command() {
    let [mac, hetzner, mini] = &three().await;
    mini.allow(hetzner, "auto", Value::Null).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    chat.send(&run("echo one")).await;
    assert_eq!(mini.says("once").await["again"], true);
    chat.done().await;
    assert!(chat.does(&run("echo one")).await.contains("one"));
    // Also in another session, and not in another folder.
    let mut second = hetzner.home.start("hello").await;
    second.done().await;
    assert!(second.does(&run("echo one")).await.contains("one"));
    assert_eq!(mini.guests().len(), 2);
    let arguments = json!({ "server": "mac-mini", "shell_command": "echo one", "folder": "src" });
    chat.send(&format!("tool run_on_server {arguments}")).await;
    mini.says("no").await;
    chat.done().await;

    let links = mini.links();
    let link = &links["links"][0];
    assert_eq!(
        (&link["from"], &link["level"]),
        (&json!(hetzner.id), &json!("auto"))
    );
    assert!(link["lastUsed"].as_i64().unwrap() > 0);
    let commands = link["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["command"], "echo one");
    assert_eq!(commands[0]["project"], links["projects"][0]["id"]);
    let mut forget = commands[0].clone();
    forget["from"] = json!(hetzner.id);
    mini.home.server.post("/links/forget", &forget);
    assert_eq!(mini.links()["links"][0]["commands"], json!([]));
    chat.send(&run("echo one")).await;
    mini.says("once").await;
    chat.done().await;

    // A rule that was taken away takes them along.
    let access = format!("access/{}/{}", mini.id, hetzner.id);
    let none = json!({ "level": "none", "projects": null });
    mac.set(&access, none.clone());
    until(&mini.home, "no link", |now| item_of(now, &access) == none).await;
    mini.allow(hetzner, "auto", Value::Null).await;
    assert_eq!(mini.links()["links"][0]["commands"], json!([]));
    chat.send(&run("echo one")).await;
    mini.says("no").await;
    chat.done().await;
}

#[tokio::test]
async fn an_agent_with_text_of_other_people_should_always_ask() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let wanted = issues::body(&hetzner.home, &run("echo from an issue"));
    let made = hetzner
        .home
        .server
        .post("/sessions/outside", &wanted)
        .json();
    let mut chat = hetzner
        .home
        .watch(made["session"]["id"].as_str().unwrap())
        .await;
    let row = mini.says("session").await;
    assert_eq!(row["again"], Value::Null);
    chat.done().await;
    assert!(heard(&chat).contains("from an issue"));
    assert_eq!(mini.guests()[0]["guarded"], true);
    chat.send(&run("echo from an issue")).await;
    mini.says("no").await;
    chat.done().await;
}

#[tokio::test]
async fn a_stop_on_either_side_should_end_the_command() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    for here in [true, false] {
        let pid = mini.home.folder.path().join("pid");
        let _ = std::fs::remove_file(&pid);
        chat.send(&run(&format!("echo $$ > {}; sleep 300", pid.display())))
            .await;
        let end = Instant::now() + PATIENCE;
        let text = loop {
            let text = std::fs::read_to_string(&pid).unwrap_or_default();
            if text.ends_with('\n') {
                break text;
            }
            assert!(Instant::now() < end, "it did not start");
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if here {
            chat.stop().await;
        } else {
            let id = mini.guests()[0]["id"].as_str().unwrap().to_owned();
            mini.home.watch(&id).await.stop().await;
        }
        assert_ends(text.trim()).await;
        chat.done().await;
        let rows = chat.closed_rows();
        let row = rows.iter().rfind(|row| row["type"] == "command").unwrap();
        assert_eq!(row["state"], "cancelled");
        let problem = row["problem"].as_str().unwrap_or_default();
        assert_eq!(
            problem.contains("It was stopped on mac-mini"),
            !here,
            "{row}"
        );
    }
}

/// "Editing files without asking: Never" counts for each link, too.
#[tokio::test]
async fn each_file_should_ask_when_the_group_says_so() {
    let [_, hetzner, mini] = &three().await;
    mini.set("setting/edits", json!("never"));
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    for level in ["edit", "auto", "full"] {
        mini.allow(hetzner, level, Value::Null).await;
        chat.send(&write("made.txt", level)).await;
        assert!(!mini.says("no").await["write"].is_null());
        chat.done().await;
        let text = heard(&chat);
        assert!(text.contains("did not allow"), "{level}: {text}");
    }
    // A command is no edit of a file.
    let text = chat.does(&run("echo ran")).await;
    assert!(text.contains("ran"), "{text}");
}

#[tokio::test]
async fn nobody_should_write_to_a_session_that_another_server_uses() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    chat.does(&run("true")).await;
    let id = mini.guests()[0]["id"].as_str().unwrap().to_owned();
    let mut there = mini.home.watch(&id).await;
    there.send("hello").await;
    assert!(there.error().await.contains("another server"));
    // A file that leads out of the copy is replaced, and a folder that does is refused.
    let outside = mini.home.folder.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("a"), "kept").unwrap();
    let place = outside.to_str().unwrap();
    chat.does(&run(&format!("ln -s {place} way; ln -s {place}/a file")))
        .await;
    let text = chat.does(&write("way/a", "gone")).await;
    assert!(text.contains("cannot write this file"), "{text}");
    chat.does(&write("file", "new")).await;
    assert_eq!(std::fs::read_to_string(outside.join("a")).unwrap(), "kept");
    assert_eq!(
        std::fs::read_to_string(copy_of(mini).join("file")).unwrap(),
        "new"
    );
    for path in [".git", ".git/hooks/x", "../x", "/x"] {
        let text = chat.does(&write(path, "x")).await;
        assert!(text.starts_with("Tool error"), "{path}: {text}");
    }
}

/// An answer without news would make the other server rest, because that looks like a broken one.
#[tokio::test]
async fn a_quick_command_should_not_wait() {
    let [_, hetzner, mini] = &three().await;
    mini.allow(hetzner, "full", Value::Null).await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    let mut times = Vec::new();
    for _ in 0..3 {
        let began = Instant::now();
        let text = chat.does(&run("echo quick")).await;
        assert!(text.contains("quick"), "{text}");
        times.push(began.elapsed());
    }
    // The rest is 5 seconds. A computer that is busy can be slow once, but not each time.
    let best = times.iter().min().unwrap();
    assert!(*best < Duration::from_secs(4), "{times:?}");
}
