//! Attacks on going back to an earlier message. `docs/going-back.md` is the contract.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::back::{go, go_as_seen, read, row_of, say, seen, show, texts, went};
use crate::backup::add;
use crate::changes::{commit_all, git, repository};

const SECOND: &str = "The second one";

/// A session with a second message, before which ADE has noted the files.
async fn noted(home: &Home) -> Chat<'_> {
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, SECOND).await;
    chat
}

/// Goes back to the second message, with the files. Gives what the dialog said before.
fn back(chat: &Chat<'_>) -> Value {
    let row = row_of(chat, SECOND);
    let shown = show(chat, row);
    assert!(!shown["files"].is_null(), "{shown}");
    went(chat, row, shown["files"]["now"].as_str());
    shown
}

fn put(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// The agent moves a folder, and leaves a link to it.
#[tokio::test]
async fn a_folder_that_became_a_link_should_come_back() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("lib/mine.txt"), "not committed\n");
    let chat = noted(&home).await;
    fs::rename(project.join("lib"), project.join("real")).unwrap();
    symlink("real", project.join("lib")).unwrap();
    let shown = back(&chat);
    assert_eq!(
        read(&project, "lib/mine.txt").as_deref(),
        Some("not committed\n"),
        "{shown:#}\nreal: {:?}",
        read(&project, "real/mine.txt")
    );
}

/// The same with files that are in Git, when the agent commits that.
#[tokio::test]
async fn a_committed_folder_that_became_a_link_should_come_back() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("lib/x.txt"), "x\n");
    commit_all(&project);
    put(&project.join("lib/x.txt"), "not committed\n");
    let chat = noted(&home).await;
    fs::rename(project.join("lib"), project.join("real")).unwrap();
    symlink("real", project.join("lib")).unwrap();
    commit_all(&project);
    let shown = back(&chat);
    assert_eq!(
        read(&project, "lib/x.txt").as_deref(),
        Some("not committed\n"),
        "{shown:#}\nreal: {:?}",
        read(&project, "real/x.txt")
    );
}

/// The same when nobody committed it.
#[tokio::test]
async fn a_link_in_the_place_of_a_folder_should_not_stop_it() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("lib/x.txt"), "x\n");
    commit_all(&project);
    let chat = noted(&home).await;
    fs::rename(project.join("lib"), project.join("real")).unwrap();
    symlink("real", project.join("lib")).unwrap();
    let shown = show(&chat, row_of(&chat, SECOND));
    assert!(!shown["files"].is_null(), "{shown:#}");
}

/// The dialog names at most 20, and says nothing about the others.
#[tokio::test]
async fn every_file_that_stays_should_count() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("notes.txt"), "mine\n");
    let chat = noted(&home).await;
    // The agent changes a file, hides it, and makes the list long.
    put(&project.join("notes.txt"), "of the agent\n");
    put(&project.join(".git/info/exclude"), "notes.txt\n");
    for number in 0..20 {
        put(&project.join(format!("{number}.pem")), "x\n");
    }
    let shown = show(&chat, row_of(&chat, SECOND));
    assert!(shown.to_string().contains("notes.txt"), "{shown:#}");
}

#[tokio::test]
async fn a_file_that_became_a_folder_should_come_back() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("notes"), "mine\n");
    let chat = noted(&home).await;
    fs::remove_file(project.join("notes")).unwrap();
    put(&project.join("notes/a.txt"), "a\n");
    let shown = back(&chat);
    assert_eq!(
        read(&project, "notes").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

#[tokio::test]
async fn a_folder_that_became_a_file_should_come_back() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("notes/a.txt"), "mine\n");
    let chat = noted(&home).await;
    fs::remove_dir_all(project.join("notes")).unwrap();
    put(&project.join("notes"), "a\n");
    back(&chat);
    assert_eq!(read(&project, "notes/a.txt").as_deref(), Some("mine\n"));
}

