//! What agents on one server may do on another one. `docs/links.md` is the contract.
//!
//! Here is the side that is opened up: it looks at its own rule for each request, keeps the code in
//! a copy of its own, and runs things in a session of its own. `away` is the other side.

pub mod app;
pub mod away;
pub mod bring;
pub mod code;
mod helper;
mod look;
mod pack;

use std::collections::{HashMap, VecDeque};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use axum::Extension;
use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::middleware::from_fn;
use axum::response::Response;
use axum::routing::post;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

use self::code::{MAX_HAVE, MAX_LEFT, MAX_PACK, is_commit};
use self::helper::{Did, Wanted};
use self::look::Look;
use crate::App;
use crate::about;
use crate::agents::{Agents, Command, lock};
use crate::changes;
use crate::describe::{shorten, visible_line};
use crate::git;
use crate::http::Failure;
use crate::lines::Line;
use crate::log;
use crate::mcp::{self, Told as Asked, ToolCall, What};
use crate::model::{Begun, CommandState, Helper, Linked, RowBody, SentCode, Status};
use crate::project;
use crate::projects;
use crate::shared::Shared;
use crate::shared::door;
use crate::shared::link::{LINK, Told};
use crate::shared::right::{Level, Right, project_id};
use crate::store::{NewSession, Store, Work, now_ms, read_body, read_output};
use crate::worktrees;

/// The agent of a session that only others use. No agent of this server has this id.
pub const NOBODY: &str = "ade-link";
/// How long a question about a task waits for news.
const WAIT: Duration = Duration::from_secs(5);
/// One part of the code, as it is sent.
pub const MAX_PIECE: usize = 2 * 1024 * 1024;
/// How long the result of a task can be asked for, and how long parts of code wait for the rest.
const KEPT: Duration = Duration::from_secs(60 * 60);
/// After this time without a question about a task, it ends. The other server gives up earlier.
const ALONE: Duration = Duration::from_secs(15 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// These are for each machine, so that one of them can't take the place of the others.
const MAX_OPEN: usize = 10;
const MAX_IN_AN_HOUR: usize = 100;
const MAX_TASKS: usize = 100;
const MAX_COPIES: i64 = 50;
const MAX_IN_A_DAY: usize = 2 * 1024 * 1024 * 1024;
/// Of the output that goes to the other server.
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_TITLE: usize = 80;
const MAX_ID: usize = 200;
/// In bytes.
const MAX_PATH: usize = 4_096;
/// The ones that were used last.
const MAX_PROJECTS: usize = 500;

pub struct Links {
    pub shared: Arc<Shared>,
    store: Arc<Store>,
    /// For code on its way.
    folder: PathBuf,
    /// The code that comes in, by the machine that sends it.
    uploads: Mutex<HashMap<String, Upload>>,
    /// By the machine that wants it, and its own name for it.
    tasks: Mutex<HashMap<(String, String), Arc<Task>>>,
    /// What each machine has asked for lately.
    lately: Mutex<HashMap<String, Lately>>,
    /// The first commits of each project. They don't change.
    roots: tokio::sync::Mutex<HashMap<String, Vec<String>>>,
    count: AtomicU64,
    /// The work of a helper on its way, by the machine that gets it.
    packs: Mutex<HashMap<String, helper::Pack>>,
    /// Only one work at a time comes in, because that is what the other side keeps.
    fetches: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Tasks that were stopped before they came, as in `tasks`.
    stopped: Mutex<HashMap<(String, String), Instant>>,
}

#[derive(Default)]
struct Lately {
    tasks: VecDeque<Instant>,
    /// Code in bytes.
    code: VecDeque<(Instant, usize)>,
}

struct Upload {
    id: String,
    file: std::fs::File,
    size: usize,
    last: Instant,
}

/// What another server wants done here.
struct Task {
    state: watch::Sender<(u64, Progress)>,
    /// Ends it: the agent that asked, or the link.
    end: CancellationToken,
    /// The session there, and the project here.
    of: (String, String),
    is_helper: bool,
    last: Mutex<Instant>,
    /// What a helper did.
    kept: Mutex<Option<helper::Kept>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Progress {
    Prepares,
    Waits { session: String },
    Runs { session: String },
    Ended(Box<Outcome>),
}

/// What became of a task.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub session: Option<String>,
    /// The user of this server said no.
    pub refused: bool,
    pub stopped: bool,
    pub exit_code: Option<i32>,
    /// Nothing when it did not start.
    pub ms: Option<u64>,
    pub hidden: usize,
    pub output: String,
    /// It could not run.
    pub problem: Option<String>,
    /// It was the task of an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<Did>,
}

impl Outcome {
    fn problem(text: impl Into<String>) -> Progress {
        Progress::Ended(Box::new(Self {
            problem: Some(text.into()),
            ..Self::default()
        }))
    }
}

/// A command or a file, for the session that only this link uses.
pub struct LinkedCall {
    pub command: String,
    /// The command is the content of this file.
    pub write: Option<String>,
    pub folder: String,
    pub code: SentCode,
    /// The rule needs no yes.
    pub allowed: bool,
    /// After a yes, it needs no other one: of this machine, in this project.
    pub remember: Option<(String, String)>,
    /// The command is a task for the agent of the session.
    pub helper: Option<Box<Helper>>,
    pub end: CancellationToken,
}

/// One question of another server.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ask {
    About {},
    Look(Look),
    Have {
        project: String,
        commits: Vec<String>,
    },
    Piece {
        upload: String,
        at: usize,
        data: String,
    },
    Start(Box<Start>),
    Wait {
        task: String,
        seen: u64,
    },
    Stop {
        task: String,
    },
    Agents {},
    /// What a helper did.
    Work {
        task: String,
        at: usize,
    },
}

