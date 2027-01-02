//! Installs agents from the registry: the download with its check, the folder of each version, and
//! what starts them.
//!
//! What counts is the row in the database. It is written when everything is in its place. A folder
//! without one is what is left of something that did not work, and goes at the next start.

use std::collections::{BTreeMap, HashSet};
use std::fs::DirBuilder;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_LENGTH, LOCATION};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::read::{self, AgentEntry, Format, Way};
use super::{Market, ask_mode, env_of, own_icon, unpack};
use crate::agents::lock;
use crate::connected::{Address, Head, Out, send, within};
use crate::describe::{shorten, visible_text};
use crate::process::{Files, Program, Tail, run_to_end};
use crate::store::now_ms;
use crate::{environment, log};

const MAX_DOWNLOAD: u64 = 2 * 1024 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
/// For the start of an answer, and for each piece of a download.
const STALL: Duration = Duration::from_secs(60);
/// What stays free on the disk.
const SPARE: u64 = 256 * 1024 * 1024;
/// How often a download tells how far it is.
const TELL: Duration = Duration::from_millis(500);
/// For a whole download.
const DOWNLOAD_TIME: Duration = Duration::from_secs(3 * 60 * 60);
const NPM_TIME: Duration = Duration::from_secs(15 * 60);
/// For the sessions that use an agent which is removed.
const LEAVE_TIME: Duration = Duration::from_secs(10);
/// Of what npm said, in letters.
const MAX_PRINTED: usize = 2_000;

/// Why an installation did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Hash {
        expected: String,
        got: String,
    },
    Download(&'static str),
    Room,
    Unpack(String),
    /// With its last words.
    Npm(String),
    Stopped,
}

impl Problem {
    /// Nothing for what the user wanted.
    fn told(&self) -> Option<Value> {
        let said = |code: &str, words: &str| json!({ "code": code, "words": words });
        Some(match self {
            Self::Hash { expected, got } => {
                let words = "The download is not the file that the registry names. ADE threw it \
                             away and installed nothing";
                let mut told = said("hash", words);
                told["expected"] = expected.as_str().into();
                told["got"] = got.as_str().into();
                told
            }
            Self::Download(words) => said("download", words),
            Self::Room => said(
                "room",
                "There is not enough room on the disk of this server",
            ),
            Self::Unpack(words) => said("unpack", words),
            Self::Npm(last) => {
                let mut told = said("npm", "npm could not install this package");
                told["printed"] = last.as_str().into();
                told
            }
            Self::Stopped => return None,
        })
    }
}

/// Why nothing was started. The words are for the user.
pub enum Refusal {
    Unknown,
    /// The list has something else than what the user saw.
    Changed,
    No(&'static str),
}

/// What goes on with an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Waits,
    Downloads,
    Unpacks,
    Npm,
    Removes,
}

pub struct Job {
    stage: Stage,
    done: u64,
    total: Option<u64>,
    stop: CancellationToken,
}

/// An agent that is installed here. Saved as it is.
#[derive(Debug, Serialize, Deserialize)]
pub struct Installed {
    pub entry: AgentEntry,
    pub icon: Option<String>,
    way: Way,
    /// Seen from the folder of all agents. Nothing when something else keeps the files.
    folder: Option<String>,
    /// Seen from `folder`, or a name for the PATH.
    command: String,
    args: Vec<String>,
    /// Of the download, also when the registry names none.
    sha256: Option<String>,
    /// A package wanted to run a script while it was installed, and did not.
    skipped_scripts: bool,
    at: i64,
}

impl Installed {
    fn program(&self, id: &str, folder: &Path) -> Option<Program> {
        let place = self.folder.as_ref().map(|name| folder.join(name));
        let command = match &place {
            Some(place) => place
                .join(&self.command)
                .into_os_string()
                .into_string()
                .ok()?,
            None => self.command.clone(),
        };
        Some(Program {
            name: self.entry.name.clone(),
            command,
            args: self.args.clone(),
            ask_mode: ask_mode(id, &self.way),
            icon: None,
            env: Vec::new(),
            set: env_of(id, &self.way),
            files: Some(Files::new(place)),
        })
    }
}

