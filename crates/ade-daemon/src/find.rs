//! Finds files of a session by a part of their path.

use std::cmp::{Ordering, Reverse};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::AsyncBufReadExt;

use crate::files::{self, Kind};
use crate::git::{self, Git, Problem};

const MAX_SHOWN: usize = 100;
/// How many entries of a folder without Git are looked at, and for how long.
const MAX_WALKED: usize = 50_000;
const WALK_TIME: Duration = Duration::from_secs(5);
/// More matches than this are thinned out while the search goes on.
const MAX_KEPT: usize = 10_000;
/// How many files are looked at to find the ones that changed last.
const MAX_RECENT: usize = 20_000;

/// The best matches, with the best one first. Without a word to look for, the files that changed
/// last.
pub struct Found {
    pub paths: Vec<String>,
    /// There are others, or not every file was looked at.
    pub more: bool,
}

pub async fn find(folder: &Path, wanted: &str) -> Result<Found, Problem> {
    let mut search = Search::new(wanted);
    if !ask_git(folder, &mut search).await? {
        let folder = folder.to_owned();
        let walked = tokio::task::spawn_blocking(move || {
            walk(&folder, &mut search);
            search.end(&folder)
        });
        return walked
            .await
            .map_err(|error| Problem::Failed(error.to_string()));
    }
    let folder = folder.to_owned();
    let ending = tokio::task::spawn_blocking(move || search.end(&folder));
    ending
        .await
        .map_err(|error| Problem::Failed(error.to_string()))
}

/// Goes through the files that Git follows, and the new ones that it does not ignore. False when
/// the folder has no Git.
async fn ask_git(folder: &Path, search: &mut Search) -> Result<bool, Problem> {
    let git = match Git::new(folder, git::TIME).await {
        Err(Problem::Missing) => return Ok(false),
        git => git?,
    };
    if git.place().await?.is_none() {
        return Ok(false);
    }
    let args = [
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "--deduplicate",
        "-z",
        "--",
    ];
    let mut running = git.start(args, Stdio::null())?;
    let mut path = Vec::new();
    loop {
        path.clear();
        let reading = running.output.read_until(0, &mut path);
        let count = git.in_time(reading).await?;
        if count.map_err(|error| Problem::Failed(error.to_string()))? == 0 {
            git.end(running).await?;
            return Ok(true);
        }
        path.pop();
        search.look_at(OsString::from_vec(path.clone()).into());
    }
}

/// Goes through the folder itself, the upper folders first.
fn walk(folder: &Path, search: &mut Search) {
    let until = Instant::now() + WALK_TIME;
    let mut left = MAX_WALKED;
    let mut folders = VecDeque::from([PathBuf::new()]);
    while let Some(path) = folders.pop_front() {
        if left == 0 || Instant::now() > until {
            search.more = true;
            return;
        }
        // Folders that cannot be opened are left out.
        let Ok(listing) = files::list(folder, &path, left) else {
            continue;
        };
        search.more |= listing.more > 0;
        left -= listing.entries.len();
        for entry in listing.entries {
            let path = path.join(&entry.name);
            match entry.kind {
                Kind::Folder => folders.push_back(path),
                Kind::File => search.look_at(path),
                Kind::Link => {}
            }
        }
    }
}

struct Search {
    /// In small letters.
    wanted: String,
    matches: Vec<Match>,
    more: bool,
}

/// How well a path fits. Smaller is better.
#[derive(Debug, PartialEq, Eq)]
struct Match {
    distance: u8,
    path: String,
}

impl Ord for Match {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |m: &Self| (m.distance, m.path.len());
        key(self)
            .cmp(&key(other))
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for Match {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Search {
    fn new(wanted: &str) -> Self {
        Self {
            wanted: wanted.trim().to_lowercase(),
            matches: Vec::new(),
            more: false,
        }
    }

    fn look_at(&mut self, path: PathBuf) {
        // The app could not ask for a path that is not text.
        let Ok(path) = path.into_os_string().into_string() else {
            return;
        };
        if self.wanted.is_empty() {
            if self.matches.len() < MAX_RECENT {
                self.matches.push(Match { distance: 0, path });
            } else {
                self.more = true;
            }
            return;
        }
        if let Some(distance) = distance(&path.to_lowercase(), &self.wanted) {
            self.matches.push(Match { distance, path });
            if self.matches.len() > MAX_KEPT {
                self.matches.sort_unstable();
                self.matches.truncate(MAX_KEPT / 10);
                self.more = true;
            }
        }
    }

    /// Leaves out what is not there any more, and what the app cannot open.
    fn end(mut self, folder: &Path) -> Found {
        if self.wanted.is_empty() {
            self.matches.sort_by_cached_key(|Match { path, .. }| {
                let about = folder.join(path).symlink_metadata();
                let changed = about.and_then(|about| about.modified()).ok();
                (Reverse(changed), path.len(), path.clone())
            });
        } else {
            self.matches.sort_unstable();
        }
        let mut paths = Vec::new();
        for Match { path, .. } in self.matches {
            let about = folder.join(&path).symlink_metadata();
            if files::relative(&path).is_none() || !about.is_ok_and(|about| about.is_file()) {
                continue;
            }
            if paths.len() == MAX_SHOWN {
                self.more = true;
                break;
            }
            paths.push(path);
        }
        Found {
            paths,
            more: self.more,
        }
    }
}

/// Nothing if the path does not fit. Both are in small letters.
fn distance(path: &str, wanted: &str) -> Option<u8> {
    let name = path.rsplit('/').next().unwrap_or_default();
    if name == wanted {
        return Some(0);
    }
    if name.starts_with(wanted) {
        return Some(1);
    }
    if name.contains(wanted) {
        return Some(2);
    }
    if path.contains(wanted) {
        return Some(3);
    }
    // All letters in the same order, such as `cmpbtn` for `components/button`.
    let has_all = |text: &str| {
        let mut letters = text.chars();
        wanted
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(|letter| letters.any(|other| other == letter))
    };
    if has_all(name) {
        return Some(4);
    }
    has_all(path).then_some(5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_matches_should_come_first() {
        let mut search = Search::new(" Orders ");
        for path in [
            "src/orders/list.ts",
            "docs/o-r-d-e-r-s.md",
            "src/my-orders.ts",
            "src/Orders.ts",
            "src/other.ts",
            "test/orders",
        ] {
            search.look_at(path.into());
        }
        search.matches.sort_unstable();
        let paths: Vec<_> = search.matches.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "test/orders",
                "src/Orders.ts",
                "src/my-orders.ts",
                "src/orders/list.ts",
                "docs/o-r-d-e-r-s.md",
            ]
        );
    }
}
