//! An agent of this server that works for one of another server. `docs/helpers.md` is the contract.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    LinkedCall, Links, MAX_ID, MAX_PIECE, MAX_TITLE, Outcome, Progress, Start, Task, code, end_of,
    failed_with, look, save, stopped,
};
use crate::App;
use crate::agents::{Command, lock};
use crate::describe::{shorten, visible_line};
use crate::helpers;
use crate::mcp::{self, Told as Asked, ToolCall};
use crate::model::{Begun, CommandState, Helper, HelperWork, Linked, RowBody, SentCode, Status};
use crate::options::{self, Chosen};
use crate::project;
use crate::shared::right::Level;
use crate::store::{NewSession, Work, read_body};
use crate::worktrees;

/// How long the data of a work is kept for the other server.
const PACK_TIME: Duration = Duration::from_secs(30 * 60);

/// Which agent the other server wants.
#[derive(Deserialize)]
pub struct Wanted {
    id: String,
    model: Option<String>,
    title: String,
    /// The session of a helper that goes on with another task.
    helper: Option<String>,
}

impl Wanted {
    pub fn goes_on(&self) -> bool {
        self.helper.is_some()
    }
}

/// What a helper did, for the server of the one that asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Did {
    pub begins: Option<String>,
    pub work: Option<HelperWork>,
}

/// The work of a task, until the other server has it.
pub struct Kept {
    folder: PathBuf,
    commit: String,
    /// What the other server has already.
    known: String,
}

/// The data of the last work that a server asked for.
pub struct Pack {
    task: String,
    data: Arc<Vec<u8>>,
}

pub async fn agents(app: &App) -> Result<Value, String> {
    Ok(json!({ "agents": helpers::shown(&app.agents, true).await? }))
}

/// A part of the work of a task.
pub async fn piece(links: &Arc<Links>, from: &str, id: &str, at: usize) -> Result<Value, String> {
    const GONE: &str = "That server does not have this work any more";
    let task = links.task(from, id).ok_or(GONE)?;
    let known = {
        let packs = lock(&links.packs);
        let pack = packs.get(from).filter(|pack| pack.task == id && at > 0);
        pack.map(|pack| Arc::clone(&pack.data))
    };
    let data = match known {
        Some(data) => data,
        None if at > 0 => return Err(GONE.to_owned()),
        None => {
            let (folder, commit, known) = {
                let kept = lock(&task.kept);
                let kept = kept.as_ref().ok_or(GONE)?;
                (kept.folder.clone(), kept.commit.clone(), kept.known.clone())
            };
            let data = Arc::new(code::pack(&folder, &commit, &[known]).await?);
            let pack = Pack {
                task: id.to_owned(),
                data: Arc::clone(&data),
            };
            lock(&links.packs).insert(from.to_owned(), pack);
            // It can be large, and the other side may never come back.
            let (links, from, given) = (Arc::clone(links), from.to_owned(), Arc::downgrade(&data));
            tokio::spawn(async move {
                tokio::time::sleep(PACK_TIME).await;
                let mut packs = lock(&links.packs);
                let is_same = |pack: &Pack| given.ptr_eq(&Arc::downgrade(&pack.data));
                if packs.get(&from).is_some_and(is_same) {
                    packs.remove(&from);
                }
            });
            data
        }
    };
    let part = data.get(at..).ok_or(GONE)?;
    let part = &part[..part.len().min(MAX_PIECE / 2)];
    if at + part.len() == data.len() {
        lock(&links.packs).remove(from);
    }
    Ok(json!({ "data": BASE64_STANDARD.encode(part), "size": data.len() }))
}

