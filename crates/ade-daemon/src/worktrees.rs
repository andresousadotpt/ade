//! Separate copies of a project, one for each task: Git worktrees on a branch of their own.
//!
//! Only half a copy is removed here: by the request that made it, or by the next server when that one
//! came to a sudden end. `copies.rs` deletes one when the user asks for it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, params};

use crate::agents::Agents;
use crate::git::{self, Git, Problem};
use crate::links::code;
use crate::log;
use crate::store::Store;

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
    store: Arc<Store>,
}

/// Copies the repository of `folder` into `<worktrees>/<project>/<name>`. It is noted as half a copy
/// until a session is saved with it.
/// An error is for the user to read.
pub async fn make(
    agents: &Agents,
    project: &str,
    folder: &Path,
    title: &str,
    from: From,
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

    let parent = parent(&agents.worktrees, project)
        .map_err(|error| format!("ADE cannot use the folder for separate copies: {error}"))?;
    let (top, branch) = claim(&agents.store, &git, &parent, &name(title), &base).await?;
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
        store: Arc::clone(&agents.store),
    };
    let filled = tokio::select! {
        filled = copy.fill(is_foreign, most) => filled,
        () = agents.stop.cancelled() => Err(Problem::Failed("the server is stopping".to_owned())),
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
    store: &Arc<Store>,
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
        let look = ["show-ref", "--verify", "--quiet", &full];
        // First, so that a branch of somebody else is never noted.
        if git.answer(look).await.is_ok() {
            let _ = std::fs::remove_dir(&top);
            continue;
        }
        let half = Half {
            path: top.to_string_lossy().into_owned(),
            repository: git.folder().to_string_lossy().into_owned(),
            branch: branch.clone(),
            base: base.to_owned(),
        };
        if let Err(error) = note(store, half).await {
            let _ = std::fs::remove_dir(&top);
            return Err(format!("ADE cannot note the copy: {error}"));
        }
        let none = "0".repeat(base.len());
        let problem = match git.answer(["update-ref", &full, base, &none]).await {
            Ok(_) => return Ok((top, branch)),
            Err(problem) => problem,
        };
        let _ = std::fs::remove_dir(&top);
        forget(store, &top).await;
        if git.answer(look).await.is_err() {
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
        if remove(Some(&self.git), &self.top, &self.branch, &self.base).await {
            forget(&self.store, &self.top).await;
        }
    }
}

/// Removes a copy that no session has. Says whether the folder is gone.
async fn remove(git: Option<&Git>, top: &Path, branch: &str, base: &str) -> bool {
    if let Some(git) = git {
        let args = ["worktree", "remove", "--force", "--force", "--"].map(AsRef::as_ref);
        let _ = git.answer(args.into_iter().chain([top.as_os_str()])).await;
    }
    // Git does not know about it when it failed early.
    let gone = match std::fs::remove_dir_all(top) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            log(format_args!("cannot remove half a copy: {error}"));
            false
        }
        _ => true,
    };
    let branch = format!("refs/heads/{branch}");
    if let Some(git) = git
        && let Err(problem) = git.answer(["update-ref", "-d", &branch, base]).await
    {
        log(format_args!(
            "cannot remove the branch of half a copy: {problem}"
        ));
    }
    gone
}

// ---- Half a copy ----

/// A copy that no session has yet.
struct Half {
    path: String,
    /// The folder that it is a copy of.
    repository: String,
    branch: String,
    base: String,
}

async fn note(store: &Arc<Store>, half: Half) -> Result<()> {
    let noted = store.write(move |conn| {
        conn.execute(
            "INSERT OR REPLACE INTO half_copies (path, repository, branch, base)
             VALUES (?1, ?2, ?3, ?4)",
            params![half.path, half.repository, half.branch, half.base],
        )?;
        Ok(())
    })?;
    noted.await?
}

async fn forget(store: &Arc<Store>, top: &Path) {
    let path = top.to_string_lossy().into_owned();
    let forgotten = store.write(move |conn| {
        conn.execute("DELETE FROM half_copies WHERE path = ?1", [path])?;
        Ok(())
    });
    let forgotten = match forgotten {
        Ok(answer) => answer.await.unwrap_or_else(|error| Err(anyhow!(error))),
        Err(error) => Err(error),
    };
    if let Err(error) = forgotten {
        log(format_args!("cannot forget half a copy: {error:#}"));
    }
}

fn halves(conn: &Connection) -> Result<Vec<Half>> {
    let mut statement =
        conn.prepare("SELECT path, repository, branch, base FROM half_copies ORDER BY path")?;
    let halves = statement.query_map([], |row| {
        Ok(Half {
            path: row.get(0)?,
            repository: row.get(1)?,
            branch: row.get(2)?,
            base: row.get(3)?,
        })
    })?;
    Ok(halves.collect::<rusqlite::Result<_>>()?)
}

/// How often this tries. A Git of the last server can still write for a moment.
const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(200);

/// Removes what a server left behind that ended while it made copies. Before this server makes some.
pub async fn remove_halves(agents: &Agents) -> Result<()> {
    let halves = agents.store.read(halves).await?;
    if halves.is_empty() {
        return Ok(());
    }
    let root = agents.worktrees.canonicalize()?;
    for half in halves {
        let top = PathBuf::from(&half.path);
        // `<project>/<name>`, and no link leads out of it.
        let inside = top
            .strip_prefix(&root)
            .map(|rest| rest.components().count());
        let parent = top.parent().and_then(|parent| parent.canonicalize().ok());
        let is_ours = inside == Ok(2) && parent.as_deref() == top.parent();
        if !is_ours && top.symlink_metadata().is_ok() {
            log(format_args!("half a copy is in another place, and stays"));
            continue;
        }
        let git = Git::new(Path::new(&half.repository), TIME).await.ok();
        // With a commit of its own, somebody works there.
        let full = format!("refs/heads/{}", half.branch);
        let head = match &git {
            Some(git) => git
                .line(["rev-parse", "--verify", "--quiet", &full])
                .await
                .ok(),
            None => None,
        };
        if head.is_some_and(|head| head != half.base) {
            forget(&agents.store, &top).await;
            continue;
        }
        for _ in 0..TRIES {
            if remove(git.as_ref(), &top, &half.branch, &half.base).await {
                forget(&agents.store, &top).await;
                break;
            }
            tokio::time::sleep(PAUSE).await;
        }
    }
    Ok(())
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
