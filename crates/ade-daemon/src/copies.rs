//! The separate copies that ADE made: what they hold, and how one is deleted.
//!
//! Deleting can lose the user's work, so a copy goes only when all of this is true: ADE made it and
//! has it in its list, its folder is still that copy and not a link, nothing works in it, and it has
//! no changes that only it holds, unless the user gives them up. Branches and commits of the project
//! always stay.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use rusqlite::params;
use serde::Serialize;
use tokio::io::AsyncBufReadExt;
use tokio::sync::{Semaphore, watch};

use crate::agents::{Agents, lock};
use crate::describe::visible_line;
use crate::git::{self, Git, Problem};
use crate::links::code;
use crate::model::Status;
use crate::term::{Ended, Screen};
use crate::{log, store};

/// How long Git may take to delete the files of a copy.
const REMOVE_TIME: Duration = Duration::from_secs(120);
/// How long counting the sizes may take, and looking through all folders of a copy.
const SIZE_TIME: Duration = Duration::from_secs(10);
/// How many copies Git looks at at the same time.
const MAX_LOOKS: usize = 3;
const MAX_NAMES: usize = 20;
/// How many bytes with the names of commits Git may answer.
const MAX_COMMITS: usize = 16 * 1024 * 1024;

/// The answer to `GET /computer`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    data: PathBuf,
    /// Without the separate copies. Nothing when counting took too long.
    data_bytes: Option<u64>,
    worktrees: PathBuf,
    copies: Vec<Copy>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Copy {
    path: String,
    project: String,
    branch: Option<String>,
    bytes: Option<u64>,
    session_id: Option<String>,
    /// Nothing when Git gave no answer.
    dirty: Option<bool>,
    lost: Option<Lost>,
}

/// The changes that are not committed, which go with the copy.
#[derive(Debug, Default, Serialize)]
pub struct Lost {
    files: usize,
    /// The first of them.
    names: Vec<String>,
    /// How many of them are whole repositories, or copies of one.
    #[serde(skip)]
    repositories: usize,
}

impl Lost {
    fn add(&mut self, name: String) {
        self.files += 1;
        if self.names.len() < MAX_NAMES {
            self.names.push(name);
        }
    }
}

/// What a user reads when a copy stays.
pub enum Refusal {
    Unknown,
    No(String),
}

/// What happens in the copies now.
#[derive(Default)]
pub struct InUse {
    /// The copies that are being deleted.
    removing: Mutex<HashSet<PathBuf>>,
    terminals: Mutex<Vec<Arc<Place>>>,
    commands: Mutex<Vec<Arc<Running>>>,
    /// The repositories whose files go back to how they were.
    returning: Mutex<Vec<PathBuf>>,
    /// One copy at a time.
    turn: tokio::sync::Mutex<()>,
}

/// The folder of a command that runs. It counts for as long as the command holds it.
#[derive(Default)]
pub struct Running(PathBuf);

/// The folder of a terminal.
pub struct Place {
    folder: PathBuf,
    ended: OnceLock<watch::Receiver<Ended>>,
}

impl Place {
    pub fn opened(&self, screen: &Screen) {
        let _ = self.ended.set(screen.watch());
    }
}

impl InUse {
    /// Whether a folder is being deleted, so that nothing may start in it. Whoever starts something
    /// must be visible to `is_used` before asking this.
    pub fn is_going(&self, folder: &Path) -> bool {
        lock(&self.removing)
            .iter()
            .any(|top| folder.starts_with(top))
    }

    /// Notes that a terminal opens in a folder. Nothing when the folder is being deleted.
    pub fn terminal(&self, folder: &Path) -> Option<Arc<Place>> {
        let place = Arc::new(Place {
            folder: folder.to_owned(),
            ended: OnceLock::new(),
        });
        let mut terminals = lock(&self.terminals);
        terminals.retain(is_open);
        terminals.push(Arc::clone(&place));
        drop(terminals);
        (!self.is_going(folder)).then_some(place)
    }

    /// Notes that a command runs in a folder. Nothing when the folder is being deleted.
    pub fn command(&self, folder: &Path) -> Option<Arc<Running>> {
        let running = Arc::new(Running(folder.to_owned()));
        let mut commands = lock(&self.commands);
        commands.retain(|command| Arc::strong_count(command) > 1);
        commands.push(Arc::clone(&running));
        drop(commands);
        (!self.is_going(folder)).then_some(running)
    }

