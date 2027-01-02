//! Reads the folder of a session, and never anything outside it.
//!
//! Every part of a path is opened from the folder before it, without following links. So nobody
//! can lead a read to another place, not even by swapping a folder for a link in the middle of it.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{
    AtFlags, Dir, FileType, Mode, OFlags, fstat, mkdirat, openat, renameat, statat, unlinkat,
};
use serde::Serialize;

use crate::describe::{shorten, start_of, visible_line};
use crate::image_header;

/// How many entries of a folder the app gets.
pub const MAX_ENTRIES: usize = 2_000;
/// How many files one message can name.
const MAX_CHOSEN: usize = 20;
const MAX_TEXT: u64 = 1024 * 1024;
/// Git calls a file binary when there is a zero in this much of its start.
const BINARY_START: usize = 8_000;
const ONLY_READ: OFlags = OFlags::RDONLY.union(OFlags::CLOEXEC);

/// The path in the folder that a request asks for. Nothing if it tries to leave the folder, or
/// to look at the files of Git.
pub fn relative(path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(name) if !is_git(name)));
    (inside && !path.as_os_str().as_bytes().contains(&0)).then(|| path.to_owned())
}

/// The path in the folder that an agent means with an address or a full path.
pub fn inside(folder: &str, uri: &str) -> Option<PathBuf> {
    let path = match uri.strip_prefix("file://") {
        Some(path) => PathBuf::from(std::ffi::OsString::from_vec(unescaped(path)?)),
        None => PathBuf::from(uri),
    };
    let path = if path.is_absolute() {
        path.strip_prefix(folder).ok()?.to_owned()
    } else if uri.contains("://") {
        return None;
    } else {
        path
    };
    relative(path.to_str()?).filter(|path| path.file_name().is_some())
}

/// Reads the `%20` of an address.
fn unescaped(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte == b'%' {
            let digits = std::str::from_utf8(rest.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            rest = &rest[2..];
        } else {
            bytes.push(byte);
        }
    }
    Some(bytes)
}

/// Some systems do not tell capital letters apart.
pub fn is_git(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(".git")
}

/// Opens the folder itself. An agent can also change the folders around it, when it works in a
/// part of a copy, so no part of the path may be a link.
#[cfg(target_vendor = "apple")]
fn open_folder(folder: &Path) -> Result<OwnedFd> {
    let flags = ONLY_READ | OFlags::DIRECTORY | OFlags::NOFOLLOW_ANY;
    Ok(openat(rustix::fs::CWD, folder, flags, Mode::empty())?)
}

#[cfg(not(target_vendor = "apple"))]
fn open_folder(folder: &Path) -> Result<OwnedFd> {
    let on_the_way = OFlags::PATH | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut place = openat(rustix::fs::CWD, "/", on_the_way, Mode::empty())?;
    for part in folder.components() {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => {
                place = openat(&place, name, on_the_way, Mode::empty())?;
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
    }
    let flags = ONLY_READ | OFlags::DIRECTORY;
    Ok(openat(&place, ".", flags, Mode::empty())?)
}

/// Opens something in the folder: a file, or also a folder when the path is empty or `want` says
/// so. This never follows a link.
fn open(folder: &Path, path: &Path, want: OFlags) -> Result<OwnedFd> {
    let mut place = open_folder(folder)?;
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(ErrorKind::InvalidInput.into());
        };
        let kind = if parts.peek().is_some() {
            OFlags::DIRECTORY
        } else {
            want
        };
        let next = openat(
            &place,
            name,
            ONLY_READ | OFlags::NOFOLLOW | kind,
            Mode::empty(),
        )?;
        // By name, and also in case the system has other ways to write the same name.
        let about = fstat(&next)?;
        let same = |git: rustix::fs::Stat| (git.st_dev, git.st_ino) == (about.st_dev, about.st_ino);
        if is_git(name) || statat(&place, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok_and(same) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        place = next;
    }
    Ok(place)
}

/// Opens a folder in the folder of a session, so that a program can start in it.
pub fn open_inside(folder: &Path, path: &Path) -> Result<OwnedFd> {
    open(folder, path, OFlags::DIRECTORY)
}

/// Whether a folder above this path is a link. Then what is there is not in this folder.
pub fn is_behind_link(folder: &Path, path: &Path) -> bool {
    let mut above = path.ancestors().skip(1);
    above.any(|part| !part.as_os_str().is_empty() && folder.join(part).is_symlink())
}

