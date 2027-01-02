//! Changes from Git, and everything that must not happen while ADE runs Git by itself.
//! `docs/sessions.md` is the contract. All repositories here are made up.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::support::{Answer, Server};

/// Runs Git like the user or the agent does, and gives what it printed.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {errors}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub fn commit_all(folder: &Path) -> String {
    git(folder, &["add", "-A"]);
    git(folder, &["commit", "-q", "--allow-empty", "-m", "Work"]);
    git(folder, &["rev-parse", "HEAD"])
}

pub fn lines(count: usize) -> String {
    (1..=count)
        .map(|number| format!("line {number}\n"))
        .collect()
}

/// Makes the project folder a repository with one commit.
pub fn repository(home: &Home) -> PathBuf {
    let project = home.project();
    git(&project, &["init", "-q", "-b", "main"]);
    std::fs::create_dir(project.join("src")).unwrap();
    std::fs::write(project.join("src/a.txt"), lines(40)).unwrap();
    std::fs::write(project.join(".gitignore"), "ignored\n").unwrap();
    commit_all(&project);
    project
}

fn look(server: &Server, id: &str) -> Value {
    let answer = server.get(&format!("/sessions/{id}/changes"));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

fn file<'a>(changes: &'a Value, path: &str) -> &'a Value {
    let mut files = changes["files"].as_array().unwrap().iter();
    let found = files.find(|file| file["path"] == path);
    found.unwrap_or_else(|| panic!("no {path} in {changes}"))
}

fn session(chat: &Chat<'_>) -> Value {
    chat.page()["session"].clone()
}

/// Reads until the session looks like this, without anyone asking for the changes.
async fn session_when(chat: &mut Chat<'_>, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let message = chat.socket.next_of("session").await;
        if message["session"]["id"] == chat.id && wanted(&message["session"]) {
            return message["session"].clone();
        }
    }
}

#[tokio::test]
async fn changes_should_hold_everything_since_the_start() {
    let home = Home::new(&[]);
    let project = repository(&home);
    std::fs::write(project.join("gone.txt"), "gone\n").unwrap();
    std::fs::write(project.join("old name.txt"), lines(20)).unwrap();
    std::fs::write(project.join("untracked later.txt"), "kept\n").unwrap();
    std::fs::write(project.join("picture"), b"\0one").unwrap();
    std::fs::write(project.join("becomes-link"), "text\n").unwrap();
    let base = commit_all(&project);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let none = look(&home.server, &chat.id);
    assert_eq!(
        (&none["git"], &none["branch"], &none["files"], &none["more"]),
        (&json!(true), &json!("main"), &json!([]), &json!(0))
    );
    let short = none["base"].as_str().unwrap();
    assert!(short.len() >= 4 && base.starts_with(short));

    // One commit, and then more without a commit.
    std::fs::write(project.join("committed.txt"), "one\n").unwrap();
    git(&project, &["mv", "old name.txt", "new name.txt"]);
    commit_all(&project);
    let changed = lines(40)
        .replace("line 2\n", "line two\n")
        .replace("line 39\n", "");
    std::fs::write(project.join("src/a.txt"), changed).unwrap();
    std::fs::remove_file(project.join("gone.txt")).unwrap();
    git(&project, &["rm", "-q", "--cached", "untracked later.txt"]);
    std::fs::write(project.join("picture"), b"\0two").unwrap();
    std::fs::remove_file(project.join("becomes-link")).unwrap();
    symlink("/etc/hosts", project.join("becomes-link")).unwrap();
    std::fs::write(project.join("ny \"fil\"\t日本.txt"), "a\nb").unwrap();
    std::fs::write(project.join("empty"), "").unwrap();
    std::fs::write(project.join("new-picture"), b"\0").unwrap();
    std::fs::write(project.join("ignored"), "x").unwrap();

    let changes = look(&home.server, &chat.id);
    let found: Vec<_> = changes["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let text = |key: &str| file[key].as_str().unwrap_or("-").to_owned();
            (
                text("path"),
                text("status"),
                file["added"].as_i64().unwrap(),
                file["removed"].as_i64().unwrap(),
                file["binary"] == true,
                file["cut"] == true,
            )
        })
        .collect();
    let entry = |path: &str, status: &str, added, removed, binary, cut| {
        (
            path.to_owned(),
            status.to_owned(),
            added,
            removed,
            binary,
            cut,
        )
    };
    assert_eq!(
        found,
        [
            entry("becomes-link", "changed", 1, 1, false, false),
            entry("committed.txt", "added", 1, 0, false, false),
            entry("empty", "added", 0, 0, false, false),
            entry("gone.txt", "deleted", 0, 1, false, false),
            entry("new name.txt", "renamed", 0, 0, false, false),
            entry("new-picture", "added", 0, 0, true, false),
            entry("ny \"fil\"\t日本.txt", "added", 2, 0, false, false),
            entry("picture", "changed", 0, 0, true, false),
            entry("src/a.txt", "changed", 1, 2, false, false),
            entry("untracked later.txt", "changed", 0, 1, false, true),
        ]
    );
    assert_eq!(file(&changes, "new name.txt")["oldPath"], "old name.txt");
    let patch = |path: &str| file(&changes, path)["patch"].as_str().unwrap().to_owned();
    assert_eq!(patch("src/a.txt").matches("\n@@ ").count(), 2);
    assert!(patch("src/a.txt").contains("\n-line 2\n+line two\n"));
    assert_eq!(patch("becomes-link").matches("diff --git").count(), 2);
    assert_eq!(
        patch("ny \"fil\"\t日本.txt"),
        "diff --git \"a/ny \\\"fil\\\"\\t日本.txt\" \"b/ny \\\"fil\\\"\\t日本.txt\"\n\
         new file mode 100644\n--- /dev/null\n+++ \"b/ny \\\"fil\\\"\\t日本.txt\"\n\
         @@ -0,0 +1,2 @@\n+a\n+b\n\\ No newline at end of file\n"
    );
    let counts = json!({ "rev": changes["rev"], "files": 10, "added": 5, "removed": 5 });
    assert_eq!(session(&chat)["changes"], counts);
    assert_eq!(session(&chat)["folder"], json!(project));

    // Git must understand all patches, also those that ADE wrote.
    let copy = home.folder.path().join("copy");
    git(home.folder.path(), &["clone", "-q", "project", "copy"]);
    git(&copy, &["checkout", "-q", &base]);
    let files = changes["files"].as_array().unwrap();
    let patches: String = files
        .iter()
        .filter(|file| file["binary"] == false)
        .map(|file| file["patch"].as_str().unwrap())
        .collect();
    std::fs::write(home.folder.path().join("patches"), patches).unwrap();
    git(&copy, &["apply", "--index", "../patches"]);
    let same = std::fs::read_to_string(copy.join("ny \"fil\"\t日本.txt")).unwrap();
    assert_eq!(same, "a\nb");
}

