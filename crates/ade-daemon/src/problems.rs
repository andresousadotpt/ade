//! What is wrong with this computer: now only a disk that is almost full. `docs/problems.md` is the
//! contract.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::store::now_ms;
use crate::{App, log};

const GB: u64 = 1_000_000_000;
/// Below this there is a warning.
const LOW: u64 = 5 * GB;
/// Below this it is urgent.
const NEARLY_FULL: u64 = GB;
/// Above this it is not urgent any more, for the same reason as `ENOUGH`.
const LESS_URGENT: u64 = GB + GB / 5;
/// Above this the problem is over. Higher than `LOW`, so that it doesn't come and go.
const ENOUGH: u64 = 6 * GB;
/// Apps hear of it when the free space changed by this much.
const STEP: u64 = GB / 10;
const LOOK: Duration = Duration::from_secs(20);
const FILE: &str = "problems.json";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Warning,
    Urgent,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Holds {
    Data,
    Copies,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    id: &'static str,
    kind: &'static str,
    level: Level,
    /// When it began. The same until it is over.
    since: i64,
    free: u64,
    total: u64,
    holds: Vec<Holds>,
}

/// What the system says about one disk.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
struct Disk {
    /// Which one it is.
    device: u64,
    free: u64,
    total: u64,
}

/// The ids, with the time when each began and its level, in the file.
type Begun = Vec<(String, i64, Level)>;

pub struct Problems {
    data: PathBuf,
    copies: PathBuf,
    /// A file with made-up disks. Only for tests.
    test: Option<PathBuf>,
    now: watch::Sender<Vec<Problem>>,
}

impl Problems {
    pub fn new(data: &Path, copies: &Path, test: Option<PathBuf>) -> Self {
        Self {
            data: data.to_owned(),
            copies: copies.to_owned(),
            test,
            now: watch::Sender::new(Vec::new()),
        }
    }

    pub fn changes(&self) -> watch::Receiver<Vec<Problem>> {
        self.now.subscribe()
    }

    /// For the disk with the data, and the one with the copies. Can wait for a disk of the network.
    fn look(&self) -> [Option<Disk>; 2] {
        match &self.test {
            Some(file) => std::fs::read(file)
                .ok()
                .and_then(|text| serde_json::from_slice(&text).ok())
                .unwrap_or_default(),
            None => [&self.data, &self.copies].map(|folder| disk_of(folder)),
        }
    }
}

/// Nothing when the system gives no answer, or one that makes no sense.
fn disk_of(folder: &Path) -> Option<Disk> {
    // The folder for the copies comes with the first of them.
    let folder = folder.ancestors().find(|folder| folder.exists())?;
    let disk = rustix::fs::statvfs(folder).ok()?;
    let (free, total) = (disk.f_bavail * disk.f_frsize, disk.f_blocks * disk.f_frsize);
    (total > 0 && free <= total).then_some(Disk {
        device: folder.metadata().ok()?.dev(),
        free,
        total,
    })
}

/// Parts of one disk can have their own number and share all of its space, like on Btrfs and on a Mac.
fn is_same(a: Disk, b: Disk) -> bool {
    a.device == b.device || a.total == b.total && a.free.abs_diff(b.free) < STEP
}

/// What is wrong now. `before` is what was wrong, with the time since when.
fn judge(before: &Begun, disks: [Option<Disk>; 2], now: i64) -> Vec<Problem> {
    let [data, copies] = disks;
    let both = data.zip(copies).is_some_and(|(a, b)| is_same(a, b));
    let held = if both {
        vec![("disk:data", data, vec![Holds::Data, Holds::Copies])]
    } else {
        vec![
            ("disk:data", data, vec![Holds::Data]),
            ("disk:copies", copies, vec![Holds::Copies]),
        ]
    };
    let judged = held.into_iter().filter_map(|(id, disk, holds)| {
        let Disk { free, total, .. } = disk?;
        let known = before.iter().find(|(known, ..)| known == id);
        let is_one = free < LOW || known.is_some() && free <= ENOUGH;
        let was_urgent = known.is_some_and(|(.., level)| *level == Level::Urgent);
        is_one.then(|| Problem {
            id,
            kind: "disk",
            level: if free < NEARLY_FULL || was_urgent && free <= LESS_URGENT {
                Level::Urgent
            } else {
                Level::Warning
            },
            since: known.map_or(now, |(_, since, _)| *since),
            free,
            total,
            holds,
        })
    });
    judged.collect()
}

/// Whether the apps should hear of it.
fn is_news(old: &[Problem], new: &[Problem]) -> bool {
    old.len() != new.len()
        || old.iter().zip(new).any(|(old, new)| {
            let same = Problem {
                free: old.free,
                ..new.clone()
            };
            same != *old || old.free.abs_diff(new.free) >= STEP
        })
}

fn begun(problems: &[Problem]) -> Begun {
    let each = problems.iter();
    each.map(|problem| (problem.id.to_owned(), problem.since, problem.level))
        .collect()
}

