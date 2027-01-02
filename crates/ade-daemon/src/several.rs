//! One task for several models: the start, what the page shows of each, and keeping one of them.
//! `docs/several-models.md` is the contract.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use futures_util::future::join_all;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agents::{MAX_PROCESSES, Task};
use crate::changes::Brief;
use crate::http::{Failure, Settle, not_found, settle};
use crate::model::{Begun, Level, RowBody, Session, Status, Turn};
use crate::options::{self, Chosen};
use crate::store::read_rows;
use crate::{App, changes, helpers, setups, turns};

/// Of the task and of the last answer, in bytes.
const MAX_TEXT: usize = 32 * 1024;
/// The last text of a session is in so many of its last rows.
const MAX_ROWS: i64 = 200;
/// The commands for a new copy can come before the task.
const FIRST_ROWS: i64 = 50;
const MAX_FILES: usize = 50;

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn conflict(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::CONFLICT, problem.into())
}

#[derive(Deserialize)]
struct Run {
    agent: String,
    #[serde(default)]
    options: Chosen,
}

/// The choices that are the same for all.
#[derive(Deserialize)]
pub struct NewSeveral {
    folder: String,
    text: String,
    #[serde(default)]
    images: Vec<String>,
    #[serde(flatten)]
    begun: Begun,
    /// The names that need a value.
    #[serde(default)]
    variables: Vec<String>,
    runs: Vec<Run>,
}

/// A path of its own, so that an older server says no, and does not start only one.
pub async fn create(
    State(app): State<Arc<App>>,
    request: Result<Json<NewSeveral>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| bad(error.body_text()))?;
    let NewSeveral {
        folder,
        text,
        images,
        begun,
        variables,
        runs,
    } = request.0;
    if !(2..=MAX_PROCESSES).contains(&runs.len()) {
        return Err(bad(format!("Choose 2 to {MAX_PROCESSES} models")));
    }
    let mut seen = HashSet::new();
    for Run { agent, options } in &runs {
        setups::check_choices(&app, &folder, agent, &begun, &variables).await?;
        // One can name what the other one does without a choice.
        let offers = app.agents.offers(agent).await?;
        if !seen.insert((agent, options::in_use(&offers, options))) {
            return Err(bad("The same model is there twice, with the same choices"));
        }
    }
    let images = app.agents.images.find(images).await.map_err(bad)?;
    // From here on the places are theirs, also while the copies are made.
    let rooms = app.agents.rooms(runs.len()).await.map_err(|free| {
        let room = match free {
            0 => "no agent has room now".to_owned(),
            1 => "only 1 agent has room now".to_owned(),
            free => format!("only {free} agents have room now"),
        };
        conflict(format!(
            "A server runs {MAX_PROCESSES} agents at a time, and {room}. Stop one, or wait until \
             one is done"
        ))
    })?;
    let tasks = runs.into_iter().map(|Run { agent, options }| Task {
        agent,
        folder: folder.clone(),
        text: text.clone(),
        images: images.clone(),
        worktree: true,
        options,
        outside: None,
        begin: None,
        begun: begun.clone(),
        schedule: None,
    });
    let tasks: Vec<_> = tasks.collect();
    // Goes on when the app is gone, so that no half of a copy stays behind.
    let agents = Arc::clone(&app.agents);
    let created = (app.tasks).spawn(async move { agents.create_several(tasks, rooms).await });
    let sessions = created.await.map_err(|error| anyhow!(error))??;
    Ok(Json(json!({ "sessions": sessions.map_err(bad)? })))
}

#[derive(Serialize)]
struct Cost {
    amount: f64,
    currency: String,
}

/// What a session has done, for the page that compares it with others.
#[derive(Serialize)]
struct Done {
    task: Option<String>,
    text: Option<String>,
    /// The text is longer.
    cut: bool,
    /// The last turn went wrong.
    problem: Option<String>,
    turn: Option<Turn>,
    ms: i64,
    cost: Option<Cost>,
}

fn start_of(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    text
}

