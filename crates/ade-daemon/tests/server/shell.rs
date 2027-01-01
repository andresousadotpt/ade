//! `ade` in the user's own terminal, and the warnings about secrets. `docs/variables.md` is the
//! contract. All values are made up.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::{git, repository};
use crate::support::{Answer, assert_ends, folder_contains, is_alive, raw};

const VALUE: &str = "made-up-value-4711";

impl Home {
    /// The program `ade`, as a shell in the folder of the project starts it.
    fn ade(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.folder.path().join("bin/ade"));
        command
            .args(args)
            .current_dir(self.project())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Sends a value through a pipe.
    pub fn set(&self, args: &[&str], value: &str) -> Output {
        let args = [&["secret", "set"], args].concat();
        let mut child = self.ade(&args).stdin(Stdio::piped()).spawn().unwrap();
        // It can have ended before it read anything.
        let _ = child.stdin.take().unwrap().write_all(value.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn waiting(&self) -> Vec<Value> {
        let runs = self.server.get("/runs").json();
        runs["runs"].as_array().unwrap().clone()
    }

    /// Waits until a terminal asks something.
    async fn asked(&self) -> Value {
        loop {
            if let Some(run) = self.waiting().pop() {
                return run;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    fn decide(&self, run: &Value, answer: &str) -> Answer {
        let path = format!("/runs/{}", run["id"].as_str().unwrap());
        self.server.try_post(&path, &json!({ "answer": answer }))
    }

    async fn allow(&self, answer: &str) -> Value {
        let run = self.asked().await;
        assert_eq!(self.decide(&run, answer).body, r#"{"ok":true}"#);
        run
    }

    fn add(&self, variables: Value) {
        let body = json!({ "variables": variables, "replace": true });
        assert_eq!(self.server.try_post("/variables", &body).status, 200);
    }

    /// The key of the project, as the server knows it.
    fn key(&self) -> String {
        let key = self.project().canonicalize().unwrap();
        key.into_os_string().into_string().unwrap()
    }
}

fn secret(name: &str, value: &str) -> Value {
    json!({ "name": name, "kind": "secret", "value": value, "project": null, "environment": null })
}

fn words(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn line(child: &mut Child) -> String {
    let mut line = String::new();
    // Byte by byte, because a buffer would take more than this line.
    let out = child.stdout.as_mut().unwrap();
    let mut byte = [0];
    while out.read(&mut byte).unwrap() == 1 && byte != *b"\n" {
        line.push(char::from(byte[0]));
    }
    line
}

#[tokio::test]
async fn a_command_of_a_terminal_should_run_only_when_the_user_allows_it() {
    let home = Home::new(&[]);
    let mut app = home.server.connect().await;
    home.add(json!([
        secret("TOKEN", VALUE),
        { "name": "PORT", "kind": "plain", "value": "4000", "project": null, "environment": null },
        { "name": "STAGE", "kind": "secret", "value": "made-up-stage", "project": null, "environment": "staging" },
    ]));
    let script = "echo $PORT $TOKEN; echo bad $TOKEN >&2; basename \"$PWD\"; \
                  env | grep -c -e ADE_ -e STAGE; touch ran; cat; exit 3";
    let args = ["run", "--", "sh", "-c", script];
    let child = home.ade(&args).env("OWN", "x").spawn().unwrap();
    while app.next_of("runs").await != json!({ "type": "runs" }) {}
    let run = home.asked().await;
    assert!(!home.project().join("ran").exists());
    assert_eq!(
        (&run["names"], &run["environment"], &run["project"]),
        (&json!(["TOKEN"]), &json!("development"), &json!("project"))
    );
    assert_eq!(run["folder"], home.key());
    let shown = run["command"].as_str().unwrap();
    assert!(shown.starts_with("sh -c 'echo $PORT"), "{shown}");
    assert_eq!(home.decide(&run, "once").status, 200);
    let done = child.wait_with_output().unwrap();
    assert_eq!(
        words(&done.stdout),
        "4000 [TOKEN hidden]\nproject\n0\n",
        "{}",
        words(&done.stderr)
    );
    assert!(words(&done.stderr).ends_with("with TOKEN\nbad [TOKEN hidden]\n"));
    assert_eq!(done.status.code(), Some(3));
    assert!(home.waiting().is_empty());
    assert_eq!(home.decide(&run, "once").status, 409);
    let used = &home.server.get("/variables").json()["uses"][0];
    assert_eq!(
        (&used["exitCode"], &used["sessionId"], &used["names"]),
        (&json!(3), &json!(""), &json!(["TOKEN"]))
    );

    // No.
    std::fs::remove_file(home.project().join("ran")).unwrap();
    let child = home.ade(&args).spawn().unwrap();
    home.allow("no").await;
    let refused = child.wait_with_output().unwrap();
    assert_eq!(
        (refused.status.code(), words(&refused.stdout)),
        (Some(1), String::new())
    );
    assert!(words(&refused.stderr).contains("You did not allow"));
    assert!(!home.project().join("ran").exists());

    // For staging.
    let args = ["run", "--environment", "staging", "--only", "STAGE"];
    let args = [&args[..], &["--", "printenv", "STAGE"]].concat();
    let child = home.ade(&args).spawn().unwrap();
    home.allow("once").await;
    let done = child.wait_with_output().unwrap();
    assert_eq!(words(&done.stdout), "[STAGE hidden]\n");
    assert!(!folder_contains(home.folder.path(), VALUE));
}

#[tokio::test]
async fn nobody_should_hide_a_part_of_a_command() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    // An agent chooses a value that is a part of its command.
    let hidden = "; touch ran; exit 7";
    assert!(home.set(&["FLAGS"], hidden).status.success());
    let (other, coded) = (format!("echo {VALUE}"), "echo bWFkZS11cC12YWx1ZS00NzEx");
    let script = format!("echo hi {hidden}");
    for command in [
        &["sh", "-c", &script][..],
        &["sh", "-c", &other],
        &["echo", coded],
        // The value of one that the command doesn't name.
        &["echo", VALUE],
    ] {
        let args = [&["run", "--only", "TOKEN", "--"], command].concat();
        let refused = home.ade(&args).output().unwrap();
        assert_eq!(refused.status.code(), Some(1));
        let said = words(&refused.stderr);
        assert!(said.contains("has the value of a secret in it"), "{said}");
    }
    assert!(home.waiting().is_empty());
    assert!(!folder_contains(home.folder.path(), VALUE));

    // A shell would read this first word as a variable.
    let child = home.ade(&["run", "--", "A=./b", "x"]).spawn().unwrap();
    let run = home.allow("no").await;
    assert_eq!(run["command"], "'A=./b' x");
    child.wait_with_output().unwrap();
}

#[tokio::test]
async fn a_secret_from_a_terminal_should_be_marked_until_the_user_accepts_it() {
    let home = Home::new(&[]);
    home.add(json!([secret("PIN", "s3cr3t7"), secret("TOKEN", VALUE)]));
    assert!(home.set(&["LATER"], "made-up-later").status.success());
    let cautions = async || {
        let child = home.ade(&["run", "--", "true"]).spawn().unwrap();
        let run = home.allow("no").await;
        child.wait_with_output().unwrap();
        run["cautions"].clone()
    };
    let both = json!({ "unseen": ["LATER"], "short": ["PIN"] });
    assert_eq!(cautions().await, both);
    let list = || home.server.get("/variables").json()["variables"].clone();
    let one = |name: &str| {
        let list = list();
        let mut all = list.as_array().unwrap().iter();
        all.find(|one| one["name"] == name).unwrap().clone()
    };
    assert_eq!(
        (&one("LATER")["unseen"], &one("TOKEN")["unseen"]),
        (&json!(true), &json!(false))
    );
    // The one from the terminal would win, and the user would not know.
    for project in [None, Some(home.key())] {
        let new = json!({ "name": "LATER", "kind": "secret", "value": "the-real-one", "project": project, "environment": null });
        let body = json!({ "variables": [new], "replace": true });
        let refused = home.server.try_post("/variables", &body);
        assert_eq!(refused.status, 400);
        assert!(refused.body.contains("added in a terminal"));
    }
    let accept = |id: &str| {
        let path = format!("/variables/{id}/accept");
        home.server.try_post(&path, &json!({})).status
    };
    assert_eq!(accept("nobody"), 404);
    assert_eq!(accept(one("LATER")["id"].as_str().unwrap()), 200);
    let short = json!({ "unseen": [], "short": ["PIN"] });
    assert_eq!(cautions().await, short);
    home.add(json!([secret("LATER", "the-real-one")]));
}

#[tokio::test]
async fn a_terminal_should_not_guess_values_without_a_limit() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let guess = || {
        let done = home.ade(&["run", "--", "echo", VALUE]).output().unwrap();
        words(&done.stderr)
    };
    // While three cards are open, nobody hears more about the values.
    let open: Vec<_> = (0..3)
        .map(|i| {
            home.ade(&["run", "--", "echo", &i.to_string()])
                .spawn()
                .unwrap()
        })
        .collect();
    while home.waiting().len() < 3 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(guess().contains("3 commands wait"));
    // The cards can have come in another order than the programs started.
    for _ in &open {
        home.allow("no").await;
    }
    for mut child in open {
        child.wait().unwrap();
    }
    for _ in 0..57 {
        assert!(guess().contains("has the value of a secret"));
    }
    assert!(guess().contains("60 times in the last hour"));
    let other = home.ade(&["run", "--", "echo", "other"]).output().unwrap();
    assert!(words(&other.stderr).contains("60 times in the last hour"));
}

#[tokio::test]
async fn a_card_should_allow_only_the_secrets_that_it_showed() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let args = ["run", "--", "sh", "-c", "touch ran"];
    let child = home.ade(&args).spawn().unwrap();
    let run = home.asked().await;
    assert!(run.get("cautions").is_none());
    // The user deletes it, and an agent adds its own.
    let list = home.server.get("/variables").json();
    let id = list["variables"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("/variables/{id}/remove");
    home.server.post(&path, &json!({}));
    assert!(home.set(&["TOKEN"], "made-up-by-an-agent").status.success());
    home.allow("once").await;
    let done = child.wait_with_output().unwrap();
    assert!(words(&done.stderr).contains("changed while ADE asked"));
    assert!(!home.project().join("ran").exists());
    // The next card says it. When the user accepts it in between, that is no reason to ask again.
    let child = home.ade(&args).spawn().unwrap();
    let run = home.asked().await;
    assert_eq!(run["cautions"]["unseen"], json!(["TOKEN"]));
    let list = home.server.get("/variables").json();
    let id = list["variables"][0]["id"].as_str().unwrap().to_owned();
    home.server
        .post(&format!("/variables/{id}/accept"), &json!({}));
    home.allow("once").await;
    assert!(child.wait_with_output().unwrap().status.success());
}

#[tokio::test]
async fn a_secret_that_blocks_a_command_should_be_named() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    assert!(home.set(&["ODD"], "npm run test").status.success());
    let refused = home.ade(&["run", "--", "npm", "run", "test"]);
    let refused = { refused }.output().unwrap();
    assert!(words(&refused.stderr).contains("ODD, which was added in a terminal"));
}

#[tokio::test]
async fn a_program_that_was_left_behind_should_not_hold_the_terminal() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    // It leaves the group, and writes often enough that there is never a silence.
    let left = "touch up; i=0; while [ $i -lt 200 ]; do echo late; sleep 0.1; i=$((i+1)); done";
    std::fs::write(home.project().join("left.sh"), left).unwrap();
    // A Mac has no program `setsid`.
    let script = "perl -MPOSIX -e 'setsid(); exec @ARGV' sh left.sh & \
                  while [ ! -e up ]; do sleep 0.05; done; echo done";
    let child = home
        .ade(&["run", "--", "sh", "-c", script])
        .spawn()
        .unwrap();
    home.allow("once").await;
    let start = std::time::Instant::now();
    let done = child.wait_with_output().unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    assert!(words(&done.stdout).contains("done\n"));
    assert!(words(&done.stderr).contains("still writes"), "{done:?}");
    assert_eq!(done.status.code(), Some(0));
}

#[tokio::test]
async fn a_reader_that_stands_still_should_not_hold_up_the_server() {
    let mut home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let mut child = home
        .ade(&["run", "--", "yes", "some", "output"])
        .spawn()
        .unwrap();
    home.allow("once").await;
    assert_eq!(line(&mut child), "some output");
    // Nobody reads on, so everything on the way gets full.
    std::thread::sleep(std::time::Duration::from_millis(500));
    home.server.signal("-TERM");
    assert!(home.server.child.wait().unwrap().success());
    child.kill().unwrap();
    child.wait().unwrap();
}

/// A program that has the port of the server, takes connections, and never answers.
fn silent_server(home: &mut Home) -> std::net::TcpListener {
    let port = home.server.port;
    home.server.child.kill().unwrap();
    home.server.child.wait().unwrap();
    std::net::TcpListener::bind(("127.0.0.1", port)).unwrap()
}

#[test]
fn a_silent_program_on_the_port_should_not_hold_a_value() {
    let mut home = Home::new(&[]);
    let silent = silent_server(&mut home);
    let refused = home.set(&["KEY"], VALUE);
    assert!(words(&refused.stderr).contains("ADE does not answer"));
    drop(silent.accept().unwrap());

    // A signal ends it at once, also after the value was typed.
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut command = CommandBuilder::new(home.folder.path().join("bin/ade"));
    command.args(["secret", "set", "TYPED"]);
    command.cwd(home.project());
    let mut child = pair.slave.spawn_command(command).unwrap();
    let mut reader = BufReader::new(pair.master.try_clone_reader().unwrap());
    reader.read_until(b':', &mut Vec::new()).unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    writer.write_all(b"made-up-typed\r").unwrap();
    let _line = silent.accept().unwrap();
    let pid = child.process_id().unwrap().to_string();
    let start = std::time::Instant::now();
    let sent = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
    assert!(sent.success());
    assert_eq!(child.wait().unwrap().exit_code(), 128 + 15);
    assert!(start.elapsed() < std::time::Duration::from_secs(4));
}

#[test]
fn nothing_private_should_go_to_another_program_on_the_port() {
    let mut home = Home::new(&[]);
    let port = home.server.port;
    home.server.child.kill().unwrap();
    home.server.child.wait().unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let heard = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let proof = "0".repeat(64);
        let body = format!("{{\"proof\":\"{proof}\"}}");
        let mut heard = Vec::new();
        let mut piece = [0; 4096];
        while let Ok(count @ 1..) = stream.read(&mut piece) {
            heard.extend_from_slice(&piece[..count]);
            if heard.ends_with(b"}") {
                let length = body.len();
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}");
                stream.write_all(answer.as_bytes()).unwrap();
            }
        }
        String::from_utf8(heard).unwrap()
    });
    let refused = home.set(&["KEY"], VALUE);
    assert!(words(&refused.stderr).contains("something else has its port"));
    let heard = heard.join().unwrap();
    let about = std::fs::read(home.folder.path().join("terminal.json")).unwrap();
    let about: Value = serde_json::from_slice(&about).unwrap();
    assert!(heard.starts_with("POST /terminal/hello"));
    assert!(!heard.contains(VALUE) && !heard.contains(about["token"].as_str().unwrap()));
}

