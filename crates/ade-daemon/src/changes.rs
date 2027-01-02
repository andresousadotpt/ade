//! What has changed in the folder of a session since it started: looks with Git, and keeps the
//! counts up to date.
//!
//! Git compares the files that it follows, in one run, and its output is read as it comes. New
//! files are read here. The paths are inside the folder of the session, like in the chat.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncBufReadExt;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::agents::{Agents, lock};
use crate::exposed::{self, Known};
use crate::git::{self, Git, Problem};
use crate::model::ChangeCounts;
use crate::store::{self, LiveSession, Look, Work};
use crate::{files, log};

/// The pause between two looks that nobody asked for.
const PAUSE: Duration = Duration::from_secs(2);
/// How many sessions may look at the same time.
const MAX_LOOKS: usize = 3;

const MAX_FILES: usize = 500;
const MAX_PATCH: usize = 1024 * 1024;
const MAX_PATCHES: usize = 8 * 1024 * 1024;
/// Larger new files are not read, and nothing more is read after this much of them.
const MAX_NEW_FILE: u64 = 8 * 1024 * 1024;
const MAX_NEW_FILES: u64 = 64 * 1024 * 1024;
/// Of files over the limits, only the size and the time are looked at, and only of this many.
const MAX_GLANCES: usize = 20_000;
/// Git calls a file binary when there is a zero in this much of its start.
const BINARY_START: usize = 8_000;
/// Longer than any line with a path.
const MAX_PATH_LINE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Added,
    Changed,
    Deleted,
    Renamed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    old_path: Option<String>,
    status: Kind,
    added: usize,
    removed: usize,
    binary: bool,
    /// Something is missing from the patch.
    cut: bool,
    patch: String,
}

/// The answer to `GET /sessions/:id/changes`, without `git`.
#[derive(Debug, Serialize)]
pub struct Changes {
    rev: i64,
    branch: Option<String>,
    base: String,
    files: Vec<File>,
    more: usize,
}

/// The names of the files, and how much changed in them.
pub struct Brief {
    pub files: Vec<Value>,
    pub more: usize,
}

impl Changes {
    pub fn brief(self, most: usize) -> Brief {
        let more = self.more + self.files.len().saturating_sub(most);
        let files = self.files.iter().take(most).map(|file| {
            json!({
                "path": file.path,
                "status": file.status,
                "added": file.added,
                "removed": file.removed,
            })
        });
        Brief {
            files: files.collect(),
            more,
        }
    }

    pub fn rev(&self) -> i64 {
        self.rev
    }

    /// The files that are there, inside the folder of the session.
    pub fn paths(&self) -> Vec<PathBuf> {
        let there = self
            .files
            .iter()
            .filter(|file| file.status != Kind::Deleted);
        there.map(|file| PathBuf::from(&file.path)).collect()
    }
}

type Turns = Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>;

/// Makes sure that each session has one look at a time.
pub struct Looks {
    sessions: Turns,
    /// Calls of the agents wait here, so that only one of them for each session stands in the way
    /// of an approval.
    calls: Turns,
    room: Semaphore,
    /// One search for values at a time.
    pub search: Semaphore,
    /// The same for commands. Each one needs much memory when there are many long values.
    pub checks: Semaphore,
    /// The values that are only for one session, for the search in its changes.
    values: Mutex<HashMap<String, Vec<Known>>>,
}

impl Looks {
    pub fn values_of(&self, session: &str) -> Vec<Known> {
        lock(&self.values).get(session).cloned().unwrap_or_default()
    }

    pub fn all_values(&self) -> Vec<Known> {
        lock(&self.values).values().flatten().cloned().collect()
    }

    pub fn keep_values(&self, session: &str, values: Vec<Known>) {
        let mut all = lock(&self.values);
        if values.is_empty() {
            all.remove(session);
        } else {
            all.insert(session.to_owned(), values);
        }
    }
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            sessions: Mutex::default(),
            calls: Mutex::default(),
            room: Semaphore::new(MAX_LOOKS),
            search: Semaphore::new(1),
            checks: Semaphore::new(1),
            values: Mutex::default(),
        }
    }
}