fn read(conn: &Connection, num: i64) -> Result<Done> {
    let first = read_rows(conn, num, Some(0), FIRST_ROWS)?;
    let task = first.rows.into_iter().find_map(|row| match row.body {
        RowBody::User { text, .. } => Some(start_of(text)),
        _ => None,
    });
    let page = read_rows(conn, num, None, MAX_ROWS)?;
    let problem = match page.rows.last().map(|row| &row.body) {
        Some(RowBody::Notice {
            level: Level::Error,
            text,
            ..
        }) => Some(text.clone()),
        _ => None,
    };
    let text = page.rows.into_iter().rev().find_map(|row| match row.body {
        RowBody::Text { text, .. } => Some(text),
        _ => None,
    });
    let whole = text.as_ref().map_or(0, String::len);
    let ms = conn
        .prepare_cached("SELECT COALESCE(SUM(ms), 0) FROM usage_turns WHERE session = ?1")?
        .query_row([num], |row| row.get(0))?;
    let mut costs = conn.prepare_cached(
        "SELECT currency, SUM(micros) FROM usage_turns
         WHERE session = ?1 AND micros IS NOT NULL AND currency IS NOT NULL GROUP BY currency",
    )?;
    let costs = costs.query_map([num], |row| {
        Ok(Cost {
            currency: row.get(0)?,
            amount: row.get::<_, i64>(1)? as f64 / 1e6,
        })
    })?;
    let mut costs: Vec<_> = costs.collect::<Result<_, _>>()?;
    Ok(Done {
        task,
        cut: whole > MAX_TEXT,
        text: text.map(start_of),
        problem,
        turn: turns::read_last(conn, num)?.map(|last| last.turn),
        ms,
        // Two of them can't be one number.
        cost: costs.pop().filter(|_| costs.is_empty()),
    })
}

pub async fn result(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    let is_live = app.agents.session(&id).is_some_and(|one| one.live);
    let num = app.store.session_num(&id).filter(|_| is_live);
    let num = num.ok_or_else(|| not_found("session"))?;
    // First, because it also finds out what changed.
    let brief = changes::look(&app.agents, &id).await.map_err(|error| {
        let message = format!("ADE cannot see the changes: {error}");
        Failure(StatusCode::INTERNAL_SERVER_ERROR, message)
    })?;
    let brief = brief.map(|changes| changes.brief(MAX_FILES));
    let done = app.store.read(move |conn| read(conn, num)).await?;
    let mut answer = json!(done);
    let (files, more) = match brief {
        Some(Brief { files, more }) => (Some(files), more),
        None => (None, 0),
    };
    answer["files"] = json!(files);
    answer["more"] = more.into();
    Ok(Json(answer))
}

/// Stops and settles the others that got the same task.
pub async fn keep(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    // Goes on when the app is gone.
    let keeping = app.tasks.spawn(keep_one(Arc::clone(&app), id));
    let left = keeping.await.map_err(|error| anyhow!(error))??;
    let left = left
        .into_iter()
        .map(|(id, why)| json!({ "id": id, "why": why }));
    Ok(Json(json!({ "left": left.collect::<Vec<_>>() })))
}

/// Gives the others that could not be settled, and why.
async fn keep_one(app: Arc<App>, id: String) -> Result<Vec<(String, String)>, Failure> {
    let find = || {
        let session = app.agents.session(&id);
        session.ok_or_else(|| not_found("session"))
    };
    let Some(several) = find()?.several.map(|several| several.id) else {
        return Err(conflict("No other session got this task"));
    };
    // Two windows can keep two different ones, and then none would be left.
    let lock = app.agents.lock_of(&several);
    let _turn = lock.lock().await;
    if find()?.settled {
        return Err(conflict(
            "This one is settled. Move it out of Settled first",
        ));
    }
    let others: Vec<Session> = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let all = sessions.values().map(|entry| &entry.session);
        all.filter(|one| one.several.as_ref().is_some_and(|of| of.id == several) && one.id != id)
            .cloned()
            .collect()
    };
    if others.is_empty() {
        return Err(conflict("No other session got this task"));
    }
    let others = others.into_iter().filter(|other| !other.settled);
    let ended = join_all(others.map(|other| end(Arc::clone(&app), other))).await;
    Ok(ended.into_iter().flatten().collect())
}

/// Stops and settles one. Gives its id and the reason when that is not possible.
async fn end(app: Arc<App>, session: Session) -> Option<(String, String)> {
    if session.status != Status::Done {
        helpers::end(&app.agents, &session.id).await;
    }
    let wanted = Settle {
        settled: true,
        only_done: false,
    };
    let settled = settle(State(app), Path(session.id.clone()), Ok(Json(wanted))).await;
    settled.err().map(|Failure(_, why)| (session.id, why))
}
