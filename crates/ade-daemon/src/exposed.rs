//! Looks for the values of secrets in the files that changed in a session, so that the app can warn
//! before someone commits one.
//!
//! This prevents accidents. It uses the forms of the filter for output, and only the names of the
//! secrets ever leave this file.

use std::collections::{BTreeSet, HashMap};
use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, anyhow};
use zeroize::Zeroizing;

use crate::agents::Agents;
use crate::changes::Changes;
use crate::filter::Filter;
use crate::model::{Exposed, ExposedFile};
use crate::secret::Secret;
use crate::store::{Work, now_ms};
use crate::variables::Stamp;
use crate::{files, log};

/// More files are only counted.
const MAX_SHOWN: usize = 20;
const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_FILES: u64 = 64 * 1024 * 1024;
const PIECE: usize = 64 * 1024;

/// A secret that the server can open now.
#[derive(Clone)]
pub struct Known {
    pub name: String,
    pub value: Arc<Secret>,
    /// Another one after each change.
    pub stamp: Stamp,
    /// From a terminal, and the user has not looked at it.
    pub unseen: bool,
}

/// What the last search looked at. Without a change, nothing is read again.
pub struct Seen {
    rev: Option<i64>,
    secrets: Vec<Stamp>,
    files: Files,
}

/// The files of the last search as they were then, and the names of the secrets in them.
type Files = HashMap<PathBuf, (Mark, BTreeSet<String>)>;

/// A file that was written since has another one.
#[derive(Clone, PartialEq)]
struct Mark {
    file: (u64, u64),
    bytes: u64,
    written: (i64, i64),
    changed: (i64, i64),
}

/// Two changes that are so close can have the same time, in milliseconds.
const SAME_TIME: i64 = 2_000;

impl Mark {
    /// None for a file that changed a moment ago: it has to be read again the next time.
    fn of(about: &Metadata, now: i64) -> Option<Self> {
        (about.ctime() * 1_000 < now - SAME_TIME).then(|| Self {
            file: (about.dev(), about.ino()),
            bytes: about.len(),
            written: (about.mtime(), about.mtime_nsec()),
            changed: (about.ctime(), about.ctime_nsec()),
        })
    }
}

/// Searches the files that changed, if they or the secrets are new, and saves what it found.
pub async fn search(
    agents: &Agents,
    session: &str,
    changes: Option<&Changes>,
    seen: &mut Option<Seen>,
) -> Result<()> {
    let mut known = agents.variables.secrets().await?;
    known.extend(agents.looks.values_of(session));
    let rev = changes.map(Changes::rev);
    let secrets: Vec<_> = known.iter().map(|known| known.stamp.clone()).collect();
    let old = match seen {
        Some(seen) if seen.secrets == secrets && seen.rev == rev => return Ok(()),
        // Taken, so that after an error everything is read again.
        _ => seen.take().filter(|seen| seen.secrets == secrets),
    };
    let old = old.map(|seen| seen.files).unwrap_or_default();
    let folder = agents.session(session).and_then(|session| session.folder);
    let (found, files) = match (folder, changes) {
        (Some(folder), Some(changes)) if !known.is_empty() => {
            // A new secret counts for all sessions at once, and the database needs these threads,
            // too.
            let _turn = agents.looks.search.acquire().await?;
            let paths = changes.paths();
            let stop = agents.stop.clone();
            let work = move || {
                let stopped = || stop.is_cancelled();
                look_in(Path::new(&folder), paths, &known, &old, now_ms(), stopped)
            };
            tokio::task::spawn_blocking(work).await?
        }
        _ => Default::default(),
    };
    let shown = agents.session(session).and_then(|session| session.exposed);
    if shown != found {
        let work = Work {
            exposed: Some(found),
            ..Work::default()
        };
        let saved = agents.store.save(session, work)?.await?;
        saved.map_err(|error| anyhow!(error))?;
    }
    *seen = Some(Seen {
        rev,
        secrets,
        files,
    });
    Ok(())
}