/// Looks each time that `wake` says so, or a variable changes, but not more often than every 2
/// seconds. Then it searches the changes for known values.
pub async fn watch(
    agents: Arc<Agents>,
    session: String,
    wake: Arc<Notify>,
    gone: CancellationToken,
) {
    let work = async {
        let mut variables = agents.variables.values();
        let mut seen = None;
        loop {
            tokio::select! {
                () = wake.notified() => {}
                Ok(()) = variables.changed() => {}
            }
            let searched = match look(&agents, &session).await {
                Ok(changes) => {
                    exposed::search(&agents, &session, changes.as_ref(), &mut seen).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = searched {
                log(format_args!("{session}: cannot see the changes: {error:#}"));
            }
            tokio::time::sleep(PAUSE).await;
        }
    };
    tokio::select! {
        () = agents.stop.cancelled() => {}
        () = gone.cancelled() => {}
        () = work => {}
    }
}

/// Looks now, when a decision depends on it. If that is not possible, the last counts stay.
pub async fn refresh(agents: &Agents, session: &str) {
    if let Err(error) = look(agents, session).await {
        log(format_args!("{session}: cannot see the changes: {error:#}"));
    }
}

/// The same for a call of the agent, which can send many at once.
pub async fn refresh_for_call(agents: &Agents, session: &str) {
    let turn = turn_of(&agents.looks.calls, session);
    let _turn = turn.lock().await;
    refresh(agents, session).await;
}

fn turn_of(turns: &Turns, session: &str) -> Arc<tokio::sync::Mutex<()>> {
    Arc::clone(lock(turns).entry(session.to_owned()).or_default())
}

/// The folder has another code now, which another server sent. Only what changes after this counts.
pub async fn start_again(
    agents: &Agents,
    session: &str,
    base: String,
    branch: String,
) -> Result<()> {
    let turn = turn_of(&agents.looks.sessions, session);
    let _turn = turn.lock().await;
    let look = Look {
        base: Some(base),
        branch: Some(branch),
        changes: None,
        digest: None,
    };
    let work = Work {
        look: Some(look),
        ..Work::default()
    };
    let saved = agents.store.save(session, work)?.await?;
    saved.map(drop).map_err(|error| anyhow!(error))
}

/// Looks now, and saves the counts if something is new. Nothing without Git.
pub async fn look(agents: &Agents, session: &str) -> Result<Option<Changes>> {
    let turn = turn_of(&agents.looks.sessions, session);
    let _turn = turn.lock().await;
    let _room = agents.looks.room.acquire().await?;

    let num = agents.store.session_num(session);
    let num = num.ok_or_else(|| anyhow!("unknown session"))?;
    let live = agents.store.read(move |conn| store::read_live(conn, num));
    let Some(live) = live.await? else {
        return Ok(None);
    };
    let found = find(&live).await.map_err(|problem| anyhow!("{problem}"))?;
    let (look, changes) = match found {
        None => {
            let look = Look {
                base: live.base.clone(),
                branch: None,
                changes: None,
                digest: None,
            };
            (look, None)
        }
        Some(found) => {
            let same = live.digest.as_ref() == Some(&found.digest);
            let rev = if same { live.rev } else { live.rev + 1 };
            let look = Look {
                base: Some(found.base),
                branch: found.branch.clone(),
                changes: Some(ChangeCounts {
                    rev,
                    files: found.files.len() + found.more,
                    added: found.added,
                    removed: found.removed,
                }),
                digest: Some(found.digest),
            };
            let changes = Changes {
                rev,
                branch: found.branch,
                base: found.short_base,
                files: found.files,
                more: found.more,
            };
            (look, Some(changes))
        }
    };
    let known = {
        let sessions = agents.store.sessions();
        let sessions = sessions.borrow();
        sessions.get(session).is_some_and(|entry| {
            entry.session.changes == look.changes && entry.session.branch == look.branch
        })
    };
    if !known || live.base != look.base {
        let work = Work {
            look: Some(look),
            ..Work::default()
        };
        let saved = agents.store.save(session, work)?.await?;
        saved.map_err(|error| anyhow!(error))?;
    }
    Ok(changes)
}

struct Found {
    /// The full id, or empty when there was no commit.
    base: String,
    short_base: String,
    branch: Option<String>,
    files: Vec<File>,
    more: usize,
    /// In all files, also in those that were left out, as far as it is known.
    added: usize,
    removed: usize,
    digest: String,
}

async fn find(live: &LiveSession) -> Result<Option<Found>, Problem> {
    let folder = Path::new(&live.folder);
    if !folder.is_dir() {
        return Ok(None);
    }
    let git = Git::new(folder, git::TIME).await?;
    let Some(place) = git.place().await? else {
        return Ok(None);
    };
    // Sessions from before this feature do not know where they started. They start here.
    let base = live.base.clone().or(place.head).unwrap_or_default();
    let (from, short_base) = match short_id(&git, &base).await? {
        Some(short) => (base.clone(), short),
        // The id of a tree without files, in the format of this repository.
        None => {
            let empty = git.line(["hash-object", "-t", "tree", "--stdin"]).await?;
            (empty, String::new())
        }
    };

    let (mut tracked, glances) = compare(&git, &from).await?;
    let (new, glances) = new_files(&git, &mut tracked, glances).await?;
    let (folder, until) = (folder.to_owned(), git.until().into_std());
    let room = MAX_PATCHES.saturating_sub(tracked.patch_bytes);
    let reading = tokio::task::spawn_blocking(move || {
        let mut hash = tracked.hash;
        let files = read_new_files(&folder, new, room, &mut hash, until);
        for path in glances {
            glance(&folder, &path, &mut hash);
        }
        (files, hash, tracked.files)
    });
    let (new, hash, mut files) = git
        .in_time(reading)
        .await?
        .map_err(|error| Problem::Failed(error.to_string()))?;
    let new = new.ok_or(Problem::Slow)?;
    let added = tracked.added + new.iter().map(|file| file.added).sum::<usize>();
    files.extend(new);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Some(Found {
        base,
        short_base,
        branch: place.branch,
        more: tracked.count - files.len(),
        files,
        added,
        removed: tracked.removed,
        digest: hash.finalize().iter().map(|b| format!("{b:02x}")).collect(),
    }))
}

/// Nothing when there is no such commit, or not any more.
async fn short_id(git: &Git, commit: &str) -> Result<Option<String>, Problem> {
    if commit.is_empty() {
        return Ok(None);
    }
    let commit = format!("{commit}^{{commit}}");
    match git
        .line(["rev-parse", "--verify", "--quiet", "--short", &commit])
        .await
    {
        Ok(short) => Ok(Some(short)),
        Err(Problem::Failed(_)) => Ok(None),
        Err(problem) => Err(problem),
    }
}

// ---- Files that Git follows ----

/// Compares the folder with a commit or tree. Also gives the files that were not read to the end.
async fn compare(git: &Git, from: &str) -> Result<(Comparison, Vec<PathBuf>), Problem> {
    let args = [
        "diff",
        "--raw",
        "--numstat",
        "--patch",
        "--relative",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=dirty",
        // Also against settings that change the format.
        "--submodule=short",
        "--no-color",
        "--find-renames",
        "--unified=3",
        "--inter-hunk-context=0",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "-O/dev/null",
        from,
        "--",
    ];
    let mut running = git.start(args, Stdio::null())?;
    let mut reader = PatchReader::default();
    loop {
        let bytes = git.in_time(running.output.fill_buf()).await?;
        let bytes = bytes.map_err(|error| Problem::Failed(error.to_string()))?;
        if bytes.is_empty() {
            git.end(running).await?;
            break;
        }
        let count = bytes.len();
        if !reader.read(bytes) {
            // Enough was read. Git ends here.
            break;
        }
        running.output.consume(count);
    }
    Ok(reader.end())
}

struct Comparison {
    files: Vec<File>,
    /// All files that changed, also those without a place in `files`.
    count: usize,
    added: usize,
    removed: usize,
    patch_bytes: usize,
    hash: Sha256,
}

/// A file with what Git prints about it, to recognise it later in the output.
struct Entry {
    file: File,
    /// The line that starts its patch. A file that became a link has two with the same line.
    header: Vec<u8>,
    place: PathBuf,
    /// The path as Git wrote it.
    written: Vec<u8>,
    seen: bool,
}

/// Reads the output of Git: first one line for each file, then one line with its counts, then all
/// patches in the same order.
#[derive(Default)]
struct PatchReader {
    entries: Vec<Entry>,
    /// Files over the limit.
    others: Vec<PathBuf>,
    count: usize,
    added: usize,
    removed: usize,
    /// The next entry without counts.
    next_counts: usize,
    /// The entry whose patch is read now.
    current: Option<usize>,
    /// The start of its last hunk.
    hunk: usize,
    /// There is a whole hunk before it.
    has_hunk: bool,
    patch: Vec<u8>,
    patch_bytes: usize,
    in_patches: bool,
    hash: Sha256,
    line: Vec<u8>,
    /// The line is longer than what is kept in `line`.
    long: bool,
    full: bool,
}

impl PatchReader {
    /// False when nothing more is needed.
    fn read(&mut self, mut bytes: &[u8]) -> bool {
        while !bytes.is_empty() && !self.full {
            let end = bytes.iter().position(|&byte| byte == b'\n');
            let (part, rest) = bytes.split_at(end.map_or(bytes.len(), |end| end + 1));
            bytes = rest;
            if self.long {
                self.hash.update(part);
                self.add(part);
            } else {
                self.line.extend_from_slice(part);
                if end.is_some() || self.line.len() > MAX_PATH_LINE {
                    let line = std::mem::take(&mut self.line);
                    self.start_line(&line);
                }
            }
            self.long = end.is_none() && (self.long || self.line.is_empty());
        }
        !self.full
    }

    /// Reads a line, or the start of a very long one.
    fn start_line(&mut self, line: &[u8]) {
        if self.in_patches {
            self.hash.update(line);
            if line.starts_with(b"diff --git ") {
                self.start_patch(line);
            } else {
                if line.starts_with(b"@@ ") {
                    self.has_hunk = self.hunk > 0;
                    self.hunk = self.patch.len();
                }
                self.add(line);
            }
            return;
        }
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        match text.first() {
            Some(b':') => self.entry(&text[1..]),
            Some(_) => {
                self.hash.update(line);
                self.counts(text);
            }
            None => self.in_patches = true,
        }
    }

    /// `old-mode new-mode old-id new-id STATUS<tab>path`, and a second path for a rename.
    fn entry(&mut self, line: &[u8]) {
        let mut parts = line.split(|&byte| byte == b'\t');
        let status = parts.next().unwrap_or_default();
        let status = status.rsplit(|&byte| byte == b' ').next();
        // Without the ids, which also change when Git only takes note of a change.
        self.hash.update(status.unwrap_or_default());
        for path in parts.clone() {
            self.hash.update(path);
            self.hash.update([0]);
        }
        let (Some(first), second) = (parts.next(), parts.next()) else {
            return;
        };
        let written = second.unwrap_or(first);
        let status = match status.and_then(<[u8]>::first) {
            Some(b'A') => Kind::Added,
            Some(b'D') => Kind::Deleted,
            Some(b'R') => Kind::Renamed,
            // A conflict comes as well as the change itself, or alone when the file is gone.
            _ => Kind::Changed,
        };
        if self
            .entries
            .last()
            .is_some_and(|last| last.written == written)
        {
            return;
        }
        self.count += 1;
        let place = unquoted(written);
        if self.entries.len() == MAX_FILES {
            if self.others.len() < MAX_GLANCES {
                self.others.push(place);
            }
            return;
        }
        let header = [
            b"diff --git ",
            prefixed("a/", first).as_slice(),
            b" ",
            &prefixed("b/", written),
            b"\n",
        ]
        .concat();
        self.entries.push(Entry {
            file: File {
                path: place.to_string_lossy().into_owned(),
                old_path: second.map(|_| unquoted(first).to_string_lossy().into_owned()),
                status,
                added: 0,
                removed: 0,
                binary: false,
                cut: false,
                patch: String::new(),
            },
            header,
            place,
            written: written.to_owned(),
            seen: false,
        });
    }

    /// `added<tab>removed<tab>path`, with `-` for both counts of a binary file.
    fn counts(&mut self, line: &[u8]) {
        let mut parts = line.splitn(3, |&byte| byte == b'\t');
        let mut next = || parts.next().unwrap_or_default();
        let (added, removed, path) = (next(), next(), next());
        let number = |text: &[u8]| std::str::from_utf8(text).ok()?.parse().ok();
        let (plus, minus) = (number(added).unwrap_or(0), number(removed).unwrap_or(0));
        self.added += plus;
        self.removed += minus;
        // A rename has its own way to write both paths.
        let found = self.entries[self.next_counts..]
            .iter()
            .position(|entry| entry.written == path || entry.file.status == Kind::Renamed);
        if let Some(found) = found {
            let at = self.next_counts + found;
            self.next_counts = at + 1;
            let file = &mut self.entries[at].file;
            (file.added, file.removed) = (plus, minus);
            file.binary = added == b"-";
        }
    }

    fn start_patch(&mut self, header: &[u8]) {
        let current = self.current;
        if let Some(current) = current
            && self.entries[current].header == header
        {
            self.hunk = self.patch.len();
            return self.add(header);
        }
        self.end_patch();
        let from = current.map_or(0, |current| current + 1);
        let found = self.entries[from..]
            .iter()
            .position(|entry| entry.header == header);
        match found {
            Some(found) => {
                self.current = Some(from + found);
                (self.hunk, self.has_hunk) = (0, false);
                self.entries[from + found].seen = true;
                self.add(header);
            }
            // This file is over the limit, and so is everything after it.
            None => self.full = true,
        }
    }

    /// Adds text to the patch, up to the limits.
    fn add(&mut self, text: &[u8]) {
        let Some(current) = self.current else {
            return;
        };
        let file = &mut self.entries[current].file;
        if file.cut {
            return;
        }
        let all = self.patch_bytes + self.patch.len() + text.len();
        if all > MAX_PATCHES || self.patch.len() + text.len() > MAX_PATCH {
            // Only whole hunks, so that the rest still makes sense.
            self.patch.truncate(self.hunk);
            if !self.has_hunk {
                self.patch.clear();
            }
            file.cut = true;
            self.full = all > MAX_PATCHES;
        } else {
            self.patch.extend_from_slice(text);
        }
    }

    fn end_patch(&mut self) {
        if let Some(current) = self.current
            && !self.patch.is_empty()
        {
            let patch = std::mem::take(&mut self.patch);
            self.patch_bytes += patch.len();
            self.entries[current].file.patch = String::from_utf8_lossy(&patch).into_owned();
        }
    }

    fn end(mut self) -> (Comparison, Vec<PathBuf>) {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.start_line(&line);
        }
        self.end_patch();
        let mut unread = self.others;
        for entry in &mut self.entries {
            if !entry.seen || entry.file.cut {
                entry.file.cut |= !entry.file.binary;
                unread.push(entry.place.clone());
            }
        }
        let comparison = Comparison {
            files: self.entries.into_iter().map(|entry| entry.file).collect(),
            count: self.count,
            added: self.added,
            removed: self.removed,
            patch_bytes: self.patch_bytes,
            hash: self.hash,
        };
        (comparison, unread)
    }
}

