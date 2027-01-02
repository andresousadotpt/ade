//! Separate copies of a project, one for each task: Git worktrees on a branch of their own.
//!
//! Only half a copy is removed here, when the same request made it. `copies.rs` deletes one when the
//! user asks for it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::git::{self, Git, Problem};
use crate::links::code;
use crate::log;

/// Writing all files of a large project, with Git LFS, takes a while.
const TIME: Duration = Duration::from_secs(120);
const MAX_NAME: usize = 40;
/// How many numbers are tried for a name that is taken.
const MAX_TRIES: usize = 1_000;

/// The code for a new copy.
pub enum From {
    /// What the project has now.
    Head,
    /// This commit is from here.
    Commit(String),
    /// This commit came from another server, so no filter of the user runs on it.
    Elsewhere(String),
}

/// A new copy. It is removed unless the caller keeps it.
pub struct Copy {
    /// The folder in the copy that stands for the chosen one.
    pub folder: PathBuf,
    pub branch: String,
    pub base: String,
    /// The top folder of the copy, without links.
    pub top: PathBuf,
    git: Git,
}

/// Copies the repository of `folder` into `<worktrees>/<project>/<name>`.
/// An error is for the user to read.
pub async fn make(
    worktrees: &Path,
    project: &str,
    folder: &Path,
    title: &str,
    from: From,
    stop: &CancellationToken,
) -> Result<Copy, String> {
    let failed = |problem: Problem| format!("ADE cannot make a separate copy: {problem}");
    let mut git = Git::new(folder, git::TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    let place = place.ok_or("this folder has no Git, so ADE cannot make a separate copy of it")?;
    // A copy of such a copy has the same code.
    let is_foreign = matches!(from, From::Elsewhere(_)) || git::is_foreign(folder);
    let most = match &from {
        From::Elsewhere(commit) => Some(code::most(&git, commit).await.map_err(failed)?),
        From::Commit(_) | From::Head => None,
    };
    let base = match from {
        From::Commit(commit) | From::Elsewhere(commit) => Some(commit),
        From::Head => place.head,
    };
    let base = base.ok_or("this project has no commit yet, so there is nothing to copy")?;
    let inside = folder.strip_prefix(&place.root).unwrap_or(Path::new(""));

    let parent = parent(worktrees, project)
        .map_err(|error| format!("ADE cannot use the folder for separate copies: {error}"))?;
    let (top, branch) = claim(&git, &parent, &name(title), &base).await?;
    git.allow(TIME);
    if is_foreign {
        git.without_filters();
        git::keep_filters_out(&top);
    }
    let mut copy = Copy {
        folder: top.join(inside),
        branch,
        base,
        top,
        git,
    };
    let filled = tokio::select! {
        filled = copy.fill(is_foreign, most) => filled,
        () = stop.cancelled() => Err(Problem::Failed("the server is stopping".to_owned())),
    };
    match filled {
        Ok(()) => Ok(copy),
        Err(problem) => {
            copy.remove().await;
            Err(format!("ADE cannot make a separate copy: {problem}"))
        }
    }
}

/// The folder for the copies of one project. An agent that works in another copy could have put a
/// link there, which would lead out of it.
fn parent(worktrees: &Path, project: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(worktrees)?;
    let parent = worktrees.canonicalize()?.join(project);
    std::fs::create_dir_all(&parent)?;
    if parent.canonicalize()? != parent {
        return Err(std::io::Error::other("it contains a link to another place"));
    }
    Ok(parent)
}

/// Finds a free name, and takes it: a new empty folder and a new branch. Both are made only if
/// they do not exist, so from here on they belong to this request.
async fn claim(
    git: &Git,
    parent: &Path,
    name: &str,
    base: &str,
) -> Result<(PathBuf, String), String> {
    for number in 1..=MAX_TRIES {
        let name = match number {
            1 => name.to_owned(),
            _ => {
                let end = format!("-{number}");
                let start = &name[..name.len().min(MAX_NAME - end.len())];
                format!("{}{end}", start.trim_end_matches('-'))
            }
        };
        let (top, branch) = (parent.join(&name), format!("ade/{name}"));
        match std::fs::create_dir(&top) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("ADE cannot make a folder for the copy: {error}")),
        }
        let full = format!("refs/heads/{branch}");
        let none = "0".repeat(base.len());
        let problem = match git.answer(["update-ref", &full, base, &none]).await {
            Ok(_) => return Ok((top, branch)),
            Err(problem) => problem,
        };
        let _ = std::fs::remove_dir(&top);
        let taken = git.answer(["show-ref", "--verify", "--quiet", &full]).await;
        if taken.is_err() {
            return Err(format!("ADE cannot make a branch for the copy: {problem}"));
        }
    }
    Err("ADE found no free name for a separate copy".to_owned())
}