/// The programs on this computer that an agent can need.
pub struct Has {
    npm: Option<PathBuf>,
    uv: bool,
}

impl Has {
    pub fn look() -> Self {
        Self {
            npm: find("node").and_then(|_| find("npm")),
            uv: find("uvx").is_some(),
        }
    }

    /// The first way that works here. Otherwise the first one, with what is missing for it.
    fn choose<'a>(&self, entry: &'a AgentEntry) -> Option<(&'a Way, Option<&'static str>)> {
        let needs = |way: &Way| match way {
            Way::Npm { .. } if self.npm.is_none() => Some("node"),
            Way::Uv { .. } if !self.uv => Some("uv"),
            _ => None,
        };
        let ways = || entry.ways.iter().map(|way| (way, needs(way)));
        ways()
            .find(|(_, needs)| needs.is_none())
            .or_else(|| ways().next())
    }
}

/// Where a program is, as a shell finds it.
fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let runs = |path: &PathBuf| {
        path.is_absolute()
            && std::fs::metadata(path)
                .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
    };
    std::env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(runs)
}

/// Whether this much fits, and something stays free.
pub fn check_room(folder: &Path, wanted: u64) -> Result<(), Problem> {
    let Ok(disk) = rustix::fs::statvfs(folder) else {
        return Ok(());
    };
    let free = disk.f_bavail.saturating_mul(disk.f_frsize);
    if free < wanted.saturating_add(SPARE) {
        return Err(Problem::Room);
    }
    Ok(())
}

impl Market {
    /// Takes up what is installed here, and clears what is not.
    pub async fn load(&self) -> Result<()> {
        let read = |conn: &Connection| {
            let mut all = conn.prepare("SELECT id, body FROM market_agents")?;
            let all = all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(all.collect::<rusqlite::Result<Vec<(String, String)>>>()?)
        };
        let (mut used, mut unread) = (HashSet::new(), HashSet::new());
        for (id, body) in self.store.read(read).await? {
            let Ok(here) = serde_json::from_str::<Installed>(&body) else {
                log(format_args!(
                    "the agent {id} can't be read, so it is not here"
                ));
                // Another version of ADE may know it.
                unread.insert(id);
                continue;
            };
            used.extend(here.folder.clone());
            let is_there = match &here.folder {
                Some(folder) => self.folder.join(folder).join(&here.command).exists(),
                None => true,
            };
            let program = here.program(&id, &self.folder).filter(|_| is_there);
            let Some(program) = program else {
                log(format_args!("the files of the agent {id} are gone"));
                continue;
            };
            let icon = self.icon(here.icon.clone()).await?;
            self.agents.put(&id, program, icon);
            lock(&self.installed).insert(id, Arc::new(here));
        }
        let folder = self.folder.clone();
        // Nobody has to wait for this, and nothing else has a folder in there yet.
        let old: Vec<_> = folders(&folder, 2)
            .into_iter()
            .filter(|path| {
                let name = path.strip_prefix(&folder).ok().and_then(Path::to_str);
                !name.is_some_and(|name| {
                    let id = name.split('/').next().unwrap_or_default();
                    used.contains(name) || unread.contains(id)
                })
            })
            .collect();
        let empty = folders(&folder, 1);
        self.agents.tasks.spawn_blocking(move || {
            for path in old {
                if let Err(error) = std::fs::remove_dir_all(&path) {
                    log(format_args!(
                        "cannot remove what is left of an agent: {error}"
                    ));
                }
            }
            for path in empty {
                // Only when nothing is in it.
                let _ = std::fs::remove_dir(path);
            }
        });
        Ok(())
    }

