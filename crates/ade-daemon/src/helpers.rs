//! Agents that work for another agent. `docs/helpers.md` is the contract.
//!
//! Here is what both sides of a link and a helper on this server have in common: how many there can
//! be, which agent it is, how long it works, and what it did. `conversation/requests/helpers.rs` is
//! the tool that starts one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::App;
use crate::agents::{Agents, Begin, Command, Task, lock};
use crate::changes;
use crate::describe::visible_line;
use crate::exposed;
use crate::links::bring;
use crate::links::code::{self, Work};
use crate::log;
use crate::model::{
    Author, Begun, EventBody, Helper, HelperWork, Level, RowBody, Said, SentCode, Session, Status,
    When,
};
use crate::options::{self, Category, Chosen, Offer};
use crate::store::{self, read_body, read_rows};

/// How many can work at once for one session, with all below it.
pub const MAX_AT_ONCE: usize = 3;
/// A helper can have helpers, and those can't.
pub const MAX_DEEP: usize = 2;
/// How long a task may take, without the time that it waits for the user.
pub const WORK_TIME: Duration = Duration::from_secs(60 * 60);
/// How long a task may take in all.
pub const WHOLE_TIME: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a helper may take to stop. The agent has 10 seconds of it.
const STOP_TIME: Duration = Duration::from_secs(20);
/// Of a helper, the newest ones. Its answer is the last text in them.
const MAX_ROWS: i64 = 200;
/// What an agent reads about the models of another one.
const MAX_MODELS: usize = 50;

// ---- How many ----

/// Who works now, by the session at the top.
#[derive(Default)]
pub struct Helping(Mutex<HashMap<String, usize>>);

/// The right of one helper to work. It ends when this is dropped.
pub struct Place {
    all: Arc<Helping>,
    top: String,
}