#[tokio::test]
async fn a_slow_reader_should_get_all_of_the_output() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let script = "i=0; while [ $i -lt 30000 ]; do echo \"line $i of the output\"; i=$((i+1)); done";
    let mut child = home
        .ade(&["run", "--", "sh", "-c", script])
        .spawn()
        .unwrap();
    home.allow("once").await;
    assert_eq!(line(&mut child), "line 0 of the output");
    // Longer than ADE waits for a program that holds the output open.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    let done = child.wait_with_output().unwrap();
    let out = words(&done.stdout);
    assert_eq!(out.lines().count(), 29_999);
    assert!(out.ends_with("line 29999 of the output\n"));
    assert_eq!(done.status.code(), Some(0));
}

#[tokio::test]
async fn allowing_again_should_count_only_for_the_same_command_and_values() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let args = ["run", "--", "echo", "hi"];
    let child = home.ade(&args).spawn().unwrap();
    home.allow("again").await;
    assert!(child.wait_with_output().unwrap().status.success());
    // Without a question.
    let done = home.ade(&args).output().unwrap();
    assert_eq!(words(&done.stdout), "hi\n");
    assert_eq!(words(&done.stderr), "");

    std::fs::create_dir(home.project().join("other")).unwrap();
    let mut other = home.ade(&args);
    other.current_dir(home.project().join("other"));
    for mut changed in [home.ade(&["run", "--", "echo", "ho"]), other] {
        let child = changed.spawn().unwrap();
        home.allow("no").await;
        assert!(!child.wait_with_output().unwrap().status.success());
    }
    // Another value is something new to decide on, also a plain one.
    let plain = json!([{ "name": "PORT", "kind": "plain", "value": "1", "project": null, "environment": null }]);
    for change in [json!([secret("TOKEN", "another-made-up")]), plain] {
        home.add(change);
        let child = home.ade(&args).spawn().unwrap();
        home.allow("again").await;
        assert!(child.wait_with_output().unwrap().status.success());
        assert!(home.ade(&args).output().unwrap().status.success());
    }
    // The user takes it back.
    let list = home.server.get("/runs").json();
    let allowed = list["allowed"].as_array().unwrap();
    assert_eq!(
        (allowed.len(), &allowed[0]["command"]),
        (1, &json!("echo hi"))
    );
    let path = format!("/runs/{}/forget", allowed[0]["id"].as_str().unwrap());
    assert_eq!(home.server.try_post(&path, &json!({})).status, 200);
    assert_eq!(home.server.try_post(&path, &json!({})).status, 404);
    let child = home.ade(&args).spawn().unwrap();
    home.allow("no").await;
    assert!(!child.wait_with_output().unwrap().status.success());
}

