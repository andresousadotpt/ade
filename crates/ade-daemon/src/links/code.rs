//! Code on its way between two servers, as data of Git. `docs/links.md` is the contract.
//!
//! The one that sends makes a commit of what is there now, without touching the branch or the list
//! of files of the user. The one that gets it checks everything before a file is written.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::pack;
use crate::describe::{shorten, visible_line};
use crate::exposed::WithValues;
use crate::files::is_behind_link;
use crate::git::{Git, Problem, TOO_MUCH};
use crate::log;
use crate::model::SentCode;

pub const MAX_PACK: usize = 50 * 1024 * 1024;
pub const TIME: Duration = Duration::from_secs(120);
/// Git compares no lines in files above this size. That can take much more memory than the file.
pub const BIG_FILE: (&str, &str) = ("core.bigFileThreshold", "1m");
/// How many commits are asked about. The other side needs to know only one that is close.
const MAX_ASKED: usize = 400;
pub const MAX_HAVE: usize = 1_000;
/// How many names of files that stay behind are shown.
pub const MAX_LEFT: usize = 20;
/// How long such a name can be, in characters.
const MAX_LEFT_NAME: usize = 200;
/// How much larger a copy can be than the project itself.
pub const MAX_MORE: u64 = 500 * 1024 * 1024;
/// How often the disk is looked at while Git writes files.
const LOOK: Duration = Duration::from_millis(200);
/// Git unpacks code for one link at a time, because that needs memory.
static UNPACKS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
/// The least that a file takes on a disk.
const BLOCK: u64 = 4096;
const MAX_ROOTS: usize = 20;
/// How often ADE begins again when files change while it reads them.
const TRIES: usize = 3;
const CHANGES: &str = "The files change all the time, so ADE cannot make a copy of them. Try again";

/// Everything that changed since a commit, as one on top of it.
#[derive(Debug, Default, PartialEq)]
pub struct Work {
    /// The same one when nothing changed.
    pub commit: String,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// The first of the files.
    pub names: Vec<String>,
    pub left_out: Vec<String>,
    pub more: usize,
}

pub struct Snapshot {
    pub code: SentCode,
    /// The folder of the session in the repository.
    pub inside: PathBuf,
    /// The top folder of the repository.
    pub root: PathBuf,
    /// All files that stay behind.
    pub left: Vec<PathBuf>,
    /// Those of them with the value of a secret in their name.
    pub unnamed: BTreeSet<PathBuf>,
}

fn failed(problem: Problem) -> String {
    format!("ADE cannot read the code of this session: {problem}")
}

/// Whether a file most likely has a secret in it, by its name. What is in it is not looked at.
pub fn looks_secret(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    let folders = [".ssh", ".aws", ".gnupg", ".azure", ".kube", ".docker"];
    if parts.any(|part| folders.contains(&part)) {
        return true;
    }
    let (start, end) = name.rsplit_once('.').unwrap_or((name, ""));
    if name == ".env" || name.starts_with(".env.") || name == ".envrc" {
        return !["example", "sample", "template", "dist", "defaults"].contains(&end);
    }
    let is_key = [
        "pem", "key", "p12", "pfx", "p8", "jks", "keystore", "kdbx", "ppk", "asc",
    ];
    let names = [
        ".npmrc",
        ".pypirc",
        ".netrc",
        "_netrc",
        ".git-credentials",
        ".htpasswd",
        ".pgpass",
        ".vault-token",
        "credentials",
        "credentials.json",
        "client_secret.json",
        "terraform.tfstate",
    ];
    let keys = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    let data = ["json", "yml", "yaml", "toml", "ini", "txt", "env", "tfvars"];
    is_key.contains(&end)
        || names.contains(&name)
        || keys.contains(&name)
        || end == "env"
        || end == "tfvars"
        || (data.contains(&end)
            && ["secret", "secrets", "service-account", "service_account"].contains(&start))
}