/// The path with `a/` or `b/`, as Git writes it at the start of a patch.
fn prefixed(prefix: &str, written: &[u8]) -> Vec<u8> {
    match written.strip_prefix(b"\"") {
        Some(rest) => [b"\"", prefix.as_bytes(), rest].concat(),
        None => [prefix.as_bytes(), written].concat(),
    }
}

/// Git puts a path with control characters or quotes in quotes, like a text in C.
fn unquoted(written: &[u8]) -> PathBuf {
    let inside = written
        .strip_prefix(b"\"")
        .and_then(|rest| rest.strip_suffix(b"\""));
    let Some(inside) = inside else {
        return OsStr::from_bytes(written).into();
    };
    let mut path = Vec::new();
    let mut bytes = inside.iter().copied();
    while let Some(byte) = bytes.next() {
        let plain = match byte {
            b'\\' => match bytes.next().unwrap_or(b'\\') {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'n' => b'\n',
                b'v' => 11,
                b'f' => 12,
                b'r' => b'\r',
                digit @ b'0'..=b'7' => {
                    let digits = [digit, bytes.next().unwrap_or(0), bytes.next().unwrap_or(0)];
                    digits.iter().fold(0_u8, |value, digit| {
                        value.wrapping_mul(8).wrapping_add(digit.wrapping_sub(b'0'))
                    })
                }
                other => other,
            },
            byte => byte,
        };
        path.push(plain);
    }
    OsString::from_vec(path).into()
}