impl Copy {
    async fn fill(&mut self, is_foreign: bool, most: Option<u64>) -> Result<(), Problem> {
        let later = is_foreign.then_some("--no-checkout");
        let args = ["worktree", "add", "--quiet"].into_iter().chain(later);
        let args = args.chain(["--"]).map(AsRef::as_ref);
        let args = args.chain([self.top.as_os_str(), self.branch.as_ref()]);
        self.git.answer(args).await?;
        if is_foreign {
            // The settings can be other ones on this branch, so Git looks for filters again.
            let git = Git::new(&self.top, TIME).await?;
            let write = git.answer(["reset", "--quiet", "--hard"]);
            match most {
                Some(most) => code::within(write, &self.top, most).await?,
                None => write.await?,
            };
        }
        // The chosen folder may be missing in the commit, or a link there.
        let folder = self.folder.canonicalize().ok();
        self.folder = folder
            .filter(|folder| folder.is_dir() && folder.starts_with(&self.top))
            .ok_or_else(|| {
                Problem::Failed("the last commit does not have this folder".to_owned())
            })?;
        Ok(())
    }

    /// Takes back what this request has made.
    pub async fn remove(mut self) {
        self.git.allow(git::TIME);
        let top = self.top.as_os_str();
        let args = ["worktree", "remove", "--force", "--force", "--"].map(AsRef::as_ref);
        let _ = self.git.answer(args.into_iter().chain([top])).await;
        // Git does not know about it when it failed early.
        match std::fs::remove_dir_all(&self.top) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                log(format_args!("cannot remove half a copy: {error}"));
            }
            _ => {}
        }
        let branch = format!("refs/heads/{}", self.branch);
        if let Err(problem) = self
            .git
            .answer(["update-ref", "-d", &branch, &self.base])
            .await
        {
            log(format_args!(
                "cannot remove the branch of half a copy: {problem}"
            ));
        }
    }
}

/// A name for a folder and a branch, from the words of a task.
fn name(title: &str) -> String {
    let mut name = String::new();
    let mut whole = 0;
    for c in title.chars().flat_map(char::to_lowercase) {
        if !c.is_ascii_alphanumeric() && !name.ends_with('-') {
            whole = name.len();
        }
        if name.len() == MAX_NAME {
            // A word that does not fit is left out, if enough stays.
            if c.is_ascii_alphanumeric() && whole >= MAX_NAME / 2 {
                name.truncate(whole);
            }
            break;
        }
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_end_matches('-');
    if name.is_empty() { "task" } else { name }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_should_be_short_and_plain() {
        assert_eq!(name("Fix: the  Login/test!"), "fix-the-login-test");
        assert_eq!(name("../../etc"), "etc");
        assert_eq!(name("検索結果"), "task");
        assert_eq!(name(&"word ".repeat(20)).len(), 39);
        let long = "One test fails. Run the tests, fix the code";
        assert_eq!(name(long), "one-test-fails-run-the-tests-fix-the");
        assert_eq!(name(&"b".repeat(60)).len(), 40);
    }
}