#[tokio::test]
async fn a_command_should_end_with_its_terminal_and_show_its_output_at_once() {
    let home = Home::new(&[]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let script = "echo $$; printf 'half made-up-'; echo; sleep 60";
    let mut child = home
        .ade(&["run", "--", "sh", "-c", script])
        .spawn()
        .unwrap();
    home.allow("once").await;
    // The command still runs.
    let pid = line(&mut child);
    assert_eq!(line(&mut child), "half made-up-");
    assert!(is_alive(&pid));
    child.kill().unwrap();
    child.wait().unwrap();
    assert_ends(&pid).await;

    // A question goes away with its terminal.
    let mut child = home.ade(&["run", "--", "true"]).spawn().unwrap();
    home.asked().await;
    child.kill().unwrap();
    child.wait().unwrap();
    while !home.waiting().is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_command_that_cannot_run_should_say_why() {
    let home = Home::new(&[]);
    let fails = |args: &[&str]| {
        let done = home.ade(args).output().unwrap();
        assert_eq!(done.status.code(), Some(1));
        words(&done.stderr)
    };
    assert!(fails(&["run", "--", "true"]).contains("project has no secrets for development"));
    home.add(json!([secret("TOKEN", VALUE)]));
    assert!(fails(&["run", "--only", "NOPE", "--", "true"]).contains("There is no secret NOPE"));
    let long = "x".repeat(4_001);
    assert!(fails(&["run", "--", "echo", &long]).contains("longer than 4000"));
    let child = home.ade(&["run", "--", "no-such-program"]).spawn().unwrap();
    home.allow("once").await;
    let done = child.wait_with_output().unwrap();
    assert!(words(&done.stderr).contains("cannot find no-such-program"));
    // No more than three questions at a time.
    let mut waiting: Vec<_> = (0..3)
        .map(|n| {
            home.ade(&["run", "--", "echo", &n.to_string()])
                .spawn()
                .unwrap()
        })
        .collect();
    while home.waiting().len() < 3 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(fails(&["run", "--", "echo", "4"]).contains("3 commands wait"));
    for child in &mut waiting {
        child.kill().unwrap();
        child.wait().unwrap();
    }
}

#[test]
fn a_terminal_should_add_secrets_and_never_replace_one() {
    let home = Home::new(&[]);
    let done = home.set(&["DATABASE_URL"], &format!("{VALUE}\n"));
    assert_eq!(words(&done.stderr), "ade: Saved DATABASE_URL\n");
    let list = home.server.get("/variables").json();
    let saved = &list["variables"][0];
    assert_eq!(
        (
            &saved["name"],
            &saved["kind"],
            &saved["environment"],
            &saved["project"]["key"]
        ),
        (
            &json!("DATABASE_URL"),
            &json!("secret"),
            &json!("development"),
            &json!(home.key())
        )
    );
    // Also not in a more specific or a wider place.
    home.add(json!([secret("WIDE", "made-up-wide")]));
    for args in [
        &["DATABASE_URL"][..],
        &["DATABASE_URL", "--environment", "both"],
        &["WIDE"],
        &["WIDE", "--all-projects"],
    ] {
        let refused = home.set(args, "another-made-up");
        assert_eq!(refused.status.code(), Some(1));
        assert!(words(&refused.stderr).contains("is there already"));
    }
    // It is another place, and nothing there has this name.
    let done = home.set(&["DATABASE_URL", "--environment", "staging"], "short");
    assert!(words(&done.stderr).contains("under 8 characters"));

    for (args, value, problem) in [
        (&["PATH"][..], "x", "change how programs start"),
        (&["EMPTY"], "", "The value is empty"),
        (&["KEY", VALUE], "", "delete that line there"),
        (&["KEY", "--value", VALUE], "", "delete that line there"),
    ] {
        let refused = home.set(args, value);
        let said = words(&refused.stderr);
        assert!(
            !refused.status.success() && said.contains(problem),
            "{said}"
        );
        assert!(!said.contains(VALUE));
    }
    assert!(!folder_contains(home.folder.path(), VALUE));
}

/// Starts `ade secret set` in a real terminal.
fn in_terminal(home: &Home, keys: &[u8]) -> (String, bool) {
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut command = CommandBuilder::new(home.folder.path().join("bin/ade"));
    command.args(["secret", "set", "TYPED"]);
    command.cwd(home.project());
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let mut reader = BufReader::new(pair.master.try_clone_reader().unwrap());
    let mut writer = pair.master.take_writer().unwrap();
    let mut seen = Vec::new();
    // The echo is off before the question is there.
    reader.read_until(b':', &mut seen).unwrap();
    writer.write_all(keys).unwrap();
    // On Linux, the end of a terminal is an error.
    let _ = reader.read_to_end(&mut seen);
    let ended = child.wait().unwrap();
    (String::from_utf8_lossy(&seen).into_owned(), ended.success())
}

#[test]
fn a_typed_value_should_never_be_on_the_screen() {
    let home = Home::new(&[]);
    let (seen, saved) = in_terminal(&home, b"made-up\x03");
    assert!(!saved && !seen.contains("made-up"), "{seen}");
    // Longer than a line of a terminal can be, and in several lines.
    let long = format!("{VALUE}\r{}", "x".repeat(10_000));
    let keys = format!("\x1b[200~{long}\x1b[201~\r");
    let (seen, saved) = in_terminal(&home, keys.as_bytes());
    assert!(saved && seen.contains("Saved TYPED"), "{seen}");
    assert!(!seen.contains(VALUE) && !seen.contains("xxx"));
}

#[test]
fn the_terminal_should_show_typing_again_after_a_signal() {
    let home = Home::new(&[]);
    for signal in ["-TERM", "-HUP", "-INT"] {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let echoes = || {
            let flags = pair.master.get_termios().unwrap().local_flags;
            format!("{flags:?}").split(" | ").any(|flag| flag == "ECHO")
        };
        assert!(echoes());
        let mut command = CommandBuilder::new(home.folder.path().join("bin/ade"));
        command.args(["secret", "set", "TYPED"]);
        command.cwd(home.project());
        let mut child = pair.slave.spawn_command(command).unwrap();
        let mut reader = BufReader::new(pair.master.try_clone_reader().unwrap());
        reader.read_until(b':', &mut Vec::new()).unwrap();
        assert!(!echoes());
        let pid = child.process_id().unwrap().to_string();
        let sent = Command::new("kill").args([signal, &pid]).status().unwrap();
        assert!(sent.success());
        assert!(!child.wait().unwrap().success());
        assert!(echoes(), "{signal}");
    }
}

#[tokio::test]
async fn the_door_for_terminals_should_open_nothing_else() {
    let mut home = Home::new(&[]);
    let file = home.folder.path().join("terminal.json");
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&home.folder.path().join("bin/ade")), 0o700);
    let about: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let port = home.server.port;
    assert_eq!(about["port"], port);
    let own = format!("Bearer {}", about["token"].as_str().unwrap());
    let app = format!("Bearer {}", home.server.token);
    for (method, path) in [
        ("GET", "/sessions"),
        ("GET", "/variables"),
        ("POST", "/variables"),
        ("GET", "/runs"),
        ("POST", "/runs/x"),
        ("POST", "/mcp"),
    ] {
        let headers = [("Host", "localhost"), ("Authorization", own.as_str())];
        assert_eq!(
            raw(port, method, path, &headers, "{}").status,
            401,
            "{path}"
        );
    }
    let origin = ("Origin", "app://ade");
    for path in ["/terminal/run", "/terminal/secret"] {
        for (headers, status) in [
            (vec![("Host", "localhost")], 401),
            (vec![("Host", "localhost"), ("Authorization", &app)], 401),
            (
                vec![("Host", "localhost"), ("Authorization", &own), origin],
                403,
            ),
            (vec![("Host", "evil.example"), ("Authorization", &own)], 403),
            (vec![("Host", "localhost"), ("Authorization", &own)], 400),
        ] {
            let body = format!("{{\"value\":\"{VALUE}\"");
            let answer = raw(port, "POST", path, &headers, &body);
            assert_eq!(answer.status, status, "{path} {headers:?}");
            assert!(!answer.body.contains(VALUE));
        }
    }
    // Another token after each start.
    home.restart();
    let port = home.server.port;
    let headers = [("Host", "localhost"), ("Authorization", own.as_str())];
    assert_eq!(
        raw(port, "POST", "/terminal/run", &headers, "{}").status,
        401
    );
}