// ---- New files ----

/// Lists the files that Git does not follow and does not ignore.
async fn new_files(
    git: &Git,
    tracked: &mut Comparison,
    mut glances: Vec<PathBuf>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), Problem> {
    let args = ["ls-files", "--others", "--exclude-standard", "-z", "--"];
    let mut running = git.start(args, Stdio::null())?;
    let known: HashMap<String, usize> = tracked
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| (file.path.clone(), index))
        .collect();
    let mut new = Vec::new();
    loop {
        let mut path = Vec::new();
        let reading = running.output.read_until(0, &mut path);
        let count = git.in_time(reading).await?;
        if count.map_err(|error| Problem::Failed(error.to_string()))? == 0 {
            git.end(running).await?;
            return Ok((new, glances));
        }
        path.pop();
        tracked.hash.update(&path);
        tracked.hash.update([0]);
        let path = PathBuf::from(OsString::from_vec(path));
        // Git has stopped following a file that is still there. It is one change, not two.
        if let Some(&index) = known.get(path.to_string_lossy().as_ref()) {
            let file = &mut tracked.files[index];
            file.status = Kind::Changed;
            file.cut = true;
            file.patch = String::new();
            glances.push(path);
            continue;
        }
        tracked.count += 1;
        if tracked.files.len() + new.len() < MAX_FILES {
            new.push(path);
        } else if glances.len() < MAX_GLANCES {
            glances.push(path);
        }
    }
}