    async fn icon(&self, url: Option<String>) -> Result<Option<String>> {
        let Some(url) = url else {
            return Ok(None);
        };
        let saved = url.clone();
        let read = move |conn: &Connection| {
            let sql = "SELECT icon FROM market_icons WHERE url = ?1";
            Ok(conn.query_row(sql, [saved], |row| row.get(0)).optional()?)
        };
        // Those that come with ADE are not fetched, so they are not saved either.
        Ok(self.store.read(read).await?.or_else(|| own_icon(&url)))
    }

    /// What the page shows about an agent. `gone`: the registry has it no more.
    pub fn agent(&self, entry: &AgentEntry, icon: Option<&String>, has: &Has, gone: bool) -> Value {
        let mut shown = json!(entry);
        let choice = has.choose(entry);
        let known = self.agents.known(&entry.id);
        let of_file = known.as_ref().is_some_and(|known| known.of_file);
        let here = lock(&self.installed).get(&entry.id).cloned();
        let update = here.as_ref().zip(choice).is_some_and(|(here, (way, _))| {
            here.entry.version != entry.version || here.way != *way
        });
        shown["icon"] = json!(icon);
        shown["way"] = json!(choice.map(|(way, _)| way));
        shown["needs"] = json!(choice.and_then(|(_, needs)| needs));
        let print = choice.map(|(way, _)| read::print(entry, way));
        // What went wrong says nothing about another entry.
        let failed = lock(&self.failed).get(&entry.id).cloned();
        let failed = failed.filter(|(of, _)| Some(of) == print.as_ref());
        shown["failed"] = json!(failed.map(|(_, problem)| problem));
        shown["print"] = json!(print);
        let mode = choice.and_then(|(way, _)| ask_mode(&entry.id, way));
        shown["asks"] = mode.is_some().into();
        shown["ofFile"] = of_file.into();
        shown["gone"] = gone.into();
        shown["update"] = update.into();
        shown["installed"] = json!(here.map(|here| json!({
            "version": here.entry.version,
            "way": here.way,
            "at": here.at,
            "sha256": here.sha256,
            "skippedScripts": here.skipped_scripts,
        })));
        shown["job"] = json!(lock(&self.jobs).get(&entry.id).map(|job| json!({
            "stage": job.stage,
            "done": job.done,
            "total": job.total,
        })));
        shown
    }

    /// Starts to install what the user saw, which `print` names. Also for another version.
    pub async fn install(self: &Arc<Self>, id: &str, print: &str) -> Result<Result<(), Refusal>> {
        if !self.installs {
            let words = "This server was started in a way that lets it install no agents";
            return Ok(Err(Refusal::No(words)));
        }
        if self.agents.known(id).is_some_and(|known| known.of_file) {
            let words = "This agent is in agents.json of this server already";
            return Ok(Err(Refusal::No(words)));
        }
        let entry = {
            let lists = lock(self.lists().await?);
            lists.agents.iter().find(|entry| entry.id == id).cloned()
        };
        let Some(entry) = entry else {
            return Ok(Err(Refusal::Unknown));
        };
        let has = Has::look();
        let way = match has.choose(&entry) {
            None => return Ok(Err(Refusal::No("The registry has nothing for this system"))),
            Some((_, Some(_))) => {
                return Ok(Err(Refusal::No(
                    "A program for this is missing on this server",
                )));
            }
            Some((way, None)) => way.clone(),
        };
        if read::print(&entry, &way) != print {
            return Ok(Err(Refusal::Changed));
        }
        let stop = self.agents.stop.child_token();
        if !self.begin(id, Stage::Waits, &stop) {
            return Ok(Err(Refusal::No("ADE is busy with this agent already")));
        }
        lock(&self.failed).remove(id);
        self.changed();
        let market = Arc::clone(self);
        let (id, print) = (id.to_owned(), print.to_owned());
        self.agents.tasks.spawn(async move {
            let work = Work {
                market: &market,
                id: &id,
                stop: &stop,
                npm: has.npm,
            };
            let done = work.run(entry, way).await;
            let problem = match done {
                Ok(Ok(())) => None,
                Ok(Err(problem)) => problem.told(),
                Err(error) => {
                    log(format_args!("cannot install {id}: {error:#}"));
                    Some(json!({ "code": "server", "words": "ADE could not save this" }))
                }
            };
            if let Some(problem) = problem {
                lock(&market.failed).insert(id.clone(), (print, problem));
            }
            lock(&market.jobs).remove(&id);
            market.changed_agents();
        });
        Ok(Ok(()))
    }