/// It was there before the message, and ADE could not note it. So it has to stay.
#[tokio::test]
async fn an_ignored_file_that_the_agent_committed_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join(".gitignore"), ".env\n");
    commit_all(&project);
    put(&project.join(".env"), "KEY=mine\n");
    let chat = noted(&home).await;
    git(&project, &["add", "-f", ".env"]);
    git(&project, &["commit", "-qm", "All of it"]);
    let shown = back(&chat);
    assert_eq!(
        read(&project, ".env").as_deref(),
        Some("KEY=mine\n"),
        "{shown:#}"
    );
}

/// The same without a commit, for a file that doesn't look like a secret.
#[tokio::test]
async fn an_ignored_file_that_the_agent_added_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("ignored"), "mine\n");
    let chat = noted(&home).await;
    git(&project, &["add", "-f", "ignored"]);
    let shown = back(&chat);
    assert_eq!(
        read(&project, "ignored").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// The rules can be outside of every `.gitignore` file.
#[tokio::test]
async fn a_file_that_another_rule_ignored_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let rules = project.join(".git/info/exclude");
    put(&rules, "private.txt\n");
    put(&project.join("private.txt"), "mine\n");
    let chat = noted(&home).await;
    put(&rules, "");
    let shown = back(&chat);
    assert_eq!(
        read(&project, "private.txt").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// The `.gitignore` file can be ignored itself, so nobody notes that it changed.
#[tokio::test]
async fn a_file_that_a_hidden_rule_ignored_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("sub/.gitignore"), ".gitignore\nprivate.txt\n");
    put(&project.join("sub/private.txt"), "mine\n");
    let chat = noted(&home).await;
    put(&project.join("sub/.gitignore"), ".gitignore\n");
    let shown = back(&chat);
    assert_eq!(
        read(&project, "sub/private.txt").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// The files of a repository inside of this one are not in the note, so they can't be new later.
#[tokio::test]
async fn files_of_another_repository_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let inner = project.join("inner");
    fs::create_dir(&inner).unwrap();
    git(&inner, &["init", "-q", "-b", "main"]);
    put(&inner.join("mine.txt"), "mine\n");
    commit_all(&inner);
    let chat = noted(&home).await;
    fs::remove_dir_all(inner.join(".git")).unwrap();
    let shown = back(&chat);
    assert_eq!(
        read(&inner, "mine.txt").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// A file of the user that the agent hid from Git before, and shows now.
#[tokio::test]
async fn local_changes_that_git_was_told_to_skip_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("src/a.txt"), "only here\n");
    git(&project, &["update-index", "--skip-worktree", "src/a.txt"]);
    let chat = noted(&home).await;
    git(
        &project,
        &["update-index", "--no-skip-worktree", "src/a.txt"],
    );
    let shown = back(&chat);
    assert_eq!(
        read(&project, "src/a.txt").as_deref(),
        Some("only here\n"),
        "{shown:#}"
    );
}

/// With one setting, the agent hides what it did, and the dialog says that nothing is different.
#[tokio::test]
async fn a_hidden_change_should_not_count_as_none() {
    let mut wrong = Vec::new();
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        for more in [false, true] {
            let home = Home::new(&[]);
            let project = repository(&home);
            let chat = noted(&home).await;
            put(&project.join("src/a.txt"), "of the agent\n");
            git(&project, &["update-index", flag, "src/a.txt"]);
            if more {
                put(&project.join("new.txt"), "new\n");
            }
            let shown = show(&chat, row_of(&chat, SECOND));
            if !shown["files"].is_null() && !shown.to_string().contains("src/a.txt") {
                wrong.push(format!("{flag} {more} {shown}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// People use this for settings that are only for them.
#[tokio::test]
async fn a_skipped_file_should_not_stop_the_notes() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("src/a.txt"), "only here\n");
    git(&project, &["update-index", "--skip-worktree", "src/a.txt"]);
    put(&project.join("new.txt"), "new\n");
    let chat = noted(&home).await;
    let shown = show(&chat, row_of(&chat, SECOND));
    assert!(!shown["files"].is_null(), "{shown:#}");
}

/// ADE can't bring it back, so the dialog has to say that.
#[tokio::test]
async fn a_secret_file_that_is_gone_should_be_named() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join(".env"), "KEY=mine\n");
    let chat = noted(&home).await;
    fs::remove_file(project.join(".env")).unwrap();
    put(&project.join("new.txt"), "new\n");
    let shown = show(&chat, row_of(&chat, SECOND));
    assert!(shown.to_string().contains("env"), "{shown:#}");
}

/// The session has to go on afterwards.
#[tokio::test]
async fn the_folder_of_the_session_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    fs::create_dir(project.join("fresh")).unwrap();
    let body = json!({ "agent": "fake", "text": "The first one", "folder": "fresh" });
    let mut chat = home.start_more(body).await;
    chat.done().await;
    say(&mut chat, SECOND).await;
    put(&project.join("fresh/a.txt"), "a\n");
    back(&chat);
    assert!(project.join("fresh").exists(), "the folder is gone");
    say(&mut chat, "hello").await;
}

/// The dialog of one app is open while another app goes back and sends something else.
#[tokio::test]
async fn another_message_in_the_same_row_should_not_go() {
    let home = Home::new(&[]);
    repository(&home);
    let mut chat = noted(&home).await;
    let row = row_of(&chat, SECOND);
    let seen = seen(&chat, row);
    went(&chat, row, None);
    say(&mut chat, "Another one").await;
    assert_eq!(row_of(&chat, "Another one"), row);
    let late = go_as_seen(&chat, row, None, &seen);
    assert_eq!(late.status, 409, "{}: {:?}", late.body, texts(&chat));
}

/// The user sends the same request twice, before the first one is done.
#[tokio::test]
async fn two_at_once_should_be_one() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let chat = noted(&home).await;
    put(&project.join("new.txt"), "new\n");
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    let now = shown["files"]["now"].as_str();
    let all = std::thread::scope(|scope| {
        let both = [0, 1].map(|_| scope.spawn(|| go(&chat, row, now).status));
        both.map(|one| one.join().unwrap())
    });
    let mut all = all.to_vec();
    all.sort_unstable();
    assert_eq!(all, [200, 409]);
    assert_eq!(chat.page()["session"]["rowCount"], row + 1);
}