/// Nothing when the time is over.
fn read_new_files(
    folder: &Path,
    paths: Vec<PathBuf>,
    mut room: usize,
    hash: &mut Sha256,
    until: std::time::Instant,
) -> Option<Vec<File>> {
    let mut left = MAX_NEW_FILES;
    let mut files = Vec::new();
    for path in paths {
        if std::time::Instant::now() > until {
            return None;
        }
        let mut file = File {
            path: path.to_string_lossy().into_owned(),
            old_path: None,
            status: Kind::Added,
            added: 0,
            removed: 0,
            binary: false,
            cut: true,
            patch: String::new(),
        };
        match read_new_file(folder, &path, left) {
            Some((content, runs)) => {
                left -= content.len() as u64;
                hash.update((content.len() as u64).to_le_bytes());
                hash.update(&content);
                describe_new_file(&mut file, &content, runs, room);
                room -= file.patch.len().min(room);
            }
            None => glance(folder, &path, hash),
        }
        files.push(file);
    }
    Some(files)
}

/// The content, and whether it is a program. Nothing if it is not a regular file, or too large.
fn read_new_file(folder: &Path, path: &Path, left: u64) -> Option<(Vec<u8>, bool)> {
    let file = files::open_file(folder, path).ok()?;
    let about = file.metadata().ok()?;
    let limit = left.min(MAX_NEW_FILE);
    if about.len() > limit {
        return None;
    }
    let mut content = Vec::new();
    // It may have grown since.
    file.take(limit).read_to_end(&mut content).ok()?;
    Some((content, about.mode() & 0o100 != 0))
}

