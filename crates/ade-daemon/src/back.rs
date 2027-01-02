//! Going back to an earlier message of the user: the chat, the memory of the agent, and the files.
//! `docs/going-back.md` is the contract.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::agents::{Agents, BUSY, Command};
use crate::files::is_behind_link;
use crate::git::{Git, Problem};
use crate::http::{Failure, not_found};
use crate::links::bring::{self, Change};
use crate::links::code::{self, Remove};
use crate::model::{RowBody, Session, Status};
use crate::store::Work;
use crate::{App, changes, copies, exposed, log, side, turns};

/// How long a message waits for the note of what is in the files.
const NOTE_TIME: Duration = Duration::from_secs(1);
/// How long putting the files back may take.
const TIME: Duration = Duration::from_secs(120);
/// How many changed files the answer names.
const MAX_CHANGED: usize = 200;
const MAX_STAY: usize = code::MAX_LEFT;
/// With more files that stay behind, there is no note.
const MAX_LEFT: usize = 1_000;
/// The same for what Git ignores. A whole folder counts as one.
const MAX_HIDDEN: usize = 100_000;

const OTHER_ROW: &str = "Only your own messages can be edited, and only when they began a turn";
const OTHER_CHAT: &str = "This chat has changed since you looked at it. Look again";
const CHANGED: &str = "The files have changed since you looked at them. Look again";

/// A place in the memory of an agent, by its own names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub session: String,
    pub cursor: String,
}

/// What was in the files of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Noted {
    /// It has everything that Git doesn't ignore, and no branch has it.
    pub commit: String,
    /// The repository, as the sum of its path.
    root: String,
    /// The files that are not in it, because they can have a secret in them.
    left: Vec<Left>,
    /// What else is not in it: all that Git ignored, or was told not to look at. It is an object of
    /// Git with the sums of the paths, one after the other.
    hidden: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Left {
    sum: String,
    /// For people. Nothing when it has a secret in it, and for more than some.
    name: Option<String>,
}

/// What the user has looked at. When the chat is another one by now, nothing goes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub row: i64,
    /// The message in this row.
    row_id: String,
    /// The last row of the chat.
    last: String,
}

/// What the agent needs after the user went back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Back {
    /// Where it goes on. Without one, it gets the text of the chat.
    pub point: Option<Point>,
    /// The files went back, too.
    pub files: bool,
}

type Sum = [u8; 16];

/// Lets what was written to one path find it again, without the path.
fn raw_sum(path: &Path) -> Sum {
    let sum = Sha256::digest(path.as_os_str().as_bytes());
    let mut short = Sum::default();
    for (to, from) in short.iter_mut().zip(sum) {
        *to = from;
    }
    short
}

fn sum_of(path: &Path) -> String {
    let sum = raw_sum(path);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Notes what is in the files of this folder, for going back to this moment. Nothing when that
/// takes too long or is not possible.
pub async fn note(agents: Arc<Agents>, folder: PathBuf) -> Option<Noted> {
    let links = agents.links.get()?;
    let search = |root, paths| exposed::with_values(&agents, root, paths);
    let index = links.free_file();
    let made = async {
        tokio::join!(
            code::snapshot(&folder, search, &index),
            find_hidden(&folder)
        )
    };
    let both = async {
        let made = made.await;
        let (snapshot, (git, hidden)) = (made.0.ok()?, made.1.ok()??);
        // Not before, so that nothing is left in a project that can't have a snapshot.
        let write = ["hash-object", "-w", "--stdin"];
        let written = git.ask(write, Some(hidden.as_flattened()), 1024).await;
        let written = String::from_utf8_lossy(&written.ok()?).trim().to_owned();
        Some((snapshot, written))
    };
    let (snapshot, hidden) = tokio::time::timeout(NOTE_TIME, both).await.ok()??;
    if snapshot.left.len() > MAX_LEFT {
        return None;
    }
    let named = snapshot.left.iter().enumerate().map(|(number, path)| Left {
        sum: sum_of(path),
        name: (number < MAX_STAY && !snapshot.unnamed.contains(path))
            .then(|| code::left_name(&path.to_string_lossy())),
    });
    Some(Noted {
        left: named.collect(),
        commit: snapshot.code.commit,
        root: sum_of(&snapshot.root),
        hidden,
    })
}

/// What a commit of everything doesn't have, and Git to write it down. Nothing when that is too much.
async fn find_hidden(folder: &Path) -> Result<Option<(Git, Vec<Sum>)>, Problem> {
    let git = Git::new(folder, TIME).await?;
    let Some(place) = git.place().await? else {
        return Ok(None);
    };
    // So that every path means the same.
    let git = Git::new(&place.root, TIME).await?;
    let status = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        "--no-renames",
        "--ignore-submodules=all",
    ];
    let (ignored, skipped) = tokio::join!(git.answer(status), skipped(&git, &place.root));
    let ignored = ignored?;
    let ignored = ignored
        .split(|&byte| byte == 0)
        .filter_map(|entry| entry.strip_prefix(b"!! "));
    let ignored = ignored.map(|path| Path::new(OsStr::from_bytes(path)));
    // A folder has a slash at its end.
    let ignored = ignored.map(|path| path.components().collect::<PathBuf>());
    let mut all: Vec<Sum> = ignored.map(|path| raw_sum(&path)).collect();
    all.extend(skipped?.iter().map(|path| raw_sum(path)));
    if all.len() > MAX_HIDDEN {
        return Ok(None);
    }
    Ok(Some((git, all)))
}

