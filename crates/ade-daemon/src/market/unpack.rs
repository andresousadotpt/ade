//! Unpacks what was downloaded. Everything in an archive is a wish of a stranger: a file that wants
//! to be anywhere else than in the folder ends the work.

use std::cell::Cell;
use std::collections::HashSet;
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use tar::EntryType;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use super::install::Problem;
use super::read::Format;
use crate::describe::{shorten, visible_line};

const MAX_FILES: usize = 50_000;
const MAX_SIZE: u64 = 6 * 1024 * 1024 * 1024;
const MAX_LINK: u64 = 4_096;
/// Everything that comes out of an archive, with what is skipped.
const MAX_ALL: u64 = MAX_SIZE + 512 * 1024 * 1024;
/// What stands between two files of a tar, such as a long name. It is read into memory.
const MAX_BETWEEN: u64 = 1024 * 1024;
/// The list of names of a zip, which is read into memory too.
const MAX_NAMES: u64 = 16 * 1024 * 1024;
/// How often the room on the disk is looked at.
const LOOK: u64 = 64 * 1024 * 1024;

/// The words are for the user.
fn wrong(words: impl Into<String>) -> Problem {
    Problem::Unpack(words.into())
}

fn broken(error: &std::io::Error) -> Problem {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Problem::Room,
        // It can have a name from the archive in it.
        _ => wrong(format!(
            "The archive can't be read: {}",
            shorten(visible_line(&error.to_string()).into_owned(), 200)
        )),
    }
}

/// What may still come out of an archive.
struct Left {
    stop: CancellationToken,
    all: Cell<u64>,
    /// Until somebody allows more.
    now: Cell<u64>,
    is_over: Cell<bool>,
}

/// Counts everything that is read, also what nobody asked for.
struct Counted<R> {
    from: R,
    left: Rc<Left>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let Left {
            stop,
            all,
            now,
            is_over,
        } = &*self.left;
        if stop.is_cancelled() {
            return Err(std::io::Error::other("stopped"));
        }
        if !buffer.is_empty() && all.get().min(now.get()) == 0 {
            is_over.set(true);
            return Err(std::io::Error::other("too much"));
        }
        let most = usize::try_from(all.get().min(now.get())).unwrap_or(usize::MAX);
        let most = most.min(buffer.len());
        let count = self.from.read(&mut buffer[..most])?;
        all.set(all.get() - count as u64);
        now.set(now.get() - count as u64);
        Ok(count)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.from.seek(to)
    }
}

/// Unpacks `from` into the empty folder `root`, and makes sure that `command` can start from there.
pub fn unpack(
    from: &Path,
    format: Format,
    root: &Path,
    command: &str,
    stop: &CancellationToken,
) -> Result<(), Problem> {
    let left = Rc::new(Left {
        stop: stop.clone(),
        all: Cell::new(MAX_ALL),
        now: Cell::new(MAX_ALL),
        is_over: Cell::new(false),
    });
    let mut out = Out {
        root,
        stop,
        left: Rc::clone(&left),
        folders: HashSet::new(),
        files: 0,
        size: 0,
        looked: 0,
    };
    let file = File::open(from).map_err(|error| broken(&error))?;
    let done = match format {
        Format::TarGz => out.tar(flate2::read::MultiGzDecoder::new(BufReader::new(file))),
        Format::TarBz2 => out.tar(bzip2::read::MultiBzDecoder::new(BufReader::new(file))),
        Format::Zip => out.zip(file),
        Format::Bare => out.file(Path::new(command), true, &mut BufReader::new(file)),
    };
    done.map_err(|problem| match problem {
        _ if stop.is_cancelled() => Problem::Stopped,
        _ if left.is_over.get() => wrong("The archive has more in it than ADE unpacks"),
        problem => problem,
    })?;
    let missing = || wrong("The program that the entry names is not in the archive");
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|_| missing());
    // It can be a link, but only to a file in here.
    let program = real(&root.join(command))?;
    let is_file = std::fs::metadata(&program).is_ok_and(|about| about.is_file());
    if !is_file || !program.starts_with(real(root)?) {
        return Err(missing());
    }
    std::fs::set_permissions(&program, Permissions::from_mode(0o755))
        .map_err(|error| broken(&error))
}

struct Out<'a> {
    root: &'a Path,
    stop: &'a CancellationToken,
    left: Rc<Left>,
    /// The folders that are surely folders, and no links. Nothing takes one away.
    folders: HashSet<PathBuf>,
    files: usize,
    size: u64,
    looked: u64,
}