fn describe_new_file(file: &mut File, content: &[u8], runs: bool, room: usize) {
    file.binary = content[..content.len().min(BINARY_START)].contains(&0);
    if file.binary {
        file.cut = false;
        return;
    }
    let text = String::from_utf8_lossy(content);
    let ends = text.is_empty() || text.ends_with('\n');
    file.added = text.bytes().filter(|&byte| byte == b'\n').count() + usize::from(!ends);
    let mode = if runs { "100755" } else { "100644" };
    let (a, b) = (quoted("a/", &file.path), quoted("b/", &file.path));
    let mut patch = format!("diff --git {a} {b}\nnew file mode {mode}\n");
    if !text.is_empty() {
        patch.push_str(&format!(
            "--- /dev/null\n+++ {b}\n@@ -0,0 +1,{} @@\n",
            file.added
        ));
    }
    let size = patch.len() + text.len() + file.added;
    if size > MAX_PATCH.min(room) {
        return;
    }
    for line in text.split_inclusive('\n') {
        patch.push('+');
        patch.push_str(line);
    }
    if !ends {
        patch.push_str("\n\\ No newline at end of file\n");
    }
    file.cut = false;
    file.patch = patch;
}

/// A path as Git writes it in a patch.
fn quoted(prefix: &str, path: &str) -> String {
    let special = |c: char| c == '"' || c == '\\' || c.is_ascii_control();
    if !path.contains(special) {
        return format!("{prefix}{path}");
    }
    let mut text = format!("\"{prefix}");
    for c in path.chars() {
        match c {
            '"' | '\\' => text.extend(['\\', c]),
            '\t' => text.push_str("\\t"),
            '\n' => text.push_str("\\n"),
            c if c.is_ascii_control() => text.push_str(&format!("\\{:03o}", u32::from(c))),
            c => text.push(c),
        }
    }
    text.push('"');
    text
}

/// Notices most changes of a file without reading it.
fn glance(folder: &Path, path: &Path, hash: &mut Sha256) {
    if let Ok(about) = folder.join(path).symlink_metadata() {
        hash.update(about.len().to_le_bytes());
        hash.update(about.mtime().to_le_bytes());
        hash.update(about.mtime_nsec().to_le_bytes());
    }
}