    /// Notes that files of this repository go back. Nothing when others do that there already. A
    /// session looks at `goes_back` when it is visible to `others_work`, and who asks for this must
    /// ask `others_work` afterwards. So one of them always sees the other one.
    pub fn go_back(&self, root: &Path) -> Option<Returning<'_>> {
        let mut returning = lock(&self.returning);
        let is_other = |other: &PathBuf| !other.starts_with(root) && !root.starts_with(other);
        if !returning.iter().all(is_other) {
            return None;
        }
        returning.push(root.to_owned());
        Some(Returning {
            in_use: self,
            root: root.to_owned(),
        })
    }

    /// Whether files around this folder go back at this moment.
    pub fn goes_back(&self, folder: &Path) -> bool {
        lock(&self.returning)
            .iter()
            .any(|root| folder.starts_with(root))
    }

    fn has_command(&self, top: &Path) -> bool {
        lock(&self.commands)
            .iter()
            .any(|command| Arc::strong_count(command) > 1 && command.0.starts_with(top))
    }

    fn has_terminal(&self, top: &Path) -> bool {
        let mut terminals = lock(&self.terminals);
        terminals.retain(is_open);
        terminals.iter().any(|place| place.folder.starts_with(top))
    }
}

/// Until the files are back.
pub struct Returning<'a> {
    in_use: &'a InUse,
    root: PathBuf,
}

impl Drop for Returning<'_> {
    fn drop(&mut self) {
        lock(&self.in_use.returning).retain(|root| *root != self.root);
    }
}

/// Until all programs in the terminal have ended, or until it could not open.
fn is_open(place: &Arc<Place>) -> bool {
    match place.ended.get() {
        Some(ended) => !ended.borrow().dead,
        None => Arc::strong_count(place) > 1,
    }
}

/// Marks a copy as being deleted for as long as this lives.
struct Going<'a> {
    in_use: &'a InUse,
    top: PathBuf,
}

impl<'a> Going<'a> {
    fn new(in_use: &'a InUse, top: &Path) -> Self {
        let top = top.to_owned();
        lock(&in_use.removing).insert(top.clone());
        Self { in_use, top }
    }
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        lock(&self.in_use.removing).remove(&self.top);
    }
}

// ---- The list ----

struct Listed {
    top: PathBuf,
    project: String,
    session: Option<String>,
}

async fn listed(agents: &Agents) -> Result<Vec<Listed>> {
    let read = agents.store.read(|conn| {
        let mut statement =
            conn.prepare("SELECT path, project, session FROM copies ORDER BY path")?;
        let copies = statement.query_map([], |row| {
            Ok(Listed {
                top: row.get::<_, String>(0)?.into(),
                project: row.get(1)?,
                session: row.get(2)?,
            })
        })?;
        Ok(copies.collect::<rusqlite::Result<_>>()?)
    });
    read.await
}

/// The top folder of the copy that `folder` is in, if ADE made one there. An error is for the user to
/// read: nothing may run for a copy that is gone, because Git would find a folder above it.
pub async fn top_of(agents: &Agents, folder: &Path) -> Result<Option<PathBuf>, String> {
    let copies = listed(agents).await.map_err(|error| {
        log(format_args!("cannot read the list of copies: {error:#}"));
        "ADE cannot read its list of copies"
    })?;
    let copies = copies.into_iter().map(|copy| copy.top);
    let inside = copies.filter(|top| folder.starts_with(top));
    let Some(top) = inside.max_by_key(|top| top.components().count()) else {
        return Ok(None);
    };
    if is_linked_copy(&top) && top.canonicalize().is_ok_and(|real| real == top) {
        Ok(Some(top))
    } else {
        Err("the copy of this session is gone, or it is not that copy any more".to_owned())
    }
}

/// The sessions whose folder is in this one.
fn inside(agents: &Agents, top: &Path) -> Vec<store::Entry> {
    let sessions = agents.store.sessions();
    let sessions = sessions.borrow();
    let inside = sessions.values().filter(|entry| {
        let folder = entry.session.folder.as_ref();
        folder.is_some_and(|folder| Path::new(folder).starts_with(top))
    });
    inside.cloned().collect()
}