/// The files that Git was told not to look at, and that are there. People do that with settings
/// that are only for them.
async fn skipped(git: &Git, root: &Path) -> Result<Vec<PathBuf>, Problem> {
    let listed = git.answer(["ls-files", "-v", "-z"]).await?;
    let skipped = listed.split(|&byte| byte == 0).filter_map(|entry| {
        let (&tag, path) = entry.split_first()?;
        let path = path.strip_prefix(b" ")?;
        (tag == b'S' || tag.is_ascii_lowercase()).then(|| PathBuf::from(OsStr::from_bytes(path)))
    });
    let (mut skipped, root) = (skipped.collect::<Vec<_>>(), root.to_owned());
    let look = move || {
        skipped.retain(|path| is_there(&root, path));
        skipped
    };
    tokio::task::spawn_blocking(look)
        .await
        .map_err(|_| Problem::Slow)
}

fn is_there(root: &Path, path: &Path) -> bool {
    !is_behind_link(root, path) && root.join(path).symlink_metadata().is_ok()
}

/// The message that the user goes back to.
pub struct Target {
    pub row_id: String,
    /// The last row of the chat.
    last: String,
    pub folder: PathBuf,
    /// Its turn is the first one, so an agent without any memory knows as much.
    is_first: bool,
    point: Option<Point>,
    noted: Option<Noted>,
}

impl Target {
    /// What the agent has to hear. Nothing for the first message.
    pub fn back(&self, files: bool) -> Option<Back> {
        (!self.is_first).then(|| Back {
            point: self.point.clone(),
            files,
        })
    }
}

/// Finds the message in this row. An error is for the user to read.
pub async fn find(agents: &Agents, id: &str, row: i64) -> Result<Target, String> {
    let session = agents.session(id).ok_or("This session is gone")?;
    may_go_back(agents, &session)?;
    let folder = session.folder.ok_or("This session has no folder")?;
    let num = agents.store.session_num(id).unwrap_or_default();
    let found = agents.store.read(move |conn| look(conn, num, row)).await;
    let found = found.map_err(|error| {
        log(format_args!("{id}: cannot read a message: {error:#}"));
        "ADE cannot read this session"
    })?;
    let (row_id, last, turn, before) = found.ok_or(OTHER_ROW)?;
    Ok(Target {
        row_id,
        last,
        folder: folder.into(),
        is_first: before.is_none(),
        point: before.and_then(|before| before.after),
        noted: turn.files,
    })
}

/// Like `find`, when the user has looked at it already.
pub async fn find_seen(agents: &Agents, id: &str, seen: &Seen) -> Result<Target, String> {
    let target = find(agents, id, seen.row).await?;
    if (&target.row_id, &target.last) != (&seen.row_id, &seen.last) {
        return Err(OTHER_CHAT.to_owned());
    }
    Ok(target)
}

