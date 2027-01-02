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
use crate::model::{Author, Said, Status, When};
use crate::outside::Outside;
use crate::restart;

/// So many of the last messages of ADE are compared with a new one.
const COMPARED: i64 = 5;

#[derive(Debug, Default, Serialize, Deserialize)]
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
        let words = "This session is settled".to_owned();
        return Err(Failure(StatusCode::GONE, words));
    }
    app.agents.may_read(&session.agent).map_err(bad)?;
    let Some(outside) = news.outside else {
        return Ok(());
    };
    outside.check().map_err(bad)?;
    let text = words(outside.item.app, news.comments, news.checks, news.conflicts);
    if has(app, id, &outside).await? {
        return Ok(());
    }
    let waits = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let entry = sessions.get(id);
        entry.is_none_or(|entry| !entry.queue.messages.is_empty())
    };
    if session.status != Status::Done || waits || session.alone().is_some() {
        return Err(later("The agent hears of it when its turn is over"));
    }
    if session.limit.is_some() {
        return Err(later("The agent has reached a limit"));
    }
    if let Some(full) = restart::limit(&app.agents).await {
        return Err(later(&full.why));
    }
    let (reply, taken) = oneshot::channel();
    let prompt = Command::Prompt {
        said: Said {
            text,
            from: Some(Author::Ade),
            outside: Some(outside),
            ..Said::default()
        },
        when: When::AfterTurn,
        received: Instant::now(),
        reply,
    };
    app.agents.send(id, prompt)?;
    let taken = taken.await.map_err(|_| later("ADE is stopping"))?;
    taken.map_err(|words| later(&words))
}

/// An answer can get lost, and then the same comes again.
async fn has(app: &App, id: &str, outside: &Outside) -> Result<bool, Failure> {
    let num = app.store.session_num(id);
    let num = num.ok_or_else(|| not_found("session"))?;
    let waits = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let queue = sessions.get(id).map(|entry| Arc::clone(&entry.queue));
        let mut messages = queue.iter().flat_map(|queue| &queue.messages);
        messages.any(|one| one.outside.as_ref() == Some(outside))
    };
    let read = move |conn: &Connection| {
        let mut query = conn.prepare_cached(
            "SELECT body ->> 'outside' FROM rows
              WHERE session = ?1 AND body ->> 'type' = 'user' AND body ->> 'from' = 'ade'
                AND body ->> 'outside' IS NOT NULL
              ORDER BY idx DESC LIMIT ?2",
        )?;
        let all = query.query_map([num, COMPARED], |row| row.get::<_, String>(0))?;
        Ok(all.collect::<rusqlite::Result<Vec<_>>>()?)
    };
    let last = app.store.read(read).await?;
    let is_same = |json: &String| {
        let one: Option<Outside> = serde_json::from_str(json).ok();
        one.as_ref() == Some(outside)
    };
    Ok(waits || last.iter().any(is_same))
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