fn works(entry: &store::Entry) -> bool {
    let starts = !entry.queue.paused && !entry.queue.messages.is_empty();
    entry.session.status != Status::Done || starts
}

/// Whether anything else than this session works in this copy.
pub fn others_work(agents: &Agents, top: &Path, session: &str) -> bool {
    let mut others = inside(agents, top).into_iter();
    others.any(|entry| entry.session.id != session && works(&entry))
        || agents.in_use.has_command(top)
}

/// Adds the copies of sessions from before there was a list.
pub async fn add_older(agents: &Agents) -> Result<()> {
    let Ok(root) = agents.worktrees.canonicalize() else {
        return Ok(());
    };
    let older: Vec<_> = {
        let sessions = agents.store.sessions();
        let sessions = sessions.borrow();
        let copies = sessions.values().filter(|entry| entry.session.worktree);
        copies
            .filter_map(|entry| {
                let session = &entry.session;
                let inside = Path::new(session.folder.as_ref()?)
                    .strip_prefix(&root)
                    .ok()?;
                // `<project>/<name>`, and then the chosen folder inside the repository.
                let mut parts = inside.components();
                let top = root.join(parts.next()?).join(parts.next()?);
                let found = is_linked_copy(&top) && top.canonicalize().ok()? == top;
                let top = top.into_os_string().into_string().ok()?;
                found.then(|| (top, session.project.clone(), session.id.clone()))
            })
            .collect()
    };
    let written = agents.store.write(move |conn| {
        for (path, project, session) in older {
            conn.execute(
                "INSERT OR IGNORE INTO copies (path, project, session) VALUES (?1, ?2, ?3)",
                params![path, project, session],
            )?;
        }
        Ok(())
    })?;
    written.await?
}

/// A copy has a file where a whole repository has a folder. Deleting a whole repository would
/// delete its branches.
fn is_linked_copy(top: &Path) -> bool {
    let is = |path: &Path, test: fn(&std::fs::Metadata) -> bool| {
        path.symlink_metadata().is_ok_and(|about| test(&about))
    };
    is(top, std::fs::Metadata::is_dir) && is(&top.join(".git"), std::fs::Metadata::is_file)
}

pub async fn computer(agents: &Agents, data: &Path) -> Result<Computer> {
    let data = data.canonicalize()?;
    let worktrees = std::path::absolute(&agents.worktrees)?;
    let worktrees = worktrees.canonicalize().unwrap_or(worktrees);
    let mut copies = listed(agents).await?;
    copies.retain(|copy| {
        copy.top
            .symlink_metadata()
            .is_ok_and(|about| about.is_dir())
    });

    let (place, skip) = (data.clone(), worktrees.clone());
    let tops: Vec<_> = copies.iter().map(|copy| copy.top.clone()).collect();
    let counting = tokio::task::spawn_blocking(move || {
        let until = Instant::now() + SIZE_TIME;
        let data = size(&place, &skip, until);
        let copies: Vec<_> = tops
            .iter()
            .map(|top| size(top, Path::new(""), until))
            .collect();
        (data, copies)
    });
    let room = Semaphore::new(MAX_LOOKS);
    let looks = futures_util::future::join_all(copies.iter().map(async |copy| {
        let _room = room.acquire().await;
        look(&copy.top).await
    }));
    let (looks, sizes) = tokio::join!(looks, counting);
    let (data_bytes, sizes) = sizes?;
    let copies = copies.into_iter().zip(looks).zip(sizes);
    Ok(Computer {
        data,
        data_bytes,
        worktrees,
        copies: copies
            .map(|((copy, look), bytes)| {
                let (branch, lost) = look.map_or((None, None), |look| (look.branch, look.lost));
                Copy {
                    path: copy.top.to_string_lossy().into_owned(),
                    project: copy.project,
                    branch,
                    bytes,
                    session_id: copy.session,
                    dirty: lost.as_ref().map(|lost| lost.files > 0),
                    lost,
                }
            })
            .collect(),
    })
}

/// The space of the separate copies, for the card about a full disk. `docs/problems.md`.
#[derive(Clone, Copy, Serialize)]
pub struct Space {
    count: usize,
    /// Nothing when counting took too long.
    bytes: Option<u64>,
}