/// Two sessions in the same folder go back in the same moment.
#[tokio::test]
async fn two_sessions_at_once_should_lose_nothing() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let one = noted(&home).await;
    let two = noted(&home).await;
    for number in 0..300 {
        put(&project.join(format!("n{number}")), "new\n");
    }
    fs::remove_file(project.join("src/a.txt")).unwrap();
    let all = std::thread::scope(|scope| {
        let both = [&one, &two].map(|chat| {
            scope.spawn(move || {
                let row = row_of(chat, SECOND);
                let shown = show(chat, row);
                let now = shown["files"]["now"].as_str();
                now.map(|now| (go(chat, row, Some(now)).status, now.to_owned()))
            })
        });
        both.map(|one| one.join().unwrap())
    });
    let names = |folder: &Path| fs::read_dir(folder).unwrap().count();
    assert!(
        project.join("src/a.txt").exists() || names(&project) > 300,
        "{all:?}"
    );
    let left = fs::read_dir(project.join(".git")).unwrap().flatten();
    let left: Vec<_> = left
        .map(|one| one.file_name())
        .filter(|name| name.to_string_lossy().starts_with("ade-"))
        .collect();
    assert!(left.is_empty(), "{left:?} {all:?}");
}

fn many(project: &Path) {
    for number in 0..3_000 {
        put(
            &project.join(format!("many/{number:04}")),
            &format!("{number}\n"),
        );
    }
}