#[derive(Deserialize)]
struct Start {
    /// The name of the task, which the one that asks makes up. So it can ask again after an answer
    /// got lost.
    task: String,
    project: String,
    from: From,
    code: SentCode,
    upload: Option<String>,
    command: String,
    write: Option<String>,
    #[serde(default)]
    folder: String,
    /// The command is a task for this agent.
    agent: Option<Wanted>,
}

#[derive(Deserialize)]
struct From {
    session: String,
    title: String,
    /// Its agent has read something that other people wrote.
    guarded: bool,
}

/// What is asked about a project that isn't there, or that the link doesn't count for.
const NO_PROJECT: &str = "This link has no such project";
const NO_LINK: &str = "That server allows nothing to agents of this one";
const ONLY_READ: &str = "This link is only for reading";
const GONE: &str = "The link was taken back, or allows less now";

pub fn router(app: &Arc<App>) -> axum::Router {
    axum::Router::new()
        .route(LINK, post(handle))
        .route_layer(from_fn(door::guard))
        .with_state(Arc::clone(app))
}

async fn handle(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Failure> {
    let asked = door::read_link(&app.shared, &line, &headers, body).await?;
    let told = answer(&app, &asked.from, asked.ask.clone()).await;
    asked.answer(told)
}

async fn answer(app: &Arc<App>, from: &str, ask: Value) -> Told {
    let failed = |error: anyhow::Error| {
        log(format_args!("cannot answer over a link: {error:#}"));
        "That server has a problem. Try again".to_owned()
    };
    let ask: Ask = serde_json::from_value(ask)
        .map_err(|_| "That server cannot read this. It may have another version".to_owned())?;
    let links = &app.links;
    // Also without a link: it only ends a task, or hears that the task has ended.
    match &ask {
        Ask::Stop { task } => {
            links.stop(from, task);
            return Ok(json!({}));
        }
        Ask::Wait { task, seen } => {
            let task = links.task(from, task);
            let task = task.ok_or("That server does not know this task. It may have restarted")?;
            *lock(&task.last) = Instant::now();
            let mut news = task.state.subscribe();
            let is_new = news.wait_for(|(number, _)| number != seen);
            let _ = tokio::time::timeout(WAIT, is_new).await;
            let (number, progress) = task.state.borrow().clone();
            return Ok(json!({ "number": number, "progress": progress }));
        }
        _ => {}
    }
    let (right, end) = app.shared.link_from(from).await.map_err(failed)?;
    if right.level == Level::None {
        return Err(NO_LINK.to_owned());
    }
    if !matches!(ask, Ask::About {}) {
        links.used(from).await.map_err(failed)?;
    }
    match ask {
        Ask::Stop { .. } | Ask::Wait { .. } => Ok(json!({})),
        Ask::About {} => links.about(&right).await.map_err(failed),
        Ask::Look(look) => {
            let (key, _) = links
                .project(&right, &look.project)
                .await
                .map_err(failed)??;
            look::look(app, &key, look).await
        }
        Ask::Have { project, commits } => {
            let (key, level) = links.project(&right, &project).await.map_err(failed)??;
            acts(level)?;
            if commits.len() > MAX_HAVE || !commits.iter().all(|one| is_commit(one)) {
                return Err("These are no commits".to_owned());
            }
            let known = code::known(Path::new(&key), &commits).await;
            let known = known.map_err(|problem| format!("That server says: {problem}"))?;
            Ok(json!({ "have": known }))
        }
        Ask::Piece { upload, at, data } => {
            acts(right.level)?;
            let data = BASE64_STANDARD.decode(data);
            let data = data.map_err(|_| "This part cannot be read".to_owned())?;
            links.take_piece(from, &upload, at, &data)?;
            Ok(json!({}))
        }
        Ask::Agents {} => {
            acts(right.level)?;
            helper::agents(app).await
        }
        Ask::Work { task, at } => {
            let key = links.task(from, &task).map(|task| task.of.1.clone());
            let id = project_id(&key.unwrap_or_default());
            let (_, level) = links.project(&right, &id).await.map_err(failed)??;
            acts(level)?;
            helper::piece(links, from, &task, at).await
        }
        Ask::Start(start) => {
            let (key, level) = links
                .project(&right, &start.project)
                .await
                .map_err(failed)??;
            acts(level)?;
            links.start(app, from, key, level, end, *start)?;
            Ok(json!({}))
        }
    }
}

fn acts(level: Level) -> Result<(), String> {
    if level >= Level::Ask {
        Ok(())
    } else {
        Err(ONLY_READ.to_owned())
    }
}

impl Links {
    pub fn new(data: &Path, shared: Arc<Shared>, store: Arc<Store>) -> Result<Self> {
        let folder = data.join("links");
        // Left behind by a server that ended in the middle.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        Ok(Self {
            shared,
            store,
            folder,
            uploads: Mutex::default(),
            tasks: Mutex::default(),
            lately: Mutex::default(),
            roots: tokio::sync::Mutex::default(),
            count: AtomicU64::new(0),
            packs: Mutex::default(),
            fetches: Mutex::default(),
            stopped: Mutex::default(),
        })
    }

    /// Call this before anything looks at the copies with code of other servers.
    pub async fn know_copies(&self) -> Result<()> {
        let read = |conn: &Connection| {
            let sql = "SELECT path FROM copies WHERE is_foreign
                       OR session IN (SELECT id FROM sessions WHERE link IS NOT NULL)";
            let mut all = conn.prepare(sql)?;
            let all = all.query_map([], |row| row.get::<_, String>(0))?;
            Ok(all.collect::<rusqlite::Result<Vec<_>>>()?)
        };
        for top in self.store.read(read).await? {
            git::keep_filters_out(Path::new(&top));
        }
        Ok(())
    }

    /// A path for a file that nobody else uses.
    pub fn free_file(&self) -> PathBuf {
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        self.folder.join(format!("{number}.part"))
    }

    fn task(&self, from: &str, id: &str) -> Option<Arc<Task>> {
        let tasks = lock(&self.tasks);
        tasks.get(&(from.to_owned(), id.to_owned())).cloned()
    }

    fn stop(&self, from: &str, id: &str) {
        // One lock, so that a start is before or after it.
        let tasks = lock(&self.tasks);
        let name = (from.to_owned(), id.to_owned());
        if let Some(task) = tasks.get(&name) {
            return task.end.cancel();
        }
        let mut stopped = lock(&self.stopped);
        stopped.retain(|_, time| time.elapsed() < ALONE);
        let own = stopped.keys().filter(|(machine, _)| machine == from);
        if own.count() < MAX_TASKS && id.len() <= MAX_ID {
            stopped.insert(name, Instant::now());
        }
    }

    async fn used(&self, from: &str) -> Result<()> {
        let from = from.to_owned();
        let write = move |conn: &Connection| {
            conn.execute(
                "INSERT OR REPLACE INTO link_uses (machine, used_at) VALUES (?1, ?2)",
                params![from, now_ms()],
            )?;
            Ok::<_, anyhow::Error>(())
        };
        self.store.write(write)?.await.context("not saved")?
    }

    /// The folder and the name of each project of this server.
    async fn projects(&self) -> Result<Vec<(String, String)>> {
        let all = projects::list(&self.store, MAX_PROJECTS).await?;
        Ok(all.into_iter().map(|one| (one.path, one.name)).collect())
    }

    /// The folder of a project that this link counts for, and what it may do there.
    async fn project(&self, right: &Right, id: &str) -> Result<Result<(String, Level), String>> {
        let level = right.in_project(id);
        let all = match level {
            Level::None => Vec::new(),
            _ => self.projects().await?,
        };
        let found = all.into_iter().find(|(key, _)| project_id(key) == id);
        Ok(found
            .map(|(key, _)| (key, level))
            .ok_or_else(|| NO_PROJECT.to_owned()))
    }

    async fn about(&self, right: &Right) -> Result<Value> {
        let mut projects = Vec::new();
        for (key, name) in self.projects().await? {
            let id = project_id(&key);
            if right.in_project(&id) > Level::None {
                let roots = self.roots(&key).await;
                projects.push(json!({ "id": id, "name": name, "roots": roots }));
            }
        }
        Ok(json!({
            "level": right.level,
            "system": about::name(),
            "projects": projects,
        }))
    }

    /// Nothing for a project without Git.
    pub async fn roots(&self, key: &str) -> Vec<String> {
        let mut known = self.roots.lock().await;
        if let Some(roots) = known.get(key) {
            return roots.clone();
        }
        let roots = code::roots(Path::new(key)).await.unwrap_or_default();
        if !roots.is_empty() {
            known.insert(key.to_owned(), roots.clone());
        }
        roots
    }

    /// Keeps the next part of the code. A new upload replaces the one before.
    fn take_piece(&self, from: &str, id: &str, at: usize, data: &[u8]) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("That server cannot keep the code: {error}");
        if data.is_empty() || data.len() > MAX_PIECE || id.len() > MAX_ID {
            return Err("This part is too large".to_owned());
        }
        let mut uploads = lock(&self.uploads);
        uploads.retain(|_, upload| upload.last.elapsed() < KEPT);
        if at == 0 {
            let path = self.free_file();
            let file = std::fs::File::options()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&path)
                .map_err(failed)?;
            // It lives for as long as it is open.
            std::fs::remove_file(&path).map_err(failed)?;
            let upload = Upload {
                id: id.to_owned(),
                file,
                size: 0,
                last: Instant::now(),
            };
            uploads.insert(from.to_owned(), upload);
        }
        let upload = uploads.get_mut(from).filter(|upload| upload.id == id);
        let upload = upload.ok_or("The parts before this one are gone. Try again")?;
        if at > upload.size || at + data.len() > MAX_PACK {
            return Err("These parts do not fit together".to_owned());
        }
        upload
            .file
            .seek(SeekFrom::Start(at as u64))
            .and_then(|_| upload.file.write_all(data))
            .map_err(failed)?;
        (upload.size, upload.last) = (at + data.len(), Instant::now());
        Ok(())
    }

    fn take_upload(&self, from: &str, id: &str) -> Result<Vec<u8>, String> {
        let gone = || "The code is gone. Try again".to_owned();
        let mut upload = {
            let mut uploads = lock(&self.uploads);
            if uploads.get(from).is_none_or(|upload| upload.id != id) {
                return Err(gone());
            }
            uploads.remove(from).ok_or_else(gone)?
        };
        let mut data = Vec::new();
        upload
            .file
            .rewind()
            .and_then(|()| std::io::Read::read_to_end(&mut upload.file, &mut data))
            .map_err(|error| format!("That server cannot read the code: {error}"))?;
        data.truncate(upload.size);
        self.count_code(from, data.len())?;
        Ok(data)
    }

    /// Only what is used counts, and not what came twice or was given up.
    fn count_code(&self, from: &str, size: usize) -> Result<(), String> {
        let mut lately = lock(&self.lately);
        let code = &mut lately.entry(from.to_owned()).or_default().code;
        code.retain(|(time, _)| time.elapsed() < DAY);
        let sum: usize = code.iter().map(|(_, size)| size).sum();
        if sum + size > MAX_IN_A_DAY {
            let oldest = code
                .front()
                .map_or(Duration::ZERO, |(time, _)| time.elapsed());
            let hours = DAY.saturating_sub(oldest).as_secs().div_ceil(60 * 60);
            return Err(format!(
                "That server got 2 GB of code from this one in the last day, which is the limit. \
                 There is room again in {hours} h. A commit that is pushed and fetched there does \
                 not count"
            ));
        }
        code.push_back((Instant::now(), size));
        Ok(())
    }

    /// Begins a task. What it does goes on without the one that asked.
    fn start(
        &self,
        app: &Arc<App>,
        from: &str,
        key: String,
        level: Level,
        link: CancellationToken,
        mut start: Start,
    ) -> Result<(), String> {
        let commits = is_commit(&start.code.commit);
        let fits = |text: &str| !text.is_empty() && text.len() <= MAX_ID;
        if !commits || !fits(&start.task) || !fits(&start.from.session) {
            return Err("That server cannot read this task".to_owned());
        }
        let paths = [Some(&start.folder), start.write.as_ref()];
        if start.code.left_out.len() > MAX_LEFT
            || paths.iter().flatten().any(|path| path.len() > MAX_PATH)
        {
            return Err("That server cannot read this task".to_owned());
        }
        for name in &mut start.code.left_out {
            *name = code::left_name(name);
        }
        let name = (from.to_owned(), start.task.clone());
        let of = (start.from.session.clone(), key.clone());
        let task = {
            let mut tasks = lock(&self.tasks);
            if tasks.contains_key(&name) {
                return Ok(());
            }
            tasks.retain(|_, task| !task.has_ended() || lock(&task.last).elapsed() < KEPT);
            let own = tasks.iter().filter(|((machine, _), _)| machine == from);
            let (ended, open): (Vec<_>, Vec<_>) = own.partition(|(_, task)| task.has_ended());
            if open.len() >= MAX_OPEN {
                return Err(format!(
                    "That server has {MAX_OPEN} tasks of this one already. Wait until one is done"
                ));
            }
            let oldest = ended.iter().min_by_key(|(_, task)| *lock(&task.last));
            let oldest = oldest.filter(|_| ended.len() >= MAX_TASKS);
            if let Some(name) = oldest.map(|(name, _)| (*name).clone()) {
                tasks.remove(&name);
            }
            let is_busy = |((machine, _), task): (&(String, String), &Arc<Task>)| {
                // Each helper has a session of its own.
                let is_helper = start.agent.is_some() || task.is_helper;
                machine == from && task.of == of && !is_helper && !task.has_ended()
            };
            if tasks.iter().any(is_busy) {
                return Err(
                    "That server still does the last task of this session. Wait for it, \
                            or stop it"
                        .to_owned(),
                );
            }
            let mut lately = lock(&self.lately);
            let lately = &mut lately.entry(from.to_owned()).or_default().tasks;
            lately.retain(|time| time.elapsed() < HOUR);
            if lately.len() >= MAX_IN_AN_HOUR {
                return Err(format!(
                    "That server got {MAX_IN_AN_HOUR} tasks from this one in the last hour, which \
                     is the limit. Try again later"
                ));
            }
            lately.push_back(Instant::now());
            let task = Arc::new(Task {
                // 0 is what the other server has seen, so that its first question waits for news.
                state: watch::Sender::new((0, Progress::Prepares)),
                end: link.child_token(),
                of,
                is_helper: start.agent.is_some(),
                last: Mutex::new(Instant::now()),
                kept: Mutex::default(),
            });
            if lock(&self.stopped).remove(&name).is_some() {
                task.end.cancel();
            }
            tasks.insert(name, Arc::clone(&task));
            task
        };
        let (app, from) = (Arc::clone(app), from.to_owned());
        tokio::spawn(end_when_alone(Arc::clone(&task), ALONE));
        // Tracked, so that no half of a copy stays when the server stops.
        let tasks = app.tasks.clone();
        tasks.spawn(async move {
            let work = work(&app, &task, &from, key, level, start);
            let end = match work.await {
                Ok(outcome) => Progress::Ended(Box::new(outcome)),
                Err(words) => Outcome::problem(words),
            };
            // When the link is gone, that is the reason, whatever else went wrong.
            task.tell(match link.is_cancelled() && !app.stop.is_cancelled() {
                true => Outcome::problem(GONE),
                false => without_values(&app, end).await,
            });
        });
        Ok(())
    }
}