impl Out<'_> {
    fn tar(&mut self, from: impl Read) -> Result<(), Problem> {
        let left = Rc::clone(&self.left);
        let mut archive = tar::Archive::new(Counted {
            from,
            left: Rc::clone(&left),
        });
        let mut entries = archive.entries().map_err(|error| broken(&error))?;
        loop {
            left.now.set(MAX_BETWEEN);
            let Some(entry) = entries.next() else {
                return Ok(());
            };
            left.now.set(MAX_ALL);
            let mut entry = entry.map_err(|error| broken(&error))?;
            self.tar_entry(&mut entry)?;
            // What nobody wanted is read here, where much may come.
            let rest = std::io::copy(&mut entry, &mut std::io::sink());
            rest.map_err(|error| broken(&error))?;
        }
    }

    fn tar_entry(&mut self, mut entry: &mut tar::Entry<impl Read>) -> Result<(), Problem> {
        let kind = entry.header().entry_type();
        let path = entry.path().map_err(|error| broken(&error))?;
        let path = inside(&path)?;
        let Some(path) = path.filter(|_| kind != EntryType::XGlobalHeader) else {
            return self.count();
        };
        let target = entry.link_name().map_err(|error| broken(&error))?;
        let target = target.map(std::borrow::Cow::into_owned).unwrap_or_default();
        match kind {
            EntryType::Directory => self.entry_folder(&path)?,
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => {
                let runs = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                self.file(&path, runs, &mut entry)?;
            }
            EntryType::Symlink => self.link(&path, &target)?,
            EntryType::Link => self.same_file(&path, &target)?,
            _ => return Err(wrong("The archive has something that is no file in it")),
        }
        Ok(())
    }

    fn zip(&mut self, from: File) -> Result<(), Problem> {
        let strange = |error: zip::result::ZipError| match error {
            zip::result::ZipError::Io(error) => broken(&error),
            error => broken(&std::io::Error::other(error)),
        };
        let left = Rc::clone(&self.left);
        left.now.set(MAX_NAMES);
        let mut archive = ZipArchive::new(Counted {
            from: BufReader::new(from),
            left: Rc::clone(&left),
        })
        .map_err(strange)?;
        // What is packed is smaller than what comes out, which `file` counts.
        left.now.set(MAX_ALL);
        for number in 0..archive.len() {
            let mut entry = archive.by_index(number).map_err(strange)?;
            let name = entry.name().map_err(strange)?;
            let Some(path) = inside(Path::new(name.as_ref()))? else {
                self.count()?;
                continue;
            };
            if entry.is_dir() {
                self.entry_folder(&path)?;
            } else if entry.is_symlink() {
                let mut target = String::new();
                let read = (&mut entry).take(MAX_LINK).read_to_string(&mut target);
                read.map_err(|error| broken(&error))?;
                self.link(&path, Path::new(&target))?;
            } else {
                let runs = entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
                self.file(&path, runs, &mut entry)?;
            }
        }
        Ok(())
    }

    fn count(&mut self) -> Result<(), Problem> {
        if self.stop.is_cancelled() {
            return Err(Problem::Stopped);
        }
        self.files += 1;
        if self.files > MAX_FILES {
            return Err(wrong(format!(
                "The archive has more than {MAX_FILES} files"
            )));
        }
        Ok(())
    }

    fn entry_folder(&mut self, path: &Path) -> Result<(), Problem> {
        self.count()?;
        self.folder(path)
    }

    /// Makes a folder with all above it. Something else in its place ends the work, above all a
    /// link. The disk is asked, because names with other capitals can be the same there.
    fn folder(&mut self, path: &Path) -> Result<(), Problem> {
        let mut now = PathBuf::new();
        for part in path {
            now.push(part);
            if self.folders.contains(&now) {
                continue;
            }
            let there = self.root.join(&now);
            match std::fs::symlink_metadata(&there) {
                Ok(about) if about.is_dir() => {}
                Ok(_) => return Err(wrong("A file of the archive wants to go through a link")),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    self.count()?;
                    let made = DirBuilder::new().mode(0o755).create(&there);
                    made.map_err(|error| broken(&error))?;
                }
                Err(error) => return Err(broken(&error)),
            }
            self.folders.insert(now.clone());
        }
        Ok(())
    }

    /// Where something new goes. An earlier one with the same name makes room, unless it is a
    /// folder.
    fn place(&mut self, path: &Path) -> Result<PathBuf, Problem> {
        self.count()?;
        self.folder(path.parent().unwrap_or(Path::new("")))?;
        let there = self.root.join(path);
        match std::fs::symlink_metadata(&there) {
            Ok(about) if about.is_dir() => Err(wrong("The archive has two things with one name")),
            Ok(_) => {
                std::fs::remove_file(&there).map_err(|error| broken(&error))?;
                Ok(there)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(there),
            Err(error) => Err(broken(&error)),
        }
    }

    fn file(&mut self, path: &Path, runs: bool, from: &mut impl Read) -> Result<(), Problem> {
        let there = self.place(path)?;
        let mode = if runs { 0o755 } else { 0o644 };
        // `create_new` follows no link.
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(mode);
        let file = options.open(&there);
        let mut file = file.map_err(|error| broken(&error))?;
        let mut buffer = vec![0; 128 * 1024];
        loop {
            if self.stop.is_cancelled() {
                return Err(Problem::Stopped);
            }
            let count = match from.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(broken(&error)),
            };
            self.size += count as u64;
            if self.size > MAX_SIZE {
                return Err(wrong("The archive has more than 6 GB in it"));
            }
            if self.size - self.looked > LOOK {
                self.looked = self.size;
                super::install::check_room(self.root, LOOK)?;
            }
            file.write_all(&buffer[..count])
                .map_err(|error| broken(&error))?;
        }
    }

    fn link(&mut self, path: &Path, target: &Path) -> Result<(), Problem> {
        if !stays(path, target) {
            return Err(wrong("A link of the archive leads out of its folder"));
        }
        let there = self.place(path)?;
        symlink(target, there).map_err(|error| broken(&error))
    }

    /// A second name for a file that is there already.
    fn same_file(&mut self, path: &Path, target: &Path) -> Result<(), Problem> {
        let out = || wrong("A link of the archive leads out of its folder");
        let target = inside(target)?.ok_or_else(out)?;
        self.folder(target.parent().unwrap_or(Path::new("")))?;
        let from = self.root.join(&target);
        let about = std::fs::symlink_metadata(&from).map_err(|_| out())?;
        if !about.is_file() {
            return Err(out());
        }
        if target == path {
            return Ok(());
        }
        let there = self.place(path)?;
        std::fs::hard_link(from, there).map_err(|error| broken(&error))
    }
}