fn may_go_back(agents: &Agents, session: &Session) -> Result<(), String> {
    if !session.live || session.side {
        return Err("Messages of this chat can't be edited".to_owned());
    }
    if session.link.is_some() {
        let text = "Agents of another server use this session, so its messages can't be edited";
        return Err(text.to_owned());
    }
    let sessions = agents.store.sessions();
    let waits = |id: &str| {
        let sessions = sessions.borrow();
        sessions
            .get(id)
            .is_some_and(|one| !one.queue.messages.is_empty())
    };
    if session.status != Status::Done || waits(&session.id) {
        return Err(BUSY.to_owned());
    }
    Ok(())
}

type Found = (String, String, turns::LastTurn, Option<turns::LastTurn>);

fn look(conn: &Connection, num: i64, row: i64) -> Result<Option<Found>> {
    let tx = conn.unchecked_transaction()?;
    let Some((turn, before)) = turns::at(&tx, num, row)? else {
        return Ok(None);
    };
    let found = tx
        .prepare_cached("SELECT id, body FROM rows WHERE session = ?1 AND idx = ?2")?
        .query_row([num, row], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        });
    let (id, body) = found?;
    let last = tx
        .prepare_cached("SELECT id FROM rows WHERE session = ?1 ORDER BY idx DESC LIMIT 1")?
        .query_row([num], |row| row.get(0))?;
    Ok(match serde_json::from_str(&body)? {
        RowBody::User {
            from: None,
            outside: None,
            ..
        } => Some((id, last, turn, before)),
        _ => None,
    })
}

// ---- The files ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum How {
    Changed,
    /// It exists again afterwards.
    Back,
    Gone,
}

#[derive(Debug, Serialize)]
struct ChangedFile {
    path: String,
    how: How,
}

/// What putting the files back would do.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// The two below: what the user has looked at.
    now: String,
    /// The commit with the files as they are.
    #[serde(skip)]
    commit: String,
    /// The files as they have to be.
    #[serde(skip)]
    tree: String,
    changed: Vec<ChangedFile>,
    /// So many more change.
    more: usize,
    /// These don't go back.
    stay: Vec<String>,
    /// So many more don't.
    stay_more: usize,
}

fn failed(problem: Problem) -> String {
    format!("ADE cannot read the files of this project: {problem}")
}