/// The last answer. Whoever asks meanwhile waits for it, so that many questions are one count.
#[derive(Default)]
pub struct Counted {
    last: tokio::sync::Mutex<Option<(Instant, Space)>>,
    /// A copy was deleted since the last count began.
    old: AtomicBool,
}

/// How long an answer is good enough.
const SPACE_TIME: Duration = Duration::from_secs(10);
/// How long others wait for a count, which has an end unless the disk never answers.
const SPACE_WAIT: Duration = Duration::from_secs(20);

impl Counted {
    /// Whoever deletes a copy wants to see that it helped.
    pub fn forget(&self) {
        self.old.store(true, Ordering::Relaxed);
    }

    pub async fn get(&self, agents: &Agents) -> Result<Space> {
        let Ok(mut last) = tokio::time::timeout(SPACE_WAIT, self.last.lock()).await else {
            return Err(anyhow!("the disk with the copies does not answer"));
        };
        if self.old.swap(false, Ordering::Relaxed) {
            *last = None;
        }
        if let Some((at, space)) = *last
            && at.elapsed() < SPACE_TIME
        {
            return Ok(space);
        }
        let mut tops: Vec<_> = listed(agents)
            .await?
            .into_iter()
            .map(|copy| copy.top)
            .collect();
        let counting = tokio::task::spawn_blocking(move || {
            let until = Instant::now() + SIZE_TIME;
            tops.retain(|top| top.symlink_metadata().is_ok_and(|about| about.is_dir()));
            let sizes = tops.iter().map(|top| size(top, Path::new(""), until));
            Space {
                count: tops.len(),
                bytes: sizes.sum(),
            }
        });
        let space = counting.await?;
        *last = Some((Instant::now(), space));
        Ok(space)
    }
}

/// The place that a folder takes on the disk. Nothing when the time is over.
fn size(folder: &Path, skip: &Path, until: Instant) -> Option<u64> {
    let mut bytes = 0;
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        if Instant::now() > until {
            return None;
        }
        // Files can go away while this counts.
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            // Does not follow links.
            let Ok(about) = entry.metadata() else {
                continue;
            };
            bytes += about.blocks() * 512;
            if about.is_dir() && entry.path() != skip {
                folders.push(entry.path());
            }
        }
    }
    Some(bytes)
}

// ---- What Git says about a copy ----

struct Look {
    /// The repository that the copy belongs to.
    repository: PathBuf,
    branch: Option<String>,
    /// Nothing when Git gave no answer.
    lost: Option<Lost>,
    /// There are commits that no branch holds. Nothing when Git gave no answer.
    loose_commits: Option<bool>,
    /// The user told Git to keep it.
    locked: bool,
}

/// Nothing when Git does not know this folder as a copy.
async fn look(top: &Path) -> Option<Look> {
    if !is_linked_copy(top) {
        return None;
    }
    let mut git = Git::new(top, git::TIME).await.ok()?;
    let place = git.place().await.ok()??;
    // Otherwise this would be the state of a repository around it.
    if place.root != top {
        return None;
    }
    let folder = async |which| {
        let args = ["rev-parse", "--path-format=absolute", which];
        let folder = git.line(args).await.ok()?;
        PathBuf::from(folder).canonicalize().ok()
    };
    let repository = folder("--git-common-dir").await?;
    let own = folder("--git-dir").await?;
    let loose_commits = match &place.head {
        Some(_) => has_loose_commits(&git).await.ok(),
        None => Some(false),
    };
    Some(Look {
        locked: own.join("locked").exists(),
        lost: lost(&mut git, top, &own).await.ok().flatten(),
        repository,
        branch: place.branch,
        loose_commits,
    })
}