    /// False when something goes on with this agent already.
    fn begin(&self, id: &str, stage: Stage, stop: &CancellationToken) -> bool {
        let mut jobs = lock(&self.jobs);
        if jobs.contains_key(id) {
            return false;
        }
        let job = Job {
            stage,
            done: 0,
            total: None,
            stop: stop.clone(),
        };
        jobs.insert(id.to_owned(), job);
        true
    }

    pub fn stop(&self, id: &str) {
        if let Some(job) = lock(&self.jobs).get(id) {
            job.stop.cancel();
        }
    }

    /// Takes an agent away with its files, when no session works with it.
    pub async fn remove(self: &Arc<Self>, id: &str) -> Result<Result<(), Refusal>> {
        if !self.begin(id, Stage::Removes, &CancellationToken::new()) {
            return Ok(Err(Refusal::No("ADE is busy with this agent already")));
        }
        self.changed();
        let market = Arc::clone(self);
        let id = id.to_owned();
        // It goes on when the app that asked is gone.
        let work = self.agents.tasks.spawn(async move {
            let done = market.remove_now(&id).await;
            lock(&market.jobs).remove(&id);
            market.changed_agents();
            done
        });
        work.await?
    }

    async fn remove_now(&self, id: &str) -> Result<Result<(), Refusal>> {
        if !lock(&self.installed).contains_key(id) {
            return Ok(Err(Refusal::Unknown));
        }
        // No sign-in starts while this waits.
        let Some(_claim) = self.agents.claim(id) else {
            let words = "A sign-in for this agent is open. Close it first";
            return Ok(Err(Refusal::No(words)));
        };
        const WORKS: Refusal = Refusal::No(
            "A session works with this agent now. Stop it first, or wait until it is done",
        );
        if self.agents.is_working(id) {
            return Ok(Err(WORKS));
        }
        let Some(known) = self.agents.take(id) else {
            return Ok(Err(Refusal::Unknown));
        };
        self.agents.release(id);
        let is_used = || {
            let files = known.program.files.as_ref();
            let older = lock(&self.older);
            let mut older = older.iter().filter(|(of, _)| of == id);
            older.any(|(_, files)| files.strong_count() > 0)
                || Arc::strong_count(&known.program) > 1
                || files.is_some_and(|files| Arc::strong_count(files) > 1)
        };
        let until = Instant::now() + LEAVE_TIME;
        while is_used() {
            if Instant::now() > until || self.agents.stop.is_cancelled() {
                self.agents.give_back(id, known);
                return Ok(Err(WORKS));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let name = id.to_owned();
        let write = move |conn: &Connection| {
            conn.execute("DELETE FROM market_agents WHERE id = ?1", [name])?;
            Ok(())
        };
        let saved = match self.store.write(write) {
            Ok(saved) => saved.await.context("not saved").flatten(),
            Err(error) => Err(error),
        };
        if let Err(error) = saved {
            self.agents.give_back(id, known);
            return Err(error);
        }
        if let Some(files) = &known.program.files {
            files.retire();
        }
        lock(&self.installed).remove(id);
        lock(&self.failed).remove(id);
        Ok(Ok(()))
    }
}

/// The folders in there, this many steps down.
fn folders(top: &Path, steps: usize) -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir(top) else {
        return Vec::new();
    };
    let all = all
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path());
    match steps {
        0 | 1 => all.collect(),
        _ => all.flat_map(|path| folders(&path, steps - 1)).collect(),
    }
}

/// One installation.
struct Work<'a> {
    market: &'a Market,
    id: &'a str,
    stop: &'a CancellationToken,
    npm: Option<PathBuf>,
}