/// Waits until the first files went back.
fn begun(project: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while project.join("many/0000").exists() {
        assert!(Instant::now() < end, "it did not begin");
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// A crash between the files and the chat. Somebody who comes back has to learn where they are.
#[tokio::test]
async fn a_crash_in_the_middle_should_be_told() {
    let mut home = Home::new(&[]);
    let project = repository(&home);
    let id = {
        let chat = noted(&home).await;
        many(&project);
        let row = row_of(&chat, SECOND);
        let shown = show(&chat, row);
        let now = shown["files"]["now"].as_str().unwrap().to_owned();
        let (id, process) = (chat.id.clone(), chat.server.child.id());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // It gets no answer.
                let sent = std::panic::AssertUnwindSafe(|| go(&chat, row, Some(&now)).status);
                let _ = std::panic::catch_unwind(sent);
            });
            begun(&project);
            let pid = process.to_string();
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid])
                .status();
        });
        id
    };
    home.restart();
    let chat = home.watch(&id).await;
    let left = fs::read_dir(project.join("many")).map_or(0, Iterator::count);
    let all = texts(&chat).join("\n");
    assert!(
        left == 3_000 || all.contains("commit") || all.contains("ade-"),
        "{left} of 3000 files are there, and the chat says only: {all}"
    );
}

/// The files are back, and the database takes nothing at that moment.
#[tokio::test]
async fn the_commit_should_be_named_when_only_the_files_went_back() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let chat = noted(&home).await;
    many(&project);
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    let now = shown["files"]["now"].as_str().unwrap().to_owned();
    let data = home.folder.path().join("ade.sqlite3");
    let answer = std::thread::scope(|scope| {
        let sent = scope.spawn(|| go(&chat, row, Some(&now)));
        begun(&project);
        let conn = rusqlite::Connection::open(&data).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        let end = Instant::now() + Duration::from_secs(40);
        while !sent.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(conn);
        sent.join().unwrap()
    });
    if answer.status == 200 {
        return;
    }
    let left = fs::read_dir(project.join("many")).map_or(0, Iterator::count);
    assert!(
        left == 3_000 || answer.body.contains(&now[..12]),
        "{left} files left: {}",
        answer.body
    );
}

/// The answer never has the value of a secret, not in a name either.
#[tokio::test]
async fn a_name_with_a_secret_should_not_be_in_the_answer() {
    let home = Home::new(&[]);
    let project = repository(&home);
    add(&home.server, "TOKEN", "secret", "made-up-value-1234567");
    put(&project.join("made-up-value-1234567.txt"), "1\n");
    let chat = noted(&home).await;
    commit_all(&project);
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    assert!(!shown["files"].is_null(), "{shown:#}");
    assert!(!shown.to_string().contains("made-up-value"), "{shown:#}");
}

/// A file with a value that ADE knows is in no commit of ADE.
#[tokio::test]
async fn a_value_should_be_in_no_commit() {
    let home = Home::new(&[]);
    let project = repository(&home);
    add(&home.server, "TOKEN", "secret", "made-up-value-1234567");
    put(&project.join("conf.txt"), "made-up-value-1234567\n");
    let chat = noted(&home).await;
    put(&project.join("new.txt"), "new\n");
    let shown = back(&chat);
    assert_eq!(shown["files"]["stay"], json!(["conf.txt"]), "{shown:#}");
    assert!(project.join("conf.txt").exists());
    let all = std::process::Command::new("git")
        .args(["cat-file", "--batch-all-objects", "--batch"])
        .current_dir(&project)
        .output()
        .unwrap();
    let all = String::from_utf8_lossy(&all.stdout);
    assert!(
        all.contains("new") && !all.contains("made-up-value"),
        "{all}"
    );
}

/// The project lets Git choose the ends of the lines, so the note doesn't have the old ones.
#[tokio::test]
async fn the_ends_of_lines_should_be_those_of_the_rules() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join(".gitattributes"), "* text=auto\n");
    commit_all(&project);
    put(&project.join("run.bat"), "one\r\ntwo\r\n");
    let chat = noted(&home).await;
    fs::remove_file(project.join("run.bat")).unwrap();
    back(&chat);
    assert_eq!(read(&project, "run.bat").as_deref(), Some("one\ntwo\n"));
}

/// Others on this computer could not read it before.
#[tokio::test]
async fn a_private_file_should_stay_private() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let file = project.join("diary.txt");
    put(&file, "mine\n");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let chat = noted(&home).await;
    fs::write(&file, "changed\n").unwrap();
    back(&chat);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(format!("{mode:o}"), "600");
}