/// The problem can be in the words of an agent, and then a secret can be in it.
async fn without_values(app: &App, end: Progress) -> Progress {
    let Progress::Ended(mut outcome) = end else {
        return end;
    };
    if let Some(problem) = outcome.problem.take() {
        let clean = look::without_values(app, problem).await;
        outcome.problem = Some(clean.unwrap_or_else(|problem| problem));
    }
    Progress::Ended(outcome)
}

/// The other server asks how a task goes, until it has ended. When it does not for so long, it has
/// given up, or was started again.
async fn end_when_alone(task: Arc<Task>, time: Duration) {
    while !task.has_ended() {
        let alone = lock(&task.last).elapsed();
        if alone >= time {
            return task.end.cancel();
        }
        tokio::time::sleep(time - alone).await;
    }
}

impl Task {
    fn tell(&self, progress: Progress) {
        self.state.send_if_modified(|(number, old)| {
            let is_new = *old != progress;
            if is_new {
                *number += 1;
                *old = progress;
            }
            is_new
        });
    }

    fn has_ended(&self) -> bool {
        matches!(self.state.borrow().1, Progress::Ended(_))
    }
}

/// Does a task, from the code that came until its result. An error is for the agent and the user
/// of the other server.
async fn work(
    app: &Arc<App>,
    task: &Task,
    from: &str,
    key: String,
    level: Level,
    mut start: Start,
) -> Result<Outcome, String> {
    let links = &app.links;
    let failed = |error: anyhow::Error| failed_with("do a task of a link", &error);
    let wanted = start.agent.take();
    if task.end.is_cancelled() {
        return Ok(stopped(None));
    }
    if wanted.as_ref().is_some_and(Wanted::goes_on) {
        // It works with what it has already.
        return helper::work(app, task, from, &key, level, start, wanted).await;
    }
    let pack = match &start.upload {
        Some(upload) => Some(links.take_upload(from, upload)?),
        None => None,
    };
    let of = (from.to_owned(), start.from.session.clone(), key.clone());
    if wanted.is_some() || links.session_of(of).await.map_err(failed)?.is_none() {
        // Before anything of the code stays here.
        links.has_room(from).await?;
    }
    code::take(Path::new(&key), pack, &start.code.commit, None).await?;
    if task.end.is_cancelled() {
        return Ok(stopped(None));
    }
    if wanted.is_some() {
        return helper::work(app, task, from, &key, level, start, wanted).await;
    }
    let session = session_for(app, from, &key, &start).await?;
    if task.end.is_cancelled() {
        return Ok(stopped(Some(session)));
    }
    let guarded = app.agents.session(&session).is_some_and(|s| s.guarded);
    let level = if guarded { Level::Ask } else { level };
    let folder = start.folder.clone();
    let asks = start.write.is_some() && app.agents.rules.get().always_ask;
    let allowed = match level {
        _ if asks => false,
        Level::Full => true,
        Level::Edit | Level::Auto if start.write.is_some() => true,
        Level::Auto => links
            .may_again(from, &key, &start.command, &folder)
            .await
            .map_err(failed)?,
        _ => false,
    };
    let call = LinkedCall {
        command: start.command,
        write: start.write,
        folder,
        code: start.code,
        allowed,
        remember: (level == Level::Auto).then(|| (from.to_owned(), key)),
        helper: None,
        end: task.end.clone(),
    };
    follow(app, task, session, call).await
}