/// Whether the copy knows commits that nothing else holds. Its own history goes with it: where it
/// was, and the references that only it has.
async fn has_loose_commits(git: &Git) -> Result<bool, Problem> {
    let mut known = BTreeSet::from([git.line(["rev-parse", "HEAD"]).await?]);
    let history = [
        "log",
        "--walk-reflogs",
        "-z",
        "--format=%H %gs",
        "HEAD",
        "--",
    ];
    each(git, history, |entry| {
        let entry = String::from_utf8_lossy(entry);
        let (commit, why) = entry.split_once(' ').unwrap_or((&entry, ""));
        // Git makes these on the way, and the result is on the branch.
        if !why.starts_with("rebase") {
            known.insert(commit.to_owned());
        }
    })
    .await?;
    let own = ["for-each-ref", "--format=%(objectname)", "refs/worktree"];
    known.extend(lines(git, own).await?);
    let found = loose(git, &known, &BTreeSet::new()).await?;
    if found.is_empty() {
        return Ok(false);
    }
    // A branch remembers what it was before, such as a commit that was made better.
    let args = ["log", "--walk-reflogs", "--format=^%H", "--branches", "--"];
    let before = lines(git, args).await?;
    Ok(!loose(git, &found, &before).await?.is_empty())
}

/// Those of the commits that no branch and no tag holds. `held` are others that stay, each with a
/// `^` before it.
async fn loose(
    git: &Git,
    commits: &BTreeSet<String>,
    held: &BTreeSet<String>,
) -> Result<BTreeSet<String>, Problem> {
    let input: String = (commits.iter().chain(held))
        .map(|line| format!("{line}\n"))
        .collect();
    let args = [
        "rev-list",
        // Git has deleted some already.
        "--ignore-missing",
        "--stdin",
        "--not",
        "--branches",
        "--tags",
        "--remotes",
    ];
    let found = git.ask(args, Some(input.as_bytes()), MAX_COMMITS).await?;
    let found = String::from_utf8_lossy(&found);
    let found: HashSet<_> = found.lines().collect();
    let loose = commits.iter().filter(|one| found.contains(one.as_str()));
    Ok(loose.cloned().collect())
}

async fn lines<const N: usize>(git: &Git, args: [&str; N]) -> Result<BTreeSet<String>, Problem> {
    let answer = git.answer(args).await?;
    let answer = String::from_utf8_lossy(&answer);
    Ok(answer.lines().map(str::to_owned).collect())
}

/// The files that are changed or new. Nothing when this cannot be said for sure.
async fn lost(git: &mut Git, top: &Path, own: &Path) -> Result<Option<Lost>, Problem> {
    let args = ["ls-files", "--stage", "-z", "--"];
    let mut has_inner = false;
    each(git, args, |entry| {
        // `160000` stands for a repository inside this one. Git must not look into it, because its
        // settings could start programs, so nobody knows what is in there.
        if let Some(rest) = entry.strip_prefix(b"160000 ") {
            let path = rest.splitn(2, |&byte| byte == b'\t').nth(1);
            has_inner |= top
                .join(path_of(path.unwrap_or_default()))
                .join(".git")
                .symlink_metadata()
                .is_ok();
        }
    })
    .await?;
    if has_inner {
        return Ok(None);
    }
    let mut lost = Lost::default();
    let (folder, until) = (top.to_owned(), Instant::now() + SIZE_TIME);
    let inside = tokio::task::spawn_blocking(move || repositories(&folder, until));
    let Ok(Some(inside)) = inside.await else {
        return Ok(None);
    };
    git.allow(git::TIME);
    for path in &inside {
        lost.repositories += 1;
        lost.add(format!("{}/", path.display()));
    }
    let mut seen = HashSet::new();
    each(git, STATUS, |entry| {
        // Two letters and a space come first.
        let path = path_of(entry.get(3..).unwrap_or_default());
        if !inside.contains(&path) {
            lost.add(path.to_string_lossy().into_owned());
            seen.insert(path);
        }
    })
    .await?;
    for path in overlooked(git, top, own).await? {
        if !seen.contains(&path) {
            lost.add(path.to_string_lossy().into_owned());
        }
    }
    Ok(Some(lost))
}

const STATUS: [&str; 6] = [
    "status",
    "--porcelain=v1",
    "-z",
    // Also against settings that hide them.
    "--untracked-files=all",
    "--no-renames",
    "--ignore-submodules=dirty",
];

fn path_of(bytes: &[u8]) -> PathBuf {
    // `inner/` and `inner` are the same.
    PathBuf::from(OsStr::from_bytes(bytes))
        .components()
        .collect()
}

