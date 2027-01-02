//! Brings the work of a helper into a folder: all of it, or nothing. `docs/helpers.md` is the
//! contract.
//!
//! Git makes the new files in a folder of ADE, out of the old ones. Then ADE changes the files of
//! the user, one after the other, and knows at each step what it did. So it can take every step
//! back, and it sees when somebody else has saved a file in the meantime.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, Metadata, Permissions};
use std::io::{Error, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

use super::code::{BIG_FILE, MAX_PACK, TIME};
use crate::describe::{shorten, visible_line};
use crate::git::{Git, Problem};
use crate::log;

const LINK: &[u8] = b"120000";
/// The mode of a file that the work deletes.
pub const GONE: &[u8] = b"000000";
/// The mode of another repository inside of this one. It is an empty folder here.
pub const OTHER: &[u8] = b"160000";
const NOTHING: &str = "so nothing changed";

/// Who made the files that come into a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// Another server.
    Far,
    /// An agent on this one.
    Here,
    /// They were in this folder before.
    Before,
}

/// Changes the files in the repository of this folder as `commit` did: all, or none. No branch and
/// no list of files changes. An error is for the user to read.
pub async fn bring(folder: &Path, begins: &str, commit: &str, from: From) -> Result<(), String> {
    let gone = |problem: Problem| format!("ADE cannot read this work any more: {problem}");
    let git = Git::new(folder, TIME).await.map_err(gone)?;
    let place = git.place().await.map_err(gone)?;
    let root = place.ok_or("The folder of this session has no Git")?.root;
    let inside = folder.strip_prefix(&root).unwrap_or(Path::new(""));
    let inside = inside.to_owned();
    let mut git = Git::new(&root, TIME).await.map_err(gone)?;
    if from == From::Far {
        git.without_filters();
    }
    for (name, value) in [
        ("apply.whitespace", "nowarn"),
        ("apply.ignoreWhitespace", "no"),
        BIG_FILE,
    ] {
        git.set(name, value);
    }
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-abbrev",
    ];
    let listed = git.answer(args.into_iter().chain([begins, commit])).await;
    let listed = listed.map_err(gone)?;
    let changes = changes(&listed).ok_or("ADE cannot read this work any more")?;
    let is_new = |change: &&Change| change.mode == LINK && from != From::Before;
    for change in changes.iter().filter(is_new) {
        let target = git.answer(["cat-file", "blob", change.id]).await;
        if !stays_inside(change.path, &target.map_err(gone)?) {
            return Err(format!(
                "{} is a link that leads out of this project, {NOTHING}",
                shown(change.path)
            ));
        }
    }
    let args = [
        "diff-tree",
        "-r",
        "-p",
        "--binary",
        "--full-index",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        begins,
        commit,
    ];
    let patch = git.ask(args, None, MAX_PACK).await.map_err(gone)?;
    let data = git.line(["rev-parse", "--absolute-git-dir"]).await;
    let data = PathBuf::from(data.map_err(gone)?);
    let paths = changes.iter().map(|change| Wanted {
        path: change.path.to_owned(),
        is_gone: change.mode == GONE,
        is_folder: change.mode == OTHER,
    });
    let paths = paths.collect();
    let place = data.clone();
    let swap = blocking(move || Swap::new(root, inside, &place, paths)).await??;
    git.use_files(swap.new_files(), data);
    let made = git.ask(["apply", "-"], Some(&patch), 64 * 1024).await;
    blocking(move || {
        made.map_err(|problem| {
            format!("This work does not fit to the files as they are now, {NOTHING}: {problem}")
        })?;
        swap.run()
    })
    .await?
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let work = tokio::task::spawn_blocking(work).await;
    work.map_err(|_| "ADE has a problem with these files".to_owned())
}

fn shown(path: &Path) -> String {
    shorten(visible_line(&path.to_string_lossy()).into_owned(), 200)
}

/// One file that is different.
pub struct Change<'a> {
    /// As it was before the work.
    pub was: &'a [u8],
    /// As it is after the work.
    pub mode: &'a [u8],
    pub id: &'a str,
    pub path: &'a Path,
}

