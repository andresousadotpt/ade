//! The files of a session, and the separate copies. `docs/chat.md` is the contract.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::{Chat, Home, agents_of, notices, text};
use crate::changes::{commit_all, git, repository};

fn get(chat: &Chat<'_>, what: &str) -> (u16, Value) {
    let path = format!("/sessions/{}/{what}", chat.id);
    let answer = chat.server.get(&path);
    (answer.status, answer.json())
}

// ---- Files ----

#[tokio::test]
async fn files_should_be_listed_and_read_only_inside_the_folder() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let outside = home.folder.path().canonicalize().unwrap().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();
    std::fs::write(project.join("B.txt"), "b").unwrap();
    std::fs::write(project.join("zero"), b"a\0b").unwrap();
    std::fs::write(project.join("odd"), b"a\xffb").unwrap();
    std::fs::write(project.join("large"), "é".repeat(1024 * 1024)).unwrap();
    let mut image = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x07\0\0\0\x05".to_vec();
    image.extend([0; 100]);
    std::fs::write(project.join("a.png"), &image).unwrap();
    symlink(&outside, project.join("link")).unwrap();
    symlink(outside.join("secret.txt"), project.join("src/link.txt")).unwrap();
    let pipe = Command::new("mkfifo").arg(project.join("pipe")).status();
    assert!(pipe.unwrap().success());
    let mut chat = home.start("hello").await;
    chat.done().await;

    let (status, listing) = get(&chat, "files");
    assert_eq!((status, &listing["more"]), (200, &json!(0)));
    let entries = listing["entries"].as_array().unwrap().iter();
    let names: Vec<_> = entries.map(|e| e["name"].as_str().unwrap()).collect();
    let all = [
        "src",
        ".gitignore",
        "a.png",
        "B.txt",
        "large",
        "link",
        "odd",
        "pipe",
        "zero",
    ];
    assert_eq!(names, all);
    let inside = get(&chat, "files?path=src").1;
    assert_eq!(
        inside["entries"][0],
        json!({ "name": "a.txt", "kind": "file", "bytes": 311 })
    );
    assert_eq!(inside["entries"][1]["kind"], "link");

    let read = |path: &str| get(&chat, &format!("file?path={path}")).1;
    assert_eq!(
        read("B.txt"),
        json!({ "text": "b", "bytes": 1, "cut": false, "binary": false, "image": null })
    );
    assert_eq!(read("odd")["text"], "a\u{fffd}b");
    assert_eq!(
        (&read("zero")["binary"], &read("zero")["text"]),
        (&json!(true), &json!(""))
    );
    let large = read("large");
    assert_eq!(
        (&large["cut"], &large["bytes"]),
        (&json!(true), &json!(2 * 1024 * 1024))
    );
    assert_eq!(large["text"].as_str().unwrap().len(), 1024 * 1024);
    let shown = read("a.png")["image"].clone();
    assert_eq!(
        (&shown["width"], &shown["name"]),
        (&json!(7), &json!("a.png"))
    );
    let path = format!("/images/{}", shown["id"].as_str().unwrap());
    assert_eq!(home.server.get(&path).bytes, image);

    for bad in [
        "..",
        "../outside/secret.txt",
        "src/../B.txt",
        "/etc/passwd",
        ".git/config",
        ".GIT/config",
        "link/secret.txt",
        "src/link.txt",
        "link",
        "pipe",
        "src",
        "missing",
        "",
    ] {
        let (status, answer) = get(&chat, &format!("file?path={bad}"));
        assert!(matches!(status, 400 | 404), "{bad}: {status}");
        assert!(answer["error"].is_string() && !answer.to_string().contains("secret\""));
    }
    for bad in ["..", "/", ".git", "link", "B.txt", "missing"] {
        let status = get(&chat, &format!("files?path={bad}")).0;
        assert!(matches!(status, 400 | 404), "{bad}: {status}");
    }
    assert_eq!(home.server.get("/sessions/nobody/files").status, 404);
}