/// The words for the other server. The reason is for the log here.
fn failed_with(what: &str, error: &anyhow::Error) -> String {
    log(format_args!("cannot {what}: {error:#}"));
    "That server has a problem. Try again".to_owned()
}

fn stopped(session: Option<String>) -> Outcome {
    Outcome {
        session,
        stopped: true,
        ..Outcome::default()
    }
}

/// Gives the call to the session, and tells how it goes until it is over.
async fn follow(
    app: &Arc<App>,
    task: &Task,
    session: String,
    call: LinkedCall,
) -> Result<Outcome, String> {
    const BUSY: &str = "That server is busy. Try again";
    let ask = async |call: ToolCall| {
        let (reply, told) = oneshot::channel();
        let sent = app.agents.send(&session, Command::Tool { call, reply });
        sent.map_err(|_| BUSY)?;
        told.await.map_err(|_| "That server is stopping")
    };
    let later = match ask(ToolCall::Linked(Box::new(call))).await? {
        Asked::Later(later) => later,
        // It did not begin.
        Asked::Now(answer) => return Err(answer.text),
    };
    let What::Command { id, runs } = later.what else {
        return Err(BUSY.to_owned());
    };
    let (mut news, mut runs) = (later.news, runs.subscribe());
    loop {
        let now = *runs.borrow_and_update();
        task.tell(match (now, session.clone()) {
            (true, session) => Progress::Runs { session },
            (false, session) => Progress::Waits { session },
        });
        tokio::select! {
            _ = &mut news => break,
            _ = runs.changed() => {}
            () = task.end.cancelled() => {
                // A card goes away, and a command ends. No yes counts any more, so this can wait.
                while app.agents.send(&session, Command::Stop).is_err() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let _ = news.await;
                break;
            }
        }
    }
    // After a stop, it takes a moment until the command has ended. And then until that is saved.
    while let Asked::Later(later) = ask(ToolCall::Result(id.clone())).await? {
        let _ = later.news.await;
    }
    let num = app.store.session_num(&session).unwrap_or_default();
    let read = app.store.read(move |conn| {
        let row_id = format!("command-{id}");
        let body = read_body(conn, num, &row_id)?;
        Ok((body, read_output(conn, num, &row_id)?.unwrap_or_default()))
    });
    let (body, output) = read.await.map_err(|error| {
        log(format_args!("cannot read the result of a task: {error:#}"));
        "That server cannot read the result".to_owned()
    })?;
    let RowBody::Command {
        state,
        exit_code,
        ms,
        hidden,
        problem,
        ..
    } = body
    else {
        return Err("That server cannot read the result".to_owned());
    };
    Ok(Outcome {
        session: Some(session),
        refused: state == CommandState::Refused,
        stopped: !matches!(state, CommandState::Done | CommandState::Refused),
        exit_code,
        ms,
        hidden,
        output: end_of(output),
        problem,
        helper: None,
    })
}