/// Refuses a command that has the value of a secret in it. Without the value, the user could not see
/// what would run. An agent can choose such a value itself, and hide a part of the command with it.
/// The error is for whoever asked.
pub async fn check_command(agents: &Agents, command: String) -> Result<(), String> {
    let failed = |error: anyhow::Error| {
        log(format_args!(
            "cannot look for values in a command: {error:#}"
        ));
        "ADE cannot check this command. Try again".to_owned()
    };
    let mut known = agents.variables.secrets().await.map_err(failed)?;
    known.extend(agents.looks.all_values());
    let _turn = agents.looks.checks.acquire().await;
    let search = move || {
        let mut filter = Filter::new(known.iter().map(|known| (&*known.name, &*known.value)));
        filter.clean(&command);
        let unseen = |name: &&str| known.iter().any(|one| one.unseen && one.name == **name);
        let from_terminal = filter.found().find(unseen).map(str::to_owned);
        (filter.hidden() > 0, from_terminal)
    };
    match tokio::task::spawn_blocking(search).await {
        Ok((false, _)) => Ok(()),
        // An agent can add `npm test` as a secret, and then nobody would know why this is refused.
        Ok((true, Some(name))) => Err(format!(
            "The command has the value of a secret in it: {name}, which was added in a terminal. \
             Look at it in Settings, Environment in ADE"
        )),
        Ok((true, None)) => Err(
            "The command has the value of a secret in it. Write the name of the variable instead, \
             such as $DATABASE_URL"
                .to_owned(),
        ),
        Err(error) => Err(failed(error.into())),
    }
}

fn look_in(
    folder: &Path,
    paths: Vec<PathBuf>,
    known: &[Known],
    old: &Files,
    now: i64,
    stopped: impl Fn() -> bool,
) -> (Option<Exposed>, Files) {
    let mut seen = Files::new();
    let mut exposed = Exposed {
        files: Vec::new(),
        more: 0,
    };
    let mut room = MAX_FILES;
    let mut filter = Filter::new(known.iter().map(|known| (&*known.name, &*known.value)));
    for path in paths {
        if room == 0 || stopped() {
            break;
        }
        // Nothing for a file that was deleted, or something that is no file.
        let Ok(file) = files::open_file(folder, &path) else {
            continue;
        };
        let mark = file
            .metadata()
            .ok()
            .as_ref()
            .and_then(|about| Mark::of(about, now));
        let (names, whole) = match (old.get(&path), &mark) {
            (Some((before, names)), Some(mark)) if before == mark => {
                room = room.saturating_sub(mark.bytes.min(MAX_FILE));
                (names.clone(), true)
            }
            _ => names_in(file, &mut filter, &mut room, &stopped),
        };
        // The room ended in the middle of it, so there was less to see.
        if whole
            && room > 0
            && let Some(mark) = mark
        {
            seen.insert(path.clone(), (mark, names.clone()));
        }
        if names.is_empty() {
            continue;
        }
        if exposed.files.len() < MAX_SHOWN {
            exposed.files.push(ExposedFile {
                path: path.to_string_lossy().into_owned(),
                names: names.into_iter().collect(),
            });
        } else {
            exposed.more += 1;
        }
    }
    ((!exposed.files.is_empty()).then_some(exposed), seen)
}

