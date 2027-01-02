use std::io::Write;
use std::os::unix::fs::PermissionsExt;

use super::*;

fn git(folder: &Path, args: &[&str]) -> String {
    let done = std::process::Command::new("git")
        .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?} {done:?}");
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

fn write(top: &Path, name: &str, text: &str) {
    let file = top.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn read(top: &Path, name: &str) -> String {
    fs::read_to_string(top.join(name)).unwrap()
}

/// A repository with one commit, and another one with the work of a helper on top of it.
struct Project {
    home: tempfile::TempDir,
    top: PathBuf,
    begins: String,
    work: String,
}

impl Project {
    fn new(make: impl Fn(&Path), change: impl Fn(&Path)) -> Self {
        let home = tempfile::tempdir().unwrap();
        let place = home.path().canonicalize().unwrap();
        let (top, copy) = (place.join("project"), place.join("copy"));
        fs::create_dir(&top).unwrap();
        git(&top, &["init", "-q", "-b", "main"]);
        make(&top);
        git(&top, &["add", "-A"]);
        git(&top, &["commit", "-qm", "one"]);
        let add = ["worktree", "add", "-q", "--detach"];
        git(&top, &[&add[..], &[copy.to_str().unwrap()]].concat());
        change(&copy);
        git(&copy, &["add", "-A"]);
        git(&copy, &["commit", "-qm", "two"]);
        Self {
            begins: git(&top, &["rev-parse", "HEAD"]),
            work: git(&copy, &["rev-parse", "HEAD"]),
            home,
            top,
        }
    }

    async fn bring(&self) -> Result<(), String> {
        bring(&self.top, &self.begins, &self.work, From::Here).await
    }

    fn state(&self) -> String {
        git(&self.top, &["status", "--porcelain"])
    }

    /// The folders of ADE that are left.
    fn left(&self) -> Vec<PathBuf> {
        let all = fs::read_dir(self.top.join(".git")).unwrap();
        let all = all.map(|entry| entry.unwrap().path());
        let is_own = |path: &PathBuf| path.file_name().unwrap().as_bytes().starts_with(b"ade-");
        all.filter(is_own).collect()
    }

    /// What is there is the same as the work.
    fn has_all(&self) -> bool {
        git(&self.top, &["add", "-A"]);
        git(&self.top, &["diff", "--cached", &self.work]).is_empty() && self.left().is_empty()
    }
}

/// Another repository inside of this one, with a file of the user in it.
fn with_other(top: &Path) {
    let other = top.parent().unwrap().join("other");
    write(&other, "f", "f");
    git(&other, &["init", "-q"]);
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-qm", "other"]);
    let add = ["submodule", "add", "-q", other.to_str().unwrap(), "zsub"];
    git(top, &add);
}

fn without_other(copy: &Path) {
    git(copy, &["rm", "-q", "--cached", "zsub"]);
    fs::remove_dir(copy.join("zsub")).unwrap();
}

#[test]
fn a_link_should_stay_in_the_project() {
    let inside = |path: &str, target: &str| stays_inside(Path::new(path), target.as_bytes());
    for (path, target) in [
        ("a", "b"),
        ("a", "./b/c"),
        ("x/a", "../b"),
        ("x/y/a", "../../b/c"),
        ("x/a", ".."),
    ] {
        assert!(inside(path, target), "{path} {target}");
    }
    for (path, target) in [
        ("a", "/etc/passwd"),
        ("a", ".."),
        ("a", "../b"),
        ("x/a", "../../b"),
        // `b` can be a link to a folder above.
        ("x/a", "b/../c"),
        ("a", ".git/hooks"),
        ("x/a", "../.GIT"),
    ] {
        assert!(!inside(path, target), "{path} {target}");
    }
}

#[tokio::test]
async fn every_kind_of_change_should_come_in() {
    let odd = |top: &Path, text: &str| {
        let name = OsStr::from_bytes(b"n\xff\n\"\t \\");
        fs::write(top.join(name), text).unwrap();
    };
    let project = Project::new(
        |top| {
            odd(top, "1\n");
            for name in [
                "Read",
                "run",
                "link",
                "down/deep/d",
                "up",
                "in/a",
                "gone/last",
            ] {
                write(top, name, "1\n");
            }
            write(top, ".gitattributes", "*.win text eol=crlf\n");
            write(top, "a.win", "1\r\n2\r\n");
        },
        |copy| {
            odd(copy, "2\n");
            fs::rename(copy.join("Read"), copy.join("READ")).unwrap();
            fs::set_permissions(copy.join("run"), Permissions::from_mode(0o755)).unwrap();
            fs::remove_file(copy.join("link")).unwrap();
            symlink("run", copy.join("link")).unwrap();
            fs::remove_dir_all(copy.join("down")).unwrap();
            write(copy, "down", "a file now\n");
            fs::remove_file(copy.join("up")).unwrap();
            write(copy, "up/x/y", "a folder now\n");
            write(copy, "in/a", "2\n");
            write(copy, "a.win", "1\r\n3\r\n");
            fs::remove_dir_all(copy.join("gone")).unwrap();
        },
    );
    fs::set_permissions(project.top.join("run"), Permissions::from_mode(0o400)).unwrap();
    let inside = project.top.join("in");
    bring(&inside, &project.begins, &project.work, From::Far)
        .await
        .unwrap();
    assert_eq!(read(&project.top, "a.win"), "1\r\n3\r\n");
    assert!(!project.top.join("gone").exists());
    assert!(project.has_all());
}

#[tokio::test]
async fn a_change_of_the_user_in_another_line_should_stay() {
    let lines = |first: &str, last: &str| format!("{first}\n{}{last}\n", "line\n".repeat(9));
    let project = Project::new(
        |top| write(top, "a", &lines("1", "1")),
        |copy| write(copy, "a", &lines("1", "helper")),
    );
    write(&project.top, "a", &lines("user", "1"));
    project.bring().await.unwrap();
    assert_eq!(read(&project.top, "a"), lines("user", "helper"));
    // A second time, it does not fit.
    let problem = project.bring().await.unwrap_err();
    assert!(problem.contains("so nothing changed"), "{problem}");
    assert_eq!(read(&project.top, "a"), lines("user", "helper"));
    assert!(project.left().is_empty());
}

/// One of the files can't change. The others have changed before it, or would after it.
#[tokio::test]
async fn nothing_should_change_when_one_file_cannot() {
    let project = Project::new(
        |top| {
            for name in ["a", "closed/f", "z/one"] {
                write(top, name, "1\n");
            }
            symlink("f", top.join("closed/link")).unwrap();
        },
        |copy| {
            write(copy, "a", "2\n");
            write(copy, "b/new", "2\n");
            fs::remove_file(copy.join("z/one")).unwrap();
            fs::remove_file(copy.join("closed/f")).unwrap();
            fs::remove_file(copy.join("closed/link")).unwrap();
            symlink("../a", copy.join("closed/link")).unwrap();
        },
    );
    let mode = |name: &str, mode: u32| {
        fs::set_permissions(project.top.join(name), Permissions::from_mode(mode)).unwrap();
    };
    mode("z", 0o700);
    mode("closed", 0o555);
    let time = |name: &str| fs::metadata(project.top.join(name)).unwrap().modified();
    let before = time("a").unwrap();
    let problem = project.bring().await.unwrap_err();
    mode("closed", 0o755);
    assert!(
        problem.starts_with("ADE cannot delete closed/") && problem.ends_with("nothing changed"),
        "{problem}"
    );
    assert_eq!((project.state().as_str(), project.left().len()), ("", 0));
    assert_eq!(time("a").unwrap(), before);
    let now = fs::metadata(project.top.join("z")).unwrap().permissions();
    assert_eq!(now.mode() & 0o777, 0o700);
    assert!(!project.top.join("b").exists());
    project.bring().await.unwrap();
    assert!(project.has_all());
}

/// The link leads to a file with the same name as a new one.
#[tokio::test]
async fn a_link_that_becomes_a_folder_should_come_back() {
    let project = Project::new(
        |top| {
            with_other(top);
            write(top.parent().unwrap(), "outside/b", "outside\n");
            symlink(top.parent().unwrap().join("outside"), top.join("link")).unwrap();
        },
        |copy| {
            fs::remove_file(copy.join("link")).unwrap();
            write(copy, "link/b", "in\n");
            write(copy, "link/c", "in\n");
            without_other(copy);
            write(copy, "zsub", "a file now\n");
        },
    );
    let problem = project.bring().await.unwrap_err();
    assert!(problem.starts_with("ADE cannot delete zsub"), "{problem}");
    assert_eq!((project.state().as_str(), project.left().len()), ("", 0));
    assert!(project.top.join("link").is_symlink());
    let outside = project.home.path().join("outside");
    assert_eq!(read(&outside, "b"), "outside\n");
    // Without the files in the other repository, it can change.
    fs::remove_dir_all(project.top.join("zsub")).unwrap();
    fs::create_dir(project.top.join("zsub")).unwrap();
    project.bring().await.unwrap();
    assert_eq!(read(&outside, "b"), "outside\n");
    assert!(!outside.join("c").exists() && project.has_all());
}

#[tokio::test]
async fn files_of_the_user_in_a_folder_that_leaves_should_stay() {
    let project = Project::new(
        |top| {
            with_other(top);
            write(top, "down/d", "1\n");
        },
        |copy| {
            without_other(copy);
            fs::remove_dir_all(copy.join("down")).unwrap();
            write(copy, "down", "a file now\n");
        },
    );
    write(&project.top, "down/own", "mine\n");
    let problem = project.bring().await.unwrap_err();
    assert!(problem.contains("so nothing changed"), "{problem}");
    assert_eq!(project.state(), "?? down/own");
    assert_eq!(read(&project.top, "down/own"), "mine\n");
    assert_eq!(read(&project.top, "zsub/f"), "f");
}

/// Like `bring`, and at one moment the user saves files, as an editor does it.
fn swap_while(saved: &[&str]) -> (tempfile::TempDir, Result<(), String>) {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("project");
    for name in ["a", "b", "c", "leaves"] {
        write(&root, name, "old");
    }
    let wanted = ["a", "b", "c", "d/new", "leaves"].map(|path| Wanted {
        path: path.into(),
        is_gone: path == "leaves",
        is_folder: false,
    });
    let swap = Swap::new(root.clone(), PathBuf::new(), home.path(), wanted.into()).unwrap();
    for name in ["a", "b", "c", "d/new"] {
        // Git makes a new file, too.
        let _ = fs::remove_file(swap.new_files().join(name));
        write(&swap.new_files(), name, "work");
    }
    for name in saved {
        write(&root, ".saving", "user");
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::rename(root.join(".saving"), root.join(name)).unwrap();
    }
    let done = swap.run();
    (home, done)
}

#[test]
fn what_the_user_saves_at_this_moment_should_stay() {
    let (home, done) = swap_while(&[]);
    done.unwrap();
    assert_eq!(read(home.path(), "project/a"), "work");
    for saved in ["a", "c", "d/new", "leaves"] {
        let (home, done) = swap_while(&[saved]);
        let expected = format!("{saved} changed at this moment, so nothing changed");
        assert_eq!(done.unwrap_err(), expected);
        let root = home.path().join("project");
        assert_eq!(read(&root, saved), "user");
        for name in ["a", "b", "c", "leaves"]
            .iter()
            .filter(|name| **name != saved)
        {
            assert_eq!(read(&root, name), "old", "{saved} {name}");
        }
        assert_eq!(root.join("d").exists(), saved == "d/new");
        // Only the project is left.
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }
    // Written into the same file.
    let home = tempfile::tempdir().unwrap();
    write(home.path(), "project/a", "old");
    let root = home.path().join("project");
    let wanted = vec![Wanted {
        path: "a".into(),
        is_gone: true,
        is_folder: false,
    }];
    let swap = Swap::new(root.clone(), PathBuf::new(), home.path(), wanted).unwrap();
    fs::write(root.join("a"), "more words").unwrap();
    assert!(swap.run().is_err());
    assert_eq!(read(&root, "a"), "more words");
}

/// The user saves a file after ADE has changed it, and then another one can't change.
#[test]
fn both_should_stay_when_the_user_saves_on_top_of_the_work() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("project");
    write(&root, "a", "old");
    write(&root, "b", "old");
    let wanted = ["a", "b"].map(|path| Wanted {
        path: path.into(),
        is_gone: false,
        is_folder: false,
    });
    let mut swap = Swap::new(root.clone(), PathBuf::new(), home.path(), wanted.into()).unwrap();
    for name in ["a", "b"] {
        fs::remove_file(swap.new_files().join(name)).unwrap();
        write(&swap.new_files(), name, "work");
    }
    swap.change_all().unwrap();
    fs::remove_file(root.join("a")).unwrap();
    write(&root, "a", "user");
    let theirs = swap.take_back();
    assert_eq!(theirs, ["a"]);
    assert_eq!(
        (read(&root, "a"), read(&root, "b")),
        ("user".into(), "old".into())
    );
    assert_eq!(read(&swap.folder, "old/0"), "old");
    assert_eq!(read(&swap.folder, "names.txt"), "0 \"a\"\n1 \"b\"\n");
}