pub fn is_commit(text: &str) -> bool {
    [40, 64].contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Makes a commit of everything in the repository of this folder that Git doesn't ignore. `search`
/// says which of these files have the value of a secret in them. `index` is a free path for a list
/// of files.
pub async fn snapshot<S: Future<Output = Result<WithValues, String>>>(
    folder: &Path,
    search: impl Fn(PathBuf, Vec<PathBuf>) -> S,
    index: &Path,
) -> Result<Snapshot, String> {
    let mut git = Git::new(folder, TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    let place = place.ok_or("The folder of this session has no Git, so its code can't be sent")?;
    let head = place
        .head
        .ok_or("This project has no commit yet, so its code can't be sent")?;
    let inside = folder.strip_prefix(&place.root).unwrap_or(Path::new(""));
    let inside = inside.to_owned();

    if !inside.as_os_str().is_empty() {
        // So that every path means the same.
        git = Git::new(&place.root, TIME).await.map_err(failed)?;
    }
    let status = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--ignore-submodules=dirty",
    ];
    for _ in 0..TRIES {
        let changed = git.answer(status).await.map_err(failed)?;
        // As bytes, because a name can be anything. One that is only gone from the list of Git is
        // in it twice.
        let changed: BTreeSet<_> = changed
            .split(|&byte| byte == 0)
            .filter_map(|entry| Some(OsStr::from_bytes(entry.get(3..)?)))
            .collect();
        let paths: Vec<_> = changed.iter().map(PathBuf::from).collect();
        let searched = look_at(&place.root, paths.clone()).await?;
        let exposed = search(place.root.clone(), paths).await?;
        let (left, sent): (Vec<_>, Vec<_>) = changed.into_iter().partition(|path| {
            let has_value =
                [&exposed.files, &exposed.names].map(|all| all.contains(Path::new(path)));
            !searched.is_gone(path)
                && (looks_secret(&path.to_string_lossy()) || has_value.contains(&true))
        });
        let (left_out, more) = names_left(&left, &exposed);
        let mut code = SentCode {
            commit: head.clone(),
            uncommitted: sent.len(),
            more,
            left_out,
        };
        if !sent.is_empty() {
            let words = "What was not committed yet";
            let made = commit_all(&place.root, &head, &left, &searched, index, words).await?;
            let Some(work) = made else { continue };
            code.commit = work.commit;
        }
        let left = left.into_iter().map(PathBuf::from).collect();
        return Ok(Snapshot {
            code,
            inside,
            root: place.root,
            left,
            unnamed: exposed.names,
        });
    }
    Err(CHANGES.to_owned())
}

/// Makes a commit of a tree on top of `parent`, without touching a branch or the list of files of
/// the user. What is in `left` stays as it is in `parent`. Gives nothing when something would be in
/// it that is not as it was in `searched`: a file changed in the meantime.
async fn commit_all(
    root: &Path,
    parent: &str,
    left: &[&OsStr],
    searched: &Searched,
    index: &Path,
    words: &str,
) -> Result<Option<Work>, String> {
    let mut git = Git::new(root, TIME).await.map_err(failed)?;
    let _gone = Remove(index);
    let own = git.line(["rev-parse", "--git-path", "index"]).await;
    let own = root.join(own.map_err(failed)?);
    // With it, Git reads only the files that changed. When there is none, it reads all.
    let _ = copy_index(&own, index).await;
    git.use_index(index.to_owned());
    let ignored = [
        "ls-files",
        "-z",
        "--cached",
        "--ignored",
        "--exclude-standard",
    ];
    let ignored = git.answer(ignored).await.map_err(failed)?;
    // What counts is what is in the files. The list can have something else, which nobody looked at.
    let as_before = ["read-tree", "--reset", "-i", parent];
    git.answer(as_before).await.map_err(failed)?;
    let with = |start: &str, path: &OsStr| {
        let mut wanted = OsString::from(start);
        wanted.push(path);
        wanted
    };
    let add = ["add", "--all", "--", ":/"].map(OsString::from);
    let out = left.iter().map(|path| with(":(top,exclude,literal)", path));
    git.answer(add.into_iter().chain(out))
        .await
        .map_err(failed)?;
    // Somebody added these by hand, although Git ignores them.
    let ignored = ignored.split(|&byte| byte == 0).map(OsStr::from_bytes);
    let ignored = ignored.filter(|path| {
        let is_left = || left.iter().any(|left| Path::new(left) == Path::new(path));
        searched.has(path) && !searched.is_gone(path) && !is_left()
    });
    let ignored: Vec<_> = ignored.collect();
    for some in ignored.chunks(100) {
        let add = ["add", "--force", "--"].map(OsString::from);
        let some = some.iter().map(|path| with(":(top,literal)", path));
        git.answer(add.into_iter().chain(some))
            .await
            .map_err(failed)?;
    }
    let tree = git.line(["write-tree"]).await.map_err(failed)?;
    // The same code is the same commit each time.
    let time = git
        .line(["show", "--no-patch", "--format=%ct", parent, "--"])
        .await;
    let time = time.map_err(failed)?.trim().parse::<i64>().unwrap_or(0);
    git.commit_at(time.saturating_mul(1_000));
    for (name, value) in [
        ("user.name", "ADE"),
        ("user.email", "ade@localhost"),
        ("commit.gpgSign", "false"),
        BIG_FILE,
    ] {
        git.set(name, value);
    }
    let commit = ["commit-tree", &tree, "-p", parent, "-m", words];
    let commit = git.line(commit).await.map_err(failed)?;
    let (work, all) = changes(&git, parent, &commit).await?;
    if !all.iter().all(|path| searched.has(path)) {
        return Ok(None);
    }
    // One that was gone, and was there only while Git read the files.
    let there = [
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        "--diff-filter=d",
    ];
    let there = git
        .answer(there.into_iter().chain([parent, &*commit]))
        .await;
    let there = there.map_err(failed)?;
    let mut there = there.split(|&byte| byte == 0).map(OsStr::from_bytes);
    if there.any(|path| searched.is_gone(path)) {
        return Ok(None);
    }
    let now = look_at(root, searched.0.keys().cloned().collect()).await?;
    Ok((now == *searched).then_some(work))
}

/// The files that are searched for secrets, and how each one was right before. Nothing for one that
/// is not there.
#[derive(PartialEq)]
struct Searched(BTreeMap<PathBuf, Option<Look>>);

/// The disk, the file, its size, and when something about it changed last.
type Look = (u64, u64, u64, [i64; 2]);

impl Searched {
    fn has(&self, path: impl AsRef<Path>) -> bool {
        self.0.contains_key(path.as_ref())
    }

    fn is_gone(&self, path: impl AsRef<Path>) -> bool {
        matches!(self.0.get(path.as_ref()), Some(None))
    }
}

async fn look_at(root: &Path, paths: Vec<PathBuf>) -> Result<Searched, String> {
    let root = root.to_owned();
    let all = tokio::task::spawn_blocking(move || {
        let look = |path: &Path| {
            // What is behind a link is not in this project, and Git doesn't take it either.
            let found = root.join(path).symlink_metadata().ok();
            let found = found.filter(|_| !is_behind_link(&root, path))?;
            let time = [found.ctime(), found.ctime_nsec()];
            Some((found.dev(), found.ino(), found.size(), time))
        };
        let all = paths.into_iter().map(|path| {
            let found = look(&path);
            (path, found)
        });
        Searched(all.collect())
    });
    all.await.map_err(|_| CHANGES.to_owned())
}

/// Makes one commit of everything in the repository of this folder that is not as in `begins`, and
/// that Git doesn't ignore. Commits that came after it are in it, too, and not before it.
pub async fn work<S: Future<Output = Result<WithValues, String>>>(
    folder: &Path,
    begins: &str,
    search: impl Fn(PathBuf, Vec<PathBuf>) -> S,
    index: &Path,
) -> Result<Work, String> {
    let git = Git::new(folder, TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    let root = place.ok_or("The folder has no Git any more")?.root;
    // So that every path means the same.
    let git = Git::new(&root, TIME).await.map_err(failed)?;
    let differs = [
        "diff",
        "--name-status",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--ignore-submodules=dirty",
        begins,
        "--",
    ];
    let others = ["ls-files", "-z", "--others", "--exclude-standard"];
    for _ in 0..TRIES {
        let changed = git.answer(differs).await.map_err(failed)?;
        let new = git.answer(others).await.map_err(failed)?;
        let mut parts = changed.split(|&byte| byte == 0);
        let mut all = BTreeSet::new();
        while let (Some(_), Some(path)) = (parts.next(), parts.next()) {
            all.insert(OsStr::from_bytes(path));
        }
        let new = new.split(|&byte| byte == 0).filter(|path| !path.is_empty());
        all.extend(new.map(OsStr::from_bytes));
        let searched = look_at(&root, all.iter().map(PathBuf::from).collect()).await?;
        let mut left: Vec<_> = all.into_iter().collect();
        // One that is gone has nothing that could go anywhere.
        left.retain(|path| !searched.is_gone(path));
        let exposed = search(root.clone(), left.iter().map(PathBuf::from).collect()).await?;
        left.retain(|path| {
            let has_value =
                [&exposed.files, &exposed.names].map(|all| all.contains(Path::new(path)));
            looks_secret(&path.to_string_lossy()) || has_value.contains(&true)
        });
        let (left_out, more) = names_left(&left, &exposed);
        let mut work = Work {
            commit: begins.to_owned(),
            ..Work::default()
        };
        if !searched.0.is_empty() {
            let words = "The work of a helper";
            let made = commit_all(&root, begins, &left, &searched, index, words).await?;
            let Some(made) = made else { continue };
            if made.files > 0 {
                work = made;
            }
        }
        (work.left_out, work.more) = (left_out, more);
        return Ok(work);
    }
    Err(CHANGES.to_owned())
}

/// What is different from one commit to the other, with the names of all files.
async fn changes(git: &Git, from: &str, to: &str) -> Result<(Work, BTreeSet<PathBuf>), String> {
    let args = [
        "diff-tree",
        "-r",
        "--numstat",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        from,
        to,
    ];
    let listed = git.answer(args).await.map_err(failed)?;
    let mut work = Work {
        commit: to.to_owned(),
        ..Work::default()
    };
    let mut all = BTreeSet::new();
    for line in listed.split(|&byte| byte == 0).filter(|l| !l.is_empty()) {
        let mut parts = line.splitn(3, |&byte| byte == b'\t');
        // A binary file has no lines.
        let mut count = || {
            let count = parts.next().and_then(|n| std::str::from_utf8(n).ok());
            count.and_then(|n| n.parse::<usize>().ok()).unwrap_or(0)
        };
        work.files += 1;
        work.added += count();
        work.removed += count();
        let path = PathBuf::from(OsStr::from_bytes(parts.next().unwrap_or_default()));
        if work.names.len() < MAX_LEFT {
            work.names.push(left_name(&path.to_string_lossy()));
        }
        all.insert(path);
    }
    Ok((work, all))
}

/// Looks at work that came from another server, as one commit on top of `begins`.
pub async fn check_work(folder: &Path, begins: &str, commit: &str) -> Result<Work, String> {
    let mut git = Git::new(folder, TIME).await.map_err(failed)?;
    git.set(BIG_FILE.0, BIG_FILE.1);
    changes(&git, begins, commit).await.map(|(work, _)| work)
}

/// The names of the first files that stay behind, and how many more there are. One with a value in
/// its name only counts.
fn names_left(left: &[&OsStr], exposed: &WithValues) -> (Vec<String>, usize) {
    let shown = left.iter().map(Path::new);
    let shown = shown.filter(|path| !exposed.names.contains(*path));
    let shown = shown.take(MAX_LEFT);
    let shown: Vec<_> = shown
        .map(|path| left_name(&path.to_string_lossy()))
        .collect();
    let more = left.len() - shown.len();
    (shown, more)
}

/// The name of a file that stayed behind, for people.
pub fn left_name(path: &str) -> String {
    shorten(visible_line(path).into_owned(), MAX_LEFT_NAME)
}

/// The copy is as old as the list itself. Git compares this time with the one of each file: in a
/// newer list, a file that changed in the same second as the list would count as not changed.
async fn copy_index(from: &Path, to: &Path) -> std::io::Result<()> {
    let time = tokio::fs::metadata(from).await?.modified()?;
    tokio::fs::copy(from, to).await?;
    let copy = tokio::fs::OpenOptions::new().write(true).open(to).await?;
    copy.into_std().await.set_modified(time)
}

/// Deletes a file at the end.
pub struct Remove<'a>(pub &'a Path);

impl Drop for Remove<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
        let mut lock = self.0.as_os_str().to_owned();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

fn lines(answer: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(answer);
    text.lines().map(str::to_owned).collect()
}

/// The first commits of a project, which say whether two are the same.
pub async fn roots(folder: &Path) -> Result<Vec<String>, Problem> {
    let git = Git::new(folder, TIME).await?;
    let roots = git.answer(["rev-list", "--max-parents=0", "HEAD"]).await?;
    let mut roots = lines(&roots);
    roots.truncate(MAX_ROOTS);
    Ok(roots)
}

/// Commits that the other side may have, too.
pub async fn candidates(folder: &Path, commit: &str) -> Result<Vec<String>, String> {
    let git = Git::new(folder, TIME).await.map_err(failed)?;
    let most = format!("--max-count={}", MAX_ASKED / 2);
    let near = git
        .answer(["rev-list", "--topo-order", &most, commit])
        .await
        .map_err(failed)?;
    let count = format!("--count={}", MAX_ASKED / 2);
    let heads = [
        "for-each-ref",
        &count,
        "--sort=-committerdate",
        "--format=%(objectname)",
        "refs/remotes",
        "refs/heads",
    ];
    let heads = git.answer(heads).await.map_err(failed)?;
    let mut all = lines(&near);
    all.extend(lines(&heads));
    all.retain(|one| is_commit(one));
    let mut seen = BTreeSet::new();
    all.retain(|one| seen.insert(one.clone()));
    Ok(all)
}

/// Which of these commits are here.
pub async fn known(folder: &Path, commits: &[String]) -> Result<Vec<String>, Problem> {
    if commits.is_empty() {
        return Ok(Vec::new());
    }
    let git = Git::new(folder, TIME).await?;
    let asked = commits.join("\n") + "\n";
    let check = ["cat-file", "--batch-check=%(objectname) %(objecttype)"];
    let found = git.ask(check, Some(asked.as_bytes()), MAX_PACK).await?;
    let known = lines(&found);
    let known = known.iter().filter_map(|line| line.strip_suffix(" commit"));
    Ok(known.map(str::to_owned).collect())
}

/// Everything of this commit that the other side is missing.
pub async fn pack(folder: &Path, commit: &str, have: &[String]) -> Result<Vec<u8>, String> {
    let git = Git::new(folder, TIME).await.map_err(failed)?;
    // Commits that only the other side has would be an error.
    let have = known(folder, have).await.map_err(failed)?;
    let mut wanted = format!("{commit}\n");
    for one in have {
        wanted.push_str(&format!("^{one}\n"));
    }
    let args = [
        "pack-objects",
        "--revs",
        "--stdout",
        "--quiet",
        "--delta-base-offset",
    ];
    let pack = git.ask(args, Some(wanted.as_bytes()), MAX_PACK).await;
    pack.map_err(|problem| match problem {
        Problem::Failed(words) if words == TOO_MUCH => {
            "The code that the other server is missing is larger than 50 MB. Push the branch, and \
             get it there first"
                .to_owned()
        }
        problem => failed(problem),
    })
}

/// Takes what another server sent into this project, and makes sure that the commit is all there,
/// and not too large for a copy. With `parent`, it also has to be the only commit on top of that
/// one. Nothing of it stays when it isn't.
pub async fn take(
    folder: &Path,
    pack: Option<Vec<u8>>,
    commit: &str,
    parent: Option<&str>,
) -> Result<(), String> {
    let failed = |problem: Problem| format!("ADE cannot use the code that came: {problem}");
    let mut git = Git::new(folder, TIME).await.map_err(failed)?;
    git.without_filters();
    let own = git.place().await.map_err(failed)?;
    let own = own.and_then(|place| place.head);
    let mut apart = None;
    if let Some(pack) = pack {
        let objects = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = PathBuf::from(git.line(objects).await.map_err(failed)?);
        let place = Apart::new(&objects)
            .map_err(|error| format!("ADE cannot keep the code that came: {error}"))?;
        git.use_objects(place.0.clone(), objects.clone());
        let id = commit.len() / 2;
        let check = move || pack::check(&pack, id).map(|()| pack);
        let check = tokio::task::spawn_blocking(check).await;
        let pack = check.map_err(|_| "ADE cannot read the code that came")??;
        let _one = UNPACKS.acquire().await;
        git.allow(TIME);
        let args = ["index-pack", "--stdin", "--strict", "--threads=1"];
        git.ask(args, Some(&pack), 64 * 1024)
            .await
            .map_err(failed)?;
        apart = Some((place, objects));
    }
    let kind = git.line(["cat-file", "-t", commit]).await;
    if kind.map_err(failed)? != "commit" {
        return Err("The code that came is not complete".to_owned());
    }
    if let Some(parent) = parent {
        let parents = ["rev-list", "--parents", "--max-count=1", commit, "--"];
        let parents = git.line(parents).await.map_err(failed)?;
        if parents != format!("{commit} {parent}") {
            return Err("The work that came does not fit to the code that was sent".to_owned());
        }
    }
    let all = ["rev-list", "--objects", "--quiet", commit, "--not", "--all"];
    git.answer(all).await.map_err(failed)?;
    let most = match &own {
        Some(head) => most(&git, head).await.map_err(failed)?,
        None => MAX_MORE,
    };
    if size(&git, commit).await.map_err(failed)? > most {
        return Err(TOO_LARGE.to_owned());
    }
    if let Some((place, objects)) = apart {
        place
            .keep(&objects)
            .map_err(|error| format!("ADE cannot keep the code that came: {error}"))?;
    }
    Ok(())
}

const TOO_LARGE: &str = "The files that came need more than 500 MB more than the project there, so \
                         ADE does not make a copy of them";

/// How large a copy of this project can be.
pub async fn most(git: &Git, head: &str) -> Result<u64, Problem> {
    Ok(size(git, head).await?.saturating_add(MAX_MORE))
}

/// Lets Git write files into a folder, and ends it when they take more of the disk than this. Some
/// settings of a project make a file larger than it is in a commit.
pub async fn within<T>(
    write: impl Future<Output = Result<T, Problem>>,
    top: &Path,
    most: u64,
) -> Result<T, Problem> {
    let too_large = async || {
        let top = top.to_owned();
        let used = tokio::task::spawn_blocking(move || on_disk(&top, most));
        used.await.unwrap_or(0) > most
    };
    let watch = async {
        loop {
            tokio::time::sleep(LOOK).await;
            if too_large().await {
                return;
            }
        }
    };
    let failed = || Problem::Failed(TOO_LARGE.to_owned());
    let written = tokio::select! {
        written = write => written?,
        () = watch => return Err(failed()),
    };
    if too_large().await {
        return Err(failed());
    }
    Ok(written)
}

/// What the files in a folder take, without following links. Stops when it is more than `most`.
pub fn on_disk(top: &Path, most: u64) -> u64 {
    let mut folders = vec![top.to_owned()];
    let mut sum = 0_u64;
    while let Some(folder) = folders.pop() {
        for one in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(about) = one.metadata() else {
                continue;
            };
            sum = sum.saturating_add(about.blocks().saturating_mul(512));
            if about.is_dir() {
                folders.push(one.path());
            }
            if sum > most {
                return sum;
            }
        }
    }
    sum
}