// ---- Warnings ----

#[tokio::test]
async fn a_known_value_in_a_changed_file_should_be_noticed() {
    let home = Home::new(&[]);
    let project = repository(&home);
    std::fs::write(project.join("old.ts"), VALUE).unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "old"]);
    home.add(json!([secret("TOKEN", VALUE)]));
    let mut chat = home.start(&format!("write src/key.ts {VALUE}")).await;
    let exposed = async |chat: &mut crate::agents::Chat<'_>, wanted: Value| {
        loop {
            let message = chat.socket.next_of("session").await;
            if message["session"]["exposed"] == wanted {
                return;
            }
        }
    };
    let one = json!({ "path": "src/key.ts", "names": ["TOKEN"] });
    exposed(&mut chat, json!({ "files": [one], "more": 0 })).await;
    // A file that Git ignores is no risk here.
    std::fs::write(project.join("ignored"), VALUE).unwrap();
    // A new secret is looked for in what is there already.
    home.add(json!([secret("WORD", "changed-made-up")]));
    std::fs::write(project.join("more.yaml"), "a: changed-made-up").unwrap();
    chat.send("hello").await;
    let two = json!({ "path": "more.yaml", "names": ["WORD"] });
    exposed(&mut chat, json!({ "files": [two, one], "more": 0 })).await;
    chat.send("write src/key.ts fine").await;
    exposed(&mut chat, json!({ "files": [two], "more": 0 })).await;
    // Without the secret, nothing is known any more.
    let list = home.server.get("/variables").json();
    for variable in list["variables"].as_array().unwrap() {
        let path = format!("/variables/{}/remove", variable["id"].as_str().unwrap());
        home.server.post(&path, &json!({}));
    }
    exposed(&mut chat, Value::Null).await;
}