/// Compares the files as they are with what ADE noted. An error says why they can't go back.
async fn plan(agents: &Agents, id: &str, target: &Target) -> Result<Plan, String> {
    let folder = &target.folder;
    let git = Git::new(folder, TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    let place = place.ok_or("This folder has no Git, so ADE can't put files back")?;
    if place.head.is_none() {
        return Err("This project has no commit yet, so ADE can't put files back".to_owned());
    }
    let noted = target.noted.as_ref();
    let noted = noted.ok_or("ADE has not noted what was in the files before this message")?;
    if noted.root != sum_of(&place.root) {
        return Err(
            "This folder belongs to another repository than before this message".to_owned(),
        );
    }
    if copies::others_work(agents, &place.root, id) {
        return Err("Another session still works in this folder".to_owned());
    }
    let git = Git::new(&place.root, TIME).await.map_err(failed)?;
    let before = noted.commit.as_str();
    let gone = "Git has deleted what ADE noted before this message";
    let files = format!("{before}^{{tree}}");
    let there = git.answer(["cat-file", "-e", &files]);
    there.await.map_err(|_| gone)?;

    let links = agents.links.get().ok_or("ADE is starting. Try again")?;
    let search = |root, paths| exposed::with_values(agents, root, paths);
    let now = code::snapshot(folder, search, &links.free_file()).await?;
    let (now_left, unnamed, now) = (now.left, now.unnamed, now.code.commit);
    let listed = [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-abbrev",
        &now,
        before,
    ];
    let listed = git.answer(listed).await.map_err(|_| gone)?;
    let all = bring::changes(&listed).ok_or(gone)?;
    let hidden = git.ask(["cat-file", "blob", &noted.hidden], None, MAX_HIDDEN * 16);
    let hidden = hidden.await.map_err(|_| gone)?;
    let (hidden, _) = hidden.as_chunks::<16>();
    let hidden: BTreeSet<&Sum> = hidden.iter().collect();
    let was_hidden = |path: &Path| path.ancestors().any(|part| hidden.contains(&raw_sum(part)));
    let skipped = skipped(&git, &place.root).await.map_err(failed)?;
    // Before this message, Git looked at them. Now nobody knows what it would say.
    let skipped = skipped.into_iter().filter(|path| !was_hidden(path));
    let skipped: BTreeSet<PathBuf> = skipped.collect();

    // What nobody noted stays, and what nobody notes now. First those that would change, because
    // not all of them have a place in the list.
    let mut stay: Vec<PathBuf> = skipped.iter().cloned().collect();
    let left: BTreeSet<&Path> = now_left.iter().map(PathBuf::as_path).collect();
    let left_then: BTreeSet<&str> = noted.left.iter().map(|left| left.sum.as_str()).collect();
    // The files of another repository are its own.
    let is_other = |change: &&Change| [change.was, change.mode].contains(&bring::OTHER);
    let others: BTreeSet<&Path> = all.iter().filter(is_other).map(|one| one.path).collect();
    let mut goes = Vec::new();
    for change in all.iter().filter(|change| !is_other(change)) {
        let path = change.path;
        if skipped.contains(path) || left.contains(path) {
            continue;
        }
        if left_then.contains(&*sum_of(path))
            || was_hidden(path)
            || path.ancestors().any(|part| others.contains(part))
        {
            stay.push(path.to_owned());
        } else {
            goes.push(change);
        }
    }
    let blocked = blocked(&place.root, &goes).await?;
    goes.retain(|change| !blocked.contains(change.path));
    stay.extend(blocked);
    let known: BTreeSet<String> = all
        .iter()
        .map(|one| one.path)
        .chain(left)
        .map(sum_of)
        .collect();
    let lost = noted.left.iter().filter(|left| !known.contains(&left.sum));
    let lost: Vec<_> = lost.map(|left| left.name.clone()).collect();
    stay.extend(now_left.iter().cloned());

    let count = stay.len() + lost.len();
    stay.truncate(MAX_STAY);
    stay.retain(|path| !unnamed.contains(path));
    let mut names: Vec<String> = names(agents, stay.iter().map(PathBuf::as_path))
        .await?
        .flatten()
        .collect();
    names.splice(0..0, lost.into_iter().flatten());
    names.truncate(MAX_STAY);

    let tree = tree_with(agents, &place.root, &now, &goes).await;
    let first = goes.iter().take(MAX_CHANGED);
    let shown = self::names(agents, first.clone().map(|change| change.path)).await?;
    let changed = first.zip(shown).map(|(change, name)| ChangedFile {
        path: name.unwrap_or_else(|| "A file with the value of a secret in its name".to_owned()),
        how: match (change.was, change.mode) {
            (bring::GONE, _) => How::Back,
            (_, bring::GONE) => How::Gone,
            _ => How::Changed,
        },
    });
    let tree = tree.map_err(|_| gone)?;
    Ok(Plan {
        now: format!("{now}-{tree}"),
        commit: now,
        tree,
        changed: changed.collect(),
        more: goes.len().saturating_sub(MAX_CHANGED),
        stay_more: count - names.len(),
        stay: names,
    })
}

/// The names of files for people, in the same order. Nothing for one with the value of a secret.
async fn names(
    agents: &Agents,
    paths: impl Iterator<Item = &Path>,
) -> Result<impl Iterator<Item = Option<String>>, String> {
    let paths = paths.map(|path| path.to_string_lossy().into_owned());
    let names = exposed::without_values(agents, paths.collect()).await?;
    Ok(names
        .into_iter()
        .map(|name| name.map(|name| code::left_name(&name))))
}

/// The files that would exist again, but something has their place that doesn't go: Git ignores it
/// since then, or it is in there.
async fn blocked(root: &Path, goes: &[&Change<'_>]) -> Result<BTreeSet<PathBuf>, String> {
    let (root, mut coming, mut going) = (root.to_owned(), Vec::new(), BTreeSet::new());
    for change in goes {
        if change.was == bring::GONE {
            coming.push(change.path.to_owned());
        } else if change.mode == bring::GONE {
            going.insert(change.path.to_owned());
        }
    }
    let look = move || {
        coming.retain(|path| !is_free(&root, path, &going));
        coming.into_iter().collect()
    };
    let looked = tokio::task::spawn_blocking(look).await;
    looked.map_err(|_| "ADE cannot look at the files there".to_owned())
}

/// Whether this place is free when these files are gone.
fn is_free(root: &Path, path: &Path, going: &BTreeSet<PathBuf>) -> bool {
    let above = path.ancestors().skip(1);
    let above = above.filter(|folder| !folder.as_os_str().is_empty());
    // The one that is closest to the top counts. What is behind a link is not in this project.
    let in_the_way = above.filter(|folder| {
        let found = root.join(folder).symlink_metadata();
        found.is_ok_and(|found| !found.is_dir())
    });
    if let Some(folder) = in_the_way.last() {
        return going.contains(folder);
    }
    match root.join(path).symlink_metadata() {
        Ok(found) if found.is_dir() => gets_empty(root, path, going),
        Ok(_) => false,
        Err(_) => true,
    }
}

fn gets_empty(root: &Path, folder: &Path, going: &BTreeSet<PathBuf>) -> bool {
    let Ok(all) = std::fs::read_dir(root.join(folder)) else {
        return false;
    };
    all.into_iter().all(|one| {
        one.is_ok_and(|one| {
            let path = folder.join(one.file_name());
            match one.file_type() {
                Ok(kind) if kind.is_dir() => gets_empty(root, &path, going),
                _ => going.contains(&path),
            }
        })
    })
}

/// The files of `now` with these changes. Git fails when it has not all of them any more.
async fn tree_with(
    agents: &Agents,
    root: &Path,
    now: &str,
    changes: &[&Change<'_>],
) -> Result<String, Problem> {
    let index = agents.links.get().map(|links| links.free_file());
    let index = index.ok_or(Problem::Slow)?;
    let _gone = Remove(&index);
    let mut git = Git::new(root, TIME).await?;
    git.use_index(index.clone());
    git.answer(["read-tree", now]).await?;
    let mut lines = Vec::new();
    // What goes can be in the way of what comes.
    let (gone, others): (Vec<&Change>, Vec<&Change>) =
        (changes.iter().copied()).partition(|one| one.mode == bring::GONE);
    for change in gone.into_iter().chain(others) {
        lines.extend(change.mode);
        lines.push(b' ');
        lines.extend(change.id.as_bytes());
        lines.push(b'\t');
        lines.extend(change.path.as_os_str().as_bytes());
        lines.push(0);
    }
    let update = ["update-index", "-z", "--add", "--replace", "--index-info"];
    git.ask(update, Some(&lines), 1024).await?;
    git.line(["write-tree"]).await
}

/// Puts the files back. `now` is from the list that the user has seen. Gives what the chat
/// says about it, or nothing when no file was different. Until the chat has saved that, the database
/// knows that it happens.
pub async fn put_files(
    agents: &Agents,
    id: &str,
    target: &Target,
    now: &str,
) -> Result<Option<String>, String> {
    let git = Git::new(&target.folder, TIME).await.map_err(failed)?;
    let root = git.place().await.map_err(failed)?.map(|place| place.root);
    let root = root.unwrap_or_else(|| target.folder.clone());
    let alone = agents.in_use.go_back(&root);
    let _alone = alone.ok_or("Another session puts files back in this folder. Look again")?;
    let plan = plan(agents, id, target).await?;
    let commit = &plan.commit;
    if plan.now != now {
        return Err(CHANGED.to_owned());
    }
    if plan.changed.is_empty() {
        return Ok(None);
    }
    let in_use = agents.in_use.command(&target.folder);
    let _in_use = in_use.ok_or("ADE is deleting the folder of this session")?;
    let note = |returning| Work {
        returning: Some(returning),
        ..Work::default()
    };
    let noted = agents.store.save_now(id, note(Some(commit.clone())));
    noted.await?;
    let done = bring::bring(&target.folder, commit, &plan.tree, bring::From::Before).await;
    if let Err(problem) = done {
        if let Err(problem) = agents.store.save_now(id, note(None)).await {
            log(format_args!(
                "{id}: cannot save that the files stay: {problem}"
            ));
        }
        return Err(problem);
    }
    let files = match plan.changed.len() + plan.more {
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    };
    Ok(Some(format!("ADE put {files} back. {}", until_now(commit))))
}

/// Where the user finds what was in the files.
pub fn until_now(commit: &str) -> String {
    format!(
        "What was in them until now is in the commit {}, which Git deletes after some time",
        commit.get(..12).unwrap_or(commit)
    )
}

/// What the chat says when the server ended in the middle.
pub fn half_done(commit: &str) -> String {
    format!(
        "ADE ended while it put files back, so some are as they were and others are not. What was in \
         them before that is in the commit {}, which Git deletes after some time",
        commit.get(..12).unwrap_or(commit)
    )
}

// ---- For the agent ----

/// What comes with the next message. The text of the chat can have anything in it, so it stands
/// between two lines that nobody can know before.
pub fn for_agent(back: &Back, told: Option<&str>) -> Result<String> {
    let files = match back.files {
        true => "The files of the project went back to that point, too.",
        false => {
            "The files of the project did not go back, so they can have changes from after it."
        }
    };
    let look = "Read a file again before you rely on what you know about it.";
    let Some(told) = told else {
        return Ok(format!(
            "ADE adds this: the user went back to this point of the chat. What came after it is not \
             in your memory any more. {files} {look}"
        ));
    };
    let word = crate::random_hex::<16>()?;
    Ok(format!(
        "ADE adds this: this chat is older than your memory. The user went back to an earlier \
         point of it, and goes on with the message above. {files} {look} Below is what was said \
         until that point, so that you know what the message is about. It ends at the line END \
         {word}.\n\nBEGIN {word}\n{told}END {word}"
    ))
}

// ---- Requests ----

#[derive(Deserialize)]
pub struct Row {
    row: i64,
}

pub async fn show(
    State(app): State<Arc<App>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(Row { row }): Query<Row>,
) -> Result<Json<Value>, Failure> {
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let target = find(&app.agents, &id, row).await.map_err(conflict)?;
    let agent = match (&target.point, target.is_first) {
        (_, true) => "new",
        (Some(_), _) => "same",
        (None, _) => "text",
    };
    let (files, why) = match plan(&app.agents, &id, &target).await {
        Ok(plan) => (Some(plan), None),
        Err(why) => (None, Some(why)),
    };
    let mut shown = json!({ "agent": agent, "last": target.last, "files": files });
    if let Some(why) = why {
        shown["why"] = why.into();
    }
    Ok(Json(shown))
}

fn conflict(problem: String) -> Failure {
    Failure(StatusCode::CONFLICT, problem)
}

#[derive(Deserialize)]
pub struct Go {
    #[serde(flatten)]
    seen: Seen,
    /// The files go back, too. This is what the user saw the list for.
    now: Option<String>,
}

pub async fn go(
    State(app): State<Arc<App>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    request: Result<Json<Go>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let Go { seen, now } = request.0;
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let found = find_seen(&app.agents, &id, &seen).await;
    found.map_err(conflict)?;
    // Also when the app goes away in the middle of it.
    let tasks = app.tasks.clone();
    let work = tasks.spawn(async move {
        let with_files = now.is_some();
        let (reply, done) = oneshot::channel();
        let command = Command::GoBack { seen, now, reply };
        app.agents.send(&id, command)?;
        if let Err(problem) = done.await? {
            return Ok(Err(problem));
        }
        // It knows what is gone now.
        if let Ok(Err(problem)) | Err(problem) = side::forget(&app.agents, &id)
            .await
            .map_err(|error| format!("{error:#}"))
        {
            log(format_args!("{id}: cannot delete the side chat: {problem}"));
        }
        if with_files {
            changes::refresh(&app.agents, &id).await;
        }
        anyhow::Ok(Ok(()))
    });
    let done = work.await.map_err(|error| anyhow!(error))??;
    done.map_err(conflict)?;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_should_hear_what_went_back() {
        let back = |files| Back { point: None, files };
        let text = for_agent(&back(true), Some("User:\nhello\n\n")).unwrap();
        assert!(text.contains("went back to that point, too"));
        let word = text.rsplit(' ').next().unwrap();
        assert_eq!(text.matches(word).count(), 3);
        assert!(text.ends_with(&format!("User:\nhello\n\nEND {word}")));
        let text = for_agent(&back(false), None).unwrap();
        assert!(text.contains("did not go back"));
        assert!(!text.contains("BEGIN"));
    }
}