#[tokio::test]
async fn the_rev_should_grow_only_with_the_content() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let rev = |file: &str, text: &str| {
        std::fs::write(project.join(file), text).unwrap();
        let changes = look(&home.server, &chat.id);
        changes["rev"].as_i64().unwrap()
    };
    let first = rev("new.txt", "one\n");
    assert_eq!(rev("new.txt", "one\n"), first);
    // Git notes the content of a new file when it is added, which changes nothing for the user.
    assert_eq!(rev("new.txt", "two\n"), first + 1);
    let edit = lines(40).replace("line 5\n", "five\n");
    assert_eq!(rev("src/a.txt", &edit), first + 2);
    assert_eq!(rev("src/a.txt", &edit), first + 2);
    let edit = lines(40).replace("line 5\n", "cinq\n");
    assert_eq!(rev("src/a.txt", &edit), first + 3);
    assert_eq!(rev("ignored", "x"), first + 3);
}

#[tokio::test]
async fn the_server_should_look_by_itself() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let mut chat = home.start("write src/new.txt one").await;
    let seen = session_when(&mut chat, |session| session["changes"]["files"] == 1).await;
    assert_eq!(
        (&seen["changes"]["added"], &seen["branch"]),
        (&json!(1), &json!("main"))
    );
    git(&project, &["switch", "-q", "-c", "other"]);
    chat.send("write src/new.txt one two").await;
    let seen = session_when(&mut chat, |session| session["branch"] == "other").await;
    assert_eq!(seen["changes"]["files"], 1);
    // While the agent waits for the user.
    std::fs::write(project.join("more.txt"), "x\n").unwrap();
    chat.send("question-one").await;
    session_when(&mut chat, |session| {
        session["changes"]["files"] == 2 && session["status"] == "needs_you"
    })
    .await;
}