/// What an installation made.
struct Made {
    /// Seen from its folder.
    command: String,
    args: Vec<String>,
    sha256: Option<String>,
    skipped_scripts: bool,
}

impl Work<'_> {
    async fn run(&self, entry: AgentEntry, way: Way) -> Result<Result<(), Problem>> {
        let room = Arc::clone(&self.market.room).acquire_owned();
        let _room = tokio::select! {
            room = room => room?,
            () = self.stop.cancelled() => return Ok(Err(Problem::Stopped)),
        };
        if let Way::Uv {
            package,
            version,
            args,
            ..
        } = &way
        {
            let mut all = vec![format!("{package}=={version}")];
            all.extend(args.iter().cloned());
            let made = Made {
                command: "uvx".to_owned(),
                args: all,
                sha256: None,
                skipped_scripts: false,
            };
            return Ok(Ok(self.keep(entry, way, None, made).await?));
        }
        let name = format!(
            "{}/{}-{}",
            self.id,
            entry.version,
            crate::random_hex::<4>()?
        );
        let folder = self.market.folder.join(&name);
        let mut maker = DirBuilder::new();
        maker.recursive(true).mode(0o700);
        maker
            .create(folder.join("files"))
            .context("cannot make the folder of an agent")?;
        let made = match &way {
            Way::Program {
                url,
                sha256,
                command,
                args,
                ..
            } => {
                self.program(&folder, url, sha256.as_deref(), command, args)
                    .await
            }
            Way::Npm {
                package,
                version,
                args,
                ..
            } => self.package(&folder, package, version, args).await,
            Way::Uv { .. } => unreachable!("it needs no folder"),
        };
        let done = match made {
            // The last moment in which a stop counts.
            Ok(_) if self.stop.is_cancelled() => Ok(Err(Problem::Stopped)),
            Ok(made) => self.keep(entry, way, Some(name), made).await.map(Ok),
            Err(problem) => Ok(Err(problem)),
        };
        if !matches!(done, Ok(Ok(()))) && !self.market.agents.stop.is_cancelled() {
            // When the server ends, the next one does this.
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await;
        }
        done
    }

    /// Writes it down, and lets new sessions use it. Those that run keep the version before.
    async fn keep(
        &self,
        entry: AgentEntry,
        way: Way,
        folder: Option<String>,
        made: Made,
    ) -> Result<()> {
        let market = self.market;
        let here = Installed {
            icon: entry.icon.clone(),
            entry,
            way,
            folder,
            command: made.command,
            args: made.args,
            sha256: made.sha256,
            skipped_scripts: made.skipped_scripts,
            at: now_ms(),
        };
        let program = here.program(self.id, &market.folder);
        let program = program.context("the path of the data folder is no text")?;
        let (id, body) = (self.id.to_owned(), serde_json::to_string(&here)?);
        let write = move |conn: &Connection| {
            let sql = "INSERT OR REPLACE INTO market_agents (id, body) VALUES (?1, ?2)";
            conn.execute(sql, params![id, body])?;
            Ok(())
        };
        market.store.write(write)?.await.context("not saved")??;
        let before = market.agents.known(self.id);
        let icon = market.icon(here.icon.clone()).await?;
        market.agents.put(self.id, program, icon);
        lock(&market.installed).insert(self.id.to_owned(), Arc::new(here));
        if let Some(files) = before.and_then(|before| before.program.files.clone()) {
            files.retire();
            let mut older = lock(&market.older);
            older.retain(|(_, files)| files.strong_count() > 0);
            older.push((self.id.to_owned(), Arc::downgrade(&files)));
        }
        // An idle one starts again with the new version.
        market.agents.release(self.id);
        Ok(())
    }

    fn stage(&self, stage: Stage, total: Option<u64>) {
        if let Some(job) = lock(&self.market.jobs).get_mut(self.id) {
            (job.stage, job.done, job.total) = (stage, 0, total);
        }
        self.market.changed();
    }

    async fn program(
        &self,
        folder: &Path,
        url: &str,
        sha256: Option<&str>,
        command: &str,
        args: &[String],
    ) -> Result<Made, Problem> {
        let strange = Problem::Download("ADE can't use the address of this download");
        let (Ok(address), Some(format)) = (Address::read(url), Format::of(url)) else {
            return Err(strange);
        };
        let from = folder.join("download");
        let got = tokio::select! {
            got = tokio::time::timeout(DOWNLOAD_TIME, self.download(&address, &from)) => {
                got.map_err(|_| Problem::Download("The download takes too long"))??
            }
            () = self.stop.cancelled() => return Err(Problem::Stopped),
        };
        if let Some(expected) = sha256.filter(|expected| *expected != got) {
            return Err(Problem::Hash {
                expected: expected.to_owned(),
                got,
            });
        }
        self.stage(Stage::Unpacks, None);
        let (root, name, stop) = (folder.join("files"), command.to_owned(), self.stop.clone());
        let work = move || {
            unpack::unpack(&from, format, &root, &name, &stop)?;
            let _ = std::fs::remove_file(from);
            Ok(())
        };
        let done = tokio::task::spawn_blocking(work).await;
        done.unwrap_or_else(|_| Err(Problem::Unpack("The archive can't be read".to_owned())))?;
        Ok(Made {
            command: format!("files/{command}"),
            args: args.to_vec(),
            sha256: Some(got),
            skipped_scripts: false,
        })
    }

    /// Gives the hash of everything that came.
    async fn download(&self, address: &Address, to: &Path) -> Result<String, Problem> {
        const GONE: Problem = Problem::Download("The download stopped in the middle");
        const DISK: Problem = Problem::Download("ADE can't write the download to the disk");
        const LARGE: Problem = Problem::Download("The download is larger than 2 GB");
        self.stage(Stage::Downloads, None);
        let mut head = self.open(address).await?;
        let length = head
            .header(&CONTENT_LENGTH)
            .and_then(|text| text.parse().ok());
        if length.is_some_and(|length| length > MAX_DOWNLOAD) {
            return Err(LARGE);
        }
        // The download, and what comes out of it, which is often three times as much.
        check_room(&self.market.folder, length.unwrap_or(0).saturating_mul(4))?;
        self.stage(Stage::Downloads, length);
        let mut file = tokio::fs::File::create_new(to).await.map_err(|_| DISK)?;
        let mut hash = Sha256::new();
        let (mut done, mut told) = (0_u64, Instant::now());
        while let Some(piece) = within(STALL, head.piece()).await.map_err(|_| GONE)? {
            done += piece.len() as u64;
            if done > MAX_DOWNLOAD {
                return Err(LARGE);
            }
            hash.update(&piece);
            file.write_all(&piece).await.map_err(|error| disk(&error))?;
            if told.elapsed() >= TELL {
                told = Instant::now();
                if let Some(job) = lock(&self.market.jobs).get_mut(self.id) {
                    job.done = done;
                }
                self.market.changed();
                check_room(&self.market.folder, 0)?;
            }
        }
        file.flush().await.map_err(|error| disk(&error))?;
        if length.is_some_and(|length| length != done) {
            return Err(GONE);
        }
        Ok(crate::hex(&hash.finalize()))
    }

    /// Follows redirects, each of them only to where a download may come from.
    async fn open(&self, address: &Address) -> Result<Head, Problem> {
        let mut address = address.clone();
        for _ in 0..=MAX_REDIRECTS {
            let reach = self.market.sites.reach(&address);
            let reach = reach.ok_or(Problem::Download(
                "The download leads to a place that is not safe",
            ))?;
            let mut out = Out::get(&address, reach);
            out.headers.clear();
            let head = within(STALL, send(out)).await;
            let head =
                head.map_err(|_| Problem::Download("The place of the download gives no answer"))?;
            match head.status {
                StatusCode::OK => return Ok(head),
                status if status.is_redirection() => {
                    let to = head.header(&LOCATION).and_then(|to| address.redirected(to));
                    address = to.ok_or(Problem::Download(
                        "The download leads to an address that ADE can't read",
                    ))?;
                }
                StatusCode::NOT_FOUND | StatusCode::GONE => {
                    return Err(Problem::Download("The download is not there any more"));
                }
                _ => {
                    let words = "The place of the download refused it. Try again later";
                    return Err(Problem::Download(words));
                }
            }
        }
        Err(Problem::Download(
            "The download leads from one place to the next",
        ))
    }

    async fn package(
        &self,
        folder: &Path,
        package: &str,
        version: &str,
        args: &[String],
    ) -> Result<Made, Problem> {
        let npm = self.npm.as_ref().ok_or(Problem::Npm(String::new()))?;
        check_room(&self.market.folder, 0)?;
        self.stage(Stage::Npm, None);
        let files = folder.join("files");
        let own = json!({ "name": "ade-agent", "private": true }).to_string();
        let written = tokio::fs::write(files.join("package.json"), own).await;
        written.map_err(|error| disk(&error))?;
        let mut command = std::process::Command::new(npm);
        command
            .args(["install", "--prefix"])
            .arg(&files)
            .args(["--ignore-scripts", "--omit=dev", "--no-audit", "--no-fund"])
            // A program of a git repository could run while it is fetched.
            .args(["--allow-git=none", "--loglevel=error", "--"])
            .arg(format!("{package}@{version}"))
            .current_dir(&files)
            .env_clear()
            .envs(environment::clean())
            .env("PWD", &files)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let printed = Tail::default();
        let limit = self.stop.child_token();
        let run = run_to_end(command, printed.clone(), &limit);
        tokio::pin!(run);
        let code = tokio::select! {
            code = &mut run => code,
            () = tokio::time::sleep(NPM_TIME) => {
                limit.cancel();
                run.await
            }
        };
        if self.stop.is_cancelled() {
            return Err(Problem::Stopped);
        }
        let failed = || Problem::Npm(last_words(&printed.text()));
        if !matches!(code, Ok(Some(0))) {
            return Err(failed());
        }
        let (name, wanted, program) = (package.to_owned(), version.to_owned(), files.clone());
        let found = tokio::task::spawn_blocking(move || command_of(&program, &name, &wanted)).await;
        let found = found.ok().flatten().ok_or_else(|| {
            Problem::Unpack(
                "npm installed another version, or nothing that ADE can start".to_owned(),
            )
        })?;
        Ok(Made {
            command: format!("files/node_modules/.bin/{found}"),
            args: args.to_vec(),
            sha256: None,
            skipped_scripts: wanted_scripts(&files),
        })
    }
}

