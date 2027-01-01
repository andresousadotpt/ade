//! Separate copies of a project. `docs/sessions.md` is the contract.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::{Home, text};
use crate::changes::{commit_all, git, repository};

pub fn copies(home: &Home) -> PathBuf {
    let data = home.folder.path().canonicalize().unwrap();
    data.join("worktrees/project")
}

pub fn task(text: &str) -> Value {
    json!({ "agent": "fake", "text": text, "worktree": true })
}

/// Tries to start a session, and gives the reason why it was refused.
fn refused(home: &Home, folder: &Path) -> String {
    let mut body = task("hello");
    body["folder"] = json!(folder);
    let answer = home.server.try_post("/sessions", &body);
    assert_eq!(answer.status, 400, "{}", answer.body);
    answer.json()["error"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_task_should_get_its_own_copy_and_branch() {
    let home = Home::new(&[]);
    let project = repository(&home);
    let base = git(&project, &["rev-parse", "HEAD"]);
    std::fs::write(project.join("src/a.txt"), "not committed\n").unwrap();
    // The name is taken by a branch, and the next one by a folder.
    git(&project, &["branch", "ade/write-b-txt-made-up"]);
    std::fs::create_dir_all(copies(&home).join("write-b-txt-made-up-2")).unwrap();

    let mut chat = home.start_more(task("write b.txt Made up!")).await;
    chat.done().await;
    let session = chat.page()["session"].clone();
    let folder = copies(&home).join("write-b-txt-made-up-3");
    assert_eq!(session["folder"], json!(folder));
    assert_eq!(session["branch"], "ade/write-b-txt-made-up-3");
    assert_eq!(
        (&session["worktree"], &session["project"]),
        (&json!(true), &json!("project"))
    );
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), base);
    assert!(folder.join("b.txt").exists() && !project.join("b.txt").exists());
    let kept = std::fs::read_to_string(project.join("src/a.txt")).unwrap();
    assert_eq!(kept, "not committed\n");
    let changes = home.server.get(&format!("/sessions/{}/changes", chat.id));
    let changes = changes.json();
    assert_eq!(changes["files"].as_array().unwrap().len(), 1);
    assert_eq!(changes["branch"], "ade/write-b-txt-made-up-3");

    // From a folder inside the repository, and from a copy.
    let mut body = task("hello");
    body["folder"] = "src".into();
    let mut chat = home.start_more(body).await;
    chat.done().await;
    let inside = home.folder.path().canonicalize().unwrap();
    let inside = inside.join("worktrees/src/hello/src");
    assert_eq!(chat.page()["session"]["folder"], json!(inside));
    assert!(text(&chat.events).starts_with("Hello!"));
}

#[tokio::test]
async fn a_failure_should_leave_nothing_behind() {
    let home = Home::new(&[]);
    let project = home.project();
    assert!(refused(&home, &project).contains("no Git"));
    git(&project, &["init", "-q", "-b", "main"]);
    assert!(refused(&home, &project).contains("no commit"));
    std::fs::write(project.join("a.txt"), "a\n").unwrap();
    std::fs::write(project.join(".gitignore"), "later\n").unwrap();
    commit_all(&project);

    // A folder that the commit does not have.
    std::fs::create_dir(project.join("later")).unwrap();
    let reason = refused(&home, &project.join("later"));
    assert!(reason.contains("does not have this folder"), "{reason}");
    // The files cannot be written, because a part of the repository is gone.
    let id = git(&project, &["rev-parse", "HEAD:a.txt"]);
    let object = project.join(".git/objects").join(&id[..2]).join(&id[2..]);
    let content = std::fs::read(&object).unwrap();
    std::fs::set_permissions(&object, PermissionsExt::from_mode(0o644)).unwrap();
    std::fs::remove_file(&object).unwrap();
    refused(&home, &project);
    std::fs::write(&object, content).unwrap();

    for folder in ["project", "later"] {
        let left = std::fs::read_dir(copies(&home).with_file_name(folder));
        assert_eq!(left.map_or(0, Iterator::count), 0, "{folder}");
    }
    assert_eq!(git(&project, &["branch", "--list", "ade/*"]), "");
    assert_eq!(git(&project, &["worktree", "list"]).lines().count(), 1);
    let sessions = home.server.get("/sessions").json();
    assert_eq!(sessions, json!({ "sessions": [] }));

    // A link must not lead the copy to another place.
    std::fs::remove_dir(copies(&home)).unwrap();
    let outside = home.folder.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    symlink(&outside, copies(&home)).unwrap();
    assert!(refused(&home, &project).contains("link"));
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}