/// Does a task with an agent of this server. An error is for the agent and the user of the other
/// one.
pub async fn work(
    app: &Arc<App>,
    task: &Task,
    from: &str,
    key: &str,
    level: Level,
    start: Start,
    wanted: Option<Wanted>,
) -> Result<Outcome, String> {
    let wanted = wanted.ok_or("There is no such agent")?;
    let agents = &app.agents;
    // No rule counts for what other people may have written.
    let allowed = level == Level::Full && !start.from.guarded;
    let program = agents.program(&wanted.id).filter(|p| p.ask_mode.is_some());
    let program = program.ok_or("There is no such agent. Call list_agents")?;
    agents.no_helpers().await?;
    let (session, begins) = match &wanted.helper {
        Some(session) => again(app, from, key, &start, &wanted, session).await?,
        None => {
            let session = make(app, from, key, &start, &wanted).await?;
            (session, start.code.commit.clone())
        }
    };
    if task.end.is_cancelled() {
        return Ok(stopped(Some(session)));
    }
    let model = agents.session(&session).and_then(|session| session.model);
    let helper = Helper {
        title: title_of(&wanted),
        agent: wanted.id.clone(),
        name: program.name.clone(),
        model,
        session: None,
        begins: Some(begins.clone()),
        waits: false,
        withheld: false,
        work: None,
    };
    let after = helpers::last_row(agents, &session).await;
    let call = LinkedCall {
        command: start.command,
        write: None,
        folder: String::new(),
        code: SentCode {
            commit: begins.clone(),
            ..start.code.clone()
        },
        allowed,
        remember: None,
        helper: Some(Box::new(helper)),
        end: task.end.clone(),
    };
    if let Some(outcome) = ask(app, task, &session, call).await? {
        return Ok(outcome);
    }
    let did = helpers::follow(agents, &session, after, &task.end, |waits| {
        let session = session.clone();
        task.tell(match waits {
            true => Progress::Waits { session },
            false => Progress::Runs { session },
        });
    });
    let did = did.await;
    let mut outcome = Outcome {
        session: Some(session.clone()),
        stopped: did.stopped,
        ms: Some(did.ms),
        // What ADE knows as a secret never leaves, as with a look.
        output: end_of(look::without_values(app, did.answer).await?),
        problem: did.problem,
        ..Outcome::default()
    };
    let folder = agents.session(&session).and_then(|session| session.folder);
    let folder = PathBuf::from(folder.unwrap_or_default());
    let in_use = agents.in_use.command(&folder);
    let found = match in_use {
        Some(_) if !app.stop.is_cancelled() => helpers::work(agents, &folder, &begins).await,
        _ => Err("its folder is gone".to_owned()),
    };
    let work = match found {
        Ok(found) => helpers::note(&begins, found),
        Err(problem) => {
            outcome
                .problem
                .get_or_insert(format!("ADE cannot read its work: {problem}"));
            None
        }
    };
    if let Some(work) = &work {
        *lock(&task.kept) = Some(Kept {
            folder,
            commit: work.commit.clone(),
            known: start.code.commit,
        });
    }
    outcome.helper = Some(Did {
        begins: Some(begins),
        work,
    });
    Ok(outcome)
}

/// Hands the task to the session: at once, or after a yes of the user here. Gives an outcome when it
/// does not begin.
async fn ask(
    app: &Arc<App>,
    task: &Task,
    session: &str,
    call: LinkedCall,
) -> Result<Option<Outcome>, String> {
    let (reply, told) = oneshot::channel();
    let call = ToolCall::Linked(Box::new(call));
    let sent = app.agents.send(session, Command::Tool { call, reply });
    sent.map_err(|_| "That server is busy. Try again")?;
    let told = told.await.map_err(|_| "That server is stopping")?;
    let later = match told {
        Asked::Now(answer) if answer.is_error => return Err(answer.text),
        Asked::Now(_) => return Ok(None),
        Asked::Later(later) => later,
    };
    let mcp::What::Command { id, .. } = later.what else {
        return Err("That server is busy. Try again".to_owned());
    };
    let waits = Progress::Waits {
        session: session.to_owned(),
    };
    task.tell(waits);
    let mut news = later.news;
    tokio::select! {
        _ = &mut news => {}
        () = task.end.cancelled() => helpers::end(&app.agents, session).await,
    }
    let num = app.store.session_num(session).unwrap_or_default();
    let mut all = app.store.sessions();
    loop {
        all.borrow_and_update();
        let row_id = format!("command-{id}");
        let read = app.store.read(move |conn| read_body(conn, num, &row_id));
        let body = read
            .await
            .map_err(|error| failed_with("read a card", &error))?;
        let RowBody::Command { state, .. } = body else {
            return Err("That server cannot read this card".to_owned());
        };
        return Ok(match state {
            CommandState::Done => None,
            CommandState::Refused => Some(Outcome {
                session: Some(session.to_owned()),
                refused: true,
                ..Outcome::default()
            }),
            CommandState::Cancelled => Some(stopped(Some(session.to_owned()))),
            // The answer is on its way to the disk.
            CommandState::Waiting | CommandState::Running => {
                all.changed().await.map_err(|_| "That server is stopping")?;
                continue;
            }
        });
    }
}