/// What another server gets of a long output.
fn end_of(output: String) -> String {
    const LEFT_OUT: &str = "[The start is only on that server]\n";
    if output.len() <= MAX_OUTPUT + LEFT_OUT.len() {
        return output;
    }
    let mut start = output.len() - MAX_OUTPUT;
    while !output.is_char_boundary(start) {
        start += 1;
    }
    format!("{LEFT_OUT}{}", &output[start..])
}

/// The session here for one session there, with the code in its copy.
async fn session_for(
    app: &Arc<App>,
    from: &str,
    key: &str,
    start: &Start,
) -> Result<String, String> {
    let failed = |error: anyhow::Error| {
        log(format_args!("cannot make a session for a link: {error:#}"));
        "That server cannot make a session for this".to_owned()
    };
    let agents = &app.agents;
    let of = (from.to_owned(), start.from.session.clone(), key.to_owned());
    let known = app.links.session_of(of.clone()).await.map_err(failed)?;
    let known = known.and_then(|(id, branch)| Some((agents.session(&id)?, branch)));
    if let Some((session, branch)) = known
        && let Some(folder) = &session.folder
        && Path::new(folder).is_dir()
    {
        if session.status != Status::Done {
            return Err(
                "That server still does the last task of this session. Wait for it, or \
                        stop it"
                    .to_owned(),
            );
        }
        let top = Path::new(folder);
        // So that nobody deletes it in the meantime.
        let in_use = agents.in_use.command(top);
        let _in_use = in_use.ok_or("That server is deleting the copy. Try again")?;
        let commit = &start.code.commit;
        code::put(top, &branch, commit).await?;
        changes::start_again(agents, &session.id, commit.clone(), branch)
            .await
            .map_err(failed)?;
        if start.from.guarded && !session.guarded {
            let work = Work {
                guard: true,
                ..Work::default()
            };
            save(agents, &session.id, work).await.map_err(failed)?;
        }
        return Ok(session.id);
    }
    app.links.has_room(from).await?;
    let name = app.shared.called(from).await.map_err(failed)?;
    let title = shorten(
        visible_line(start.from.title.trim()).into_owned(),
        MAX_TITLE,
    );
    let project = project::name(key);
    let copy = worktrees::make(
        &agents.worktrees,
        &project,
        Path::new(key),
        &format!("{name} {title}"),
        worktrees::From::Elsewhere(start.code.commit.clone()),
        &agents.stop,
    )
    .await?;
    let id = format!("live-{}", crate::random_id());
    let new = NewSession {
        title: format!("{name}: {title}"),
        own_title: false,
        project,
        agent: NOBODY.to_owned(),
        folder: copy.folder.to_string_lossy().into_owned(),
        worktree: true,
        branch: Some(copy.branch.clone()),
        base: Some(copy.base.clone()),
        chosen: Default::default(),
        model: None,
        copy: copy.top.to_str().map(str::to_owned),
        project_key: Some(key.to_owned()),
        tool_server: mcp::new_server_name(),
        link: Some(Linked {
            machine: from.to_owned(),
            name,
            session: start.from.session.clone(),
            title,
            helper: false,
        }),
        asker: None,
        side: false,
        schedule: None,
        begun: Begun::default(),
        prepare: false,
    };
    let work = Work {
        create: Some(new),
        guard: start.from.guarded,
        ..Work::default()
    };
    if let Err(error) = save(agents, &id, work).await {
        copy.remove().await;
        return Err(failed(error));
    }
    let saved = app.links.keep_session(of, id.clone(), copy.branch).await;
    saved.map_err(failed)?;
    Ok(id)
}