/// Reads `diff-tree --raw -z`: ":<mode> <mode> <id> <id> <letter>", and then the path.
pub fn changes(listed: &[u8]) -> Option<Vec<Change<'_>>> {
    let mut parts = listed.split(|&byte| byte == 0);
    let mut all = Vec::new();
    while let Some(about) = parts.next().filter(|about| !about.is_empty()) {
        let path = Path::new(OsStr::from_bytes(parts.next()?));
        let mut about = about.split(|&byte| byte == b' ');
        let was = about.next()?.strip_prefix(b":")?;
        let (mode, id) = (about.next()?, about.nth(1)?);
        let is_plain = path.components().all(|c| matches!(c, Component::Normal(_)));
        if !is_plain || path.as_os_str().is_empty() {
            return None;
        }
        let id = std::str::from_utf8(id).ok()?;
        all.push(Change {
            was,
            mode,
            id,
            path,
        });
    }
    Some(all)
}

/// Whether a link at this path leads to something in the same project. The folders above it are
/// real ones.
fn stays_inside(path: &Path, target: &[u8]) -> bool {
    let mut deep = path.components().count().saturating_sub(1);
    let mut is_down = false;
    for part in Path::new(OsStr::from_bytes(target)).components() {
        match part {
            Component::CurDir => {}
            // After a name, this could come from another link.
            Component::ParentDir if !is_down && deep > 0 => deep -= 1,
            Component::Normal(name) if !name.eq_ignore_ascii_case(".git") => is_down = true,
            _ => return false,
        }
    }
    true
}

/// One file as it has to be.
struct Wanted {
    path: PathBuf,
    is_gone: bool,
    is_folder: bool,
}

/// Enough to know a file again, and to see that somebody wrote into it.
#[derive(Debug, PartialEq)]
struct Stamp([u64; 3], [i64; 2], u32);

impl Stamp {
    fn of(found: &Metadata) -> Self {
        Self(
            [found.dev(), found.ino(), found.size()],
            [found.mtime(), found.mtime_nsec()],
            found.mode(),
        )
    }
}

/// What ADE did in the folder of the user.
enum Step {
    /// The old file is now in the folder of ADE, with this number.
    Away(usize),
    Placed(PathBuf, Stamp),
    FolderMade(PathBuf),
    FolderGone(PathBuf, Permissions),
}

/// The change of all files.
struct Swap {
    root: PathBuf,
    /// The folder of the session in it. It stays, because the session goes on there.
    inside: PathBuf,
    /// Of ADE, and on the same disk. It has `new` with the new files, and `old` with the old ones,
    /// each with its number in `wanted` as a name.
    folder: PathBuf,
    wanted: Vec<Wanted>,
    /// What was at each path.
    old: Vec<Option<Metadata>>,
    steps: Vec<Step>,
    /// The old files stay, because somebody needs them.
    stays: bool,
}

impl Drop for Swap {
    fn drop(&mut self) {
        if self.stays {
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.folder)
            && error.kind() != ErrorKind::NotFound
        {
            log(format_args!("cannot delete old files: {error}"));
        }
    }
}

fn look(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(Some(found)),
        Err(error) if [ErrorKind::NotFound, ErrorKind::NotADirectory].contains(&error.kind()) => {
            Ok(None)
        }
        Err(error) => Err(format!("ADE cannot look at the files there: {error}")),
    }
}

/// The folders above a path in the project, the closest one first.
fn above(path: &Path) -> impl Iterator<Item = &Path> {
    let all = path.ancestors().skip(1);
    all.filter(|folder| !folder.as_os_str().is_empty())
}

