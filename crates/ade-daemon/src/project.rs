//! Which project a folder belongs to. Secrets belong to a project, so nothing in the folder may
//! lead to another one.
//!
//! This looks only at the files, and not at what Git says, because the settings of a repository can
//! name any other folder as its own.

use std::path::{Path, PathBuf};

/// Longer than any file that names a folder of Git.
const MAX_FILE: u64 = 16 * 1024;

/// The real path of the main repository, or of the folder when there is no Git. `folder` is a real
/// path itself. Nothing when the path is not text.
pub fn key(folder: &Path) -> Option<String> {
    let top = folder
        .ancestors()
        .find(|top| top.join(".git").symlink_metadata().is_ok());
    let main = match top {
        Some(top) => main_repository(top).unwrap_or_else(|| top.to_owned()),
        None => folder.to_owned(),
    };
    main.into_os_string().into_string().ok()
}

/// The name that people see.
pub fn name(key: &str) -> String {
    let name = Path::new(key).file_name();
    name.map_or(key.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The repository that `top` is a separate copy of. The copy names the repository, and that alone
/// says nothing. So the repository must also name the copy.
fn main_repository(top: &Path) -> Option<PathBuf> {
    let link = top.join(".git");
    let named = read(&link)?;
    let own = top.join(named.strip_prefix("gitdir:")?.trim());
    let own = own.canonicalize().ok()?;
    let copies = own
        .parent()
        .filter(|copies| copies.ends_with("worktrees"))?;
    let back = own.join(read(&own.join("gitdir"))?.trim());
    if back.canonicalize().ok()? != link {
        return None;
    }
    let git = copies.parent()?;
    Some(if git.ends_with(".git") {
        git.parent()?.to_owned()
    } else {
        // A repository without files of its own.
        git.to_owned()
    })
}

/// A small regular file. Not a link.
fn read(file: &Path) -> Option<String> {
    let about = file.symlink_metadata().ok()?;
    if !about.is_file() || about.len() > MAX_FILE {
        return None;
    }
    std::fs::read_to_string(file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(folder: &Path, args: &[&str]) {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
            .args(args)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[test]
    fn copies_should_belong_to_their_project_and_nothing_else_should() {
        let place = tempfile::tempdir().unwrap();
        let place = place.path().canonicalize().unwrap();
        let folder = |name: &str| {
            let folder = place.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        let is = |folder: &Path, main: &Path| {
            assert_eq!(
                key(folder).as_deref(),
                main.to_str(),
                "{}",
                folder.display()
            );
        };
        let main = folder("acme-api");
        git(&main, &["init", "-q"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "x"]);
        git(&main, &["worktree", "add", "-q", "../copy"]);
        is(&main, &main);
        is(&folder("acme-api/src/deep"), &main);
        is(&place.join("copy"), &main);
        is(&folder("copy/src"), &main);
        is(&folder("plain"), &folder("plain"));
        assert_eq!(name(main.to_str().unwrap()), "acme-api");

        // It says that it belongs to the project, and that is not enough.
        let bad = folder("bad");
        for target in ["../acme-api/.git", "../acme-api/.git/worktrees/copy"] {
            std::fs::write(bad.join(".git"), format!("gitdir: {target}\n")).unwrap();
            is(&bad, &bad);
            is(&folder("bad/src"), &bad);
        }
        std::fs::remove_file(bad.join(".git")).unwrap();
        std::os::unix::fs::symlink(main.join(".git"), bad.join(".git")).unwrap();
        is(&bad, &bad);
        // Its settings name the project as its folder.
        let other = folder("acme-api/vendor/other");
        git(&other, &["init", "-q"]);
        git(&other, &["config", "core.worktree", main.to_str().unwrap()]);
        is(&other, &other);

        let bare = folder("bare.git");
        git(
            &bare,
            &["clone", "-q", "--bare", main.to_str().unwrap(), "."],
        );
        git(&bare, &["worktree", "add", "-q", "../of-bare"]);
        is(&place.join("of-bare"), &bare);
    }
}