#[tokio::test]
async fn find_should_leave_out_what_git_ignores() {
    let home = Home::new(&[]);
    let project = home.project();
    std::fs::create_dir_all(project.join("src/orders")).unwrap();
    for file in [
        "src/orders/list.ts",
        "src/orders.ts",
        "gone-orders.ts",
        "ignored",
    ] {
        std::fs::write(project.join(file), "x").unwrap();
    }
    symlink("orders.ts", project.join("src/orders-link.ts")).unwrap();
    let mut chat = home.start("hello").await;
    chat.done().await;
    let find = |wanted: &str| get(&chat, &format!("find?q={wanted}")).1;
    // Without Git.
    assert_eq!(
        find("orders"),
        json!({ "paths": ["src/orders.ts", "gone-orders.ts", "src/orders/list.ts"], "more": false })
    );
    assert_eq!(find("ignored")["paths"], json!(["ignored"]));
    git(&project, &["init", "-q", "-b", "main"]);
    std::fs::write(project.join(".gitignore"), "ignored\n").unwrap();
    commit_all(&project);
    std::fs::remove_file(project.join("gone-orders.ts")).unwrap();
    std::fs::write(project.join("new orders.ts"), "x").unwrap();
    let found = find("orders");
    assert_eq!(
        found["paths"],
        json!(["src/orders.ts", "new orders.ts", "src/orders/list.ts"])
    );
    assert_eq!(find("ignored")["paths"], json!([]));
    // The files that changed last, when nobody says what to look for.
    let mut hour = 0;
    for file in [
        "new orders.ts",
        "src/orders/list.ts",
        "ignored",
        ".gitignore",
        "src/orders.ts",
    ] {
        hour += 1;
        let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(3600 * hour);
        let file = std::fs::File::options()
            .write(true)
            .open(project.join(file));
        file.unwrap().set_modified(at).unwrap();
    }
    let recent = [
        "src/orders.ts",
        ".gitignore",
        "src/orders/list.ts",
        "new orders.ts",
    ];
    assert_eq!(find(""), json!({ "paths": recent, "more": false }));
    for number in 0..101 {
        std::fs::write(project.join(format!("many-{number}")), "x").unwrap();
    }
    let many = find("many");
    assert_eq!(many["paths"].as_array().unwrap().len(), 100);
    assert_eq!(many["more"], true);
}

#[tokio::test]
async fn files_of_a_message_should_reach_the_agent_as_links() {
    let home = Home::new(&[]);
    let project = home.project();
    std::fs::create_dir(project.join("src")).unwrap();
    std::fs::write(project.join("src/a.ts"), "x").unwrap();
    std::fs::write(project.join("my notes.md"), "x").unwrap();
    std::fs::write(home.folder.path().join("outside.txt"), "x").unwrap();
    symlink("src/a.ts", project.join("link")).unwrap();
    let mut chat = home.start("hello").await;
    chat.done().await;
    let prompt =
        |text: &str, files: &[&str]| json!({ "type": "prompt", "text": text, "files": files });

    let words = "blocks @src/a.ts, @\"my notes.md\" and @src/a.tsx";
    chat.command(prompt(words, &["src/a.ts", "my notes.md"]))
        .await;
    let events = chat.done().await;
    let folder = project.canonicalize().unwrap();
    let folder = folder.to_str().unwrap();
    assert_eq!(
        text(&events),
        format!(
            "blocks  [a.ts](file://{folder}/src/a.ts) ,  \
             [my notes.md](file://{folder}/my%20notes.md)  and @src/a.tsx"
        )
    );
    let rows = chat.page()["rows"].clone();
    let rows = rows.as_array().unwrap();
    let said = rows.iter().rfind(|row| row["type"] == "user").unwrap();
    assert_eq!(said["text"], words);
    assert_eq!(said["files"], json!(["src/a.ts", "my notes.md"]));
    assert!(rows[0].get("files").is_none());

    // Nothing is sent when one of them is not a file of this session.
    let count = rows.len();
    for bad in [
        "../outside.txt",
        "/etc/passwd",
        "link",
        "src",
        "missing",
        "",
        ".git/config",
    ] {
        chat.command(prompt("blocks", &["src/a.ts", bad])).await;
        let error = chat.socket.next_of("error").await;
        let message = error["message"].as_str().unwrap();
        assert!(message.starts_with("ADE cannot open the file"), "{message}");
    }
    chat.command(prompt("blocks", &["src/a.ts"; 21])).await;
    let error = chat.socket.next_of("error").await;
    assert_eq!(error["message"], "choose at most 20 files for one message");
    assert_eq!(chat.page()["rows"].as_array().unwrap().len(), count);

    // A message that waits keeps its files.
    let mut chat = home.watch(&chat.id).await;
    chat.command(json!({ "type": "prompt", "text": "slow 300" }))
        .await;
    chat.command(prompt("blocks", &["src/a.ts"])).await;
    let wanted = format!("blocks  [a.ts](file://{folder}/src/a.ts)");
    let mut said = String::new();
    while !said.contains(&wanted) {
        said += &text(&chat.until(|event| event["kind"] == "text_end").await);
    }
}

// ---- Copies ----