impl Helping {
    pub fn enter(self: &Arc<Self>, top: &str) -> Option<Place> {
        let mut all = lock(&self.0);
        let count = all.entry(top.to_owned()).or_default();
        if *count >= MAX_AT_ONCE {
            return None;
        }
        *count += 1;
        Some(Place {
            all: Arc::clone(self),
            top: top.to_owned(),
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut all = lock(&self.all.0);
        if let Some(count) = all.get_mut(&self.top) {
            *count -= 1;
            if *count == 0 {
                all.remove(&self.top);
            }
        }
    }
}

/// The session at the top, and how many are above this one.
pub fn above(agents: &Agents, session: &str) -> (String, usize) {
    let sessions = agents.store.sessions();
    let sessions = sessions.borrow();
    let (mut top, mut count) = (session.to_owned(), 0);
    while let Some(asker) = sessions.get(&top).and_then(|e| e.session.asker.clone()) {
        (top, count) = (asker, count + 1);
        if count > MAX_DEEP {
            break;
        }
    }
    (top, count)
}

/// Whether the agent of this session can hand work to others.
pub fn may_start(agents: &Agents, session: &str) -> bool {
    above(agents, session).1 < MAX_DEEP
}

// ---- Which one ----

pub struct Wanted {
    pub agent: String,
    pub name: String,
    pub options: Chosen,
    pub model: Option<String>,
}

/// The agent and the model for a helper of this session. An error is for the agent that asks.
pub async fn choose(
    agents: &Agents,
    asker: &Session,
    agent: Option<&str>,
    model: Option<&str>,
) -> Result<Wanted, String> {
    let id = match agent {
        None => asker.agent.clone(),
        Some(wanted) => find(agents, wanted)?,
    };
    let program = agents.program(&id);
    let program = program.ok_or("This server does not have this agent any more")?;
    let asks = |id: &str| agents.program(id).is_none_or(|p| p.ask_mode.is_some());
    if program.ask_mode.is_none() && asks(&asker.agent) {
        return Err(format!(
            "{} decides by itself when to ask the user, and you do not. So it cannot work for you",
            program.name
        ));
    }
    if asker.guarded {
        agents.may_read(&id)?;
    }
    let unread = |error: anyhow::Error| {
        log(format_args!("cannot read what an agent offers: {error:#}"));
        "ADE cannot read what this agent offers. Try again".to_owned()
    };
    let offers = agents.offers(&id).await.map_err(unread)?;
    let mut options = Chosen::new();
    if id == asker.agent {
        let num = agents.store.session_num(&asker.id).unwrap_or_default();
        let read = move |conn: &rusqlite::Connection| store::read_live(conn, num);
        let live = agents.store.read(read).await.map_err(unread)?;
        options = live.map(|live| live.chosen).unwrap_or_default();
        // What the agent does not offer any more would end the start.
        options.retain(|id, value| {
            let offer = offers.iter().find(|offer| offer.id == *id);
            offer.is_some_and(|offer| offer.choice(value).is_some())
        });
    }
    if let Some(wanted) = model {
        options = with_model(&program.name, &offers, wanted)?;
    }
    let model = options::model_name(&options::with_choices(offers, &options));
    Ok(Wanted {
        agent: id,
        name: program.name.clone(),
        options,
        model,
    })
}

/// The id of an agent that is meant by its id or its name.
fn find(agents: &Agents, wanted: &str) -> Result<String, String> {
    let all = agents.list();
    let wanted = wanted.trim();
    if all.iter().any(|(id, _)| id == wanted) {
        return Ok(wanted.to_owned());
    }
    let named = |(_, known): &&(String, crate::agents::Known)| known.program.name == wanted;
    let mut found = all.iter().filter(named);
    match (found.next(), found.next()) {
        (Some((id, _)), None) => Ok(id.clone()),
        (Some(_), Some(_)) => Err("Several agents have this name. Use the id".to_owned()),
        (None, _) => Err("There is no such agent. Call list_agents".to_owned()),
    }
}

/// The choice of a model, by its value or its name.
pub fn with_model(agent: &str, offers: &[Offer], wanted: &str) -> Result<Chosen, String> {
    let wanted = wanted.trim();
    let models = || offers.iter().filter(|o| o.category == Category::Model);
    if models().next().is_none() {
        return Err(format!(
            "ADE does not know the models of {agent} yet. Leave the model out"
        ));
    }
    let by = |fits: &dyn Fn(&options::OfferedValue) -> bool| {
        models().find_map(|offer| {
            let choice = offer.choices.iter().find(|choice| fits(choice))?;
            Some(Chosen::from([(offer.id.clone(), choice.value.clone())]))
        })
    };
    by(&|choice| choice.value == wanted)
        .or_else(|| by(&|choice| choice.name == wanted))
        .ok_or_else(|| format!("{agent} does not offer this model. Call list_agents"))
}

/// One agent, for an agent that looks for help.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    /// The value and the name of each.
    pub models: Vec<(String, String)>,
}

/// All agents of this server. With `asking`, only those with a mode that asks.
pub async fn shown(agents: &Agents, asking: bool) -> Result<Vec<Shown>, String> {
    let mut all = Vec::new();
    for (id, known) in agents.list() {
        if asking && known.program.ask_mode.is_none() {
            continue;
        }
        let offers = agents.offers(&id).await.map_err(|error| {
            log(format_args!("cannot read what an agent offers: {error:#}"));
            "ADE cannot read what the agents offer. Try again".to_owned()
        })?;
        let models = offers.into_iter().filter(|o| o.category == Category::Model);
        let models = models.flat_map(|offer| offer.choices);
        all.push(Shown {
            id,
            name: known.program.name.clone(),
            models: models
                .take(MAX_MODELS)
                .map(|choice| (choice.value, choice.name))
                .collect(),
        });
    }
    Ok(all)
}

/// What `list_agents` says about them.
pub fn words(all: &[Shown], own: Option<&str>) -> String {
    let mut text = String::new();
    for agent in all {
        let same = match own == Some(agent.id.as_str()) {
            true => ", the same as you",
            false => "",
        };
        let (name, id) = (visible_line(&agent.name), visible_line(&agent.id));
        text.push_str(&format!("- {name} (id {id}{same})\n"));
        for (value, name) in &agent.models {
            let (value, name) = (visible_line(value), visible_line(name));
            text.push_str(&format!("  - model {value}: {name}\n"));
        }
        if agent.models.is_empty() {
            text.push_str("  - ADE does not know its models yet\n");
        }
    }
    if text.is_empty() {
        text = "There is no agent".to_owned();
    }
    text.trim_end().to_owned()
}

// ---- Its work ----

/// What became of a task.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The user of this server said no to its start.
    pub refused: bool,
    pub stopped: bool,
    /// How long it worked.
    pub ms: u64,
    pub answer: String,
    /// It could not go on.
    pub problem: Option<String>,
}