#[tokio::test]
async fn what_is_over_a_limit_should_be_named() {
    let home = Home::new(&[]);
    let project = repository(&home);
    std::fs::write(project.join("long.txt"), "x\n").unwrap();
    commit_all(&project);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let long = "y".repeat(1024 * 1024);
    std::fs::write(project.join("long.txt"), &long).unwrap();
    // The first hunk fits, and the second does not.
    let half = lines(40)
        .replace("line 2\n", "two\n")
        .replace("line 39\n", &long);
    std::fs::write(project.join("src/a.txt"), half).unwrap();
    std::fs::write(project.join("new-long.txt"), &long).unwrap();
    std::fs::write(project.join("z-huge.txt"), long.repeat(9)).unwrap();
    symlink("/etc", project.join("link")).unwrap();
    let made = Command::new("mkfifo").arg(project.join("pipe")).status();
    assert!(made.unwrap().success());
    std::fs::create_dir(project.join("nested")).unwrap();
    git(&project.join("nested"), &["init", "-q"]);
    std::fs::write(project.join("nested/file"), "x").unwrap();

    let changes = look(&home.server, &chat.id);
    for path in ["long.txt", "new-long.txt", "z-huge.txt", "link", "nested/"] {
        let file = file(&changes, path);
        assert_eq!(
            (&file["cut"], &file["patch"]),
            (&json!(true), &json!("")),
            "{path}"
        );
    }
    assert!(!changes.to_string().contains("localhost"));
    let partly = file(&changes, "src/a.txt");
    assert_eq!(partly["cut"], true);
    let patch = partly["patch"].as_str().unwrap();
    assert_eq!(patch.matches("\n@@ ").count(), 1);
    assert!(patch.contains("+two\n") && !patch.contains("yyy"));

    // More than 8 MiB in total: 20 files of half a MiB, half of them new.
    git(&project, &["clean", "-ffdq"]);
    git(&project, &["checkout", "-q", "."]);
    let base: Vec<_> = (10..20).map(|n| project.join(format!("big-{n}"))).collect();
    for file in &base {
        std::fs::write(file, "x\n").unwrap();
    }
    commit_all(&project);
    let text = "some words\n".repeat(50_000);
    for file in &base {
        std::fs::write(file, &text).unwrap();
        std::fs::write(file.with_extension("new"), &text).unwrap();
    }
    let changes = look(&home.server, &chat.id);
    let files = changes["files"].as_array().unwrap();
    assert_eq!((files.len(), &changes["more"]), (20, &json!(0)));
    let bytes = files.iter().map(|f| f["patch"].as_str().unwrap().len());
    let bytes: usize = bytes.sum();
    assert!(
        (7 * 1024 * 1024..=8 * 1024 * 1024).contains(&bytes),
        "{bytes}"
    );
    for file in files {
        assert_eq!(file["cut"] == true, file["patch"] == "");
        assert_eq!(file["added"], 50_000);
    }

    // More than 500 files, some tracked and some new.
    for number in 0..490 {
        std::fs::write(project.join(format!("many-{number}")), "x\n").unwrap();
    }
    let changes = look(&home.server, &chat.id);
    assert_eq!(changes["files"].as_array().unwrap().len(), 500);
    assert_eq!(changes["more"], 10);
    assert_eq!(session(&chat)["changes"]["files"], 510);
    commit_all(&project);
    let changes = look(&home.server, &chat.id);
    assert_eq!(changes["files"].as_array().unwrap().len(), 500);
    assert_eq!(changes["more"], 10);
}

#[tokio::test]
async fn a_folder_without_git_or_commits_should_work() {
    let home = Home::new(&[]);
    let project = home.project();
    let mut chat = home.start("write a.txt one").await;
    chat.done().await;
    assert_eq!(look(&home.server, &chat.id), json!({ "git": false }));
    assert_eq!(
        (&session(&chat)["changes"], &session(&chat)["branch"]),
        (&Value::Null, &Value::Null)
    );
    let missing = home.server.get("/sessions/nobody/changes");
    assert_eq!(missing.status, 404);

    // Without a commit, everything is new, also after the first commit.
    git(&project, &["init", "-q", "-b", "main"]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    for _ in 0..2 {
        let changes = look(&home.server, &chat.id);
        assert_eq!(
            (&changes["base"], &changes["branch"]),
            (&json!(""), &json!("main"))
        );
        assert_eq!(file(&changes, "a.txt")["status"], "added");
        commit_all(&project);
    }

    // A session in a folder inside the repository shows only that folder.
    std::fs::create_dir(project.join("inside")).unwrap();
    std::fs::write(project.join("inside/b.txt"), "b\n").unwrap();
    commit_all(&project);
    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "hello", "folder": "inside" }))
        .await;
    chat.done().await;
    for path in ["a.txt", "inside/b.txt", "inside/new.txt"] {
        std::fs::write(project.join(path), "changed\n").unwrap();
    }
    let changes = look(&home.server, &chat.id);
    let paths = changes["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["path"]);
    assert_eq!(paths.collect::<Vec<_>>(), ["b.txt", "new.txt"]);

    // The folder is gone.
    std::fs::remove_dir_all(project.join("inside")).unwrap();
    assert_eq!(look(&home.server, &chat.id), json!({ "git": false }));
}

