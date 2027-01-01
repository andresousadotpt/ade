//! Code on its way between two servers, as data of Git. `docs/links.md` is the contract.
//!
//! The one that sends makes a commit of what is there now, without touching the branch or the list
//! of files of the user. The one that gets it checks everything before a file is written.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::pack;
use crate::describe::{shorten, visible_line};
use crate::exposed::WithValues;
use crate::git::{Git, Problem, TOO_MUCH};
use crate::log;
use crate::model::SentCode;

pub const MAX_PACK: usize = 50 * 1024 * 1024;
const TIME: Duration = Duration::from_secs(120);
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

pub struct Snapshot {
    pub code: SentCode,
    /// The folder of the session in the repository.
    pub inside: PathBuf,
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
pub async fn snapshot(
    folder: &Path,
    search: impl AsyncFnOnce(PathBuf, Vec<PathBuf>) -> Result<WithValues, String>,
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
    let changed = git.answer(status).await.map_err(failed)?;
    // As bytes, because a name can be anything.
    let changed: Vec<_> = changed
        .split(|&byte| byte == 0)
        .filter_map(|entry| Some((entry.get(..2)?, OsStr::from_bytes(entry.get(3..)?))))
        .collect();
    let paths = changed.iter().map(|(_, path)| path.into()).collect();
    let exposed = search(place.root.clone(), paths).await?;
    let (left, sent): (Vec<_>, Vec<_>) = changed.into_iter().partition(|(state, path)| {
        let is_gone = state.trim_ascii() == b"D";
        let has_value = [&exposed.files, &exposed.names].map(|all| all.contains(Path::new(path)));
        !is_gone && (looks_secret(&path.to_string_lossy()) || has_value.contains(&true))
    });
    let shown = left.iter().map(|(_, path)| Path::new(path));
    let shown = shown.filter(|path| !exposed.names.contains(*path));
    let left_out: Vec<_> = shown
        .take(MAX_LEFT)
        .map(|path| left_name(&path.to_string_lossy()))
        .collect();
    let mut code = SentCode {
        commit: head.clone(),
        uncommitted: sent.len(),
        more: left.len() - left_out.len(),
        left_out,
    };
    if sent.is_empty() {
        return Ok(Snapshot { code, inside });
    }

    let _gone = Remove(index);
    let own = git.line(["rev-parse", "--git-path", "index"]).await;
    let own = place.root.join(own.map_err(failed)?);
    // With it, Git reads only the files that changed.
    let copied = copy_index(&own, index).await;
    git.use_index(index.to_owned());
    if copied.is_err() {
        git.answer(["read-tree", &head]).await.map_err(failed)?;
    }
    let with = |start: &str, path: &OsStr| {
        let mut wanted = OsString::from(start);
        wanted.push(path);
        wanted
    };
    let add = ["add", "--all", "--", ":/"].map(OsString::from);
    let out = left
        .iter()
        .map(|(_, path)| with(":(top,exclude,literal)", path));
    git.answer(add.into_iter().chain(out))
        .await
        .map_err(failed)?;
    if !left.is_empty() {
        // The user may have added them already.
        let reset = ["reset", "--quiet", &head, "--"].map(OsString::from);
        let paths = left.iter().map(|(_, path)| with(":(top,literal)", path));
        git.answer(reset.into_iter().chain(paths))
            .await
            .map_err(failed)?;
    }
    let tree = git.line(["write-tree"]).await.map_err(failed)?;
    // The same code is the same commit each time.
    let time = git
        .line(["show", "--no-patch", "--format=%ct", &head, "--"])
        .await;
    let time = time.map_err(failed)?.trim().parse::<i64>().unwrap_or(0);
    git.commit_at(time.saturating_mul(1_000));
    for (name, value) in [
        ("user.name", "ADE"),
        ("user.email", "ade@localhost"),
        ("commit.gpgSign", "false"),
    ] {
        git.set(name, value);
    }
    let commit = [
        "commit-tree",
        &tree,
        "-p",
        &head,
        "-m",
        "What was not committed yet",
    ];
    code.commit = git.line(commit).await.map_err(failed)?;
    Ok(Snapshot { code, inside })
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
struct Remove<'a>(&'a Path);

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
/// and not too large for a copy. Nothing of it stays when it isn't.
pub async fn take(folder: &Path, pack: Option<Vec<u8>>, commit: &str) -> Result<(), String> {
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
        assert!(take(&b, Some(cut), commit).await.is_err());
        assert!(take(&b, None, commit).await.is_err());
        take(&b, Some(data), commit).await.unwrap();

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
}