/// Opens a regular file.
pub fn open_file(folder: &Path, path: &Path) -> Result<File> {
    // Opening a pipe must not wait for the other end.
    let file = File::from(open(folder, path, OFlags::NONBLOCK | OFlags::NOCTTY)?);
    if !file.metadata()?.is_file() {
        return Err(Error::other("this is not a file"));
    }
    Ok(file)
}

/// Writes a file, and makes the folders for it. A file that is there is replaced and not changed,
/// because other places can have the same one.
pub fn write_inside(folder: &Path, path: &Path, text: &[u8]) -> Result<()> {
    let name = path.file_name().filter(|name| !is_git(name));
    let name = name.ok_or(ErrorKind::InvalidInput)?;
    let mut made = PathBuf::new();
    for part in path.parent().into_iter().flat_map(Path::components) {
        let place = open_inside(folder, &made)?;
        let Component::Normal(part) = part else {
            return Err(ErrorKind::InvalidInput.into());
        };
        match mkdirat(&place, part, Mode::from_raw_mode(0o777)) {
            Ok(()) => {}
            Err(error) if error == rustix::io::Errno::EXIST => {}
            Err(error) => return Err(error.into()),
        }
        made.push(part);
    }
    let place = open_inside(folder, &made)?;
    let mut mode = Mode::from_raw_mode(0o666);
    if let Ok(before) = statat(&place, name, AtFlags::SYMLINK_NOFOLLOW) {
        match FileType::from_raw_mode(before.st_mode) {
            FileType::RegularFile => mode = Mode::from_raw_mode(before.st_mode & 0o777),
            FileType::Symlink => {}
            _ => return Err(Error::other("something else has this name")),
        }
    }
    let other = format!(".ade-{}", crate::random_id());
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file = File::from(openat(&place, &other, flags, mode)?);
    let written = file
        .write_all(text)
        .and_then(|()| Ok(renameat(&place, &other, &place, name)?));
    if written.is_err() {
        let _ = unlinkat(&place, &other, AtFlags::empty());
    }
    written
}

/// Checks the files that the user chose for a message. An error is for the user to read.
pub fn check_chosen(folder: &Path, paths: &[String]) -> std::result::Result<(), String> {
    if paths.len() > MAX_CHOSEN {
        return Err(format!("choose at most {MAX_CHOSEN} files for one message"));
    }
    for path in paths {
        let opened = match relative(path) {
            Some(path) if path.file_name().is_some() => open_file(folder, &path),
            _ => Err(ErrorKind::InvalidInput.into()),
        };
        if opened.is_err() {
            let path = shorten(visible_line(path).into_owned(), 200);
            return Err(format!(
                "ADE cannot open the file \"{path}\" in this session"
            ));
        }
    }
    Ok(())
}

/// The content of a file, if it is not larger than this.
pub fn read_whole(folder: &Path, path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = open_file(folder, path).ok()?;
    if file.metadata().ok()?.len() > max {
        return None;
    }
    let mut content = Vec::new();
    // It may have grown since.
    file.take(max).read_to_end(&mut content).ok()?;
    Some(content)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    File,
    Link,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    bytes: u64,
}

/// What is in one folder, and how many entries were left out.
#[derive(Debug, Serialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub more: usize,
}

/// Lists a folder: first folders, then the rest, by name.
pub fn list(folder: &Path, path: &Path, max: usize) -> Result<Listing> {
    let place = open(folder, path, OFlags::DIRECTORY)?;
    let mut found = Vec::new();
    for entry in Dir::read_from(&place)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == "." || name == ".." || is_git(name) {
            continue;
        }
        let kind = match entry.file_type() {
            FileType::Unknown => match statat(&place, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(about) => FileType::from_raw_mode(about.st_mode),
                Err(_) => continue,
            },
            kind => kind,
        };
        let kind = match kind {
            FileType::Directory => Kind::Folder,
            FileType::Symlink => Kind::Link,
            _ => Kind::File,
        };
        found.push((kind != Kind::Folder, name.to_owned(), kind));
    }
    found.sort_by_cached_key(|(after, name, _)| (*after, name.to_ascii_lowercase(), name.clone()));
    let more = found.len().saturating_sub(max);
    found.truncate(max);
    let entries = found.into_iter().map(|(_, name, kind)| Entry {
        bytes: match kind {
            Kind::File => size(place.as_fd(), &name),
            Kind::Folder | Kind::Link => 0,
        },
        name: name.to_string_lossy().into_owned(),
        kind,
    });
    Ok(Listing {
        entries: entries.collect(),
        more,
    })
}