fn ask_folder(server: &Server, path: &Path) -> Answer {
    let path = path.to_str().unwrap().replace(' ', "%20");
    server.get(&format!("/folder?path={path}"))
}

#[test]
fn the_form_should_learn_about_a_folder() {
    let home = Home::new(&[]);
    let state = || {
        let answer = ask_folder(&home.server, &home.project());
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    };
    let none = json!({
        "git": false, "branch": null, "dirty": false, "project": "project", "origin": null,
        "commits": false,
    });
    assert_eq!(state(), none);
    let project = repository(&home);
    let mut clean = json!({
        "git": true, "branch": "main", "dirty": false, "project": "project", "origin": null,
        "commits": true,
    });
    assert_eq!(state(), clean);
    let url = "git@github.com:acme/api.git";
    git(&project, &["remote", "add", "origin", url]);
    clean["origin"] = "github.com/acme/api".into();
    assert_eq!(state(), clean);
    std::fs::write(project.join("new"), "").unwrap();
    assert_eq!(state()["dirty"], true);
    git(&project, &["checkout", "-q", "--detach"]);
    assert_eq!(state()["branch"], Value::Null);
    for bad in [
        home.folder.path(),
        Path::new("/no/such"),
        Path::new("project"),
    ] {
        let answer = ask_folder(&home.server, bad);
        assert_eq!(answer.status, 400);
        assert!(answer.json()["error"].as_str().unwrap().len() > 10);
    }
    assert_eq!(home.server.get("/folder").status, 400);
}

/// Plants a program in every setting that could make Git run one. Each leaves a file behind.
struct Trap {
    program: PathBuf,
    traces: PathBuf,
}

