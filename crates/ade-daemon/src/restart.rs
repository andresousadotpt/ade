//! Sessions that were cut off when the last server here ended go on by themselves. `docs/chat.md`
//! is the contract.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::agents::{Agents, Command};
use crate::http::Failure;
use crate::model::{Author, EventBody, Level, Said, Status};
use crate::store::{Cut, Entry, GONE, MOST_TRIES, Reached, Work, can_go_on, has_work, now_ms};
use crate::transcript::row_id;
use crate::{App, log};

pub const STOPPED: &str = "ADE stopped while the agent was working";
pub const COPIED: &str = "ADE stopped while the agent was working. Its data was copied or moved \
                          since then, so the agent waits for you";
/// How long the start of the server waits until all of them are saved.
const PATIENCE: Duration = Duration::from_secs(2);

/// Why a turn did not reach its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Restart,
    Limit,
}

/// For a message that the agent gets once more.
pub fn sent_again(why: Why) -> &'static str {
    match why {
        Why::Restart => "ADE stopped before the agent was at work, so it sends this message again",
        Why::Limit => {
            "The limit ended the turn before the agent was at work, so ADE sends this message again"
        }
    }
}

/// What the agent gets, when it has the message of the user already.
pub fn message(why: Why) -> Said {
    let happened = match why {
        Why::Restart => {
            "ADE was closed or restarted in the middle of your turn, or while a helper worked for \
             you. Helpers, questions and requests that were open have ended."
        }
        Why::Limit => {
            "A usage limit ended your turn in the middle, and now you can go on. \
             Questions and requests that were open have ended."
        }
    };
    Said {
        text: format!(
            "Go on where you stopped. {happened} A command that you started may be done, or may \
             still run. So look before you do a step again that changes something. Ask again for \
             what you still need."
        ),
        from: Some(Author::Ade),
        ..Said::default()
    }
}

/// What the agent gets when nobody knows whether it has this message.
pub fn message_with(why: Why, last: Said) -> Said {
    let Said { text, from, .. } = message(why);
    Said {
        text: format!(
            "{text}\n\nThe last message may not have reached you. If you don't know it, this is \
             it:\n\n{}",
            last.text
        ),
        from,
        ..last
    }
}

/// Lets the sessions go on, or says in them why not. Before apps connect, so that no app sees them
/// as done in between. `apart` is the time between two agents that start.
pub async fn go_on(agents: &Arc<Agents>, is_client: bool, cut: Vec<Cut>, apart: Duration) {
    if cut.is_empty() {
        return;
    }
    let reached = limit(agents).await;
    let now = Instant::now();
    let mut start = now;
    let mut replies = Vec::new();
    for cut in cut {
        let agent = agents.session(&cut.session).map(|session| session.agent);
        let is_known = agent.is_some_and(|agent| agents.program(&agent).is_some());
        let can_wait = !is_client && is_known && !agents.rules.get().waits_after_restart;
        let why = if !can_wait {
            Some(STOPPED.to_owned())
        } else if cut.tries >= MOST_TRIES {
            Some(format!(
                "{STOPPED}, again and soon after it had let the agent go on. So it waits for you now"
            ))
        } else {
            let why = reached.as_ref().map(|full| &full.why);
            why.map(|why| format!("{STOPPED}. It did not go on by itself: {why}"))
        };
        if let Some(why) = why {
            // Only that keeps it from going on, so it can wait for it.
            let limit = (reached.as_ref())
                .filter(|_| can_wait && cut.tries < MOST_TRIES)
                .and_then(|full| full.until)
                .map(|until| Reached {
                    until: Some(until),
                    waits: agents.rules.get().goes_on_after_limit,
                    tries: Some(cut.tries),
                });
            tell(agents, &cut.session, why, limit, None).await;
            continue;
        }
        let (reply, taken) = oneshot::channel();
        let id = cut.session.clone();
        if let Err(error) = agents.send(&id, Command::GoOn { cut, start, reply }) {
            log(format_args!("{id}: cannot go on: {error}"));
            tell(agents, &id, STOPPED.to_owned(), None, None).await;
            continue;
        }
        start += apart;
        let agents = Arc::clone(agents);
        replies.push(agents.tasks.clone().spawn(async move {
            if let Ok(Err(problem)) = taken.await {
                log(format_args!("{id}: cannot go on: {problem}"));
                let text = format!("{STOPPED}. It did not go on by itself: {problem}");
                tell(&agents, &id, text, None, None).await;
            }
        }));
    }
    for reply in replies {
        let _ = tokio::time::timeout_at(now + PATIENCE, reply).await;
    }
}

/// The limit of use that keeps them from going on.
pub struct Full {
    pub why: String,
    /// When it ends.
    pub until: Option<i64>,
}

pub async fn limit(agents: &Agents) -> Option<Full> {
    let limits = agents.rules.get().limits;
    let read = move |conn: &rusqlite::Connection| limits.reached(conn, now_ms());
    match agents.store.read(read).await {
        Ok(limit) => limit.map(|limit| Full {
            why: format!("{} is reached", limit.words),
            until: Some(limit.until),
        }),
        Err(error) => {
            log(format_args!("cannot read what was used: {error:#}"));
            Some(Full {
                why: "ADE cannot read how much was used".to_owned(),
                until: None,
            })
        }
    }
}

/// Says in a session why it does not go on, and no other limit keeps it waiting then. With
/// `while_waits`, only when it still waits for the limit that ends then.
pub async fn tell(
    agents: &Agents,
    session: &str,
    text: String,
    reached: Option<Reached>,
    while_waits: Option<i64>,
) {
    let notice = EventBody::Notice {
        row_id: row_id("notice"),
        level: Level::Error,
        text,
        action: None,
    };
    let work = Work {
        bodies: vec![notice],
        rests: true,
        reached,
        waits_for_limit: reached.is_none().then_some(false),
        while_waits,
        ..Work::default()
    };
    match agents.store.save_now(session, work).await {
        // Then the session is done without a word, and only the log says why.
        Err(problem) if problem != GONE => {
            log(format_args!(
                "{session}: cannot say that it waits: {problem}"
            ));
        }
        _ => {}
    }
}

// ---- Before the app closes ----

pub fn at_home() -> Router<Arc<App>> {
    Router::new().route("/working", get(working))
}

/// What ends with this server.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Working {
    /// Sessions whose agent works, or waits for the user in its turn.
    working: usize,
    /// How many of them go on when the server starts again.
    go_on: usize,
}

async fn working(State(app): State<Arc<App>>) -> Result<Json<Working>, Failure> {
    let open: Vec<Entry> = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        // A side chat belongs to another session.
        let open = sessions.values().filter(|entry| {
            let session = &entry.session;
            session.live && !session.side && session.status != Status::Done
        });
        open.cloned().collect()
    };
    let rests = app.agents.rules.get().waits_after_restart || limit(&app.agents).await.is_some();
    let count = move |conn: &rusqlite::Connection| {
        let (mut working, mut go_on) = (0, 0);
        for entry in &open {
            if has_work(conn, entry)? {
                working += 1;
                let cut = can_go_on(conn, entry, entry.session.updated_at, now_ms())?;
                go_on += usize::from(!rests && cut.is_some_and(|cut| cut.tries < MOST_TRIES));
            }
        }
        Ok(Working { working, go_on })
    };
    Ok(Json(app.store.read(count).await?))
}