/// The last row of a session, to know later what came after.
pub async fn last_row(agents: &Agents, session: &str) -> i64 {
    let num = agents.store.session_num(session).unwrap_or_default();
    let read = move |conn: &rusqlite::Connection| {
        let sql = "SELECT COALESCE(MAX(idx), -1) FROM rows WHERE session = ?1";
        Ok(conn.query_row(sql, [num], |row| row.get(0))?)
    };
    agents.store.read(read).await.unwrap_or(-1)
}

/// Waits until a session has done its task, whose message is saved. `after` is the last row before
/// it. `waits` hears whether it needs the user.
pub async fn follow(
    agents: &Arc<Agents>,
    session: &str,
    after: i64,
    stop: &CancellationToken,
    mut waits: impl FnMut(bool),
) -> Outcome {
    let (began, mut worked) = (Instant::now(), Duration::ZERO);
    let mut news = agents.store.sessions();
    let mut late = None;
    let ended = loop {
        let state = {
            let sessions = news.borrow_and_update();
            sessions.get(session).map(|entry| {
                let queue = &entry.queue;
                let is_over = queue.messages.is_empty() || queue.paused;
                // Its own helpers can need the user, too.
                let below = sessions.values().any(|other| {
                    other.session.asker.as_deref() == Some(session)
                        && !other.session.side
                        && other.session.status == Status::NeedsYou
                });
                let waits = below || entry.session.status == Status::NeedsYou;
                (entry.session.status == Status::Done && is_over, waits)
            })
        };
        let Some((is_done, now)) = state else {
            break false;
        };
        if is_done {
            break true;
        }
        waits(now);
        let since = Instant::now();
        // It can work on while a question is open, so there is a limit for that, too.
        let whole = WHOLE_TIME.saturating_sub(began.elapsed());
        let left = match now {
            true => whole,
            false => whole.min(WORK_TIME.saturating_sub(worked)),
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => break false,
            changed = news.changed() => if changed.is_err() { break false },
            () = sleep(left) => {
                late = Some(match left == whole {
                    true => "did not end in 24 hours".to_owned(),
                    false => format!("worked for {} minutes", WORK_TIME.as_secs() / 60),
                });
                break false;
            }
        }
        if !now {
            worked += since.elapsed();
        }
    };
    if !ended {
        end(agents, session).await;
    }
    let ms = worked.as_millis().try_into().unwrap_or(u64::MAX);
    let mut outcome = read(agents, session, after).await;
    outcome.ms = ms;
    if let Some(late) = late {
        outcome.problem = Some(format!("It {late}, which is the limit, so ADE stopped it"));
    } else if !ended {
        outcome.stopped = true;
    }
    outcome
}

/// Stops a session, with everything that works for it, and waits for its end.
pub async fn end(agents: &Arc<Agents>, session: &str) {
    while agents.send(session, Command::Stop).is_err() {
        if agents.stop.is_cancelled() {
            return;
        }
        sleep(Duration::from_millis(100)).await;
    }
    let mut news = agents.store.sessions();
    let is_done = news.wait_for(|all| {
        let entry = all.get(session);
        entry.is_none_or(|entry| entry.session.status == Status::Done)
    });
    tokio::select! {
        () = agents.stop.cancelled() => {}
        _ = timeout(STOP_TIME, is_done) => {}
    }
}