fn disk(error: &std::io::Error) -> Problem {
    match error.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Problem::Room,
        _ => Problem::Download("ADE can't write to the disk"),
    }
}

/// The end of what a program printed, for the user.
fn last_words(text: &str) -> String {
    let text = visible_text(text.trim()).into_owned();
    let more = text.chars().count().saturating_sub(MAX_PRINTED);
    shorten(text.chars().skip(more).collect(), MAX_PRINTED)
}

fn read_small(path: &Path) -> Option<Value> {
    let is_small = std::fs::metadata(path).is_ok_and(|about| about.len() < 32 * 1024 * 1024);
    is_small
        .then(|| std::fs::read(path).ok())?
        .and_then(|json| serde_json::from_slice(&json).ok())
}

/// The program of a package, which `npx` would start. Nothing when it is another version.
fn command_of(files: &Path, package: &str, version: &str) -> Option<String> {
    let modules = files.join("node_modules");
    let about = read_small(&modules.join(package).join("package.json"))?;
    // What comes after a plus says nothing about the order, and npm leaves it out.
    let plain = |version: &str| version.split('+').next().map(str::to_owned);
    if plain(about["version"].as_str()?) != plain(version) {
        return None;
    }
    let short = package.rsplit('/').next()?;
    let name = match &about["bin"] {
        Value::String(_) => short.to_owned(),
        Value::Object(all) => {
            let same = all.values().all(|path| Some(path) == all.values().next());
            let first = all.keys().next().filter(|_| same);
            let named = all.contains_key(short).then_some(short);
            named.or(first.map(String::as_str))?.to_owned()
        }
        _ => return None,
    };
    let fits = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    let is_name = !name.is_empty() && !name.starts_with('.') && name.bytes().all(fits);
    (is_name && modules.join(".bin").join(&name).is_file()).then_some(name)
}