/// A path that stays in the folder. Nothing for the folder itself.
fn inside(path: &Path) -> Result<Option<PathBuf>, Problem> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            _ => return Err(wrong("A file of the archive wants to go out of its folder")),
        }
    }
    Ok((!clean.as_os_str().is_empty()).then_some(clean))
}

/// Whether a link stays in the folder. `..` may only stand at the start: after a name, it would
/// depend on where that one leads.
fn stays(path: &Path, target: &Path) -> bool {
    let mut depth = path.components().count().saturating_sub(1);
    let mut is_down = false;
    for part in target.components() {
        match part {
            Component::Normal(_) => is_down = true,
            Component::CurDir => {}
            Component::ParentDir if !is_down && depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    !target.as_os_str().is_empty()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;

    /// Writes names into a tar as they are, also bad ones.
    struct Tar(tar::Builder<Vec<u8>>);

    impl Tar {
        fn new() -> Self {
            Self(tar::Builder::new(Vec::new()))
        }

        fn add(mut self, kind: EntryType, name: &str, target: &str, body: &[u8]) -> Self {
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
            header.set_entry_type(kind);
            // Anybody may write it, and it runs as its owner.
            header.set_mode(0o6777);
            header.set_size(body.len() as u64);
            header.set_cksum();
            self.0.append(&header, body).unwrap();
            self
        }

        fn file(self, name: &str) -> Self {
            self.add(EntryType::Regular, name, "", b"text")
        }

        fn link(self, name: &str, target: &str) -> Self {
            self.add(EntryType::Symlink, name, target, b"")
        }

        fn same(self, name: &str, target: &str) -> Self {
            self.add(EntryType::Link, name, target, b"")
        }

        fn unpack(self) -> (tempfile::TempDir, Result<(), Problem>) {
            let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            packed.write_all(&self.0.into_inner().unwrap()).unwrap();
            run(&packed.finish().unwrap(), Format::TarGz)
        }
    }

    fn run(bytes: &[u8], format: Format) -> (tempfile::TempDir, Result<(), Problem>) {
        let folder = tempfile::tempdir().unwrap();
        let (from, root) = (folder.path().join("download"), folder.path().join("files"));
        std::fs::write(&from, bytes).unwrap();
        std::fs::create_dir(&root).unwrap();
        let done = unpack(&from, format, &root, "acme", &CancellationToken::new());
        (folder, done)
    }

    #[test]
    fn an_archive_should_be_unpacked() {
        let (folder, done) = Tar::new()
            .add(EntryType::Directory, "./lib/", "", b"")
            .file("./lib/deep/acme")
            .link("acme", "lib/deep/acme")
            .same("other", "lib/deep/acme")
            .link("lib/up", "../lib/deep")
            .file("lib/deep/acme2")
            .unpack();
        done.unwrap();
        let root = folder.path().join("files");
        assert_eq!(std::fs::read(root.join("acme")).unwrap(), b"text");
        let about = std::fs::metadata(root.join("lib/deep/acme2")).unwrap();
        assert_eq!(about.mode() & 0o7777, 0o755);
        assert_eq!(std::fs::metadata(root.join("other")).unwrap().nlink(), 2);
    }

    #[test]
    fn nothing_should_leave_the_folder() {
        let acme = || Tar::new().file("acme");
        for (case, archive) in [
            ("up", acme().file("../evil")),
            ("up inside", acme().file("a/../../evil")),
            ("full", acme().file("/tmp/evil")),
            ("link up", acme().link("a", "../evil")),
            ("link full", acme().link("a", "/tmp")),
            (
                "link through a link",
                acme().link("d/l", "..").link("a", "d/l/../../evil"),
            ),
            (
                "file through a link",
                acme().link("a", "acme").file("a/evil"),
            ),
            (
                "folder link",
                acme().file("d/x").link("a", "d").file("a/evil"),
            ),
            ("same file up", acme().same("a", "../download")),
            (
                "same file as a link",
                acme().link("a", "acme").same("b", "a"),
            ),
            ("device", acme().add(EntryType::Char, "a", "", b"")),
            ("pipe", acme().add(EntryType::Fifo, "a", "", b"")),
            ("empty link", acme().link("a", "")),
        ] {
            let (folder, done) = archive.unpack();
            assert!(matches!(done, Err(Problem::Unpack(_))), "{case}: {done:?}");
            assert!(!folder.path().join("evil").exists(), "{case}");
            assert!(!folder.path().join("files/d/evil").exists(), "{case}");
        }
    }

    #[test]
    fn a_later_file_should_take_the_place_of_a_link() {
        let (folder, done) = Tar::new()
            .file("x")
            .link("acme", "x")
            .add(EntryType::Regular, "acme", "", b"new")
            .unpack();
        done.unwrap();
        let root = folder.path().join("files");
        assert_eq!(std::fs::read(root.join("x")).unwrap(), b"text");
        assert_eq!(std::fs::read(root.join("acme")).unwrap(), b"new");
    }

    #[test]
    fn the_program_should_be_there() {
        for archive in [Tar::new().file("other"), Tar::new().file("acme/x")] {
            assert!(matches!(archive.unpack().1, Err(Problem::Unpack(_))));
        }
        assert!(run(b"no archive", Format::TarGz).1.is_err());
        assert!(run(b"no archive", Format::TarBz2).1.is_err());
        assert!(run(b"no archive", Format::Zip).1.is_err());
        let (folder, done) = run(b"#!/bin/sh\n", Format::Bare);
        done.unwrap();
        let about = std::fs::metadata(folder.path().join("files/acme")).unwrap();
        assert_eq!(about.mode() & 0o777, 0o755);
    }

    #[test]
    fn a_zip_should_be_unpacked_with_the_same_care() {
        let pack = |files: &[(&str, u32, &str)]| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, mode, text) in files {
                let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
                if *mode == 0 {
                    zip.add_symlink(*name, *text, options).unwrap();
                } else {
                    zip.start_file(*name, options).unwrap();
                    zip.write_all(text.as_bytes()).unwrap();
                }
            }
            zip.finish().unwrap().into_inner()
        };
        // Without the right to run, as some programs pack it.
        let (folder, done) = run(
            &pack(&[
                ("acme", 0o644, "text"),
                ("lib/a", 0o755, "a"),
                ("l", 0, "lib/a"),
            ]),
            Format::Zip,
        );
        done.unwrap();
        let root = folder.path().join("files");
        assert_eq!(
            std::fs::metadata(root.join("acme")).unwrap().mode() & 0o777,
            0o755
        );
        assert_eq!(std::fs::read(root.join("l")).unwrap(), b"a");
        for bad in [
            ("../evil", 0o644, "x"),
            ("l", 0, "../evil"),
            ("/tmp/evil", 0o644, "x"),
        ] {
            let (folder, done) = run(&pack(&[("acme", 0o644, "text"), bad]), Format::Zip);
            assert!(matches!(done, Err(Problem::Unpack(_))), "{bad:?} {done:?}");
            assert!(!folder.path().join("evil").exists());
        }
    }

    /// What is packed, and how much of nothing comes after it. gzip allows many parts.
    fn much(kind: EntryType, name: &str, size: u64) -> Vec<u8> {
        const PART: usize = 32 * 1024 * 1024;
        let pack = |bytes: &[u8]| {
            let best = flate2::Compression::best();
            let mut packed = flate2::write::GzEncoder::new(Vec::new(), best);
            packed.write_all(bytes).unwrap();
            packed.finish().unwrap()
        };
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        header.set_size(size);
        header.set_cksum();
        let mut all = pack(header.as_bytes());
        let part = pack(&vec![0; PART]);
        for _ in 0..size / PART as u64 {
            all.extend(&part);
        }
        all
    }

    #[test]
    fn a_long_name_should_not_fill_the_memory() {
        let over = Problem::Unpack("The archive has more in it than ADE unpacks".to_owned());
        for kind in [
            EntryType::GNULongName,
            EntryType::GNULongLink,
            EntryType::XHeader,
        ] {
            let archive = much(kind, "././@LongLink", 64 * 1024 * 1024);
            assert_eq!(run(&archive, Format::TarGz).1, Err(over.clone()));
        }
    }

    #[test]
    fn what_is_skipped_should_count_and_be_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let (from, root) = (folder.path().join("download"), folder.path().join("files"));
        std::fs::create_dir(&root).unwrap();
        // 32 GB. All of it would take minutes.
        for (kind, name) in [
            (EntryType::Regular, "./"),
            (EntryType::XGlobalHeader, "x"),
            (EntryType::Directory, "d/"),
        ] {
            let stop = CancellationToken::new();
            std::fs::write(&from, much(kind, name, 32 << 30)).unwrap();
            let done = std::thread::scope(|scope| {
                let work = scope.spawn(|| unpack(&from, Format::TarGz, &root, "acme", &stop));
                stop.cancel();
                work.join().unwrap()
            });
            assert_eq!(done, Err(Problem::Stopped), "{name}");
        }
    }

    #[test]
    fn a_zip_with_many_names_should_not_fill_the_memory() {
        let mut zip = b"PK\x03\x04\x0a\0".to_vec();
        zip.extend([0; 20]);
        zip.extend(b"\x01\0\0\0a");
        let start = zip.len() as u64;
        let count = 400_000_u64;
        for number in 0..count {
            zip.extend(b"PK\x01\x02\x14\0\x0a\0");
            zip.extend([0; 20]);
            zip.extend(8_u16.to_le_bytes());
            zip.extend([0; 16]);
            zip.extend(format!("{number:08x}").bytes());
        }
        let end = zip.len() as u64;
        zip.extend(b"PK\x06\x06");
        zip.extend(44_u64.to_le_bytes());
        zip.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for part in [count, count, end - start, start] {
            zip.extend(part.to_le_bytes());
        }
        zip.extend(b"PK\x06\x07\0\0\0\0");
        zip.extend(end.to_le_bytes());
        zip.extend(1_u32.to_le_bytes());
        zip.extend(b"PK\x05\x06\0\0\0\0");
        zip.extend([0xff; 12]);
        zip.extend([0, 0]);
        let over = Problem::Unpack("The archive has more in it than ADE unpacks".to_owned());
        assert_eq!(run(&zip, Format::Zip).1, Err(over));
    }

    #[test]
    fn hidden_characters_in_an_error_should_be_shown() {
        let mut header = tar::Header::new_gnu();
        let name = "a\u{202e}gnp\u{1b}[31m";
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_size(0);
        header.as_old_mut().cksum = *b"zzzzzzz\0";
        let mut tar = header.as_bytes().to_vec();
        tar.extend([0; 1024]);
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(&tar).unwrap();
        let Err(Problem::Unpack(words)) = run(&packed.finish().unwrap(), Format::TarGz).1 else {
            panic!("it was unpacked");
        };
        assert!(!words.contains(crate::describe::is_hidden), "{words:?}");
    }

    #[test]
    fn a_stop_should_end_it() {
        let folder = tempfile::tempdir().unwrap();
        let from = folder.path().join("download");
        std::fs::write(&from, b"x").unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        let done = unpack(&from, Format::Bare, folder.path(), "acme", &stop);
        assert!(matches!(done, Err(Problem::Stopped)));
    }
}