impl Trap {
    fn new(home: &Home) -> Self {
        let traces = home.folder.path().canonicalize().unwrap().join("traces");
        std::fs::create_dir(&traces).unwrap();
        let program = traces.with_file_name("trap");
        let script = format!(
            "#!/bin/sh\ntouch '{}'/\"$1-$(basename \"$0\")\"\ncat\n",
            traces.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        Self { program, traces }
    }

    fn plant(&self, project: &Path) {
        let run = |name: &str| format!("'{}' {name}", self.program.display());
        std::fs::write(
            project.join(".gitattributes"),
            "*.txt filter=evil diff=evil\n*.md filter=later\n*.log filter=server\n",
        )
        .unwrap();
        for name in ["b.md", "c.log", "d.txt"] {
            std::fs::write(project.join(name), lines(5)).unwrap();
        }
        commit_all(project);
        let hooks = project.join(".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        for hook in [
            "post-checkout",
            "reference-transaction",
            "post-index-change",
            "fsmonitor-watchman",
        ] {
            let _ = std::fs::remove_file(hooks.join(hook));
            symlink(&self.program, hooks.join(hook)).unwrap();
        }
        let hooks = hooks.to_str().unwrap().to_owned();
        git(project, &["config", "extensions.worktreeConfig", "true"]);
        for (name, value) in [
            ("core.fsmonitor", run("fsmonitor")),
            ("core.hooksPath", hooks),
            ("hook.evil.command", run("hook")),
            ("diff.external", run("external")),
            ("diff.evil.command", run("command")),
            ("diff.evil.textconv", run("textconv")),
            ("filter.evil.clean", run("clean")),
            ("filter.evil.smudge", run("smudge")),
            ("filter.evil.required", "true".to_owned()),
            ("filter.server.process", run("process")),
            ("core.pager", run("pager")),
            ("pager.diff", "true".to_owned()),
            ("core.sshCommand", run("ssh")),
            ("credential.helper", format!("!{}", run("credential"))),
        ] {
            git(project, &["config", name, &value]);
        }
        for event in [
            "post-checkout",
            "reference-transaction",
            "post-index-change",
        ] {
            git(project, &["config", "--add", "hook.evil.event", event]);
        }
        let clean = run("worktree-clean");
        let args = ["config", "--worktree", "filter.later.clean", &clean];
        git(project, &args);
        // Git also reads other files that the settings name.
        let more = project.join(".git/more");
        let smudge = format!("[filter \"later\"]\n\tsmudge = \"{}\"\n", run("included"));
        std::fs::write(&more, smudge).unwrap();
        git(project, &["config", "include.path", "more"]);
    }

    fn touch(&self, project: &Path) {
        for name in ["src/a.txt", "b.md", "c.log", "d.txt", "new.txt", "new.md"] {
            std::fs::write(project.join(name), "changed\n").unwrap();
        }
    }

    fn sprung(&self) -> Vec<String> {
        let traces = std::fs::read_dir(&self.traces).unwrap();
        let names = traces.map(|trace| trace.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    fn clear(&self) {
        std::fs::remove_dir_all(&self.traces).unwrap();
        std::fs::create_dir(&self.traces).unwrap();
    }
}

#[tokio::test]
async fn no_program_of_the_repository_should_ever_run() {
    let home = Home::new(&[]);
    let trap = Trap::new(&home);
    let project = repository(&home);
    trap.plant(&project);
    trap.touch(&project);

    // The traps work: Git itself would run them.
    let _ = Command::new("git")
        .args(["diff", "HEAD"])
        .current_dir(&project)
        .output();
    let sprung = trap.sprung().join(" ");
    for name in ["fsmonitor", "external"] {
        assert!(sprung.contains(name), "{name} is not in {sprung}");
    }
    let _ = Command::new("git")
        .args(["diff", "--no-ext-diff", "HEAD"])
        .current_dir(&project)
        .output();
    let _ = Command::new("git")
        .args(["worktree", "add", "-q", "--detach", "../trial"])
        .current_dir(&project)
        .output();
    let sprung = trap.sprung().join(" ");
    for name in [
        "clean",
        "textconv",
        "smudge",
        "process",
        "included",
        "post-checkout",
    ] {
        assert!(sprung.contains(name), "{name} is not in {sprung}");
    }
    trap.clear();

    assert_eq!(ask_folder(&home.server, &project).json()["dirty"], true);
    assert_eq!(trap.sprung(), [""; 0], "by GET /folder");

    let mut chat = home.start("hello").await;
    chat.done().await;
    trap.touch(&project);
    std::fs::write(project.join("src/a.txt"), "again\n").unwrap();
    let changes = look(&home.server, &chat.id);
    assert_eq!(changes["files"].as_array().unwrap().len(), 6);
    assert_eq!(trap.sprung(), [""; 0], "by the changes");

    let mut copy = home
        .start_more(json!({ "agent": "fake", "text": "hello", "worktree": true }))
        .await;
    copy.done().await;
    let folder = session(&copy)["folder"].as_str().unwrap().to_owned();
    let folder = Path::new(&folder);
    let text = std::fs::read_to_string(folder.join("src/a.txt")).unwrap();
    assert_eq!(text, lines(40));
    trap.touch(folder);
    let changes = look(&home.server, &copy.id);
    assert_eq!(changes["files"].as_array().unwrap().len(), 6);
    // Also when the agent turns the copy, or a folder in it, into something else.
    let fsmonitor = format!("'{}' nested", trap.program.display());
    git(&folder.join("src"), &["init", "-q"]);
    git(
        &folder.join("src"),
        &["config", "core.fsmonitor", &fsmonitor],
    );
    look(&home.server, &copy.id);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(trap.sprung(), [""; 0], "by the copy");
}

#[tokio::test]
async fn filters_of_the_user_should_stay() {
    let home = Home::new(&[]);
    // The home folder of the server is this folder. The repository gives the filter another
    // program, as an agent could do.
    let own = "[filter \"up\"]\n\tclean = tr a-z A-Z\n\tsmudge = tr A-Z a-z\n";
    std::fs::write(home.folder.path().join(".gitconfig"), own).unwrap();
    let project = repository(&home);
    std::fs::write(project.join(".gitattributes"), "*.up filter=up\n").unwrap();
    std::fs::write(project.join("a.up"), "SOME TEXT\n").unwrap();
    commit_all(&project);
    git(&project, &["config", "filter.up.clean", "false"]);
    git(&project, &["config", "filter.up.smudge", "false"]);

    let mut chat = home
        .start_more(json!({ "agent": "fake", "text": "hello", "worktree": true }))
        .await;
    chat.done().await;
    let folder = session(&chat)["folder"].as_str().unwrap().to_owned();
    let file_in_copy = Path::new(&folder).join("a.up");
    assert_eq!(
        std::fs::read_to_string(&file_in_copy).unwrap(),
        "some text\n"
    );
    assert_eq!(look(&home.server, &chat.id)["files"], json!([]));
    std::fs::write(&file_in_copy, "other text\n").unwrap();
    let changes = look(&home.server, &chat.id);
    let patch = file(&changes, "a.up")["patch"].as_str().unwrap();
    assert!(patch.contains("+OTHER TEXT"), "{patch}");
}