/// Whether any package wanted to run a script. npm writes this down.
fn wanted_scripts(files: &Path) -> bool {
    let list = read_small(&files.join("node_modules/.package-lock.json"));
    let list: BTreeMap<String, Value> = list
        .and_then(|list| serde_json::from_value(list["packages"].clone()).ok())
        .unwrap_or_default();
    list.values().any(|one| one["hasInstallScript"] == true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(about: &Value) -> Option<String> {
        let files = tempfile::tempdir().unwrap();
        let modules = files.path().join("node_modules");
        std::fs::create_dir_all(modules.join("@acme/cli")).unwrap();
        std::fs::create_dir_all(modules.join(".bin")).unwrap();
        for name in ["cli", "acme", "other"] {
            std::fs::write(modules.join(".bin").join(name), "").unwrap();
        }
        let json = about.to_string();
        std::fs::write(modules.join("@acme/cli/package.json"), json).unwrap();
        assert_eq!(command_of(files.path(), "@acme/cli", "1.0.1"), None);
        command_of(files.path(), "@acme/cli", "1.0.0+build")
    }

    #[test]
    fn the_program_of_a_package_should_be_found() {
        let of = |bin: Value| package(&json!({ "version": "1.0.0", "bin": bin }));
        assert_eq!(of(json!("x.js")).as_deref(), Some("cli"));
        assert_eq!(of(json!({ "acme": "x.js" })).as_deref(), Some("acme"));
        let two = json!({ "other": "y.js", "cli": "x.js" });
        assert_eq!(of(two).as_deref(), Some("cli"));
        assert_eq!(of(json!({ "other": "y.js", "acme": "x.js" })), None);
        assert_eq!(
            of(json!({ "acme": "x.js", "other": "x.js" })).as_deref(),
            Some("acme")
        );
        for bad in [
            json!({ "../../x": "x.js" }),
            json!({ "missing": "x.js" }),
            json!({}),
            json!(1),
        ] {
            assert_eq!(of(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn the_best_way_that_works_should_be_taken() {
        let entry = json!({
            "id": "acme", "name": "Acme", "version": "1.0.0",
            "distribution": {
                "npx": { "package": "acme@1.0.0" }, "uvx": { "package": "acme==1.0.0" },
            },
        });
        let (read, _) = read::agents(&json!({ "agents": [entry] }), &[]).unwrap();
        let of = |npm: bool, uv: bool| {
            let has = Has {
                npm: npm.then(|| "/npm".into()),
                uv,
            };
            let (way, needs) = has.choose(&read[0]).unwrap();
            (matches!(way, Way::Npm { .. }), needs)
        };
        assert_eq!(of(true, true), (true, None));
        assert_eq!(of(false, true), (false, None));
        assert_eq!(of(false, false), (true, Some("node")));
    }

    #[test]
    fn a_wrong_hash_should_say_both() {
        let told = Problem::Hash {
            expected: "a".to_owned(),
            got: "b".to_owned(),
        }
        .told()
        .unwrap();
        assert_eq!(
            (&told["code"], &told["expected"], &told["got"]),
            (&"hash".into(), &"a".into(), &"b".into())
        );
        assert_eq!(Problem::Stopped.told(), None);
        assert!(check_room(Path::new("/"), u64::MAX / 2) == Err(Problem::Room));
        assert_eq!(last_words(&"é".repeat(3_000)).chars().count(), MAX_PRINTED);
    }
}