fn read(file: &Path) -> Begun {
    let text = std::fs::read(file).ok();
    text.and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

fn save(file: &Path, begun: &Begun) -> Result<()> {
    let new = file.with_extension("new");
    std::fs::write(&new, serde_json::to_vec(begun)?)?;
    Ok(std::fs::rename(new, file)?)
}

pub async fn run(app: Arc<App>) {
    let problems = &app.problems;
    let file = problems.data.join(FILE);
    let pause = match problems.test {
        Some(_) => Duration::from_millis(50),
        None => LOOK,
    };
    let mut known = read(&file);
    let mut is_saved = true;
    loop {
        let asked = Arc::clone(&app);
        let look = tokio::task::spawn_blocking(move || asked.problems.look());
        let disks = tokio::select! {
            () = app.stop.cancelled() => return,
            disks = look => disks,
        };
        if let Ok(disks) = disks {
            let new = judge(&known, disks, now_ms());
            let now = begun(&new);
            if now != known || !is_saved {
                // On a full disk this can fail. Then it is tried again, and said only once.
                let saved = save(&file, &now);
                if let (Err(error), true) = (&saved, is_saved) {
                    log(format_args!("cannot save {FILE}: {error}"));
                }
                is_saved = saved.is_ok();
                known = now;
            }
            problems.now.send_if_modified(|old| {
                let is_news = is_news(old, &new);
                if is_news {
                    *old = new;
                }
                is_news
            });
        }
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = tokio::time::sleep(pause) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn disk(device: u64, free: u64) -> Option<Disk> {
        let total = 100 * GB;
        Some(Disk {
            device,
            free,
            total,
        })
    }

    /// The level and the start after each of these sizes, one minute apart.
    fn after(sizes: &[u64]) -> Vec<Option<(Level, i64)>> {
        let mut known = Begun::new();
        let steps = sizes.iter().zip(1..).map(|(free, minute)| {
            let found = judge(&known, [disk(1, *free), disk(1, *free)], minute);
            known = begun(&found);
            found.first().map(|one| (one.level, one.since))
        });
        steps.collect()
    }

    #[test]
    fn a_disk_should_warn_and_then_be_urgent() {
        use Level::{Urgent, Warning};
        assert_eq!(
            after(&[50 * GB, 5 * GB, 5 * GB - 1, GB, GB - 1, 0]),
            [
                None,
                None,
                Some((Warning, 3)),
                Some((Warning, 3)),
                Some((Urgent, 3)),
                Some((Urgent, 3)),
            ]
        );
    }

    #[test]
    fn a_warning_should_not_come_and_go() {
        use Level::Warning;
        let nearly = 5_500 * MB;
        assert_eq!(
            after(&[nearly, 4 * GB, nearly, 6 * GB, 6 * GB + 1, nearly, 4 * GB]),
            [
                None,
                Some((Warning, 2)),
                Some((Warning, 2)),
                Some((Warning, 2)),
                None,
                None,
                Some((Warning, 7)),
            ]
        );
    }

    #[test]
    fn an_urgent_one_should_not_come_and_go_either() {
        use Level::{Urgent, Warning};
        let sizes = [1_100 * MB, 999 * MB, 1_200 * MB, 1_201 * MB, 1_100 * MB];
        let levels = after(&sizes).into_iter().map(|one| one.unwrap().0);
        assert!(levels.eq([Warning, Urgent, Urgent, Warning, Warning]));
    }

    #[test]
    fn one_disk_should_be_one_problem_and_two_disks_two() {
        let holds = |disks| {
            let found = judge(&Begun::new(), disks, 1);
            let each = found.into_iter().map(|one| (one.id, one.holds));
            each.collect::<Vec<_>>()
        };
        use Holds::{Copies, Data};
        let low = 2 * GB;
        assert_eq!(
            holds([disk(1, low), disk(1, low)]),
            [("disk:data", vec![Data, Copies])]
        );
        assert_eq!(
            holds([disk(1, low), disk(2, 0)]),
            [("disk:data", vec![Data]), ("disk:copies", vec![Copies])]
        );
        assert_eq!(
            holds([disk(1, 50 * GB), disk(2, low)]),
            [("disk:copies", vec![Copies])]
        );
        // Two parts of one disk, which changed between the two looks.
        assert_eq!(
            holds([disk(1, low), disk(2, low - MB)]),
            [("disk:data", vec![Data, Copies])]
        );
        // Nobody knows whether it is the same disk, and that one has a problem in any case.
        assert_eq!(holds([disk(1, low), None]), [("disk:data", vec![Data])]);
        assert_eq!(holds([None, None]), []);
    }

    #[test]
    fn apps_should_hear_only_what_they_can_see() {
        let at = |free| judge(&Begun::new(), [disk(1, free), disk(1, free)], 1);
        assert!(is_news(&[], &at(4 * GB)) && is_news(&at(4 * GB), &[]));
        assert!(!is_news(&at(4 * GB), &at(4 * GB - 99 * MB)));
        assert!(is_news(&at(4 * GB), &at(4 * GB - 100 * MB)));
        assert!(is_news(&at(GB), &at(GB - 1)));
    }

    #[test]
    fn a_restart_should_know_since_when_it_is_so() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        assert_eq!(read(&file), Begun::new());
        let found = judge(&Begun::new(), [disk(1, GB), None], 7);
        save(&file, &begun(&found)).unwrap();
        let again = judge(&read(&file), [disk(1, 5_500 * MB), None], 9);
        assert_eq!((again.len(), again[0].since), (1, 7));
        std::fs::write(&file, "half a fi").unwrap();
        assert_eq!(read(&file), Begun::new());
    }

    #[test]
    fn a_real_folder_should_have_a_disk() {
        let folder = tempfile::tempdir().unwrap();
        let here = disk_of(folder.path()).unwrap();
        assert!(here.total > 0);
        let later = disk_of(&folder.path().join("not/there/yet")).unwrap();
        assert_eq!(later.device, here.device);
    }
}