/// How much disk the files and folders of a commit need, once they are written out.
async fn size(git: &Git, commit: &str) -> Result<u64, Problem> {
    let args = ["ls-tree", "-r", "-t", "-l", "-z", "--full-tree", commit];
    let listed = git.ask(args, None, MAX_PACK).await?;
    let sizes = listed.split(|&byte| byte == 0).map(|line| {
        let about = line.split(|&byte| byte == b'\t').next().unwrap_or_default();
        let size = about.rsplit(|&byte| byte == b' ').next();
        let size = size.and_then(|size| std::str::from_utf8(size).ok()?.parse::<u64>().ok());
        size.unwrap_or(0).max(BLOCK)
    });
    Ok(sizes.fold(0, u64::saturating_add))
}

/// A folder for objects that nobody has looked at yet. It is next to the others, and has a name that
/// Git knows as one for this. It goes away with what is still in it.
struct Apart(PathBuf);

impl Apart {
    fn new(objects: &Path) -> std::io::Result<Self> {
        let place = Self(objects.join(format!("tmp_objdir-ade-{}", crate::random_id())));
        std::fs::create_dir(&place.0)?;
        std::fs::create_dir(place.0.join("pack"))?;
        Ok(place)
    }

    /// From now on, the objects belong to the project.
    fn keep(self, objects: &Path) -> std::io::Result<()> {
        let to = objects.join("pack");
        std::fs::create_dir_all(&to)?;
        let mut files: Vec<_> = std::fs::read_dir(self.0.join("pack"))?
            .map(|file| file.map(|file| file.path()))
            .collect::<std::io::Result<_>>()?;
        // The list comes last, because Git uses a pack as soon as it has one.
        files.sort_by_key(|file| file.extension() == Some(OsStr::new("idx")));
        for file in files {
            if let Some(name) = file.file_name() {
                std::fs::rename(&file, to.join(name))?;
            }
        }
        Ok(())
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Puts another commit into a copy. Whatever a command did with the branches there, only the one
/// of the copy moves. What Git doesn't know stays, such as builds.
pub async fn put(top: &Path, branch: &str, commit: &str) -> Result<(), String> {
    let failed = |problem: Problem| format!("ADE cannot put the code into the copy: {problem}");
    let git = Git::new(top, TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    if place.as_ref().is_none_or(|place| place.root != top) {
        return Err("The copy on the other server is broken. Delete it there first".to_owned());
    }
    // Something may have ended in the middle of a merge.
    git.answer(["reset", "--quiet", "--hard"])
        .await
        .map_err(failed)?;
    let old = place.and_then(|place| place.head);
    // What a build left there stays, and doesn't count.
    let most = most(&git, commit).await.map_err(failed)?;
    let now = top.to_owned();
    let now = tokio::task::spawn_blocking(move || on_disk(&now, u64::MAX)).await;
    let now = now.map_err(|_| "ADE cannot look at the copy")?;
    let to = |commit: &str| {
        let args = ["checkout", "--quiet", "--force", "--no-track", "-B"];
        let all = args.into_iter().chain([branch, commit, "--"]);
        all.map(str::to_owned).collect::<Vec<_>>()
    };
    let written = within(git.answer(to(commit)), top, now.saturating_add(most)).await;
    let problem = match written {
        Ok(_) if tracked(&git, top).await.map_err(failed)? <= most => return Ok(()),
        Ok(_) => TOO_LARGE.to_owned(),
        Err(problem) => failed(problem),
    };
    // So that what was written does not stay.
    if let Some(old) = old
        && let Err(problem) = git.answer(to(&old)).await
    {
        log(format_args!("cannot put a copy back: {problem}"));
    }
    Err(problem)
}

/// What the files of the commit take on the disk.
async fn tracked(git: &Git, top: &Path) -> Result<u64, Problem> {
    let listed = git.ask(["ls-files", "-z"], None, MAX_PACK).await?;
    let paths = listed.split(|&byte| byte == 0).filter(|p| !p.is_empty());
    let sizes = paths.map(|path| {
        let about = std::fs::symlink_metadata(top.join(OsStr::from_bytes(path)));
        about.map_or(0, |about| about.blocks().saturating_mul(512))
    });
    Ok(sizes.fold(0, u64::saturating_add))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(folder: &Path, args: &[&str]) -> String {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
            .args(args)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn files_with_secrets_should_be_known_by_their_names() {
        for path in [
            ".env",
            "web/.env.local",
            "deploy/prod.env",
            "certs/server.PEM",
            ".npmrc",
            "id_ed25519",
            ".aws/config",
            "config/secrets.yml",
            "service-account.json",
        ] {
            assert!(looks_secret(path), "{path}");
        }
        for path in [
            ".env.example",
            "src/env.ts",
            "src/keys.rs",
            "docs/secrets.md",
            "id_ed25519.pub",
            "environment.json",
            "src/secret.rs",
        ] {
            assert!(!looks_secret(path), "{path}");
        }
    }

    #[tokio::test]
    async fn code_should_arrive_as_it_is_and_change_nothing_at_home() {
        let place = tempfile::tempdir().unwrap();
        let place = place.path().canonicalize().unwrap();
        let (a, b) = (place.join("a"), place.join("b"));
        std::fs::create_dir(&a).unwrap();
        git(&a, &["init", "-q", "-b", "main"]);
        let write = |name: &str, text: &str| {
            let file = a.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        write("web/app.ts", "one");
        write("old.txt", "old");
        write(".gitignore", "dist\n");
        write(".env.test", "URL=committed");
        git(&a, &["add", "-A"]);
        git(&a, &["commit", "-q", "-m", "x"]);
        git(&place, &["clone", "-q", "a", "b"]);
        assert_eq!(roots(&a).await.unwrap(), roots(&b).await.unwrap());

        let index = place.join("index");
        let none = async |_, _| Ok(WithValues::default());
        let clean = snapshot(&a, none, &index).await.unwrap();
        assert_eq!(clean.code.commit, git(&a, &["rev-parse", "HEAD"]));

        // A change that has the same size and the same time as the list of files.
        let time = std::time::SystemTime::now() - Duration::from_secs(100);
        let old = |name: &str| {
            let file = std::fs::OpenOptions::new().write(true).open(a.join(name));
            file.unwrap().set_modified(time).unwrap();
        };
        git(&a, &["config", "core.trustctime", "false"]);
        old("web/app.ts");
        git(&a, &["update-index", "--refresh"]);
        write("web/app.ts", "1ne");
        old("web/app.ts");
        old(".git/index");
        let quick = snapshot(&a, none, &index).await.unwrap();
        let file = format!("{}:web/app.ts", quick.code.commit);
        assert_eq!(git(&a, &["show", &file]), "1ne");

        write("web/app.ts", "two");
        write("web/new.ts", "new");
        write("web/leaky.ts", "has a value");
        write("web/staged.ts", "staged");
        write("web/named.ts", "has a value in its name");
        write("dist/out.js", "built");
        write(".env", "KEY=value");
        write(".env.test", "URL=changed");
        std::fs::remove_file(a.join("old.txt")).unwrap();
        git(&a, &["add", "-f", ".env", "web/staged.ts"]);
        let before = git(&a, &["status", "--porcelain"]);
        let search = async |root: PathBuf, paths: Vec<PathBuf>| {
            assert!(root == a && paths.contains(&"web/leaky.ts".into()));
            Ok(WithValues {
                files: BTreeSet::from(["web/leaky.ts".into()]),
                names: BTreeSet::from(["web/named.ts".into()]),
            })
        };
        let sent = snapshot(&a.join("web"), search, &index).await.unwrap();
        assert_eq!(git(&a, &["status", "--porcelain"]), before);
        assert!(!index.exists());
        assert_eq!(sent.inside, Path::new("web"));
        assert_eq!(sent.code.uncommitted, 4);
        assert_eq!(sent.code.left_out, [".env", ".env.test", "web/leaky.ts"]);
        assert_eq!(sent.code.more, 1);
        let again = snapshot(&a.join("web"), search, &index).await.unwrap();
        assert_eq!(again.code, sent.code);

        let commit = &sent.code.commit;
        let asked = candidates(&a, commit).await.unwrap();
        let have = known(&b, &asked).await.unwrap();
        assert!(!have.is_empty() && !have.contains(commit));
        let data = pack(&a, commit, &have).await.unwrap();
        assert!(data.len() < 4_000, "{}", data.len());
        // Nothing that is cut, changed, or not all there.
        let cut = data[..data.len() - 30].to_vec();
        assert!(take(&b, Some(cut), commit, None).await.is_err());
        assert!(take(&b, None, commit, None).await.is_err());
        take(&b, Some(data), commit, None).await.unwrap();

        let copy = place.join("copy");
        let to = copy.to_str().unwrap();
        git(&b, &["worktree", "add", "-q", "-b", "ade/x", to, "HEAD"]);
        std::fs::create_dir(copy.join("dist")).unwrap();
        std::fs::write(copy.join("dist/cache"), "kept").unwrap();
        std::fs::write(copy.join("web/app.ts"), "changed by a command").unwrap();
        // A command left the branch of the copy.
        git(&copy, &["checkout", "-q", "-f", "-b", "other"]);
        let other = git(&copy, &["rev-parse", "other"]);
        put(&copy, "ade/x", commit).await.unwrap();
        let read = |name: &str| std::fs::read_to_string(copy.join(name)).unwrap_or_default();
        assert_eq!(read("web/app.ts"), "two");
        assert_eq!(
            (read("web/new.ts"), read("web/staged.ts")),
            ("new".into(), "staged".into())
        );
        assert_eq!(
            (read(".env"), read(".env.test")),
            (String::new(), "URL=committed".into())
        );
        assert_eq!((read("old.txt"), read("web/leaky.ts")), Default::default());
        assert_eq!(read("dist/cache"), "kept");
        assert_eq!(git(&b, &["rev-parse", "other"]), other);
        assert_eq!(git(&copy, &["symbolic-ref", "--short", "HEAD"]), "ade/x");
    }

    #[tokio::test]
    async fn work_should_be_what_is_in_the_files() {
        let folder = tempfile::tempdir().unwrap();
        let (top, index) = (folder.path(), folder.path().join(".git/other"));
        git(top, &["init", "-q"]);
        std::fs::write(top.join(".gitignore"), "out/\n").unwrap();
        std::fs::write(top.join("a"), "a\n").unwrap();
        std::fs::write(top.join("b"), "b\n").unwrap();
        std::fs::create_dir(top.join("out")).unwrap();
        std::fs::write(top.join("out/made"), "1\n").unwrap();
        std::fs::write(top.join("out/other"), "1\n").unwrap();
        git(top, &["add", "-A"]);
        let who = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
        git(top, &[&who[..], &["commit", "-qm", "first"]].concat());
        let first = git(top, &["rev-parse", "HEAD"]);
        // Each list entry says something else than the file, and Git is told to trust the list.
        for name in ["a", "new"] {
            std::fs::write(top.join(name), "hidden\n").unwrap();
            git(top, &["add", name]);
            git(top, &["update-index", "--assume-unchanged", name]);
            std::fs::write(top.join(name), "seen\n").unwrap();
        }
        // Git ignores it, but somebody added it.
        git(top, &["add", "-f", "out/made"]);
        std::fs::write(top.join("b"), vec![b'\n'; 2 << 20]).unwrap();
        let none = async |_, _| Ok(WithValues::default());
        let work = work(top, &first, none, &index).await.unwrap();
        assert_eq!(work.names, ["a", "b", "new", "out/made"]);
        // A file of this size has no lines.
        assert_eq!((work.files, work.added, work.removed), (4, 3, 1));
        let show = |name: &str| git(top, &["show", &format!("{}:{name}", work.commit)]);
        assert_eq!((show("a"), show("new")), ("seen".into(), "seen".into()));
    }

    /// `git rm --cached`, and the file stays on the disk.
    #[tokio::test]
    async fn a_file_that_git_forgot_should_be_searched() {
        let folder = tempfile::tempdir().unwrap();
        let (top, index) = (folder.path(), folder.path().join(".git/other"));
        let write = |name: &str, text: &str| std::fs::write(top.join(name), text).unwrap();
        git(top, &["init", "-q"]);
        for name in [".env", "local.conf", "gone", "a"] {
            write(name, "first\n");
        }
        std::fs::create_dir(top.join("made")).unwrap();
        write("made/x", "1\n");
        git(top, &["add", "-A"]);
        git(top, &["commit", "-qm", "first"]);
        let first = git(top, &["rev-parse", "HEAD"]);
        git(top, &["rm", "-q", "--cached", ".env", "local.conf"]);
        write(".gitignore", ".env\nlocal.conf\nx\n");
        write(".env", "real\n");
        write("local.conf", "VALUE\n");
        std::fs::remove_file(top.join("gone")).unwrap();
        // Git takes nothing that is behind a link.
        std::fs::rename(top.join("made"), top.join("real")).unwrap();
        std::os::unix::fs::symlink("real", top.join("made")).unwrap();
        let search = async |root: PathBuf, paths: Vec<PathBuf>| {
            let has_value = |path: &PathBuf| {
                std::fs::read_to_string(root.join(path)).is_ok_and(|text| text.contains("VALUE"))
            };
            Ok(WithValues {
                files: paths.into_iter().filter(has_value).collect(),
                ..WithValues::default()
            })
        };
        let sent = snapshot(top, search, &index).await.unwrap().code;
        let work = work(top, &first, search, &index).await.unwrap();
        for (commit, left) in [(sent.commit, sent.left_out), (work.commit, work.left_out)] {
            assert_eq!(left, [".env", "local.conf"]);
            for name in [".env", "local.conf"] {
                assert_eq!(git(top, &["show", &format!("{commit}:{name}")]), "first");
            }
            let all = git(top, &["ls-tree", "-r", "--name-only", &commit]);
            assert_eq!(all, ".env\n.gitignore\na\nlocal.conf\nmade");
        }
    }

    #[tokio::test]
    async fn a_file_that_changes_should_be_searched_again() {
        let folder = tempfile::tempdir().unwrap();
        let (top, index) = (folder.path(), folder.path().join(".git/other"));
        let write = |text: &str| std::fs::write(top.join("a"), text).unwrap();
        git(top, &["init", "-q"]);
        write("first\n");
        git(top, &["add", "-A"]);
        git(top, &["commit", "-qm", "first"]);
        let first = git(top, &["rev-parse", "HEAD"]);
        write("second\n");
        // An agent writes right after the search.
        let count = std::cell::Cell::new(0);
        let search = async |times: usize| {
            count.set(count.get() + 1);
            if count.get() <= times {
                write(&format!("{} more\n", count.get()));
            }
            Ok(WithValues::default())
        };
        let done = work(top, &first, |_, _| search(2), &index).await.unwrap();
        assert_eq!(count.get(), 3);
        let show = |commit: &str| git(top, &["show", &format!("{commit}:a")]);
        assert_eq!(show(&done.commit), "2 more");
        count.set(0);
        let sent = snapshot(top, |_, _| search(1), &index).await.unwrap();
        assert_eq!(
            (count.get(), show(&sent.code.commit)),
            (2, "1 more".to_owned())
        );
        count.set(0);
        let problem = work(top, &first, |_, _| search(9), &index).await;
        assert_eq!(problem.unwrap_err(), CHANGES);
    }

    /// A tracked file that is gone, and that a program makes and deletes again and again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_that_comes_and_goes_should_be_searched() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let folder = tempfile::tempdir().unwrap();
        let (top, index) = (folder.path(), folder.path().join(".git/other"));
        git(top, &["init", "-q"]);
        for i in 0..50 {
            std::fs::write(top.join(format!("f{i}")), "x\n").unwrap();
        }
        std::fs::write(top.join(".env"), "KEY=example\n").unwrap();
        git(top, &["add", "-A"]);
        git(top, &["commit", "-qm", "first"]);
        let first = git(top, &["rev-parse", "HEAD"]);
        std::fs::remove_file(top.join(".env")).unwrap();
        std::fs::write(top.join("f1"), "more\n").unwrap();
        let ends = std::sync::Arc::new(AtomicBool::new(false));
        let (env, end) = (top.join(".env"), ends.clone());
        let program = std::thread::spawn(move || {
            while !end.load(Ordering::Relaxed) {
                std::fs::write(&env, "KEY=real\n").unwrap();
                std::thread::sleep(Duration::from_millis(3));
                std::fs::remove_file(&env).unwrap();
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        let none = async |_, _| Ok(WithValues::default());
        let mut leaked = 0;
        for _ in 0..60 {
            // It can also say that the files change all the time.
            if let Ok(work) = work(top, &first, none, &index).await {
                let all = git(top, &["log", "-1", "-p", &*work.commit]);
                leaked += usize::from(all.contains("KEY=real"));
            }
        }
        ends.store(true, Ordering::Relaxed);
        program.join().unwrap();
        assert_eq!(leaked, 0);
    }
}
