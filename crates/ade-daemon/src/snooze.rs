//! Sessions that the user wants to see later. `docs/sessions.md` is the contract.

use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::{Failure, not_found};
use crate::store::{Work, now_ms};
use crate::{App, log};

/// The longest wait until the next look, because a computer that slept has another time.
const LOOK: Duration = Duration::from_secs(30);
const LONGEST: i64 = 366 * 24 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
pub struct Snooze {
    /// Nothing wakes it.
    #[serde(deserialize_with = "Option::deserialize")]
    until: Option<i64>,
}

pub async fn snooze(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<Snooze>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let until = request.0.until;
    let now = now_ms();
    if until.is_some_and(|until| until <= now || until - now > LONGEST) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the time must be in the next 366 days".to_owned(),
        ));
    }
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    if until.is_some() && !app.agents.session(&id).is_some_and(|one| one.can_sleep()) {
        return Err(Failure(
            StatusCode::CONFLICT,
            "this session cannot be snoozed".to_owned(),
        ));
    }
    let work = Work {
        snooze: Some(until),
        ..Work::default()
    };
    let saved = app.store.save(&id, work)?.await;
    let saved = saved.map_err(|error| anyhow!(error))?;
    saved.map_err(|problem| Failure(StatusCode::CONFLICT, problem))?;
    let session = app
        .agents
        .session(&id)
        .ok_or_else(|| not_found("session"))?;
    Ok(Json(json!({ "session": session })))
}

/// Brings them back when their time is over.
pub async fn run(app: Arc<App>) {
    loop {
        let next = look(&app).await;
        let wait = async {
            match next {
                Some(at) => {
                    let left = u64::try_from(at - now_ms()).unwrap_or_default();
                    tokio::time::sleep(Duration::from_millis(left).min(LOOK)).await;
                }
                // Nobody sleeps, until the store says so.
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = app.store.snoozed.notified() => {}
            () = wait => {}
        }
    }
}

/// Says when the next one comes back.
async fn look(app: &App) -> Option<i64> {
    let sleeping: Vec<_> = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let all = sessions.values();
        all.filter_map(|entry| Some((entry.session.snoozed?.until, entry.session.id.clone())))
            .collect()
    };
    let now = now_ms();
    for (_, id) in sleeping.iter().filter(|(until, _)| *until <= now) {
        let work = Work {
            wakes: true,
            ..Work::default()
        };
        let saved = match app.store.save(id, work) {
            Ok(saved) => saved.await.is_ok_and(|saved| saved.is_ok()),
            Err(_) => false,
        };
        if !saved {
            log(format_args!("{id}: cannot save that it is back"));
        }
    }
    let times = sleeping.into_iter().map(|(until, _)| until);
    times.filter(|until| *until > now).min()
}