async fn save(agents: &Agents, id: &str, work: Work) -> Result<()> {
    let saved = agents.store.save(id, work)?.await?;
    saved.map(drop).map_err(|error| anyhow!(error))
}

// ---- What is saved ----

type Key = (String, String, String);

impl Links {
    async fn session_of(&self, (machine, far, project): Key) -> Result<Option<(String, String)>> {
        let read = move |conn: &Connection| {
            let sql = "SELECT session, branch FROM link_sessions
                       WHERE machine = ?1 AND far_session = ?2 AND project = ?3";
            let found = conn.query_row(sql, [machine, far, project], |row| {
                Ok((row.get(0)?, row.get(1)?))
            });
            Ok(found.optional()?)
        };
        self.store.read(read).await
    }

    /// Whether there can be one more copy for agents of this server.
    async fn has_room(&self, from: &str) -> Result<(), String> {
        let machine = from.to_owned();
        let read = move |conn: &Connection| {
            let sql = "SELECT COUNT(*) FROM copies WHERE session IN
                       (SELECT id FROM sessions WHERE link ->> 'machine' = ?1)";
            Ok(conn.query_row(sql, [machine], |row| row.get::<_, i64>(0))?)
        };
        let count = self.store.read(read).await.map_err(|error| {
            log(format_args!("cannot count copies: {error:#}"));
            "That server has a problem. Try again".to_owned()
        })?;
        if count >= MAX_COPIES {
            return Err(format!(
                "That server has {MAX_COPIES} copies for agents of this one. Delete some there \
                 first, in Settings"
            ));
        }
        Ok(())
    }

