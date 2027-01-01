//! Backups in a Git repository of the user. `git` reaches it, with the keys and settings that the
//! user has for it. Nothing is checked out, and nothing is ever forced.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::file::is_name;
use crate::git::{Git, Problem};
use crate::store::now_ms;

/// For all of it. A slow line needs a while.
const TIME: Duration = Duration::from_secs(120);
/// At the end, the server has to stop. So nothing waits for this.
const FOLDER: &str = "backup.git";
/// What is read at once. One backup is smaller, and many computers have small ones.
const MAX_READ: usize = 48 * 1024 * 1024;
const MAX_FILES: usize = 16;
/// How much a host may send. One commit can have many files that are not backups.
const MAX_FETCH: u64 = 1024 * 1024 * 1024;
const LOOK: Duration = Duration::from_millis(250);
const MAX_LIST: usize = 16 * 1024 * 1024;
const MAX_ADDRESS: usize = 1_000;

/// Where a repository is.
#[derive(Debug, PartialEq, Eq)]
pub enum Address {
    /// On this computer. Somebody else can have changed its settings, so Git runs in it with care.
    Folder(PathBuf),
    /// As `git` takes it.
    Remote(String),
}

const WRONG: &str = "An address looks like git@example.com:me/backups.git, https://example.com/me/backups.git \
                     or /Volumes/Stick/backups.git";

impl Address {
    /// The error is for the user to read.
    pub fn read(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let wrong = || WRONG.to_owned();
        if text.is_empty() || text.len() > MAX_ADDRESS || text.chars().any(char::is_control) {
            return Err(wrong());
        }
        if let Some(rest) = text.strip_prefix("~/") {
            let home = std::env::home_dir().ok_or_else(wrong)?;
            return Ok(Self::Folder(home.join(rest)));
        }
        if text.starts_with('/') {
            return Ok(Self::Folder(text.into()));
        }
        if !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(wrong());
        }
        let secret = "Take the name and the password out of the address. ADE would have to keep them, and \
                      everyone who can read its database could read them. `git` can keep them for you";
        let is_host = |host: &str| {
            let fits = |byte: u8| byte.is_ascii_alphanumeric() || b".-_:[]".contains(&byte);
            !host.is_empty() && !host.starts_with('-') && host.bytes().all(fits)
        };
        if let Some(rest) = text.strip_prefix("https://") {
            let (host, path) = rest.split_once('/').ok_or_else(wrong)?;
            if host.contains('@') || path.contains(['?', '#']) {
                return Err(secret.to_owned());
            }
            return match is_host(host) && !path.is_empty() {
                true => Ok(Self::Remote(text.to_owned())),
                false => Err(wrong()),
            };
        }
        let (place, path) = match text.strip_prefix("ssh://") {
            Some(rest) => rest.split_once('/').ok_or_else(wrong)?,
            // Git takes what has two colons as the name of a program.
            None if text.contains("::") || text.contains("://") => return Err(wrong()),
            None => text.split_once(':').ok_or_else(wrong)?,
        };
        let (user, host) = place.split_once('@').unwrap_or(("git", place));
        // With `me:secret@example.com:backups.git`, Git would ask the host `me`.
        if user.contains(':') || path.contains('@') {
            return Err(secret.to_owned());
        }
        let is_right = is_host(user) && is_host(host) && !path.is_empty() && !path.starts_with('-');
        match is_right {
            true => Ok(Self::Remote(text.to_owned())),
            false => Err(wrong()),
        }
    }
}

impl Address {
    /// What is kept of it. Of a folder it is the real place, so that nobody can lead it somewhere
    /// else later with a link on its way.
    pub fn place(&self) -> String {
        match self {
            Self::Remote(address) => address.clone(),
            Self::Folder(folder) => {
                let above = folder.parent().and_then(|above| above.canonicalize().ok());
                let real = above.zip(folder.file_name());
                let real = real.map_or_else(|| folder.clone(), |(above, name)| above.join(name));
                real.to_string_lossy().into_owned()
            }
        }
    }
}

fn words(problem: Problem) -> String {
    match problem {
        Problem::Failed(reason) => format!("Git says: {reason}"),
        other => other.to_string(),
    }
}