/// Changed files that Git leaves out because somebody told it to, with `git update-index`.
/// `own` is the folder that Git has for this copy.
async fn overlooked(git: &mut Git, top: &Path, own: &Path) -> Result<Vec<PathBuf>, Problem> {
    let mut marked = HashSet::new();
    let args = ["ls-files", "-v", "-z", "--"];
    each(git, args, |entry| {
        // A small letter and an `S` say so.
        let is_marked = entry
            .first()
            .is_some_and(|&b| b == b'S' || b.is_ascii_lowercase());
        let path = path_of(entry.get(2..).unwrap_or_default());
        // One that isn't there has nothing to lose. Git can leave out a part of a large project.
        if is_marked && top.join(&path).symlink_metadata().is_ok() {
            marked.insert(path);
        }
    })
    .await?;
    if marked.is_empty() {
        return Ok(Vec::new());
    }
    // A new list of the files has no such marks.
    let list = own.join(format!("ade-{}", crate::random_id()));
    let _gone = code::Remove(&list);
    git.use_index(list.clone());
    let args = ["read-tree", "HEAD"];
    git.answer(args).await?;
    let mut changed = Vec::new();
    each(git, STATUS, |entry| {
        let path = path_of(entry.get(3..).unwrap_or_default());
        if marked.contains(&path) {
            changed.push(path);
        }
    })
    .await?;
    Ok(changed)
}

/// The repositories in a folder, and the copies of one, also where Git doesn't look. Nothing when
/// the time is over, or when a folder can't be read.
fn repositories(top: &Path, until: Instant) -> Option<HashSet<PathBuf>> {
    let mut found = HashSet::new();
    let mut folders = vec![top.to_owned()];
    while let Some(folder) = folders.pop() {
        if Instant::now() > until {
            return None;
        }
        let mut names = HashSet::new();
        for entry in std::fs::read_dir(&folder).ok()? {
            let entry = entry.ok()?;
            // Does not follow links.
            if entry.file_type().ok()?.is_dir() {
                folders.push(entry.path());
            }
            let name = entry.file_name();
            if [".git", "HEAD", "objects", "refs"]
                .iter()
                .any(|known| name == *known)
            {
                names.insert(name);
            }
        }
        let has = |name: &str| names.contains(OsStr::new(name));
        // One without files of its own has no `.git`.
        if folder != top && (has(".git") || has("HEAD") && has("objects") && has("refs")) {
            // What is inside goes or stays with it.
            folders.retain(|inner| !inner.starts_with(&folder));
            found.insert(folder.strip_prefix(top).ok()?.to_owned());
        }
    }
    Some(found)
}

/// Runs Git, and passes on each entry that it prints with a zero after it.
async fn each<const N: usize>(
    git: &Git,
    args: [&str; N],
    mut take: impl FnMut(&[u8]),
) -> Result<(), Problem> {
    let mut running = git.start(args, Stdio::null())?;
    let mut entry = Vec::new();
    loop {
        entry.clear();
        let count = git
            .in_time(running.output.read_until(0, &mut entry))
            .await?;
        if count.map_err(|error| Problem::Failed(error.to_string()))? == 0 {
            return git.end(running).await;
        }
        entry.pop();
        take(&entry);
    }
}

// ---- With the sessions that go ----

/// The separate copy of a session that the user wants to delete.
#[derive(Clone)]
pub struct OfSession {
    pub path: String,
    /// It goes with the session. Otherwise another session still uses it.
    pub goes: bool,
    /// Why it can't go, for the user.
    pub stays: Option<String>,
}