    async fn keep_session(
        &self,
        (machine, far, project): Key,
        session: String,
        branch: String,
    ) -> Result<()> {
        let write = move |conn: &Connection| {
            let sql = "INSERT OR REPLACE INTO link_sessions VALUES (?1, ?2, ?3, ?4, ?5)";
            conn.execute(sql, [machine, far, project, session, branch])?;
            Ok::<_, anyhow::Error>(())
        };
        self.store.write(write)?.await.context("not saved")?
    }

    /// Whether the user allowed this before.
    async fn may_again(
        &self,
        from: &str,
        project: &str,
        command: &str,
        folder: &str,
    ) -> Result<bool> {
        let all = [from, project, command, folder].map(str::to_owned);
        let read = move |conn: &Connection| {
            let sql = "SELECT 1 FROM link_commands
                       WHERE machine = ?1 AND project = ?2 AND command = ?3 AND folder = ?4";
            Ok(conn.prepare(sql)?.exists(all)?)
        };
        self.store.read(read).await
    }
}

/// The user said yes to a command, under a rule that asks only once. `end` is the one of the task:
/// when the rule is gone, its list is gone, too, or will be.
pub async fn remember(
    store: &Store,
    (machine, project): (String, String),
    command: String,
    folder: String,
    end: CancellationToken,
) -> Result<()> {
    let write = move |conn: &Connection| {
        if end.is_cancelled() {
            return Ok(());
        }
        let sql = "INSERT OR IGNORE INTO link_commands VALUES (?1, ?2, ?3, ?4)";
        conn.execute(sql, [machine, project, command, folder])?;
        Ok::<_, anyhow::Error>(())
    };
    store.write(write)?.await.context("not saved")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_task_should_end_when_nobody_asks_about_it() {
        let task = Arc::new(Task {
            state: watch::Sender::new((0, Progress::Prepares)),
            end: CancellationToken::new(),
            of: Default::default(),
            is_helper: true,
            last: Mutex::new(Instant::now()),
            kept: Mutex::default(),
        });
        let time = Duration::from_millis(300);
        let ends = tokio::spawn(end_when_alone(Arc::clone(&task), time));
        let begins = Instant::now();
        while begins.elapsed() < time * 2 {
            *lock(&task.last) = Instant::now();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!task.end.is_cancelled());
        task.end.cancelled().await;
        ends.await.unwrap();
    }
}