/// The own folder of this, which goes away again.
struct Temporary(PathBuf);

impl Temporary {
    fn new(data: &Path) -> Self {
        let folder = Self(data.join(FOLDER));
        // Left behind by a server that ended in the middle.
        folder.clear();
        folder
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The last commit of a repository, and where Git can work with it.
struct Last {
    git: Git,
    /// Such as `refs/heads/main`.
    branch: String,
    /// Nothing while the repository is empty.
    commit: Option<String>,
    _folder: Option<Temporary>,
}

impl Last {
    async fn of(data: &Path, address: &Address, whole: bool) -> Result<Self, String> {
        match address {
            Address::Folder(folder) => Self::here(folder).await,
            Address::Remote(url) => Self::there(data, url, whole).await,
        }
        .map_err(words)
    }

    async fn here(folder: &Path) -> Result<Self, Problem> {
        if !folder.is_dir() {
            return Err(Problem::Failed("this folder is not there".to_owned()));
        }
        let git = Git::new(folder, TIME).await?;
        let branch = git.line(["symbolic-ref", "--quiet", "HEAD"]).await?;
        let commit = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
        Ok(Self {
            commit: git.line(commit).await.ok(),
            git,
            branch,
            _folder: None,
        })
    }

    /// `whole`: with the content of the files, and not only their names.
    async fn there(data: &Path, url: &str, whole: bool) -> Result<Self, Problem> {
        let folder = Temporary::new(data);
        let init = ["init", "--quiet", "--bare", "--template=", FOLDER];
        Git::new(data, TIME).await?.answer(init).await?;
        let mut git = Git::new(&folder.0, TIME).await?;
        git.allow_network();
        // Another place would get a backup that is not for it, and its answer would count.
        git.set("http.followRedirects", "false");
        let heads = ["ls-remote", "--symref", "--", url, "HEAD"];
        let found = git.line(heads).await?;
        let branch = found.lines().find_map(|line| {
            let name = line.strip_prefix("ref: ")?.split('\t').next()?;
            name.starts_with("refs/heads/").then(|| name.to_owned())
        });
        let mut last = Self {
            branch: branch
                .clone()
                .unwrap_or_else(|| "refs/heads/main".to_owned()),
            commit: None,
            git,
            _folder: Some(folder),
        };
        let from = match branch {
            Some(branch) => branch,
            // Empty, or its main branch is not there. Another one with the usual name can be.
            None if !last.says(url, &last.branch).await? => return Ok(last),
            None => last.branch.clone(),
        };
        let to = format!("+{from}:refs/ade/last");
        let mut fetch = vec!["fetch", "--quiet", "--depth=1", "--no-tags"];
        if !whole {
            fetch.push("--filter=blob:none");
        }
        fetch.extend(["--", url, &to]);
        last.fetch(fetch).await?;
        let commit = ["rev-parse", "--verify", "refs/ade/last^{commit}"];
        last.commit = Some(last.git.line(commit).await?);
        Ok(last)
    }

    async fn says(&self, url: &str, branch: &str) -> Result<bool, Problem> {
        let heads = ["ls-remote", "--", url, branch];
        Ok(!self.git.answer(heads).await?.is_empty())
    }

    /// Ends when it gets too much.
    async fn fetch(&self, args: Vec<&str>) -> Result<(), Problem> {
        let fetch = self.git.answer(args);
        tokio::pin!(fetch);
        loop {
            tokio::select! {
                done = &mut fetch => return done.map(drop),
                () = tokio::time::sleep(LOOK) => {}
            }
            let folder = self._folder.as_ref().map(|folder| folder.0.clone());
            let size = tokio::task::spawn_blocking(move || folder.map_or(0, |one| size_of(&one)));
            if size.await.unwrap_or(0) > MAX_FETCH {
                let problem = "this repository has more than 1 GB in its last commit";
                return Err(Problem::Failed(problem.to_owned()));
            }
        }
    }

    /// The files at the top, as `git mktree` reads them.
    async fn files(&self) -> Result<Vec<Vec<u8>>, Problem> {
        let Some(commit) = &self.commit else {
            return Ok(Vec::new());
        };
        let list = self.git.ask(["ls-tree", "-z", commit], None, MAX_LIST);
        let list = list.await?;
        let files = list.split(|&byte| byte == 0).filter(|one| !one.is_empty());
        Ok(files.map(<[u8]>::to_vec).collect())
    }

    /// A new commit on top of the last one, with this file, and the name that the file got.
    async fn add(&mut self, name: &str, file: &[u8]) -> Result<(String, String), Problem> {
        self.git.commit_at(now_ms());
        for who in ["user", "author", "committer"] {
            self.git.set(&format!("{who}.name"), "ADE");
            self.git.set(&format!("{who}.email"), "ade@localhost");
        }
        let line = |answer: Vec<u8>| String::from_utf8_lossy(&answer).trim().to_owned();
        let write = ["hash-object", "-w", "--stdin"];
        let blob = line(self.git.ask(write, Some(file), 100).await?);
        let mut files = self.files().await?;
        files.retain(|one| name_in(one) != Some(name.as_bytes()));
        files.push(format!("100644 blob {blob}\t{name}").into_bytes());
        let files: Vec<u8> = files
            .into_iter()
            .flat_map(|one| [one, vec![0]].concat())
            .collect();
        // The others were not fetched. The repository has them.
        let make = ["mktree", "-z", "--missing"];
        let tree = line(self.git.ask(make, Some(&files), 100).await?);
        let mut commit = vec!["commit-tree", "-m", "Save a backup", &tree];
        if let Some(last) = &self.commit {
            commit.extend(["-p", last]);
        }
        Ok((self.git.line(commit).await?, blob))
    }
}

/// Everything in a folder, in bytes.
fn size_of(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = entries.map(|entry| match entry.metadata() {
        Ok(about) if about.is_dir() => size_of(&entry.path()),
        Ok(about) => about.len(),
        Err(_) => 0,
    });
    sizes.sum()
}

/// Says why ADE must not write into a repository on this computer. Its files can be links, and then
/// Git would change something outside of it.
async fn check_folder(git: &Git, folder: &Path) -> Result<(), String> {
    let is_bare = git.line(["rev-parse", "--is-bare-repository"]);
    if is_bare.await.map_err(words)? != "true" {
        return Err(
            "This repository has files that somebody works with. Make one only for backups, with \
                    git init --bare"
                .to_owned(),
        );
    }
    let real = git.line(["rev-parse", "--absolute-git-dir"]);
    let real = PathBuf::from(real.await.map_err(words)?);
    // Without a / at its end, which would follow a link.
    let folder: PathBuf = folder.components().collect();
    let is_plain = tokio::task::spawn_blocking(move || {
        // Neither the folder nor one above it is a link.
        let same = folder == real && folder.canonicalize().is_ok_and(|folder| folder == real);
        same && !folder.join("commondir").exists() && has_no_links(&folder, &folder.join("objects"))
    });
    match is_plain.await {
        Ok(true) => Ok(()),
        _ => Err(
            "Parts of this repository are somewhere else, so ADE doesn't write into it. Make one \
                  only for backups, with git init --bare"
                .to_owned(),
        ),
    }
}

fn has_no_links(folder: &Path, objects: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.into_iter().all(|entry| {
        let Ok((about, entry)) = entry.and_then(|entry| Ok((entry.metadata()?, entry))) else {
            return false;
        };
        if about.is_dir() {
            // Git never changes an object that is there.
            return folder == objects || has_no_links(&entry.path(), objects);
        }
        about.is_file() && about.nlink() == 1
    })
}

/// The name in a line of `git ls-tree`.
fn name_in(line: &[u8]) -> Option<&[u8]> {
    let end = line.iter().position(|&byte| byte == b'\t')?;
    Some(&line[end + 1..])
}

/// Puts a file into the repository, on top of what is there. The answer is the name that Git gave it.
pub async fn put(
    data: &Path,
    address: &Address,
    name: &str,
    file: &[u8],
) -> Result<String, String> {
    let mut last = Last::of(data, address, false).await?;
    let url = match address {
        Address::Folder(folder) => {
            check_folder(&last.git, folder).await?;
            None
        }
        Address::Remote(url) => Some(url),
    };
    let (new, blob) = last.add(name, file).await.map_err(words)?;
    let to = format!("{new}:{}", last.branch);
    let old = last.commit.clone().unwrap_or_default();
    let save = match url {
        None => vec!["update-ref", &last.branch, &new, &old],
        Some(url) => vec![
            "push",
            "--quiet",
            // The content of the last backup is not here, so Git can't use it to send less.
            "--no-thin",
            "--no-verify",
            "--no-signed",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            url,
            &to,
        ],
    };
    last.git.answer(save).await.map_err(words)?;
    Ok(blob)
}

/// Whether the last commit still has the file that `put` gave this name.
pub async fn has(data: &Path, address: &Address, name: &str, blob: &str) -> Result<bool, String> {
    let last = Last::of(data, address, false).await?;
    let line = format!("100644 blob {blob}\t{name}");
    let files = last.files().await.map_err(words)?;
    Ok(files.iter().any(|one| one == line.as_bytes()))
}

/// The backups that are in the last commit, small ones first, and how many more there are.
pub async fn get(
    data: &Path,
    address: &Address,
) -> Result<(Vec<(String, Vec<u8>)>, usize), String> {
    let last = Last::of(data, address, true).await?;
    let files = last.files().await.map_err(words)?;
    let backups = files.iter().filter_map(|line| {
        let line = std::str::from_utf8(line).ok()?;
        let (about, name) = line.split_once('\t')?;
        let [_, "blob", id] = about.split(' ').collect::<Vec<_>>()[..] else {
            return None;
        };
        is_name(name).then_some((id, name))
    });
    let backups: Vec<_> = backups.collect();
    if backups.is_empty() {
        return Err("There is no backup in this repository".to_owned());
    }
    let sizes = ["cat-file", "--batch-check=%(objectsize)"];
    let ids: String = backups.iter().map(|(id, _)| format!("{id}\n")).collect();
    let sizes = last.git.ask(sizes, Some(ids.as_bytes()), MAX_LIST);
    let sizes = String::from_utf8(sizes.await.map_err(words)?).unwrap_or_default();
    let sizes = sizes.lines().map(|size| size.parse().unwrap_or(usize::MAX));
    let mut backups: Vec<_> = sizes.zip(&backups).collect();
    backups.sort_by_key(|(size, _)| *size);
    let all = backups.len();
    let mut room = MAX_READ;
    let mut found = Vec::new();
    for (size, (id, name)) in backups.into_iter().take(MAX_FILES) {
        let Some(left) = room.checked_sub(size) else {
            break;
        };
        room = left;
        let read = last.git.ask(["cat-file", "blob", id], None, MAX_READ);
        found.push(((*name).to_owned(), read.await.map_err(words)?));
    }
    let more = all - found.len();
    Ok((found, more))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_should_be_one_that_git_can_reach_without_a_program_or_a_password() {
        for text in [
            "https://example.com/me/backups.git",
            "ssh://git@example.com:2222/me/backups.git",
            "git@example.com:me/backups.git",
            "homelab:backups.git",
        ] {
            assert_eq!(Address::read(text), Ok(Address::Remote(text.to_owned())));
        }
        let folder = Address::Folder("/Volumes/My stick/backups.git".into());
        assert_eq!(Address::read(" /Volumes/My stick/backups.git "), Ok(folder));
        for text in [
            "",
            "backups",
            "-oProxyCommand=x:backups",
            "git@-oProxyCommand=x:backups",
            "ssh://-oProxyCommand=x/backups",
            "git@example.com:-x",
            "ext::sh -c x",
            "ext::x",
            "file:///tmp/backups.git",
            "http://example.com/backups.git",
            "https://example.com",
            "https://example.com/a b",
            "https://example.com/a\nb",
            "--upload-pack=x",
        ] {
            assert!(Address::read(text).is_err(), "{text}");
        }
        for text in [
            "https://me:secret@example.com/backups.git",
            "https://secret@example.com/backups.git",
            "https://example.com/backups.git?token=secret",
            "ssh://me:secret@example.com/backups.git",
            "me:secret@example.com:backups.git",
        ] {
            let problem = Address::read(text).unwrap_err();
            assert!(problem.contains("password"), "{text}");
            assert!(!problem.contains("secret@"), "{problem}");
        }
    }
}