impl Swap {
    /// Gives Git what it needs to make the new files. An error is for the user.
    fn new(
        root: PathBuf,
        inside: PathBuf,
        data: &Path,
        wanted: Vec<Wanted>,
    ) -> Result<Self, String> {
        let leaving: BTreeSet<&Path> = wanted
            .iter()
            .filter(|wanted| wanted.is_gone)
            .map(|wanted| wanted.path.as_path())
            .collect();
        let mut old = Vec::new();
        for Wanted { path, .. } in &wanted {
            let mut is_below = false;
            for above in above(path) {
                match look(&root.join(above))? {
                    // What is behind a link is not in this project.
                    Some(found) if !found.is_dir() && leaving.contains(above) => is_below = true,
                    Some(found) if !found.is_dir() => {
                        return Err(format!(
                            "{} is a folder in this work, and a file or a link here, {NOTHING}",
                            shown(above)
                        ));
                    }
                    _ => {}
                }
            }
            let found = look(&root.join(path))?;
            old.push(found.filter(|_| !is_below));
        }
        // A file can only change its place on the same disk.
        let disk = |folder: &Path| fs::metadata(folder).map(|found| found.dev()).ok();
        let is_same = disk(data).is_some_and(|data| Some(data) == disk(&root));
        let name = format!("ade-{}", crate::random_id());
        let folder = if is_same {
            data.join(name)
        } else {
            root.join(format!(".{name}"))
        };
        let swap = Self {
            root,
            inside,
            folder,
            wanted,
            old,
            steps: Vec::new(),
            stays: false,
        };
        swap.copy_files()
            .map_err(|error| format!("ADE cannot copy the files there, {NOTHING}: {error}"))?;
        Ok(swap)
    }

    fn new_files(&self) -> PathBuf {
        self.folder.join("new")
    }

    fn copy_files(&self) -> std::io::Result<()> {
        let new = self.new_files();
        fs::create_dir(&self.folder)?;
        fs::create_dir(&new)?;
        fs::create_dir(self.folder.join("old"))?;
        let held = self.folder.join("held");
        fs::create_dir(&held)?;
        // For the user, when the server ends in the middle.
        let names = self.wanted.iter().zip(&self.old).enumerate();
        let names = names.filter(|(_, (_, old))| old.is_some());
        let names: String = names
            .map(|(number, (wanted, _))| format!("{number} {:?}\n", wanted.path))
            .collect();
        fs::write(self.folder.join("names.txt"), names)?;
        for (number, (wanted, old)) in self.wanted.iter().zip(&self.old).enumerate() {
            let (from, to) = (self.root.join(&wanted.path), new.join(&wanted.path));
            match old {
                Some(old) if old.is_dir() => fs::create_dir_all(to)?,
                Some(old) => {
                    fs::create_dir_all(to.parent().unwrap_or(&new))?;
                    same_file(&from, old, &to)?;
                    // A disk gives the number of a file to another one when it has no name left.
                    let _ = fs::hard_link(from, held.join(number.to_string()));
                }
                None => {}
            }
        }
        // They say how the lines of a file end, for example.
        let mut rules: BTreeSet<PathBuf> = BTreeSet::from([PathBuf::new()]);
        for wanted in &self.wanted {
            rules.extend(above(&wanted.path).map(Path::to_owned));
        }
        for folder in rules {
            let path = folder.join(".gitattributes");
            let (from, to) = (self.root.join(&path), new.join(&path));
            let is_own = self.wanted.iter().any(|wanted| wanted.path == path);
            let is_file = fs::symlink_metadata(&from).is_ok_and(|found| found.is_file());
            // What is behind a link is not in this project, and the same link is in `new`, too.
            let is_real = folder.ancestors().all(|folder| {
                fs::symlink_metadata(self.root.join(folder)).is_ok_and(|found| found.is_dir())
            });
            if !is_own && is_file && is_real {
                fs::create_dir_all(new.join(&folder))?;
                fs::copy(from, to)?;
            }
        }
        Ok(())
    }

    /// Changes the files of the user: all, or none. An error is for the user.
    fn run(mut self) -> Result<(), String> {
        let Err(problem) = self.change_all() else {
            return Ok(());
        };
        let theirs = self.take_back();
        if theirs.is_empty() {
            return Err(format!("{problem}, {NOTHING}"));
        }
        self.stays = true;
        let more = theirs.len().saturating_sub(5);
        let mut names = theirs.into_iter().take(5).collect::<Vec<_>>().join(", ");
        if more > 0 {
            names += &format!(" and {more} more");
        }
        Err(format!(
            "{problem}. ADE put back what it could, but not {names}. What ADE had taken away is in \
             {}",
            self.folder.display()
        ))
    }

