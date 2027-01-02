//! Deletes settled sessions, with their images and their separate copies. `docs/settings.md` is the
//! contract.
//!
//! An agent and the helpers that it asked go together, or stay together. What is not committed is
//! never taken: then the whole family stays, and the user hears why.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::agents::Agents;
use crate::copies;
use crate::http::Failure;
use crate::model::Status;
use crate::store::{Sessions, now_ms};
use crate::{App, log};

const DAY: i64 = 24 * 60 * 60 * 1000;
const DAYS: [i64; 4] = [0, 7, 30, 90];

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/cleanup", get(plan).post(clean))
}

#[derive(Deserialize)]
struct Since {
    days: i64,
}

#[derive(Serialize)]
struct Goes {
    id: String,
    title: String,
    /// Its separate copy goes, too.
    copy: bool,
}

#[derive(Serialize)]
struct Stays {
    id: String,
    title: String,
    why: String,
}

#[derive(Serialize)]
struct Plan {
    /// All settled ones, of any age.
    settled: usize,
    go: Vec<Goes>,
    stay: Vec<Stays>,
}

#[derive(Deserialize)]
struct Wanted {
    ids: HashSet<String>,
}

#[derive(Serialize)]
struct Cleaned {
    gone: Vec<String>,
    stay: Vec<Stays>,
}

/// A session and the helpers that it asked, also those that the helpers asked. The first one is the
/// one at the top, which the user sees in the list.
struct Family(Vec<String>);

/// The families whose work is over, and which the user has settled, the oldest first.
fn settled(sessions: &Sessions) -> Vec<(Family, i64)> {
    let top_of = |id: &String| {
        let mut top = id;
        // No chain is that long. This only ends one that goes round.
        for _ in 0..100 {
            let asker = sessions[top].session.asker.as_ref();
            match asker.filter(|asker| sessions.contains_key(*asker)) {
                Some(asker) => top = asker,
                None => break,
            }
        }
        top.clone()
    };
    let mut families: HashMap<String, Vec<String>> = HashMap::new();
    for id in sessions.keys() {
        families.entry(top_of(id)).or_default().push(id.clone());
    }
    let mut found: Vec<_> = families
        .into_iter()
        .filter_map(|(top, mut ids)| {
            ids.sort_by_key(|id| (*id != top, id.clone()));
            let over = is_over(sessions, &ids);
            let last = ids.iter().map(|id| sessions[id].session.updated_at).max()?;
            over.then_some((Family(ids), last))
        })
        .collect();
    found.sort_by(|(a, at), (b, bt)| at.cmp(bt).then_with(|| a.0.cmp(&b.0)));
    found
}

/// Whether a family is settled, and nothing of it works or waits. Nobody settles a side chat, which
/// can go alone.
pub fn is_over(sessions: &Sessions, family: &[String]) -> bool {
    let top = family.first().and_then(|id| sessions.get(id));
    top.is_some_and(|top| top.session.settled || top.session.side)
        && family.iter().all(|id| {
            sessions.get(id).is_some_and(|entry| {
                entry.session.status == Status::Done && entry.queue.messages.is_empty()
            })
        })
}

fn title_of(agents: &Agents, id: &str) -> String {
    agents.session(id).map_or_else(String::new, |s| s.title)
}