/// The copies of these sessions, by the id of the session. One that is gone already isn't there.
pub async fn of_sessions(
    agents: &Agents,
    ids: &HashSet<String>,
) -> Result<HashMap<String, OfSession>> {
    let mut copies = listed(agents).await?;
    // One that Git doesn't know any more is a reason to stay, and so is a link in its place.
    copies.retain(|copy| copy.top.symlink_metadata().is_ok());
    let places: Vec<(String, PathBuf)> = {
        let sessions = agents.store.sessions();
        let sessions = sessions.borrow();
        let places = sessions.iter().filter_map(|(id, entry)| {
            let folder = entry.session.folder.as_ref()?;
            Some((id.clone(), PathBuf::from(folder)))
        });
        places.collect()
    };
    let room = Semaphore::new(MAX_LOOKS);
    let found = futures_util::future::join_all(copies.iter().map(async |copy| {
        let inside = places
            .iter()
            .filter(|(_, folder)| folder.starts_with(&copy.top));
        let (go, others): (Vec<_>, Vec<_>) = inside.partition(|(id, _)| ids.contains(id));
        if go.is_empty() {
            return Vec::new();
        }
        let goes = others.is_empty();
        let stays = match goes {
            true => {
                let _room = room.acquire().await;
                why_it_stays(agents, &copy.top).await
            }
            false => None,
        };
        let about = OfSession {
            path: copy.top.to_string_lossy().into_owned(),
            goes: goes && stays.is_none(),
            stays,
        };
        go.into_iter()
            .map(|(id, _)| (id.clone(), about.clone()))
            .collect()
    }))
    .await;
    Ok(found.into_iter().flatten().collect())
}

/// Takes the copies of these sessions that are gone already out of the list, such as after a crash.
pub async fn forget(agents: &Agents, sessions: &[String]) -> Result<()> {
    let mut gone = listed(agents).await?;
    gone.retain(|copy| {
        let of_them = copy
            .session
            .as_ref()
            .is_some_and(|id| sessions.contains(id));
        let about = copy.top.symlink_metadata();
        of_them && about.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    });
    let forgotten = agents.store.write(move |conn| {
        for copy in gone {
            let top = copy.top.to_string_lossy();
            conn.execute("DELETE FROM copies WHERE path = ?1", [top])?;
        }
        Ok(())
    })?;
    forgotten.await?
}

/// What the user reads before anything is tried. `remove` looks at all of this again.
async fn why_it_stays(agents: &Agents, top: &Path) -> Option<String> {
    let why = if agents.in_use.has_terminal(top) {
        "A terminal is open in its copy"
    } else if agents.in_use.has_command(top) {
        "A command still runs in its copy"
    } else {
        let Some(look) = look(top).await else {
            return Some("Git gave no answer about its copy".to_owned());
        };
        if let Some(Lost {
            repositories: 1..,
            names,
            ..
        }) = &look.lost
        {
            let name = visible_line(&names[0]).into_owned();
            return Some(format!("Another repository is inside its copy: {name}"));
        }
        match (&look.lost, look.loose_commits) {
            _ if look.locked => "Git has a lock on its copy",
            (None, _) | (_, None) => "Git gave no answer about its copy",
            (Some(Lost { files: 0, .. }), Some(false)) => return None,
            (Some(Lost { files: 0, .. }), Some(true)) => {
                "Its copy has commits that are on no branch"
            }
            (Some(Lost { files: 1, .. }), _) => "1 file in its copy is not committed",
            (Some(Lost { files, .. }), _) => {
                return Some(format!("{files} files in its copy are not committed"));
            }
        }
    };
    Some(why.to_owned())
}

// ---- Deleting ----