/// Starts a session in a copy, and gives the folder of the copy.
async fn in_copy<'a>(home: &'a Home, text: &str) -> (Chat<'a>, PathBuf) {
    let body = json!({ "agent": "fake", "text": text, "worktree": true });
    let mut chat = home.start_more(body).await;
    chat.done().await;
    let folder = chat.page()["session"]["folder"].as_str().unwrap().into();
    (chat, folder)
}

fn copies(home: &Home) -> Vec<Value> {
    let computer = home.server.get("/computer");
    assert_eq!(computer.status, 200, "{}", computer.body);
    computer.json()["copies"].as_array().unwrap().clone()
}

fn remove(home: &Home, path: &Path, lose: bool) -> (u16, String) {
    let body = json!({ "path": path, "lose": lose });
    let answer = home.server.try_post("/copies/remove", &body);
    let error = answer.json()["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    (answer.status, error)
}

#[tokio::test]
async fn a_copy_should_go_and_its_branch_should_stay() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let (mut chat, folder) = in_copy(&home, "write b.txt Made up").await;
    git(&folder, &["add", "b.txt"]);
    git(&folder, &["commit", "-q", "-m", "Work"]);
    let commit = git(&folder, &["rev-parse", "HEAD"]);
    std::fs::write(folder.join("c.txt"), "new").unwrap();
    std::fs::write(folder.join("src/a.txt"), "changed").unwrap();

    let computer = home.server.get("/computer").json();
    let data = home.folder.path().canonicalize().unwrap();
    assert_eq!(computer["data"], json!(data));
    assert_eq!(computer["worktrees"], json!(data.join("worktrees")));
    assert!(computer["dataBytes"].as_u64() > Some(0));
    let copy = &computer["copies"][0];
    assert_eq!(copy["path"], json!(folder));
    assert_eq!(copy["project"], "project");
    assert_eq!(copy["branch"], "ade/write-b-txt-made-up");
    assert_eq!(copy["sessionId"], chat.id);
    assert!(copy["bytes"].as_u64() > Some(0));
    assert_eq!(copy["dirty"], true);
    assert_eq!(
        copy["lost"],
        json!({ "files": 2, "names": ["src/a.txt", "c.txt"] })
    );

    let (status, error) = remove(&home, &folder, false);
    assert_eq!(status, 409);
    assert!(error.contains("not committed"), "{error}");
    assert!(folder.join("c.txt").exists());
    // A file that links to another place goes, and the place stays.
    symlink(&project, folder.join("link")).unwrap();
    assert_eq!(remove(&home, &folder, true), (200, String::new()));
    assert!(!folder.exists());
    assert!(project.join("src/a.txt").exists());
    assert_eq!(copies(&home), [Value::Null; 0]);
    assert_eq!(
        git(&project, &["rev-parse", "ade/write-b-txt-made-up"]),
        commit
    );
    assert_eq!(git(&project, &["worktree", "list"]).lines().count(), 1);
    assert!(agents_of(&home.server).is_empty());
    assert_eq!(remove(&home, &folder, true).0, 404);

    // The session can still be read.
    assert_eq!(chat.closed_rows()[0]["text"], "write b.txt Made up");
    let gone = "The folder of this session does not exist any more";
    assert_eq!(notices(&chat.say("hello").await), [gone]);
    assert!(!folder.exists());
}