async fn plan(
    State(app): State<Arc<App>>,
    Query(Since { days }): Query<Since>,
) -> Result<Json<Plan>, Failure> {
    if !DAYS.contains(&days) {
        let problem = "Choose 7, 30 or 90 days, or 0 for all".to_owned();
        return Err(Failure(StatusCode::BAD_REQUEST, problem));
    }
    let families = settled(&app.store.sessions().borrow());
    let count = families.len();
    let before = now_ms() - days * DAY;
    let old: Vec<_> = families
        .into_iter()
        .filter(|(_, last)| days == 0 || *last < before)
        .map(|(family, _)| family)
        .collect();
    let all: HashSet<String> = old.iter().flat_map(|Family(ids)| ids.clone()).collect();
    let copies = copies::of_sessions(&app.agents, &all).await?;
    let (mut go, mut stay) = (Vec::new(), Vec::new());
    for Family(ids) in old {
        let id = ids[0].clone();
        let title = title_of(&app.agents, &id);
        let mut with_copy = ids.iter().filter_map(|id| copies.get(id));
        match with_copy.clone().find_map(|copy| copy.stays.clone()) {
            Some(why) => stay.push(Stays { id, title, why }),
            None => {
                let copy = with_copy.any(|copy| copy.goes);
                go.push(Goes { id, title, copy });
            }
        }
    }
    Ok(Json(Plan {
        settled: count,
        go,
        stay,
    }))
}

async fn clean(
    State(app): State<Arc<App>>,
    wanted: Result<Json<Wanted>, JsonRejection>,
) -> Result<Json<Cleaned>, Failure> {
    let wanted = wanted.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let Json(Wanted { ids }) = wanted;
    // Goes on when the app is gone, so that no half of anything stays behind.
    let all = Arc::clone(&app);
    let cleaning = app.tasks.spawn(async move { clean_all(&all, &ids).await });
    let cleaned = cleaning.await.map_err(|error| anyhow!(error))?;
    Ok(Json(cleaned?))
}

async fn clean_all(app: &Arc<App>, wanted: &HashSet<String>) -> Result<Cleaned> {
    let mut cleaned = Cleaned {
        gone: Vec::new(),
        stay: Vec::new(),
    };
    let families = settled(&app.store.sessions().borrow());
    for (Family(ids), _) in families {
        let id = ids[0].clone();
        if !wanted.contains(&id) {
            continue;
        }
        if app.stop.is_cancelled() {
            break;
        }
        let title = title_of(&app.agents, &id);
        match clean_one(app, &ids).await? {
            Ok(()) => cleaned.gone.extend(ids),
            Err(why) => cleaned.stay.push(Stays { id, title, why }),
        }
    }
    app.copies_space.forget();
    if !cleaned.gone.is_empty() {
        if let Err(error) = app.agents.images.clean().await {
            log(format_args!("cannot delete old images: {error:#}"));
        }
        // The sessions are gone either way, and the app must hear that.
        if let Err(error) = app.store.give_back_room().await {
            log(format_args!("cannot make the database smaller: {error:#}"));
        }
    }
    Ok(cleaned)
}

const STARTED: &str = "Something started in it in the meantime";

/// An inner error says why the family stays.
async fn clean_one(app: &Arc<App>, ids: &[String]) -> Result<Result<(), String>> {
    let family: HashSet<_> = ids.iter().cloned().collect();
    // All of them first, so that one that has to stay keeps the others.
    let copies = copies::of_sessions(&app.agents, &family).await?;
    if let Some(why) = copies.values().find_map(|copy| copy.stays.clone()) {
        return Ok(Err(why));
    }
    for id in ids {
        if let Err(problem) = app.agents.end_idle(id).await {
            return Ok(Err(problem));
        }
    }
    // From here on nobody can open it again, so that a session that stays has its copy.
    let Some(_left) = app.store.leave(ids).await? else {
        return Ok(Err(STARTED.to_owned()));
    };
    let mut tops: Vec<_> = copies.into_values().filter(|copy| copy.goes).collect();
    tops.sort_by(|a, b| a.path.cmp(&b.path));
    tops.dedup_by(|a, b| a.path == b.path);
    for copy in tops {
        match copies::remove(&app.agents, &copy.path, false).await? {
            // Somebody else deleted it.
            Ok(()) | Err(copies::Refusal::Unknown) => {}
            Err(copies::Refusal::No(why)) => return Ok(Err(why)),
        }
    }
    copies::forget(&app.agents, ids).await?;
    if !app.store.remove(ids.to_vec()).await? {
        return Ok(Err(STARTED.to_owned()));
    }
    app.agents.forget(ids);
    Ok(Ok(()))
}