/// Deletes one copy. An outer error is for the log.
pub async fn remove(agents: &Arc<Agents>, path: &str, lose: bool) -> Result<Result<(), Refusal>> {
    let no = |text: &str| Ok(Err(Refusal::No(text.to_owned())));
    let _turn = agents.in_use.turn.lock().await;
    let given = Path::new(path);
    let real = given.canonicalize().ok();
    let copies = listed(agents).await?;
    let Some(copy) = copies
        .into_iter()
        .find(|copy| real.as_ref() == Some(&copy.top))
    else {
        // Also when a link has taken the place of the copy, or of a folder on the way.
        return Ok(Err(Refusal::Unknown));
    };
    let top = copy.top;
    if given
        .symlink_metadata()
        .is_ok_and(|about| about.is_symlink())
    {
        return no("This is a link, so ADE does not delete anything");
    }
    if top.join(".git").symlink_metadata().is_ok() && !is_linked_copy(&top) {
        return no("This folder is not the copy that ADE made any more, so ADE does not delete it");
    }

    // First the mark and then the question, so that nothing can start in between.
    let _going = Going::new(&agents.in_use, &top);
    let inside = inside(agents, &top);
    if inside.iter().any(works) {
        return no("A session still works in this copy. Stop it, or wait until it is done");
    }
    if agents.in_use.has_terminal(&top) {
        return no("A terminal is open in this copy. Close it first");
    }
    if agents.in_use.has_command(&top) {
        return no("A command still runs in this copy. Stop it, or wait until it is done");
    }
    for entry in &inside {
        if let Err(problem) = agents.end_idle(&entry.session.id).await {
            return Ok(Err(Refusal::No(problem)));
        }
    }

    let look = look(&top).await;
    if let Some(look) = &look {
        if look.locked {
            return no("Git has a lock on this copy. Remove it with \"git worktree unlock\" first");
        }
        match look.loose_commits {
            Some(false) => {}
            Some(true) => {
                return no(
                    "This copy has commits that are on no branch. Make a branch for them \
                           first, or they would be lost",
                );
            }
            None => return no("Git did not say whether all commits are on a branch. Try again"),
        }
    }
    if !lose {
        match look.as_ref().and_then(|look| look.lost.as_ref()) {
            Some(Lost { files: 0, .. }) => {}
            Some(_) => return no("This copy has changes that are not committed"),
            None => {
                return no("ADE cannot see whether this copy has changes that are not committed");
            }
        }
    }

    let whole = top.clone();
    let can = tokio::task::spawn_blocking(move || open_folders(&whole));
    if let Err(error) = can.await? {
        return Ok(Err(Refusal::No(format!(
            "ADE may not delete all files of this copy: {error}"
        ))));
    }
    if let Some(look) = look {
        let forgotten = async {
            let mut git = Git::new(&look.repository, git::TIME).await?;
            git.allow(REMOVE_TIME);
            if git::is_foreign(&top) {
                git.without_filters();
            }
            // Without `--force`, Git looks for changes once more.
            let force = lose.then_some("--force");
            let args = ["worktree", "remove"].into_iter().chain(force);
            let args = args.chain(["--"]).map(AsRef::as_ref);
            git.answer(args.chain([top.as_os_str()])).await
        };
        if let Err(problem) = forgotten.await {
            log(format_args!("Git did not remove a copy: {problem}"));
            if !lose {
                return no(
                    "Git did not delete this copy. Look at it again, and then try once more",
                );
            }
        }
    }
    let gone = top.clone();
    let deleted = tokio::task::spawn_blocking(move || match gone.canonicalize() {
        // Without following links inside it.
        Ok(real) if real == gone => std::fs::remove_dir_all(&gone),
        Ok(_) => Err(std::io::Error::other("a link has taken its place")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    });
    if let Err(error) = deleted.await? {
        return Ok(Err(Refusal::No(format!(
            "ADE could not delete the whole copy: {error}"
        ))));
    }
    let top = top.to_string_lossy().into_owned();
    let forgotten = agents.store.write(move |conn| {
        conn.execute("DELETE FROM copies WHERE path = ?1", [top])?;
        Ok(())
    })?;
    forgotten.await.map_err(|error| anyhow!(error))??;
    Ok(Ok(()))
}

/// Makes sure that everything in a copy can be deleted, before anything is. Some tools make folders
/// that nobody may write to, such as the modules of Go. Those of this user can be changed.
fn open_folders(top: &Path) -> std::io::Result<()> {
    use rustix::fs::{Access, access};
    use std::os::unix::fs::PermissionsExt;
    const ALL: u32 = 0o700;
    let me = rustix::process::geteuid().as_raw();
    let (mut folders, mut closed) = (vec![top.to_owned()], Vec::new());
    while let Some(folder) = folders.pop() {
        // Does not follow links.
        let about = match folder.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            about => about?,
        };
        if about.uid() == me {
            if about.mode() & ALL != ALL {
                // To look into it. It gets its old rights back when another folder stops this.
                closed.push((folder.clone(), about.permissions()));
                let open = std::fs::Permissions::from_mode(about.mode() | ALL);
                std::fs::set_permissions(&folder, open)?;
            }
        } else if access(&folder, Access::WRITE_OK | Access::EXEC_OK).is_err() {
            for (folder, rights) in closed {
                let _ = std::fs::set_permissions(folder, rights);
            }
            let name = folder.strip_prefix(top).unwrap_or(&folder).display();
            return Err(std::io::Error::other(format!(
                "{name} belongs to somebody else"
            )));
        }
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    Ok(())
}