/// The names of the secrets whose values are in a file, and whether all of it could be read.
fn names_in(
    file: File,
    filter: &mut Filter,
    room: &mut u64,
    stopped: impl Fn() -> bool,
) -> (BTreeSet<String>, bool) {
    let mut whole = true;
    let mut file = file.take(MAX_FILE.min(*room));
    filter.start_again();
    let mut piece = Zeroizing::new(vec![0; PIECE]);
    let mut clean = Vec::new();
    loop {
        if stopped() {
            whole = false;
            break;
        }
        match file.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => {
                *room -= count as u64;
                filter.push(&piece[..count], &mut clean);
                clean.clear();
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => {
                log(format_args!("cannot read a file that changed: {error}"));
                whole = false;
                break;
            }
        }
    }
    filter.finish(false, &mut clean);
    (filter.found().map(str::to_owned).collect(), whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(list: &[(&str, &str)]) -> Vec<Known> {
        let one = |(name, value): &(&str, &str)| Known {
            name: (*name).to_owned(),
            value: Arc::new(Secret::new((*value).to_owned())),
            stamp: Stamp::Session(1),
            unseen: false,
        };
        list.iter().map(one).collect()
    }

    fn all_in(folder: &Path, paths: Vec<PathBuf>, known: &[Known]) -> Option<Exposed> {
        look_in(folder, paths, known, &Files::new(), now_ms(), || false).0
    }

    #[test]
    fn a_file_should_be_read_again_only_after_a_change() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let known = known(&[("TOKEN", "made-up-token")]);
        let path = PathBuf::from("a.ts");
        let look =
            |old: &Files, now| look_in(&folder, vec![path.clone()], &known, old, now, || false);
        let names = |found: Option<Exposed>| found.map(|found| found.files[0].names.join());
        std::fs::write(folder.join(&path), "no value").unwrap();
        // It changed a moment ago, so another change can have the same time.
        let (_, seen) = look(&Files::new(), now_ms());
        assert!(seen.is_empty());

        let later = now_ms() + 10_000;
        let (found, mut seen) = look(&Files::new(), later);
        assert!(found.is_none());
        // Something that only the memory can say.
        seen.get_mut(&path)
            .unwrap()
            .1
            .insert("REMEMBERED".to_owned());
        assert_eq!(names(look(&seen, later).0).as_deref(), Some("REMEMBERED"));
        std::fs::write(folder.join(&path), "made-up-token, and more").unwrap();
        assert_eq!(names(look(&seen, later).0).as_deref(), Some("TOKEN"));
    }

    #[test]
    fn a_known_value_should_be_found_with_its_file_and_its_names() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let known = known(&[
            ("TOKEN", "made-up-token"),
            ("KEY", "another/made+up=key"),
            ("SHORT", "abc"),
        ]);
        let write = |name: &str, text: &str| {
            std::fs::write(folder.join(name), text).unwrap();
            PathBuf::from(name)
        };
        let clean = write("clean.ts", "const short = \"abc\"; // made-up-toke");
        let plain = write("plain.ts", "const token = \"made-up-token\";");
        // In Base64, and as in an address.
        let coded = write(
            "coded.yaml",
            "a: bWFkZS11cC10b2tlbg==\nb: another%2Fmade%2Bup%3Dkey",
        );
        // After more than one piece.
        let long = write("long.txt", &format!("{}made-up-token", "x ".repeat(70_000)));
        std::os::unix::fs::symlink("plain.ts", folder.join("link.ts")).unwrap();
        let paths = vec![
            clean,
            coded,
            "gone.ts".into(),
            "link.ts".into(),
            long,
            plain,
        ];
        let found = all_in(&folder, paths, &known).unwrap();
        let found: Vec<_> = (found.files.iter())
            .map(|file| (file.path.as_str(), file.names.join()))
            .collect();
        assert_eq!(
            found,
            [
                ("coded.yaml", "KEY TOKEN".to_owned()),
                ("long.txt", "TOKEN".to_owned()),
                ("plain.ts", "TOKEN".to_owned()),
            ]
        );
    }

    #[test]
    fn only_so_many_files_should_be_listed() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let paths: Vec<_> = (10..35)
            .map(|n| {
                let name = PathBuf::from(format!("{n}.txt"));
                std::fs::write(folder.join(&name), "made-up-token").unwrap();
                name
            })
            .collect();
        let known = known(&[("TOKEN", "made-up-token")]);
        let found = all_in(&folder, paths.clone(), &known).unwrap();
        assert_eq!((found.files.len(), found.more), (MAX_SHOWN, 5));
        assert!(all_in(&folder, paths, &[]).is_none());
    }

    trait Join {
        fn join(&self) -> String;
    }
    impl Join for Vec<String> {
        fn join(&self) -> String {
            <[String]>::join(self, " ")
        }
    }

    /// Run it in a release build: `cargo test --release -- --ignored --nocapture a_big_change`.
    #[test]
    #[ignore = "it only measures"]
    fn a_big_change_should_be_searched_fast() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let values: Vec<_> = (0..50)
            .map(|i| {
                (
                    format!("NAME_{i}"),
                    format!("made-up-value-{i}-{:x}", i * 7_919),
                )
            })
            .collect();
        let list: Vec<_> = (values.iter())
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let line = "    const made = await something(request, { up: true }); // for the test\n";
        let text = line.repeat(64 * 1024 * 1024 / 500 / line.len());
        let paths: Vec<_> = (0..500).map(|i| PathBuf::from(format!("{i}.ts"))).collect();
        for path in &paths {
            std::fs::write(folder.join(path), &text).unwrap();
        }
        let known = known(&list);
        let start = std::time::Instant::now();
        let later = now_ms() + 10_000;
        let (found, seen) = look_in(&folder, paths.clone(), &known, &Files::new(), later, || {
            false
        });
        println!("500 files, 64 MiB, 50 values: {:?}", start.elapsed());
        assert!(found.is_none());
        let start = std::time::Instant::now();
        look_in(&folder, paths, &known, &seen, later, || false);
        println!("again, without a change: {:?}", start.elapsed());
    }
}
