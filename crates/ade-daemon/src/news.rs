//! Takes what is new at a request that somebody watches, for a session of this server.
//! `docs/issues.md` is the contract.
//!
//! Nobody is there when this comes. So this server decides if it starts something, and writes the
//! words of the task itself.

use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::App;
use crate::agents::Command;
use crate::codehosts::Kind;
use crate::http::{Failure, not_found, read_private};
use crate::model::{Author, Said, Session, Status};
use crate::outside::Outside;
use crate::restart;
use crate::store::{Store, now_ms};

/// So many of the last messages of ADE are compared with a new one.
const COMPARED: i64 = 20;
pub const MOST_A_DAY: usize = 10;
const DAY: i64 = 24 * 60 * 60 * 1000;
pub const SETTLED: &str = "This session is settled";
pub const LATER: &str = "The agent hears of it when its turn is over";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct News {
    /// Nothing: would this session take some?
    pub outside: Option<Outside>,
    #[serde(default)]
    pub comments: usize,
    #[serde(default)]
    pub checks: usize,
    #[serde(default)]
    pub conflicts: bool,
}

pub async fn news(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let news: News = read_private(body).await?;
    take(&app, &id, news).await?;
    Ok(Json(json!({ "ok": true })))
}

fn later(words: &str) -> Failure {
    Failure(StatusCode::CONFLICT, words.to_owned())
}

pub async fn take(app: &App, id: &str, news: News) -> Result<(), Failure> {
    let bad = |words: String| Failure(StatusCode::BAD_REQUEST, words);
    let session = app.agents.session(id).ok_or_else(|| not_found("session"))?;
    if !session.live || session.link.is_some() || session.asker.is_some() {
        return Err(bad("This session can't watch a request".to_owned()));
    }
    if session.settled {
        return Err(Failure(StatusCode::GONE, SETTLED.to_owned()));
    }
    app.agents.may_read(&session.agent).map_err(bad)?;
    let Some(outside) = news.outside else {
        return Ok(());
    };
    outside.check().map_err(bad)?;
    let Some(app_of) = outside.item.as_ref().map(|item| item.app) else {
        return Err(bad("ADE doesn't know this request".to_owned()));
    };
    let text = words(app_of, news.comments, news.checks, news.conflicts);
    let said = Said {
        text,
        from: Some(Author::Ade),
        outside: Some(outside),
        ..Said::default()
    };
    if has(&app.store, id, &said)
        .await
        .map_err(|why| later(&why))?
    {
        return Ok(());
    }
    if let Some(why) = why_not_now(&session) {
        return Err(later(why));
    }
    if let Some(full) = restart::limit(&app.agents).await {
        return Err(later(&full.why));
    }
    let (reply, taken) = oneshot::channel();
    let news = Command::FromOutside {
        said,
        received: Instant::now(),
        reply,
    };
    app.agents.send(id, news)?;
    // It can be in there already.
    let stopping = |_| {
        let words = "ADE is stopping".to_owned();
        Failure(StatusCode::SERVICE_UNAVAILABLE, words)
    };
    let taken = taken.await.map_err(stopping)?;
    taken.map_err(|words| later(&words))
}

/// Something else goes on in the session. Messages that wait are not seen here.
pub fn why_not_now(session: &Session) -> Option<&'static str> {
    if session.settled {
        Some(SETTLED)
    } else if session.limit.is_some() {
        Some("The agent has reached a limit")
    } else if session.status != Status::Done || session.alone().is_some() {
        Some(LATER)
    } else {
        None
    }
}

/// An answer can get lost, and then the same comes again. An error is for the user to read.
pub async fn has(store: &Arc<Store>, id: &str, said: &Said) -> Result<bool, String> {
    let num = store.session_num(id);
    let num = num.ok_or("ADE cannot read this session")?;
    let read = move |conn: &Connection| {
        let mut query = conn.prepare_cached(
            "SELECT ts, body ->> 'outside' FROM rows
              WHERE session = ?1 AND body ->> 'type' = 'user' AND body ->> 'from' = 'ade'
                AND body ->> 'outside' IS NOT NULL
              ORDER BY idx DESC LIMIT ?2",
        )?;
        let all = query.query_map([num, COMPARED], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(all.collect::<rusqlite::Result<Vec<(i64, String)>>>()?)
    };
    let last = store.read(read).await;
    let last = last.map_err(|_| "ADE cannot read this session")?;
    let is_same = |(_, json): &(i64, String)| {
        let one: Option<Outside> = serde_json::from_str(json).ok();
        one == said.outside
    };
    if last.iter().any(is_same) {
        return Ok(true);
    }
    // Whoever looks should count, too. But this is what costs money here.
    let recent = |(at, _): &&(i64, String)| *at > now_ms() - DAY;
    if last.iter().filter(recent).count() >= MOST_A_DAY {
        return Err(format!(
            "The agent got {MOST_A_DAY} messages in 24 hours. ADE waits"
        ));
    }
    Ok(false)
}

/// Nothing in here comes from other people, and the numbers are all that changes.
fn words(app: Kind, comments: usize, checks: usize, conflicts: bool) -> String {
    let (request, place) = match app {
        Kind::Github => ("pull request", "GitHub"),
        Kind::Gitlab => ("merge request", "GitLab"),
    };
    let mut all = Vec::new();
    match comments {
        0 => {}
        1 => all.push("1 comment".to_owned()),
        many => all.push(format!("{many} comments")),
    }
    match checks {
        0 => {}
        1 => all.push("1 check that failed".to_owned()),
        many => all.push(format!("{many} checks that failed")),
    }
    if conflicts {
        all.push("conflicts with the branch that it goes into".to_owned());
    }
    let new = match &all[..] {
        [] => "something".to_owned(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    format!(
        "ADE watches the {request} of this session for the user. New there: {new}. Look at it, and \
         fix here what is wrong, as far as it fits the task of the user. When something is not \
         clear, ask the user. Don't push, and don't write anything at {place} by yourself: call \
         propose_pull_request to push, and propose_reply to answer. The user sends it, or not."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_should_say_what_is_new() {
        let new = |comments, checks, conflicts| {
            let words = words(Kind::Gitlab, comments, checks, conflicts);
            let rest = words.split_once("New there: ").unwrap().1;
            rest.split_once(". Look").unwrap().0.to_owned()
        };
        assert_eq!(new(1, 0, false), "1 comment");
        assert_eq!(
            new(2, 1, true),
            "2 comments, 1 check that failed and conflicts with the branch that it goes into"
        );
        assert!(words(Kind::Github, 1, 0, false).contains("at GitHub by yourself"));
    }
}