/// How the task of a session ended, from its chat.
async fn read(agents: &Agents, session: &str, after: i64) -> Outcome {
    let num = agents.store.session_num(session).unwrap_or_default();
    let page = agents
        .store
        .read(move |conn| read_rows(conn, num, None, MAX_ROWS));
    let mut outcome = Outcome::default();
    let page = match page.await {
        Ok(page) => page,
        Err(error) => {
            log(format_args!("{session}: cannot read it: {error:#}"));
            outcome.problem = Some("ADE cannot read what the helper did".to_owned());
            return outcome;
        }
    };
    let mut rows: Vec<_> = page.rows.into_iter().filter(|r| r.index > after).collect();
    rows.sort_by_key(|row| row.index);
    // A turn that went wrong ends with the reason.
    if let Some(RowBody::Notice { level, text, .. }) = rows.last().map(|row| &row.body) {
        match level {
            Level::Error => outcome.problem = Some(text.clone()),
            Level::Info => outcome.stopped = text == "Stopped",
        }
    }
    let answer = rows.into_iter().rev().find_map(|row| match row.body {
        RowBody::Text { text, .. } => Some(text),
        _ => None,
    });
    outcome.answer = answer.unwrap_or_default();
    outcome
}

/// A commit of everything in the copy of a helper, on top of `begins`.
pub async fn work(agents: &Agents, folder: &Path, begins: &str) -> Result<Work, String> {
    let links = agents.links.get().ok_or("ADE is starting. Try again")?;
    let search = |root, paths| exposed::with_values(agents, root, paths);
    code::work(folder, begins, search, &links.free_file()).await
}

/// What the card says about it. Nothing when there is nothing to say.
pub fn note(begins: &str, work: Work) -> Option<HelperWork> {
    let is_empty = work.commit == begins && work.left_out.is_empty();
    (!is_empty).then_some(HelperWork {
        commit: work.commit,
        files: work.files,
        added: work.added,
        removed: work.removed,
        names: work.names,
        left_out: work.left_out,
        more: work.more,
        brought: false,
    })
}

// ---- On this server ----

/// One task for a helper on this server.
pub struct Job {
    pub agents: Arc<Agents>,
    pub asker: String,
    pub helper: Helper,
    pub options: Chosen,
    pub task: String,
    pub stop: CancellationToken,
}

/// Does everything until the task has ended. `news` hears what becomes known.
pub async fn run(job: Job, news: impl Fn(Helper, Option<Box<SentCode>>)) -> Outcome {
    let mut helper = job.helper.clone();
    match go(&job, &mut helper, &news).await {
        Ok(outcome) => outcome,
        Err(problem) => Outcome {
            stopped: job.stop.is_cancelled(),
            problem: Some(problem),
            ..Outcome::default()
        },
    }
}

async fn go(
    job: &Job,
    helper: &mut Helper,
    news: &impl Fn(Helper, Option<Box<SentCode>>),
) -> Result<Outcome, String> {
    let agents = &job.agents;
    let asker = agents.session(&job.asker).ok_or("This session is gone")?;
    let stopped = || Outcome {
        stopped: true,
        ..Outcome::default()
    };
    let (session, after) = match helper.session.clone() {
        Some(session) => {
            let after = last_row(agents, &session).await;
            go_on(job, &session, helper).await?;
            news(helper.clone(), None);
            (session, after)
        }
        None => {
            let folder = PathBuf::from(asker.folder.clone().ok_or("This session has no folder")?);
            let links = agents.links.get().ok_or("ADE is starting. Try again")?;
            let search = |root, paths| exposed::with_values(agents, root, paths);
            let snapshot = code::snapshot(&folder, search, &links.free_file()).await?;
            let code = snapshot.code;
            if job.stop.is_cancelled() {
                return Ok(stopped());
            }
            helper.begins = Some(code.commit.clone());
            let task = Task {
                agent: helper.agent.clone(),
                folder: folder.to_string_lossy().into_owned(),
                text: job.task.clone(),
                images: Vec::new(),
                worktree: true,
                options: job.options.clone(),
                outside: None,
                begin: Some(Begin {
                    asker: job.asker.clone(),
                    title: helper.title.clone(),
                    project: asker.project.clone(),
                    key: agents.project_of(&job.asker),
                    commit: code.commit.clone(),
                    // As it is now: the task was written before.
                    guarded: asker.guarded,
                }),
                // Not its permission. And no app that the asker doesn't have.
                schedule: None,
                begun: Begun {
                    apps: asker.begun.apps.clone(),
                    ..Begun::default()
                },
            };
            let made = agents.create(task).await.map_err(|error| {
                log(format_args!("cannot start a helper: {error:#}"));
                "ADE cannot make a session for the helper".to_owned()
            })?;
            let session = made?.id;
            helper.session = Some(session.clone());
            news(helper.clone(), Some(Box::new(code)));
            (session, -1)
        }
    };
    let mut told = false;
    let waits = |waits: bool| {
        if waits != told {
            told = waits;
            let waiting = Helper {
                waits,
                ..helper.clone()
            };
            news(waiting, None);
        }
    };
    let mut outcome = follow(agents, &session, after, &job.stop, waits).await;
    let (Some(now), Some(begins)) = (agents.session(&session), helper.begins.clone()) else {
        return Ok(outcome);
    };
    let folder = PathBuf::from(now.folder.unwrap_or_default());
    // So that nobody deletes it in the meantime.
    let in_use = agents.in_use.command(&folder);
    let found = match in_use {
        Some(_) if !agents.stop.is_cancelled() => work(agents, &folder, &begins).await,
        _ => Err("its folder is gone".to_owned()),
    };
    match found {
        Ok(found) => helper.work = note(&begins, found),
        Err(problem) => {
            log(format_args!("{session}: cannot read its work: {problem}"));
            outcome
                .problem
                .get_or_insert(format!("ADE cannot read its work: {problem}"));
        }
    }
    // At the end, because a message can come while ADE collects the work.
    let may_know = |id: &str| agents.session(id).is_none_or(|session| session.guarded);
    let knows = |id: &str| agents.session(id).is_some_and(|session| session.guarded);
    helper.withheld = may_know(&session) && !knows(&job.asker);
    news(helper.clone(), None);
    Ok(outcome)
}