/// The work turns a link into a folder. The link of the user leads to a folder with rules.
#[tokio::test]
async fn rules_behind_a_link_should_not_be_emptied() {
    let project = Project::new(
        |top| {
            let outside = top.parent().unwrap().join("outside");
            write(&outside, ".gitattributes", "*.png binary\n");
            symlink(&outside, top.join("link")).unwrap();
        },
        |copy| {
            fs::remove_file(copy.join("link")).unwrap();
            write(copy, "link/b", "in\n");
        },
    );
    let done = project.bring().await;
    let outside = project.home.path().join("outside");
    assert_eq!(
        read(&outside, ".gitattributes"),
        "*.png binary\n",
        "{done:?}"
    );
}

/// A new file in a folder that is there, where nothing else changes.
#[tokio::test]
async fn rules_next_to_a_new_file_should_count() {
    let project = Project::new(
        |top| write(top, "win/.gitattributes", "*.bat text eol=crlf\n"),
        |copy| write(copy, "win/new.bat", "1\r\n2\r\n"),
    );
    project.bring().await.unwrap();
    assert_eq!(read(&project.top, "win/new.bat"), "1\r\n2\r\n");
}

/// What a disk does that doesn't tell large and small letters apart: both names are one file.
#[test]
fn two_names_for_one_file_should_not_empty_it() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("project");
    write(&root, "read", "old");
    let wanted = [false, true].map(|is_gone| Wanted {
        path: "read".into(),
        is_gone,
        is_folder: false,
    });
    let swap = Swap::new(root.clone(), PathBuf::new(), home.path(), wanted.into());
    assert_eq!(read(&root, "read"), "old", "{:?}", swap.err());
}

/// An editor that writes into the same file: it opens it before ADE takes it away, and writes after.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_written_into_the_old_file_should_stay() {
    use std::os::unix::fs::MetadataExt;
    let n = 1500;
    let project = Project::new(
        |top| (0..n).for_each(|i| write(top, &format!("f{i:04}"), "old\n")),
        |copy| (0..n).for_each(|i| write(copy, &format!("f{i:04}"), "work\n")),
    );
    let path = project.top.join("f0000");
    let mut file = fs::File::options().write(true).open(&path).unwrap();
    let first = file.metadata().unwrap().ino();
    let place = path.clone();
    let saver = std::thread::spawn(move || {
        while fs::metadata(&place).is_ok_and(|now| now.ino() == first) {}
        file.set_len(0).unwrap();
        file.write_all(b"user\n").unwrap();
    });
    let done = project.bring().await;
    saver.join().unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "user\n", "{done:?}");
    assert!(done.unwrap_err().contains("nothing changed"));
}