#[tokio::test]
async fn a_copy_in_use_should_stay() {
    let home = Home::new(&["--no-steering"]);
    repository(&home);
    let (mut chat, folder) = in_copy(&home, "hello").await;
    let refused = |word: &str| {
        let (status, error) = remove(&home, &folder, true);
        assert_eq!(status, 409);
        assert!(error.contains(word), "{error}");
        assert!(folder.join("src/a.txt").exists());
    };
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    refused("still works");
    chat.stop().await;
    chat.done().await;
    chat.send("ask").await;
    let ask = chat.asks(1).await.remove(0);
    refused("still works");
    chat.answer(&ask, "reject").await;
    chat.done().await;

    // Another session works in a folder inside the copy.
    let inside = folder.join("src");
    let body = json!({ "agent": "fake", "text": "slow", "folder": inside });
    let other = home.server.post("/sessions", &body).json()["session"]["id"].clone();
    refused("still works");
    let mut other = home.watch(other.as_str().unwrap()).await;
    other.stop().await;
    other.done().await;

    chat.command(json!({
        "type": "term_open", "termId": 1, "cols": 80, "rows": 24, "mode": "shell"
    }))
    .await;
    chat.socket.type_text(1, "echo re''ady\n").await;
    chat.socket.read_until(1, "ready").await;
    refused("terminal");
    chat.socket
        .send(json!({ "type": "term_close", "termId": 1 }))
        .await;
    for _ in 0..100 {
        if remove(&home, &folder, false).0 == 200 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{:?}", remove(&home, &folder, false));
}

#[tokio::test]
async fn only_a_copy_that_ade_made_should_go() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let (_chat, folder) = in_copy(&home, "hello").await;
    let data = home.folder.path().canonicalize().unwrap();
    // A copy by hand, next to the one of ADE.
    let by_hand = folder.with_file_name("by-hand");
    git(
        &project,
        &["worktree", "add", "-q", by_hand.to_str().unwrap()],
    );
    let link = data.join("link");
    symlink(&folder, &link).unwrap();
    for (path, status) in [
        (project.clone(), 404),
        (by_hand.clone(), 404),
        (folder.join("src"), 404),
        (folder.parent().unwrap().to_owned(), 404),
        (data.clone(), 404),
        ("/".into(), 404),
        ("".into(), 404),
        (folder.join("missing"), 404),
        (link, 409),
    ] {
        assert_eq!(remove(&home, &path, true).0, status, "{}", path.display());
    }
    assert!(by_hand.join("src/a.txt").exists() && folder.join("src/a.txt").exists());

    // Another folder has taken its place: a link, and then a whole repository.
    let moved = data.join("moved");
    let valuable = data.join("valuable");
    std::fs::create_dir(&valuable).unwrap();
    git(&valuable, &["init", "-q", "-b", "main"]);
    std::fs::write(valuable.join("a.txt"), "mine").unwrap();
    commit_all(&valuable);
    std::fs::rename(&folder, &moved).unwrap();
    symlink(&valuable, &folder).unwrap();
    assert_eq!(remove(&home, &folder, true).0, 404);
    assert!(valuable.join("a.txt").exists());
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&valuable, &folder).unwrap();
    let (status, error) = remove(&home, &folder, true);
    assert_eq!(status, 409);
    assert!(error.contains("not the copy"), "{error}");
    assert!(folder.join("a.txt").exists());
    std::fs::rename(&folder, &valuable).unwrap();
    // A link on the way to it.
    let parent = folder.parent().unwrap();
    let parent_moved = data.join("parent-moved");
    std::fs::rename(&moved, &folder).unwrap();
    std::fs::rename(parent, &parent_moved).unwrap();
    symlink(&parent_moved, parent).unwrap();
    assert_eq!(remove(&home, &folder, true).0, 404);
    assert!(folder.join("src/a.txt").exists());
}

#[tokio::test]
async fn work_that_only_the_copy_has_should_not_get_lost() {
    let mut home = Home::new(&[]);
    let project = repository(&home);
    let (chat, folder) = in_copy(&home, "hello").await;
    drop(chat);
    let refused = |home: &Home, lose: bool, word: &str| {
        let (status, error) = remove(home, &folder, lose);
        assert_eq!(status, 409, "{word}");
        assert!(error.contains(word), "{error}");
        assert!(folder.join("src/a.txt").exists());
    };

    // Settings that hide new files from people do not hide them here.
    git(&project, &["config", "status.showUntrackedFiles", "no"]);
    std::fs::write(folder.join("new.txt"), "new").unwrap();
    refused(&home, false, "not committed");
    std::fs::remove_file(folder.join("new.txt")).unwrap();

    // Commits without a branch.
    git(&folder, &["checkout", "-q", "--detach"]);
    std::fs::write(folder.join("only-here.txt"), "x").unwrap();
    commit_all(&folder);
    refused(&home, true, "on no branch");
    git(&folder, &["branch", "saved"]);
    git(&project, &["worktree", "lock", folder.to_str().unwrap()]);
    refused(&home, true, "lock");
    git(&project, &["worktree", "unlock", folder.to_str().unwrap()]);

    // Git gives no answer, so nobody knows what is in there.
    let file = std::fs::read_to_string(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git"), "gitdir: /nowhere\n").unwrap();
    let copy = copies(&home).remove(0);
    assert_eq!(
        (&copy["dirty"], &copy["lost"]),
        (&Value::Null, &Value::Null)
    );
    refused(&home, false, "cannot see");
    std::fs::write(folder.join(".git"), file).unwrap();

    // A database from before the list knows the copy from its session.
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    conn.execute_batch("DROP TABLE copies").unwrap();
    drop(conn);
    home.restart();
    assert_eq!(copies(&home)[0]["path"], json!(folder));
    assert_eq!(remove(&home, &folder, false), (200, String::new()));
    assert!(git(&project, &["branch", "--list", "saved"]).contains("saved"));
}