/// Gives another task to a helper that is done with the last one.
async fn go_on(job: &Job, session: &str, helper: &mut Helper) -> Result<(), String> {
    const BUSY: &str = "This helper still works. Wait for it, or start another one";
    let agents = &job.agents;
    let now = agents.session(session).ok_or("This helper is gone")?;
    if now.status != Status::Done {
        return Err(BUSY.to_owned());
    }
    let folder = PathBuf::from(now.folder.unwrap_or_default());
    let in_use = agents.in_use.command(&folder);
    let in_use = in_use.ok_or("ADE is deleting the folder of this helper")?;
    helper.begins = Some(begins_now(agents, session, &folder).await?);
    drop(in_use);
    // Its asker may have read such a text since it began.
    let asker = agents.session(&job.asker);
    if asker.is_some_and(|asker| asker.guarded) && !now.guarded {
        agents.may_read(&now.agent)?;
        guard(agents, session).await?;
    }
    let (reply, taken) = oneshot::channel();
    let prompt = Command::Prompt {
        said: Said {
            text: job.task.clone(),
            from: Some(Author::Asker),
            ..Said::default()
        },
        when: When::AfterTurn,
        received: Instant::now(),
        reply,
    };
    agents.send(session, prompt).map_err(|_| BUSY)?;
    taken.await.map_err(|_| "ADE is stopping")?
}

/// From now on, each yes counts once.
pub async fn guard(agents: &Agents, session: &str) -> Result<(), String> {
    let work = store::Work {
        guard: true,
        ..store::Work::default()
    };
    let failed = |_| "ADE cannot save this".to_owned();
    let saved = agents.store.save(session, work).map_err(failed)?;
    saved.await.map_err(|_| "ADE is stopping")?.map(drop)
}

/// A commit of what is in the copy of a helper now, for its next task. It stands on the one that the
/// helper began with, so it has nothing that stayed out of its work before.
pub async fn begins_now(agents: &Agents, session: &str, folder: &Path) -> Result<String, String> {
    let num = agents.store.session_num(session).unwrap_or_default();
    let read = move |conn: &rusqlite::Connection| store::read_live(conn, num);
    let live = agents.store.read(read).await.ok().flatten();
    let base = live.and_then(|live| live.base).filter(|b| !b.is_empty());
    let base = base.ok_or("ADE does not know with which code this helper began")?;
    Ok(work(agents, folder, &base).await?.commit)
}

// ---- Bringing it together ----