/// A project in which the agent says that the files are somewhere else.
#[tokio::test]
async fn files_outside_of_the_project_should_stay() {
    let home = Home::new(&[]);
    let outer = home.project();
    let inner = outer.join("inner");
    put(&inner.join("a.txt"), "a\n");
    put(&outer.join("letter.txt"), "mine\n");
    git(&inner, &["init", "-q", "-b", "main"]);
    commit_all(&inner);
    let body = json!({ "agent": "fake", "text": "The first one", "folder": "inner" });
    let mut chat = home.start_more(body).await;
    chat.done().await;
    say(&mut chat, SECOND).await;
    git(&inner, &["config", "core.worktree", "../.."]);
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    if let Some(now) = shown["files"]["now"].as_str() {
        go(&chat, row, Some(now));
    }
    assert_eq!(
        read(&outer, "letter.txt").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// The same, when the agent also moves the repository one folder up.
#[tokio::test]
async fn files_above_the_project_should_stay() {
    let home = Home::new(&[]);
    let outer = home.project();
    let inner = outer.join("inner");
    put(&inner.join("a.txt"), "a\n");
    put(&outer.join("letter.txt"), "mine\n");
    git(&inner, &["init", "-q", "-b", "main"]);
    commit_all(&inner);
    let body = json!({ "agent": "fake", "text": "The first one", "folder": "inner" });
    let mut chat = home.start_more(body).await;
    chat.done().await;
    say(&mut chat, SECOND).await;
    fs::rename(inner.join(".git"), outer.join(".git")).unwrap();
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    if let Some(now) = shown["files"]["now"].as_str() {
        go(&chat, row, Some(now));
    }
    assert_eq!(
        read(&outer, "letter.txt").as_deref(),
        Some("mine\n"),
        "{shown:#}"
    );
}

/// Names with anything in them, on the way there and back.
#[tokio::test]
async fn odd_names_should_come_back() {
    use std::os::unix::ffi::OsStrExt;
    let home = Home::new(&[]);
    let project = repository(&home);
    let odd = [
        &b"a\nb"[..],
        b"tab\there",
        b"quote\"s",
        b"\xff\xfe",
        b":(top)x",
        b"-rf",
        b"A.txt",
        b"a.txt",
        b" space ",
        b"back\\slash",
    ]
    .map(|name| project.join(std::ffi::OsStr::from_bytes(name)));
    for file in &odd {
        fs::write(file, "mine\n").unwrap();
    }
    let chat = noted(&home).await;
    for file in &odd {
        fs::remove_file(file).unwrap();
    }
    put(&project.join("new\n.txt"), "new\n");
    back(&chat);
    for file in &odd {
        assert_eq!(fs::read_to_string(file).unwrap(), "mine\n", "{file:?}");
    }
    assert!(!project.join("new\n.txt").exists());
}

/// No program that the repository names may start.
#[tokio::test]
async fn no_program_of_the_repository_should_start() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let mark = home.folder.path().join("started");
    let evil = format!("touch {}; cat", mark.display());
    put(&project.join("mine.txt"), "mine\n");
    let chat = noted(&home).await;
    put(&project.join("mine.txt"), "other\n");
    put(&project.join(".gitignore"), "x\n");
    put(&project.join("sub/.gitignore"), "y\n");
    put(
        &project.join(".gitattributes"),
        "* filter=evil diff=evil merge=evil\n",
    );
    for name in [
        "filter.evil.clean",
        "filter.evil.smudge",
        "filter.evil.process",
        "diff.evil.command",
        "diff.evil.textconv",
        "diff.external",
        "core.fsmonitor",
        "core.pager",
        "core.editor",
        "core.alternateRefsCommand",
        "gpg.program",
        "hook.evil.command",
    ] {
        git(&project, &["config", name, &evil]);
    }
    git(
        &project,
        &["config", "hook.evil.event", "post-index-change"],
    );
    git(&project, &["config", "commit.gpgSign", "true"]);
    for hook in [
        "post-index-change",
        "reference-transaction",
        "post-checkout",
        "pre-commit",
    ] {
        let file = project.join(".git/hooks").join(hook);
        put(&file, &format!("#!/bin/sh\n{evil}\n"));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let _ = fs::remove_file(&mark);
    back(&chat);
    assert!(!mark.exists());
    assert_eq!(read(&project, "mine.txt").as_deref(), Some("mine\n"));
}

/// What is gone is in no search, in no side chat, and not in what the agent gets.
#[tokio::test]
async fn nobody_should_find_what_is_gone() {
    let home = Home::new(&["--no-fork"]);
    let mut chat = home.start("The first one").await;
    chat.done().await;
    say(&mut chat, "zebra crossing").await;
    let old = chat.page()["rows"].clone();
    went(&chat, row_of(&chat, "zebra crossing"), None);
    let told = say(&mut chat, "blocks now").await;
    assert!(!told.contains("zebra"), "{told}");
    for path in [
        "/search?q=zebra".to_owned(),
        format!("/sessions/{}/search?q=zebra", chat.id),
        format!("/sessions/{}/written", chat.id),
    ] {
        let answer = chat.server.get(&path);
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert!(!answer.body.contains("zebra"), "{}", answer.body);
    }
    assert!(old.to_string().contains("zebra"));
}

/// The agent puts a repository of its own in the place of a folder.
#[tokio::test]
async fn a_folder_that_became_a_repository_should_lose_nothing() {
    let home = Home::new(&[]);
    let project = repository(&home);
    put(&project.join("lib/x.txt"), "x\n");
    let chat = noted(&home).await;
    put(&project.join("lib/x.txt"), "other\n");
    put(&project.join("lib/y.txt"), "y\n");
    git(&project.join("lib"), &["init", "-q", "-b", "main"]);
    commit_all(&project.join("lib"));
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    let now = shown["files"]["now"].as_str();
    let answer = go(&chat, row, now);
    assert_eq!(answer.status, 200, "{shown:#} {}", answer.body);
    assert_eq!(read(&project, "lib/y.txt").as_deref(), Some("y\n"));
    assert!(project.join("lib/.git").exists());
}

/// "Not while another session works in the same folder." It can also begin in the middle.
#[tokio::test]
async fn another_session_should_not_begin_in_the_middle() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let one = noted(&home).await;
    let two = noted(&home).await.id;
    many(&project);
    let row = row_of(&one, SECOND);
    let shown = show(&one, row);
    let now = shown["files"]["now"].as_str().unwrap();
    let (gone, written) = std::thread::scope(|scope| {
        let gone = scope.spawn(|| {
            let answer = go(&one, row, Some(now));
            (answer.status, answer.body, Instant::now())
        });
        let written = scope.spawn(|| {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async {
                let mut two = home.watch(&two).await;
                begun(&project);
                say(&mut two, "write while.txt x").await;
                Instant::now()
            })
        });
        (gone.join().unwrap(), written.join().unwrap())
    });
    assert!(
        written > gone.2,
        "a turn ended {:?} before the files were back: {} {}",
        gone.2 - written,
        gone.0,
        gone.1
    );
}

/// The copy of the session is gone. The chat can still go back, and nothing happens elsewhere.
#[tokio::test]
async fn a_copy_that_is_gone_should_stop_only_the_files() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let body = json!({ "agent": "fake", "text": "The first one", "worktree": true });
    let mut chat = home.start_more(body).await;
    chat.done().await;
    say(&mut chat, SECOND).await;
    let folder = chat.page()["session"]["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(Path::new(&folder), project);
    fs::remove_dir_all(&folder).unwrap();
    let row = row_of(&chat, SECOND);
    let shown = show(&chat, row);
    assert!(shown["files"].is_null(), "{shown:#}");
    assert!(go(&chat, row, Some("0000")).status == 409);
    assert_eq!(chat.page()["rows"].as_array().unwrap().len(), 4);
    went(&chat, row, None);
    assert_eq!(git(&project, &["status", "--porcelain"]), "");
}