fn size(place: rustix::fd::BorrowedFd<'_>, name: &OsStr) -> u64 {
    let about = statat(place, name, AtFlags::SYMLINK_NOFOLLOW);
    about.map_or(0, |about| u64::try_from(about.st_size).unwrap_or(0))
}

/// A file for the app to show.
pub struct Shown {
    pub text: String,
    pub bytes: u64,
    /// There is more text in the file.
    pub cut: bool,
    pub binary: bool,
    /// All of the file, when it is an image that is not too large.
    pub image: Option<Vec<u8>>,
}

pub fn read(folder: &Path, path: &Path, max_image: u64) -> Result<Shown> {
    let mut file = open_file(folder, path)?;
    let bytes = file.metadata()?.len();
    let mut content = Vec::new();
    (&mut file).take(MAX_TEXT).read_to_end(&mut content)?;
    let mut shown = Shown {
        text: String::new(),
        bytes,
        cut: false,
        binary: content[..content.len().min(BINARY_START)].contains(&0),
        image: None,
    };
    if image_header::kind(&content).is_some() {
        shown.binary = true;
        if bytes <= max_image {
            file.seek(SeekFrom::Start(0))?;
            content.clear();
            file.take(max_image).read_to_end(&mut content)?;
            shown.image = Some(content);
        }
    } else if !shown.binary {
        shown.cut = bytes > content.len() as u64;
        // A cut in the middle of a character must not look like a broken one.
        let whole = match std::str::from_utf8(&content) {
            Err(error) if shown.cut && error.error_len().is_none() => error.valid_up_to(),
            _ => content.len(),
        };
        let text = String::from_utf8_lossy(&content[..whole]);
        shown.text = start_of(&text, MAX_TEXT as usize).to_owned();
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_should_stay_inside() {
        for bad in [
            "..",
            "a/../..",
            "/etc/passwd",
            ".git",
            "a/.GIT/config",
            "./a",
            "a\0b",
        ] {
            assert_eq!(relative(bad), None, "{bad}");
        }
        assert_eq!(relative("src/a b.ts"), Some("src/a b.ts".into()));
        assert_eq!(relative(""), Some("".into()));

        let path = |uri| inside("/p/x", uri);
        assert_eq!(path("file:///p/x/a%20b.png"), Some("a b.png".into()));
        assert_eq!(path("/p/x/c.png"), Some("c.png".into()));
        assert_eq!(path("c.png"), Some("c.png".into()));
        for bad in [
            "/p/xy/c.png",
            "/p/x/../c.png",
            "file:///p/x/%2e%2e/c.png",
            "file://host/p/x/c.png",
            "https://example.com/c.png",
            "file:///p/x/%",
            "/p/x",
            "",
        ] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    /// Swaps a folder for a link to another place, again and again, while it is read.
    #[test]
    fn a_swapped_folder_should_never_lead_outside() {
        let place = tempfile::tempdir().unwrap();
        let top = place.path().canonicalize().unwrap();
        let folder = top.join("session");
        std::fs::create_dir_all(folder.join("real")).unwrap();
        std::fs::create_dir(top.join("outside")).unwrap();
        std::fs::write(folder.join("real/a.txt"), "inside").unwrap();
        std::fs::write(top.join("outside/a.txt"), "secret").unwrap();
        std::os::unix::fs::symlink("../outside", folder.join("link")).unwrap();
        let (real, link, used) = (
            folder.join("real"),
            folder.join("link"),
            folder.join("used"),
        );
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            // It goes on until the reader has seen enough, because a busy computer can keep the
            // reader away for all of a fixed number of swaps.
            let swapping = scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    for (from, back) in [(&real, &real), (&link, &link)] {
                        std::fs::rename(from, &used).unwrap();
                        std::fs::rename(&used, back).unwrap();
                    }
                }
            });
            let (mut seen, mut looked) = (0, 0);
            while (seen < 20 || looked < 5_000) && !swapping.is_finished() {
                looked += 1;
                if let Ok(shown) = read(&folder, Path::new("used/a.txt"), 0) {
                    assert_eq!(shown.text, "inside");
                    seen += 1;
                }
                if let Ok(listing) = list(&folder, Path::new("used"), 10) {
                    assert_eq!(listing.entries.len(), 1);
                }
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(seen >= 20);
        });
        // The same for a folder on the way to the session.
        std::fs::rename(&folder, top.join("moved")).unwrap();
        std::os::unix::fs::symlink(top.join("moved"), &folder).unwrap();
        assert!(read(&folder, Path::new("real/a.txt"), 0).is_err());
        assert!(list(&folder, Path::new("real"), 10).is_err());
    }
}