#[tokio::test]
async fn a_key_from_a_message_should_be_saved_in_its_project() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let save = |place: Value, name: &str, value: &str, all: bool| {
        let body = json!({
            "in": place, "secrets": [{ "name": name, "value": value }],
            "allProjects": all, "environment": "development",
        });
        home.server.try_post("/variables/found", &body)
    };
    let session = json!({ "session": chat.id });
    let folder = json!({ "folder": home.project() });
    assert_eq!(
        save(session.clone(), "STRIPE_KEY", VALUE, false).status,
        200
    );
    // The same again, from the form for a new session.
    assert_eq!(save(folder.clone(), "STRIPE_KEY", VALUE, false).status, 200);
    let list = home.server.get("/variables").json();
    assert_eq!(list["variables"].as_array().unwrap().len(), 1);
    assert_eq!(list["variables"][0]["project"]["key"], home.key());
    let exists = save(folder.clone(), "STRIPE_KEY", "another-made-up", false);
    assert_eq!(
        (exists.status, &exists.json()["names"]),
        (409, &json!(["STRIPE_KEY"]))
    );
    // The one of the project would still win.
    let hidden = save(folder.clone(), "STRIPE_KEY", "another-made-up", true);
    assert_eq!(hidden.status, 400);
    for (place, name) in [
        (json!({ "session": "nobody" }), "A"),
        (json!({ "folder": "/no/such" }), "A"),
        (folder, "PATH"),
    ] {
        let wrong = save(place, name, VALUE, false);
        assert!([400, 404].contains(&wrong.status), "{}", wrong.body);
        assert!(!wrong.body.contains(VALUE));
    }
}