fn title_of(wanted: &Wanted) -> String {
    let title = visible_line(wanted.title.trim()).into_owned();
    let title = shorten(title, MAX_TITLE);
    match title.is_empty() {
        true => "A task".to_owned(),
        false => title,
    }
}

/// A session of an agent here, which only this link uses, with the code in a copy of its own.
async fn make(
    app: &Arc<App>,
    from: &str,
    key: &str,
    start: &Start,
    wanted: &Wanted,
) -> Result<String, String> {
    let failed = |error: anyhow::Error| failed_with("make a session for a link", &error);
    let agents = &app.agents;
    app.links.has_room(from).await?;
    let offers = agents.offers(&wanted.id).await.map_err(failed)?;
    let chosen = match &wanted.model {
        Some(model) => helpers::with_model("That agent", &offers, model)?,
        None => Chosen::new(),
    };
    let model = options::model_name(&options::with_choices(offers, &chosen));
    let name = app.shared.called(from).await.map_err(failed)?;
    let title = title_of(wanted);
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
        title: title.clone(),
        own_title: false,
        project,
        agent: wanted.id.clone(),
        folder: copy.folder.to_string_lossy().into_owned(),
        worktree: true,
        branch: Some(copy.branch.clone()),
        base: Some(copy.base.clone()),
        chosen,
        model,
        copy: copy.top.to_str().map(str::to_owned),
        project_key: Some(key.to_owned()),
        tool_server: mcp::new_server_name(),
        link: Some(Linked {
            machine: from.to_owned(),
            name,
            session: start.from.session.clone(),
            title: shorten(
                visible_line(start.from.title.trim()).into_owned(),
                MAX_TITLE,
            ),
            helper: true,
        }),
        asker: None,
        side: false,
        schedule: None,
        begun: Begun::default(),
        prepare: false,
    };
    let work = Work {
        create: Some(new),
        // Each yes counts once: nobody here knows what the agent there has read.
        guard: true,
        ..Work::default()
    };
    if let Err(error) = save(agents, &id, work).await {
        copy.remove().await;
        return Err(failed(error));
    }
    Ok(id)
}

/// The session of a helper that this link made, and the commit of what is in its copy now.
async fn again(
    app: &Arc<App>,
    from: &str,
    key: &str,
    start: &Start,
    wanted: &Wanted,
    id: &str,
) -> Result<(String, String), String> {
    const GONE: &str = "This helper is gone";
    let agents = &app.agents;
    if id.len() > MAX_ID || agents.project_of(id).as_deref() != Some(key) {
        return Err(GONE.to_owned());
    }
    let session = agents.session(id).ok_or(GONE)?;
    let is_own = session.link.as_ref().is_some_and(|link| {
        link.helper && link.machine == from && link.session == start.from.session
    });
    if !is_own || session.agent != wanted.id {
        return Err(GONE.to_owned());
    }
    if session.status != Status::Done {
        return Err("This helper still works. Wait for it, or stop it".to_owned());
    }
    let folder = PathBuf::from(session.folder.ok_or(GONE)?);
    let in_use = agents.in_use.command(&folder);
    let _in_use = in_use.ok_or("That server is deleting the copy of this helper")?;
    let begins = helpers::begins_now(agents, id, &folder).await?;
    Ok((id.to_owned(), begins))
}