    fn change_all(&mut self) -> Result<(), String> {
        let wanted = std::mem::take(&mut self.wanted);
        let done = self
            .change_each(&wanted)
            .and_then(|()| self.still_old(&wanted));
        self.wanted = wanted;
        done
    }

    /// Somebody can have had an old file open, and have written into it after it was taken away.
    fn still_old(&self, all: &[Wanted]) -> Result<(), String> {
        for step in &self.steps {
            let Step::Away(number) = step else { continue };
            let now = fs::symlink_metadata(self.kept(*number)).ok();
            let old = self.old.get(*number).and_then(Option::as_ref);
            if now.as_ref().map(Stamp::of) != old.map(Stamp::of) {
                return Err(all
                    .get(*number)
                    .map_or_else(String::new, |one| changed(&one.path)));
            }
        }
        Ok(())
    }

    fn change_each(&mut self, all: &[Wanted]) -> Result<(), String> {
        // What leaves can be in the way of something new.
        for (number, wanted) in all.iter().enumerate().filter(|(_, wanted)| wanted.is_gone) {
            self.away(number, wanted)?;
            for folder in above(&wanted.path) {
                // Git does not know empty folders.
                if self.inside.starts_with(folder) || !self.without_folder(folder).unwrap_or(false)
                {
                    break;
                }
            }
        }
        for (number, wanted) in all.iter().enumerate().filter(|(_, wanted)| !wanted.is_gone) {
            let was_folder = matches!(self.old.get(number), Some(Some(old)) if old.is_dir());
            if wanted.is_folder && was_folder {
                continue;
            }
            self.away(number, wanted)?;
            let failed = |error| format!("ADE cannot write {}: {error}", shown(&wanted.path));
            let folders: Vec<_> = above(&wanted.path).collect();
            for folder in folders.into_iter().rev() {
                self.with_folder(folder).map_err(failed)?;
            }
            if wanted.is_folder {
                self.with_folder(&wanted.path).map_err(failed)?;
                continue;
            }
            let from = self.new_files().join(&wanted.path);
            if let Some(Some(old)) = self.old.get(number) {
                keep_mode(&from, old).map_err(failed)?;
            }
            let stamp = Stamp::of(&fs::symlink_metadata(&from).map_err(failed)?);
            match without_loss(&from, &self.root.join(&wanted.path)) {
                Ok(()) => {
                    let step = Step::Placed(wanted.path.clone(), stamp);
                    self.steps.push(step);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    return Err(changed(&wanted.path));
                }
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(())
    }

    /// Takes the old file away, if it is still the one that Git saw.
    fn away(&mut self, number: usize, wanted: &Wanted) -> Result<(), String> {
        let Some(Some(old)) = self.old.get(number) else {
            return Ok(());
        };
        let failed = |error| format!("ADE cannot delete {}: {error}", shown(&wanted.path));
        if old.is_dir() {
            if self.inside.starts_with(&wanted.path) {
                return Err(format!(
                    "{} is the folder of this session",
                    shown(&wanted.path)
                ));
            }
            self.without_folder(&wanted.path).map_err(failed)?;
            return Ok(());
        }
        let stamp = Stamp::of(old);
        let (path, kept) = (self.root.join(&wanted.path), self.kept(number));
        match fs::rename(&path, &kept) {
            Ok(()) => self.steps.push(Step::Away(number)),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Err(changed(&wanted.path));
            }
            Err(error) => return Err(failed(error)),
        }
        // Looked at only now, so nobody can save in between.
        let now = fs::symlink_metadata(kept).map_err(failed)?;
        if Stamp::of(&now) == stamp {
            Ok(())
        } else {
            Err(changed(&wanted.path))
        }
    }

    fn kept(&self, number: usize) -> PathBuf {
        self.folder.join("old").join(number.to_string())
    }

    fn with_folder(&mut self, folder: &Path) -> std::io::Result<()> {
        let path = self.root.join(folder);
        match fs::create_dir(&path) {
            Ok(()) => {
                self.steps.push(Step::FolderMade(folder.to_owned()));
                Ok(())
            }
            Err(error) => match fs::symlink_metadata(path) {
                Ok(found) if found.is_dir() => Ok(()),
                _ => Err(error),
            },
        }
    }

    /// Gives `false` when there was none.
    fn without_folder(&mut self, folder: &Path) -> std::io::Result<bool> {
        let path = self.root.join(folder);
        let found = match fs::symlink_metadata(&path) {
            Ok(found) => found,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        fs::remove_dir(path)?;
        let step = Step::FolderGone(folder.to_owned(), found.permissions());
        self.steps.push(step);
        Ok(true)
    }

    /// Takes every step back, the last one first. What somebody else saved in the meantime stays
    /// as it is. Gives the files that are not as they were.
    fn take_back(&mut self) -> Vec<String> {
        let mut theirs = BTreeSet::new();
        while let Some(step) = self.steps.pop() {
            let (path, back) = match step {
                Step::Away(number) => {
                    let Some(Wanted { path, .. }) = self.wanted.get(number) else {
                        continue;
                    };
                    let kept = self.kept(number);
                    let back = without_loss(&kept, &self.root.join(path));
                    if back.is_ok() {
                        let _ = fs::remove_file(kept);
                    }
                    (path.clone(), back)
                }
                Step::Placed(path, stamp) => {
                    let back = self.take_out(&path, &stamp);
                    (path, back)
                }
                // Somebody can have put something in it.
                Step::FolderMade(path) => {
                    let _ = fs::remove_dir(self.root.join(path));
                    continue;
                }
                Step::FolderGone(path, permissions) => {
                    let folder = self.root.join(&path);
                    let back = match fs::create_dir(&folder) {
                        Err(error) if !folder.is_dir() => Err(error),
                        Err(_) => Ok(()),
                        Ok(()) => fs::set_permissions(folder, permissions),
                    };
                    (path, back)
                }
            };
            if let Err(error) = back {
                log(format_args!("cannot put a file back: {error}"));
                theirs.insert(shown(&path));
            }
        }
        theirs.into_iter().collect()
    }

    /// Takes a file out that ADE has put there, if it is still the same one.
    fn take_out(&self, path: &Path, stamp: &Stamp) -> std::io::Result<()> {
        let place = self.root.join(path);
        let out = self.folder.join("out");
        match fs::rename(&place, &out) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        if Stamp::of(&fs::symlink_metadata(&out)?) == *stamp {
            return fs::remove_file(out);
        }
        without_loss(&out, &place)?;
        let _ = fs::remove_file(out);
        Err(Error::other("somebody else has changed it"))
    }
}

/// Git knows only whether a file can be run. Who else can read it stays as it was.
fn keep_mode(new: &Path, old: &Metadata) -> std::io::Result<()> {
    let found = fs::symlink_metadata(new)?;
    if !old.is_file() || !found.is_file() || (found.dev(), found.ino()) == (old.dev(), old.ino()) {
        return Ok(());
    }
    let was = old.mode() & 0o777;
    let mode = match (found.mode() & 0o111 != 0, was & 0o111 != 0) {
        (true, false) => was | (was & 0o444) >> 2,
        (false, true) => was & !0o111,
        _ => was,
    };
    fs::set_permissions(new, Permissions::from_mode(mode))
}

fn changed(path: &Path) -> String {
    format!("{} changed at this moment", shown(path))
}

/// Gives a file another place. What is there already stays, and then this is an error. The file can
/// have its first name, too. As long as it has, no other file gets its number.
fn without_loss(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(error),
        // Some disks don't know a second name for a file.
        Err(_) if fs::symlink_metadata(to).is_ok() => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

/// Git never writes into an old file, it makes a new one. So another name for the same file is
/// enough.
fn same_file(from: &Path, old: &Metadata, to: &Path) -> std::io::Result<()> {
    if old.is_symlink() {
        return symlink(fs::read_link(from)?, to);
    }
    match fs::hard_link(from, to) {
        // Two names can be the same file, and a copy would empty it.
        Err(error) if error.kind() != ErrorKind::AlreadyExists => fs::copy(from, to).map(drop),
        done => done,
    }
}

#[cfg(test)]
mod tests;