/// Only one at a time, so that the same work never comes twice.
static BRINGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Changes the files of the session as the helper of this row did: all, or none. Gives how many
/// there are. An error is for the user to read.
pub async fn bring_in(app: &Arc<App>, id: &str, row_id: String) -> Result<usize, String> {
    const UNKNOWN: &str = "This session has no such work";
    let agents = &app.agents;
    let _one = BRINGING.lock().await;
    let num = agents.store.session_num(id).ok_or(UNKNOWN)?;
    let wanted = row_id.clone();
    let body = agents
        .store
        .read(move |conn| Ok(read_body(conn, num, &wanted).ok()));
    let body = body
        .await
        .map_err(|_| "ADE cannot read this session".to_owned())?;
    let Some(RowBody::Command { place, .. }) = body else {
        return Err(UNKNOWN.to_owned());
    };
    let is_far = place.server.is_some();
    let mut helper = place.helper.ok_or(UNKNOWN)?;
    let (Some(begins), Some(work)) = (helper.begins.clone(), &mut helper.work) else {
        return Err(UNKNOWN.to_owned());
    };
    if work.brought || work.files == 0 {
        return Err("There is nothing to bring in".to_owned());
    }
    let folder = agents.session(id).and_then(|session| session.folder);
    let folder = PathBuf::from(folder.ok_or("This session has no folder")?);
    let in_use = agents.in_use.command(&folder);
    let _in_use = in_use.ok_or("ADE is deleting the folder of this session")?;
    if helper.withheld {
        take_over(agents, id).await?;
    }
    let from = match is_far {
        true => bring::From::Far,
        false => bring::From::Here,
    };
    bring::bring(&folder, &begins, &work.commit, from).await?;
    let files = work.files;
    work.brought = true;
    let note = store::Work {
        bodies: vec![EventBody::Helper {
            row_id,
            helper: Box::new(helper),
        }],
        ..store::Work::default()
    };
    let saved = match agents.store.save(id, note) {
        Ok(saved) => saved.await.is_ok_and(|saved| saved.is_ok()),
        Err(_) => false,
    };
    if !saved {
        log(format_args!("{id}: cannot note that work came in"));
    }
    changes::refresh(agents, id).await;
    Ok(files)
}

/// Work that comes from text of other people can repeat it. So from now on, the session counts as
/// one that has read it.
async fn take_over(agents: &Arc<Agents>, id: &str) -> Result<(), String> {
    let session = agents.session(id).ok_or("This session is gone")?;
    if session.guarded {
        return Ok(());
    }
    agents.may_read(&session.agent)?;
    // A turn that runs already would not know.
    let guarded = agents.guard(id).await;
    guarded.map_err(|problem| {
        log(format_args!("{id}: cannot bring in such work: {problem}"));
        "This work comes from text that other people wrote. Wait until the agent of this session \
         is done, answer what is open, and try again"
            .to_owned()
    })
}

/// A commit, for people.
pub fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::OfferedValue;

    #[test]
    fn only_so_many_should_work_at_once() {
        let all = Arc::new(Helping::default());
        let mut places: Vec<_> = (0..MAX_AT_ONCE).filter_map(|_| all.enter("a")).collect();
        assert_eq!(places.len(), MAX_AT_ONCE);
        assert!(all.enter("a").is_none() && all.enter("b").is_some());
        places.pop();
        assert!(all.enter("a").is_some());
        drop(places);
        assert!(lock(&all.0).is_empty());
    }

    #[test]
    fn a_model_should_be_found_by_its_value_or_its_name() {
        let choice = |value: &str, name: &str| OfferedValue {
            value: value.to_owned(),
            name: name.to_owned(),
            description: String::new(),
            group: None,
        };
        let offers = [Offer {
            id: "model".to_owned(),
            name: "Model".to_owned(),
            category: Category::Model,
            value: "a".to_owned(),
            choices: vec![choice("a", "b"), choice("b", "Large")],
        }];
        let found = |wanted| with_model("Claude", &offers, wanted).map(|c| c["model"].clone());
        assert_eq!(found("b"), Ok("b".to_owned()));
        assert_eq!(found("Large"), Ok("b".to_owned()));
        assert!(found("large").is_err());
        assert!(with_model("Claude", &[], "a").is_err());
    }
}
